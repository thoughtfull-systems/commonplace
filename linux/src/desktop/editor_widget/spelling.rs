//! The note editor's spelling marks and correction menu.

use std::ops::Range;
use std::time::Duration;

use adw::prelude::*;
use commonplace_core::markdown::spelling::{base_dictionary, retain_misspellings};
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};

use super::{Content, EditorWidget, PasteTarget, Piece, units};

const CHECK_PAUSE: Duration = Duration::from_millis(150);

#[derive(Clone, Copy)]
pub(crate) enum SpellingAction {
    AddToSpace,
    IgnoreInNote,
}

#[derive(Default)]
pub(super) struct Check {
    generation: u64,
    pending: Option<glib::SourceId>,
    misspellings: Vec<Range<usize>>,
    pub(super) text: String,
    pub(super) menu: Option<gtk::PopoverMenu>,
}

impl Check {
    pub(super) fn cancel(&mut self) {
        if let Some(pending) = self.pending.take() {
            pending.remove();
        }
        self.generation = self.generation.wrapping_add(1);
    }

    pub(super) fn reset(&mut self) {
        self.menu.take();
        self.misspellings.clear();
        self.text.clear();
    }
}

impl EditorWidget {
    /// Enables spelling and connects the actions that accept a word.
    pub(crate) fn connect_spelling_word(&self, f: impl Fn(SpellingAction, String) + 'static) {
        *self.imp().spelling_word.borrow_mut() =
            Some(Box::new(move |(action, word)| f(action, word)));
    }

    /// Schedules a check after changes to the source or its space's dictionary.
    pub(crate) fn refresh_spelling(&self) {
        let imp = self.imp();
        let mut check = imp.spelling.borrow_mut();
        check.cancel();
        if imp.spelling_word.borrow().is_none() || imp.dictionary.get() {
            return;
        }
        let editor = imp.editor.borrow();
        let Some(editor) = editor.as_ref() else {
            return;
        };
        let Check {
            misspellings, text, ..
        } = &mut *check;
        if text != editor.text() {
            retain_misspellings(misspellings, text, editor.text());
            editor.text().clone_into(text);
        }
        let generation = check.generation;
        let widget = self.downgrade();
        check.pending = Some(glib::timeout_add_local_once(CHECK_PAUSE, move || {
            if let Some(widget) = widget.upgrade() {
                widget.run_spelling_check(generation);
            }
        }));
    }

    fn run_spelling_check(&self, generation: u64) {
        self.imp().spelling.borrow_mut().pending.take();
        let (text, accepted) = {
            let editor = self.imp().editor.borrow();
            let Some(editor) = editor.as_ref() else {
                return;
            };
            (
                editor.text().to_owned(),
                self.imp().accepted.borrow().clone(),
            )
        };
        let widget = self.downgrade();
        glib::spawn_future_local(async move {
            let checked =
                gio::spawn_blocking(move || base_dictionary().misspellings(&text, &accepted)).await;
            let (Some(widget), Ok(checked)) = (widget.upgrade(), checked) else {
                return;
            };
            let mut check = widget.imp().spelling.borrow_mut();
            if check.generation != generation || check.misspellings == checked {
                return;
            }
            check.misspellings = checked;
            drop(check);
            widget.relayout();
        });
    }

    pub(super) fn underline_misspellings(
        &self,
        attributes: &pango::AttrList,
        pieces: &[Piece],
        line: Range<usize>,
    ) {
        let check = self.imp().spelling.borrow();
        let first = check
            .misspellings
            .partition_point(|word| word.end <= line.start);
        for word in check.misspellings[first..]
            .iter()
            .take_while(|word| word.start < line.end)
        {
            for piece in pieces.iter().filter(|p| p.content == Content::Source) {
                let start = word.start.max(piece.source);
                let end = word.end.min(piece.source + piece.source_len);
                if start >= end {
                    continue;
                }
                let index =
                    |at| u32::try_from(piece.shown + (at - piece.source)).unwrap_or(u32::MAX);
                for mut attr in [
                    pango::AttrInt::new_underline(pango::Underline::Error).upcast(),
                    pango::AttrColor::new_underline_color(0xe600, 0x3400, 0x3400).upcast(),
                ] {
                    attr.set_start_index(index(start));
                    attr.set_end_index(index(end));
                    attributes.change(attr);
                }
            }
        }
    }

