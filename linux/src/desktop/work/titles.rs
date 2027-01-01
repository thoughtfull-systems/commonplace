//! Single click opens notes, double click edits only the first line.
use super::*;

pub(super) struct TitleEdit {
    pub(super) entry: gtk::Entry,
    stack: gtk::Stack,
    note: Value,
}

impl Area {
    pub(super) fn save_title(&self, ui: &Workspace) -> bool {
        let mut pending = self.rename.borrow_mut();
        let Some(edit) = pending.as_mut() else {
            return true;
        };
        let next = edit.entry.text();
        let next = next.trim();
        if next.is_empty() {
            edit.entry
                .set_tooltip_text(Some("Enter a title or press Escape to restore it"));
            return false;
        }
        let body = edit.note["body"].as_str().unwrap_or_default();
        let first = body.split('\n').next().unwrap_or_default();
        if next == first.trim() || next == details::title(&edit.note) {
            return true;
        }
        let id = &edit.note["id"];
        let Some(latest) = ui.request(json!({"op":"get","id":id})) else {
            return false;
        };
        let source = latest["body"].as_str().unwrap_or_default();
        let (current, suffix) = source.split_at(source.find('\n').unwrap_or(source.len()));
        if first != current {
            ui.toast("The title changed elsewhere. Press Escape to reload it.");
            return false;
        }
        let request = json!({
            "op":"edit","id":id,"expected":latest["version"],
            "body":format!("{}{suffix}",literal_title(next))
        });
        let Some(saved) = ui.request(request) else {
            return false;
        };
        if let Some(title) = descendant::<gtk::Label>(edit.stack.upcast_ref(), "cp-task-title") {
            title.set_label(details::title(&saved));
        }
        edit.note = saved;
        true
    }

    pub(super) fn finish_title(&self, ui: &Workspace, discard: bool) {
        if (discard || self.save_title(ui))
            && let Some(edit) = self.rename.take()
        {
            edit.stack.set_visible_child_name("label");
            if discard
                && let Some(note) = ui.request(json!({"op":"get","id":edit.note["id"]}))
                && let Some(label) =
                    descendant::<gtk::Label>(edit.stack.upcast_ref(), "cp-task-title")
            {
                label.set_label(details::title(&note));
            }
        }
    }

    pub(in crate::desktop) fn title_widget(
        &self,
        ui: &Rc<Workspace>,
        note: &Value,
        open: &gtk::Button,
    ) -> gtk::Stack {
        let stack = gtk::Stack::builder()
            .hexpand(true)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .build();
        stack.add_named(open, Some("label"));
        let entry = gtk::Entry::builder()
            .placeholder_text("Title")
            .width_chars(6)
            .build();
        stack.add_named(&entry, Some("entry"));
        let gesture = gtk::GestureClick::new();
        gesture.set_name(Some("task-title-clicks"));
        gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
        let count = Rc::new(Cell::new(0));
        gesture.connect_pressed(glib::clone!(
            #[strong]
            count,
            move |_, n, _, _| count.set(n)
        ));
        open.add_controller(gesture);
        let id = note["id"].as_str().unwrap_or_default().to_owned();
        open.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            entry,
            #[weak]
            stack,
            move |b| {
                let work = &ui.work;
                if let Some(timer) = work.pending.take() {
                    timer.remove();
                }
                match count.replace(0) {
                    0 => work.toggle(&ui, &id),
                    1 => {
                        let delay = b.settings().gtk_double_click_time().max(0) as u64;
                        let target = id.clone();
                        let timer = glib::timeout_add_local_once(
                            Duration::from_millis(delay),
                            glib::clone!(
                                #[weak]
                                ui,
                                #[strong]
                                b,
                                move || {
                                    ui.work.pending.take();
                                    if b.is_mapped() {
                                        ui.work.toggle(&ui, &target);
                                    }
                                }
                            ),
                        );
                        work.pending.replace(Some(timer));
                    }
                    2 => {
                        if !ui.save() {
                            return;
                        }
                        if work.task.borrow()["id"] == id {
                            work.close();
                            if let Some(parent) = work.drawer.parent().and_downcast::<gtk::Box>() {
                                parent.remove(&work.drawer);
                            }
                        }
                        let Some(note) = ui.request(json!({"op":"get","id":id})) else {
                            return;
                        };
                        entry.set_text(note["title"].as_str().unwrap_or_default());
                        work.rename.replace(Some(TitleEdit {
                            entry: entry.clone(),
                            stack: stack.clone(),
                            note,
                        }));
                        stack.set_visible_child_name("entry");
                        entry.grab_focus();
                    }
                    _ => {}
                }
            }
        ));
        entry.connect_changed(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if ui.work.rename.borrow().is_some() {
                    ui.save_after
                        .set(Some(Instant::now() + Duration::from_millis(750)));
                }
            }
        ));
        entry.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_| ui.work.finish_title(&ui, false)
        ));
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak]
            ui,
            move |_| ui.work.finish_title(&ui, false)
        ));
        entry.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    ui.work.finish_title(&ui, true);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        entry.add_controller(keys);
        stack
    }
}

pub(super) fn descendant<T: IsA<gtk::Widget>>(widget: &gtk::Widget, class: &str) -> Option<T> {
    if widget.has_css_class(class) {
        return widget.clone().downcast::<T>().ok();
    }
    let mut child = widget.first_child();
    while let Some(item) = child {
        if let Some(hit) = descendant(&item, class) {
            return Some(hit);
        }
        child = item.next_sibling();
    }
    None
}
