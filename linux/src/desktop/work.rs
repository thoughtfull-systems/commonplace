//! Task and project controls share the Markdown layout. The inline task
//! retains an independent editing session while the project stays open.
use super::*;
mod controls;
mod titles;
use controls::{Header, clear};
use editor_widget::EditorWidget;
use gtk::Orientation::{Horizontal, Vertical};
use titles::{TitleEdit, descendant};

pub(super) struct Area {
    main: Header,
    inline: Header,
    drawer: gtk::Box,
    pub(super) editor: EditorWidget,
    pub(super) task: RefCell<Value>,
    actions: gtk::Box,
    pub(super) dirty: Cell<bool>,
    entry: gtk::Entry,
    add: gtk::Button,
    completed: gtk::CheckButton,
    project: RefCell<Value>,
    // Unsubmitted quick-add text belongs to its project, never to the next selection.
    drafts: RefCell<std::collections::HashMap<String, String>>,
    rename: RefCell<Option<TitleEdit>>,
    pending: RefCell<Option<glib::SourceId>>,
    cached: RefCell<Value>,
}

impl Area {
    pub(super) fn new(main: &EditorWidget) -> Self {
        let editor = EditorWidget::default();
        editor.add_css_class("cp-note-editor");
        editor.add_css_class("cp-work-editor");
        editor.add_css_class("cp-task-drawer-editor");
        editor.update_property(&[gtk::accessible::Property::Label("Task title and notes")]);
        let drawer = gtk::Box::new(Vertical, 0);
        drawer.append(&editor);
        drawer.add_css_class("cp-task-drawer");
        let actions = gtk::Box::new(Horizontal, 2);
        actions.add_css_class("cp-work-header");
        let inline = Header::new(&editor, Some(&actions));
        let entry = gtk::Entry::builder()
            .placeholder_text("New task")
            .hexpand(true)
            .build();
        let completed = gtk::CheckButton::with_label("Show completed");
        Self {
            actions,
            main: Header::new(main, None),
            inline,
            drawer,
            editor,
            entry,
            completed,
            add: gtk::Button::builder()
                .label("Add a task")
                .css_classes(["flat"])
                .halign(gtk::Align::Start)
                .build(),
            dirty: Cell::default(),
            task: RefCell::default(),
            project: RefCell::default(),
            drafts: RefCell::default(),
            rename: RefCell::default(),
            pending: RefCell::default(),
            cached: RefCell::default(),
        }
    }