    fn misspelling_at(&self, x: f64, y: f64) -> Option<Range<usize>> {
        let lines = self.imp().lines.borrow();
        let line = lines
            .iter()
            .find(|line| line.y <= y && y < line.y + line.height)?;
        let (inside, index, _) = line
            .layout
            .xy_to_index(units(x - line.left), units(y - line.y));
        let index = usize::try_from(index).ok()?;
        if !inside
            || !line.pieces.iter().any(|p| {
                p.content == Content::Source && (p.shown..p.shown + p.len).contains(&index)
            })
        {
            return None;
        }
        let at = line.source(index);
        let check = self.imp().spelling.borrow();
        let i = check.misspellings.partition_point(|word| word.end <= at);
        check
            .misspellings
            .get(i)
            .filter(|word| word.contains(&at))
            .cloned()
    }

    pub(super) fn spelling_menu(&self, x: f64, y: f64) -> bool {
        if self.imp().read_only.get() {
            return false;
        }
        let Some(range) = self.misspelling_at(x, y) else {
            return false;
        };
        let (word, target) = {
            let editor = self.imp().editor.borrow();
            let Some(editor) = editor.as_ref() else {
                return false;
            };
            let Some(target) = editor.edit_target_for(range.clone()) else {
                return false;
            };
            (
                editor.text()[range].to_owned(),
                PasteTarget {
                    session: self.session(),
                    selection: target,
                },
            )
        };
        let dictionary = base_dictionary();
        let suggestions = gio::Menu::new();
        for suggestion in dictionary.suggestions(&word).into_iter().take(6) {
            let item = gio::MenuItem::new(Some(&suggestion), None);
            item.set_action_and_target_value(
                Some("spelling.replace"),
                Some(&suggestion.to_variant()),
            );
            suggestions.append_item(&item);
        }
        if suggestions.n_items() == 0 {
            suggestions.append(Some("No suggestions"), None);
        }
        let model = gio::Menu::new();
        model.append_section(None, &suggestions);
        model.append(Some("Add to Space Dictionary"), Some("spelling.add"));
        model.append(Some("Ignore in This Note"), Some("spelling.ignore"));
        let menu = gtk::PopoverMenu::from_model(Some(&model));
        #[allow(clippy::cast_possible_truncation)]
        menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        menu.set_has_arrow(false);
        let actions = gio::SimpleActionGroup::new();
        let replace = gio::SimpleAction::new("replace", Some(glib::VariantTy::STRING));
        let widget = self.downgrade();
        replace.connect_activate(move |_, value| {
            if let (Some(widget), Some(text)) =
                (widget.upgrade(), value.and_then(glib::Variant::str))
            {
                widget.paste_text(&target, text);
            }
        });
        actions.add_action(&replace);
        let session = self.session();
        for (name, choice) in [
            ("add", SpellingAction::AddToSpace),
            ("ignore", SpellingAction::IgnoreInNote),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let widget = self.downgrade();
            let word = word.clone();
            action.connect_activate(move |_, _| {
                if let Some(widget) = widget.upgrade()
                    && widget.session() == session
                    && let Some(accept) = widget.imp().spelling_word.borrow().as_ref()
                {
                    accept((choice, word.clone()));
                }
            });
            actions.add_action(&action);
        }
        menu.insert_action_group("spelling", Some(&actions));
        let widget = self.downgrade();
        menu.connect_closed(move |menu| {
            if let Some(widget) = widget.upgrade() {
                let mut check = widget.imp().spelling.borrow_mut();
                if check.menu.as_ref() == Some(menu) {
                    check.menu.take();
                }
            }
            let menu = menu.clone();
            glib::idle_add_local_once(move || {
                if menu.parent().is_some() {
                    menu.unparent();
                }
            });
        });
        let previous = self.imp().spelling.borrow_mut().menu.replace(menu.clone());
        if let Some(previous) = previous {
            previous.popdown();
        }
        menu.set_parent(self);
        menu.popup();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::pixels;
    use super::*;
    use std::collections::HashSet;
    // Omit the second "l" to exercise the correction path.
    const MISSPELLED: &str = concat!("spel", "ing");

    #[test]
    fn packaged_dictionary_checks_and_suggests() {
        let dictionary = base_dictionary();
        let text = format!("Check {MISSPELLED}");
        let words: Vec<_> = dictionary
            .misspellings(&text, &HashSet::new())
            .into_iter()
            .map(|range| &text[range])
            .collect();
        assert_eq!(words, [MISSPELLED]);
        assert!(
            dictionary
                .suggestions(MISSPELLED)
                .iter()
                .take(6)
                .any(|word| word == "spelling")
        );
    }

    fn until(mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while !ready() {
            assert!(
                std::time::Instant::now() < deadline,
                "Editor check timed out"
            );
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    #[test]
    #[ignore = "needs a graphical display"]
    fn spelling_menu_replaces_ignores_and_adds() {
        gtk::test_synced(|| {
            let source = format!("A **{MISSPELLED}** test with {MISSPELLED}");
            let widget = super::super::tests::widget(&format!("|{source}")).unwrap();
            let root = tempfile::tempdir().unwrap();
            let core = std::sync::Arc::new(commonplace_core::Core::open(root.path()).unwrap());
            let note = core.call(serde_json::json!({"op":"capture","body":source}));
            let id = note["id"].as_str().unwrap().to_owned();
            let space = note["space"].as_str().unwrap().to_owned();
            let state = core.clone();
            let editor = widget.downgrade();
            let current = id.clone();
            widget.connect_spelling_word(move |action, word| {
                let op = match action {
                    SpellingAction::AddToSpace => "spelling_add",
                    SpellingAction::IgnoreInNote => "spelling_ignore",
                };
                let result = state.call(serde_json::json!({"op":op,"id":current,"word":word}));
                assert!(result["error"].is_null(), "{result}");
                let config = state.call(serde_json::json!({"op":"spelling","id":current}));
                let widget = editor.upgrade().unwrap();
                *widget.imp().accepted.borrow_mut() =
                    serde_json::from_value(config["words"].clone()).unwrap();
                widget.refresh_spelling();
            });
            widget.set_context(core.clone(), id.clone(), space, HashSet::new(), false);
            let window = gtk::Window::builder()
                .child(&widget)
                .default_width(440)
                .build();
            window.present();
            until(|| widget.imp().spelling.borrow().misspellings.len() == 2);
            let point = |source_index| {
                let lines = widget.imp().lines.borrow();
                let line = &lines[0];
                let shown = u32::try_from(line.shown(source_index)).unwrap();
                let attrs = line.layout.attributes().unwrap().attributes();
                assert!(attrs.iter().any(|attr| {
                    attr.type_() == pango::AttrType::UnderlineColor
                        && attr.start_index() == shown
                        && attr.end_index() == shown + u32::try_from(MISSPELLED.len()).unwrap()
                }));
                let rect = line.layout.index_to_pos(i32::try_from(shown).unwrap());
                (
                    line.left + pixels(rect.x()) + pixels(rect.width()) / 2.0,
                    line.y + pixels(rect.y()) + pixels(rect.height()) / 2.0,
                )
            };

            let prefix = "Élan ";
            widget.type_text(prefix);
            point(4 + prefix.len());
            widget.edit(|e| assert!(e.undo()));
            let popup = || {
                let (x, y) = point(4);
                assert!(widget.spelling_menu(x, y));
                widget.imp().spelling.borrow().menu.clone().unwrap()
            };
            let menu = popup();
            menu.activate_action("spelling.replace", Some(&"spelling".to_variant()))
                .unwrap();
            menu.popdown();
            assert_eq!(
                widget.source(),
                format!("A **spelling** test with {MISSPELLED}")
            );
            let last = widget.source().rfind(MISSPELLED).unwrap();
            assert_eq!(
                widget.imp().spelling.borrow().misspellings,
                std::slice::from_ref(&(last..last + MISSPELLED.len()))
            );
            widget.edit(|e| assert!(e.undo()));
            assert_eq!(widget.source(), source);
            until(|| widget.imp().spelling.borrow().misspellings.len() == 2);
            let menu = popup();
            menu.activate_action("spelling.ignore", None).unwrap();
            menu.popdown();
            until(|| widget.imp().spelling.borrow().misspellings.is_empty());
            assert_eq!(widget.source(), source);
            widget.imp().accepted.borrow_mut().clear();
            widget.refresh_spelling();
            until(|| widget.imp().spelling.borrow().misspellings.len() == 2);
            let menu = popup();
            menu.activate_action("spelling.add", None).unwrap();
            menu.popdown();
            until(|| widget.imp().spelling.borrow().misspellings.is_empty());
            let dictionary = core.call(serde_json::json!({"op":"spelling_dictionary","id":id}));
            assert!(dictionary["body"].as_str().unwrap().ends_with(MISSPELLED));
            assert_eq!(widget.source(), source);
            window.destroy();
        });
    }
}