    pub(super) fn connect(&self, ui: &Rc<Workspace>) {
        let editor = &self.editor;
        editor.connect_edited(glib::clone!(
            #[weak]
            ui,
            move || {
                ui.work.dirty.set(true);
                ui.layout.save_status.set_label("Editing…");
                ui.save_after
                    .set(Some(Instant::now() + Duration::from_millis(450)));
            }
        ));
        editor.connect_error(glib::clone!(
            #[weak]
            ui,
            move |error| ui.toast(&error)
        ));
        editor.connect_open_link(glib::clone!(
            #[weak]
            ui,
            move |target| ui.follow_target(target)
        ));
        editor.connect_pick_link(glib::clone!(
            #[weak]
            ui,
            move |range| {
                let task = ui.work.task.borrow().clone();
                forms::editor_picker(&ui, &ui.work.editor, &task, range);
            }
        ));
        editor.connect_spelling_word(glib::clone!(
            #[weak]
            ui,
            move |action, word| {
                let op = match action {
                    editor_widget::SpellingAction::AddToSpace => "spelling_add",
                    editor_widget::SpellingAction::IgnoreInNote => "spelling_ignore",
                };
                let note = ui.work.task.borrow().clone();
                if ui
                    .request(json!({"op":op,"id":note["id"],"space":note["space"],"word":word}))
                    .is_some()
                {
                    ui.refresh_spelling();
                    ui.configure_spelling(&ui.work.editor, &note);
                }
            }
        ));
        self.add.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| ui.work.reveal_entry()
        ));
        self.completed.connect_toggled(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if !ui.loading.get() && ui.save() {
                    let project = ui.current.borrow()["id"].clone();
                    ui.reload(project.as_str())
                }
            }
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |entry| {
                let text = entry.text();
                let parent = ui.current.borrow().clone();
                if text.trim().is_empty() || parent["kind"] != "project" || !ui.save() {
                    return;
                }
                let request = json!({
                    "op":"create", "kind":"task",
                    "project":parent["id"], "body":literal_title(&text)
                });
                if ui.request(request).is_some() {
                    entry.set_text("");
                    // Its first action can remove the project from the planning results.
                    ui.reload(parent["id"].as_str());
                    entry.grab_focus();
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape && ui.save() {
                    ui.work.entry.set_text("");
                    ui.work.entry.set_visible(false);
                    ui.work.add.set_visible(true);
                    ui.layout.editor.grab_focus();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.entry.add_controller(keys);
        let escape = gtk::EventControllerKey::new();
        escape.connect_key_pressed(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape && ui.work.editor.is_focus() {
                    let target = ui.work.task.borrow()["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    ui.work.toggle(&ui, &target);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.editor.add_controller(escape);
    }

    pub(super) fn editing_task(&self) -> bool {
        self.editor.is_focus() && !self.task.borrow().is_null()
    }

    pub(super) fn reveal_entry(&self) {
        self.add.set_visible(false);
        self.entry.set_visible(true);
        self.entry.grab_focus();
    }

    pub(super) fn save(&self, ui: &Workspace) -> bool {
        if !self.save_title(ui) {
            return false;
        }
        if !self.dirty.get() {
            return true;
        }
        let note = self.task.borrow().clone();
        let request = json!({
            "op":"edit","id":note["id"],"expected":note["version"],
            "body":self.editor.source()
        });
        let Some(saved) = ui.request(request) else {
            ui.layout.save_status.set_label("Unsaved task");
            ui.layout.recover.set_visible(true);
            return false;
        };
        if let Some(row) = self.drawer.prev_sibling()
            && let Some(title) = descendant::<gtk::Label>(&row, "cp-task-title")
        {
            title.set_label(details::title(&saved));
        }
        // A child's body changes independently of its project.
        self.task.replace(saved);
        self.dirty.set(false);
        ui.layout.save_status.set_label("Saved");
        ui.layout.recover.set_visible(false);
        ui.load_titles(&self.editor, false);
        true
    }

    pub(super) fn toggle(&self, ui: &Rc<Workspace>, id: &str) {
        if !ui.save() {
            return;
        }
        if self.task.borrow()["id"] == id {
            self.close();
            ui.layout.editor.grab_focus();
        } else if let Some(note) = ui.request(json!({"op":"get","id":id})) {
            self.task.replace(note);
        } else {
            return;
        }
        let parent = ui.current.borrow().clone();
        self.children(ui, &parent);
        if !self.task.borrow().is_null() {
            self.editor.grab_focus();
        }
    }

    pub(super) fn discard_task(&self) {
        self.dirty.set(false);
        self.cached.take();
        self.close();
    }

    fn close(&self) {
        if !self.task.borrow().is_null() || self.editor.text().is_some() {
            self.task.take();
            self.editor.set_editor(None);
        }
    }

    fn open_inline(&self, ui: &Rc<Workspace>, note: &Value) {
        let editor = &self.editor;
        let text = note["body"].as_str().unwrap_or_default();
        let changed = !editor.editing_note(note);
        if changed || editor.source() != text {
            let cursor = editor.selection();
            editor.set_editor(Some(editor_widget::draft(text)));
            if !changed {
                editor.select(cursor);
            }
            editor.set_read_only(false);
            ui.configure_spelling(editor, note);
            ui.load_titles(editor, true);
        }
        self.task.replace(note.clone());
        self.inline.show(ui, editor, note, true);
        let trailing = &self.actions;
        clear(trailing);
        for (icon, hint, open) in [
            ("view-fullscreen-symbolic", "Open task", true),
            ("window-close-symbolic", "Close task editor", false),
        ] {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .tooltip_text(hint)
                .css_classes(["flat"])
                .build();
            let id = note["id"].as_str().unwrap_or_default().to_owned();
            button.connect_clicked(glib::clone!(
                #[weak]
                ui,
                move |_| {
                    if open {
                        ui.visit(&id)
                    } else {
                        ui.work.toggle(&ui, &id)
                    }
                }
            ));
            trailing.append(&button);
        }
    }

    pub(super) fn display(&self, ui: &Rc<Workspace>, note: &Value) {
        self.main.show(ui, &ui.layout.editor, note, false);
        let parent = if note["kind"] == "project" && note["trashed"] != true {
            note["id"].clone()
        } else {
            Value::Null
        };
        if *self.project.borrow() != parent {
            self.rename.take();
            if let Some(open) = self.pending.take() {
                open.remove();
            }
            self.cached.take();
            let mut drafts = self.drafts.borrow_mut();
            if let Some(previous) = self.project.borrow().as_str()
                && !self.entry.text().is_empty()
            {
                drafts.insert(previous.to_owned(), self.entry.text().to_string());
            }
            let draft = parent
                .as_str()
                .and_then(|id| drafts.remove(id))
                .unwrap_or_default();
            self.entry.set_text(&draft);
            self.entry.set_visible(!draft.is_empty());
            let loading = ui.loading.replace(true);
            self.completed.set_active(false);
            ui.loading.set(loading);
            self.close();
            self.project.replace(parent.clone());
        }
        if parent.is_null() {
            clear(&ui.layout.panel.tasks);
            ui.layout.panel.tasks.set_visible(false);
        } else {
            self.children(ui, note);
        }
    }

    fn children(&self, ui: &Rc<Workspace>, project: &Value) {
        let panel = &ui.layout.panel;
        let list = &panel.tasks;
        let focus = self.entry.has_focus() || self.entry.focus_child().is_some();
        let editing = self.editor.is_focus();

        list.set_visible(true);
        let Some(reply) = ui.request(json!({"op":"list","project":project["id"]})) else {
            return;
        };
        let Some(tasks) = reply["notes"].as_array() else {
            return;
        };
        let active = self.task.borrow()["id"].clone();
        // The workspace polls for changes. Keep the focused field, undo stack
        // and popovers attached while the result and display options are stable.
        // Body versions do not change with metadata, and timestamps can tie.
        let state = json!([
            tasks,
            active,
            self.completed.is_active(),
            project["archived"],
            project["scheduled-on"],
            project["due-on"]
        ]);
        if *self.cached.borrow() == state && list.first_child().is_some() {
            return;
        }
        self.cached.replace(state);
        clear(list);
        let mut attached = false;
        let add = project["archived"] != true;
        let heading = gtk::Box::new(Horizontal, 6);
        let label = layout::label("Tasks", "heading");
        label.set_hexpand(true);
        heading.append(&label);
        heading.append(&self.completed);
        heading.set_visible(!tasks.is_empty());
        list.append(&heading);
        for (index, task) in tasks.iter().enumerate() {
            if task["completed"] == true && !self.completed.is_active() {
                continue;
            }
            panel.relation(ui, task, Some((index, tasks.len())));
            if task["id"] == active {
                self.open_inline(ui, task);
                list.append(&self.drawer);
                attached = true;
            }
        }
        if !attached {
            self.close();
        }
        if add {
            let typing = (self.entry.get_visible() && (focus || !self.entry.text().is_empty()))
                || !tasks.is_empty();
            self.entry.set_visible(typing);
            self.add.set_visible(!typing);
            list.append(&self.add);
            list.append(&self.entry);
            if focus {
                self.entry.grab_focus_without_selecting();
            }
        }
        if editing && attached {
            self.editor.grab_focus();
        }
    }
}

/// The quick-add field accepts a literal title, even when it starts with "# " or "- ".
fn literal_title(text: &str) -> String {
    let mut source = String::new();
    for ch in text.trim().chars() {
        if ch.is_ascii_punctuation() {
            source.push('\\');
        }
        source.push(ch);
    }
    source
}

#[cfg(test)]
pub(super) mod tests;
