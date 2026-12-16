//! A fixed Inbox pass. Incoming captures wait for the next pass.
use super::*;
use gtk::Orientation::{Horizontal, Vertical};

pub(super) struct Session {
    queue: Vec<Value>,
    index: Cell<usize>,
    processed: Cell<usize>,
    skipped: Cell<usize>,
    note: RefCell<Value>,
    editor: gtk::TextView,
    title: gtk::Entry,
    title_view: gtk::Stack,
    progress: gtk::Label,
    bar: gtk::ProgressBar,
    position: gtk::Label,
    feedback: gtk::Label,
    actions: gtk::Box,
    task: gtk::Button,
    project: gtk::Button,
    keep: gtk::Button,
    done: gtk::Button,
    retry: gtk::Button,
    skip: gtk::Button,
    rescue: gtk::Button,
    editor_page: gtk::ScrolledWindow,
    paused: Vec<gio::SimpleAction>,
}

impl Session {
    fn load(&self, ui: &Workspace) {
        self.feedback.set_visible(false);
        self.rescue.set_visible(false);
        self.retry.set_visible(false);
        while let Some(original) = self.queue.get(self.index.get()) {
            let index = self.index.get() + 1;
            self.bar
                .set_fraction(index as f64 / self.queue.len() as f64);
            self.position
                .set_label(&format!("{index} of {}", self.queue.len()));
            match call(&ui.core, json!({"op":"get","id":original["id"]})) {
                Ok(note) if note["inbox"] == true && note["trashed"] != true => {
                    self.progress.set_label(&format!(
                        "Inbox    ·    {}",
                        space_name(&ui.status.borrow(), &note["space"]),
                    ));
                    self.progress.set_visible(true);
                    self.actions.set_visible(true);
                    self.editor_page.set_visible(true);
                    self.title_view.set_visible(true);
                    self.skip.set_visible(false);
                    let memo = note["kind"] == "memo";
                    let promote = memo || (note["kind"] == "task" && note["series"].is_null());
                    self.task.set_visible(memo);
                    self.project.set_visible(promote);
                    self.keep
                        .set_label(if memo { "Keep memo" } else { "Process" });
                    let buffer = self.editor.buffer();
                    buffer.begin_irreversible_action();
                    let source = note["body"].as_str().unwrap_or_default();
                    let (title, body) = source.split_once('\n').unwrap_or((source, ""));
                    self.title.set_text(title);
                    self.title_view.set_visible_child_name("heading");
                    buffer.set_text(body);
                    buffer.end_irreversible_action();
                    buffer.set_modified(false);
                    buffer.place_cursor(&buffer.start_iter());
                    self.editor
                        .scroll_to_iter(&mut buffer.start_iter(), 0.0, false, 0.0, 0.0);
                    self.note.replace(note);
                    return;
                }
                Err(error) if error != "Note not found" => {
                    self.note.take();
                    self.progress.set_label("Unable to load this item");
                    self.progress.set_visible(true);
                    self.editor_page.set_visible(false);
                    self.title_view.set_visible(false);
                    self.actions.set_visible(false);
                    self.feedback.set_label(&error);
                    self.feedback.set_visible(true);
                    self.retry.set_visible(true);
                    self.skip.set_visible(true);
                    return;
                }
                _ => self.index.set(self.index.get() + 1),
            }
        }
        self.note.take();
        self.position.set_label("");
        self.bar.set_fraction(1.0);
        self.progress.set_visible(true);
        self.progress.set_label(if self.queue.is_empty() {
            "Inbox is empty"
        } else {
            "Inbox pass complete"
        });
        if !self.queue.is_empty() {
            self.feedback.set_label(&format!(
                "{} processed  ·  {} skipped",
                self.processed.get(),
                self.skipped.get()
            ));
            self.feedback.set_visible(true);
        }
        self.actions.set_visible(false);
        self.editor_page.set_visible(false);
        self.title_view.set_visible(false);
        self.skip.set_visible(false);
        self.done.set_visible(true);
        self.done.grab_focus();
    }

    fn draft(&self, original: &Value) -> String {
        let title = self.title.text();
        let body = text(&self.editor);
        if !body.is_empty()
            || original["body"]
                .as_str()
                .is_some_and(|source| source.contains('\n'))
        {
            format!("{title}\n{body}")
        } else {
            title.into()
        }
    }

    fn apply(&self, ui: &Workspace, decision: &str) -> bool {
        let note = self.note.borrow();
        if note.is_null() {
            return true;
        }
        let draft = self.draft(&note);
        let edited = note["body"] != draft;
        if decision == "skip" && !edited {
            return true;
        }
        let result = call(
            &ui.core,
            json!({
                "op":"triage", "id":note["id"], "expected":note["version"],
                "decision":decision, "body":draft,
            }),
        );
        match result {
            Ok(_) => true,
            Err(error) => {
                self.feedback.set_label(&error);
                self.feedback.set_visible(true);
                self.rescue.set_visible(edited);
                false
            }
        }
    }
}

pub(super) fn start(ui: &Rc<Workspace>) {
    if ui.inbox.borrow().is_some() || ui.window.visible_dialog().is_some() || !ui.save() {
        return;
    }
    let Some(mut response) = ui.request(json!({"op":"list","view":"inbox"})) else {
        return;
    };
    let Some(mut queue) = response["notes"].take().as_array().cloned() else {
        return;
    };
    queue.sort_by_key(|note| {
        (
            note["created"].as_i64(),
            note["id"].as_str().unwrap_or_default().to_owned(),
        )
    });

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&layout::label("Inbox review", "title")));
    header.add_css_class("classic-chrome");
    let exit = layout::command("Exit", "go-previous-symbolic", "", "flat");
    exit.set_widget_name("inbox-exit");
    header.pack_start(&exit);
    let position = layout::label("", "secondary");
    header.pack_end(&position);
    let view = adw::ToolbarView::new();
    view.set_vexpand(true);
    view.add_top_bar(&header);

    let body = gtk::Box::new(Vertical, 12);
    layout::inset(&body, 20, 21);
    let bar = gtk::ProgressBar::new();
    bar.add_css_class("inbox-progress");
    bar.update_property(&[gtk::accessible::Property::Label("Inbox review progress")]);
    body.append(&bar);
    let progress = layout::label("", "secondary");
    body.append(&progress);
    let title = gtk::Entry::builder()
        .css_classes(["inbox-title"])
        .placeholder_text("Title")
        .width_chars(8)
        .build();
    title.set_widget_name("inbox-title");
    title.update_property(&[gtk::accessible::Property::Label("Note title")]);
    let headline = layout::label("", "inbox-title");
    headline.set_wrap(true);
    headline.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    headline.set_ellipsize(gtk::pango::EllipsizeMode::None);
    let title_button = gtk::Button::builder()
        .child(&headline)
        .tooltip_text("Edit title")
        .css_classes(["flat", "inbox-title-toggle"])
        .build();
    let title_view = gtk::Stack::new();
    title_view.set_vhomogeneous(false);
    title_view.add_named(&title_button, Some("heading"));
    title_view.add_named(&title, Some("edit"));
    title.connect_changed(glib::clone!(
        #[weak]
        headline,
        move |title| {
            let text = title.text();
            let plain = text.trim_start_matches('#').trim();
            headline.set_label(if plain.is_empty() { "Untitled" } else { plain });
        }
    ));
    title_button.connect_clicked(glib::clone!(
        #[weak]
        title_view,
        #[weak]
        title,
        move |_| {
            title_view.set_visible_child_name("edit");
            title.grab_focus_without_selecting();
        }
    ));
    let title_focus = gtk::EventControllerFocus::new();
    title_focus.connect_leave(glib::clone!(
        #[weak]
        title_view,
        move |_| {
            title_view.set_visible_child_name("heading");
        }
    ));
    title.add_controller(title_focus);
    title.connect_activate(glib::clone!(
        #[weak]
        title_button,
        move |_| {
            title_button.grab_focus();
        }
    ));
    body.append(&title_view);
    let editor = layout::editor("Inbox note body");
    editor.set_top_margin(12);
    editor.set_bottom_margin(12);
    editor.set_left_margin(13);
    editor.set_right_margin(13);
    let editor_page = layout::scroll(&editor);
    editor_page.add_css_class("inbox-editor");
    editor_page.set_min_content_height(180);
    editor_page.set_vexpand(false);
    editor.set_vexpand(false);
    body.append(&editor_page);

    let feedback = layout::label("", "secondary");
    feedback.set_wrap(true);
    feedback.set_ellipsize(gtk::pango::EllipsizeMode::None);
    body.append(&feedback);
    let rescue = gtk::Button::with_label("Save draft as a new capture");
    rescue.set_visible(false);
    body.append(&rescue);
    let retry = gtk::Button::with_label("Retry");
    let skip_unavailable = gtk::Button::with_label("Skip item");

    let actions = gtk::Box::new(Horizontal, 8);
    actions.add_css_class("inbox-footer");
    let skip = gtk::Button::with_label("Skip");
    skip.set_valign(gtk::Align::Start);
    skip.add_css_class("flat");
    skip.add_css_class("classic-button");
    actions.append(&skip);
    let trailing = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .min_children_per_line(1)
        .max_children_per_line(4)
        .column_spacing(6)
        .row_spacing(6)
        .hexpand(true)
        .halign(gtk::Align::End)
        .build();
    actions.append(&trailing);
    let task = gtk::Button::with_label("Make task");
    let project = gtk::Button::with_label("Make project");
    let trash = gtk::Button::with_label("Trash");
    trash.add_css_class("flat");
    let keep = gtk::Button::with_label("Keep memo");
    keep.set_tooltip_text(Some("Process and advance (Ctrl+Enter)"));
    for (button, style) in [
        (&task, "classic-outline"),
        (&project, "classic-outline"),
        (&trash, "classic-danger"),
        (&keep, "suggested-action"),
    ] {
        button.add_css_class("classic-button");
        button.add_css_class(style);
        let item = gtk::FlowBoxChild::new();
        item.set_focusable(false);
        item.set_child(Some(button));
        item.set_width_request(108);
        trailing.append(&item);
        button
            .bind_property("visible", &item, "visible")
            .sync_create()
            .build();
    }
    let done = gtk::Button::with_label("Done");
    done.add_css_class("classic-button");
    done.add_css_class("suggested-action");
    done.set_halign(gtk::Align::End);
    done.set_visible(false);
    let recovery = gtk::Box::new(Horizontal, 8);
    recovery.append(&retry);
    recovery.append(&skip_unavailable);
    body.append(&recovery);
    let spacer = gtk::Box::new(Vertical, 0);
    spacer.set_vexpand(true);
    body.append(&spacer);
    body.append(&actions);
    body.append(&done);
    let clamp = adw::Clamp::builder().maximum_size(768).child(&body).build();
    view.set_content(Some(&clamp));
    ui.layout.inbox.append(&view);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        ui,
        #[weak]
        keep,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, modifiers| {
            use gtk::gdk::{Key, ModifierType};
            if key == Key::Escape {
                stop(&ui);
                return glib::Propagation::Stop;
            }
            if matches!(key, Key::Return | Key::KP_Enter)
                && modifiers.contains(ModifierType::CONTROL_MASK)
                && !modifiers.intersects(
                    ModifierType::SHIFT_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK,
                )
                && keep.is_mapped()
            {
                keep.emit_clicked();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    view.add_controller(keys);

    // Review owns the window while it is active. Global capture and quit still work.
    let paused = ui
        .window
        .list_actions()
        .into_iter()
        .filter(|name| !matches!(name.as_str(), "new" | "quit"))
        .filter_map(|name| {
            ui.window
                .lookup_action(&name)?
                .downcast::<gio::SimpleAction>()
                .ok()
        })
        .filter(|action| action.is_enabled())
        .collect::<Vec<_>>();
    for action in &paused {
        action.set_enabled(false);
    }
    let state = Rc::new(Session {
        queue,
        index: Cell::new(0),
        processed: Cell::new(0),
        skipped: Cell::new(0),
        note: RefCell::default(),
        editor,
        title,
        title_view,
        editor_page,
        progress,
        bar,
        position,
        feedback,
        actions: actions.clone(),
        task: task.clone(),
        project: project.clone(),
        keep: keep.clone(),
        done: done.clone(),
        retry: retry.clone(),
        skip: skip_unavailable.clone(),
        paused,
        rescue: rescue.clone(),
    });

    for (button, decision) in [
        (task, "task"),
        (project, "project"),
        (trash, "trash"),
        (skip, "skip"),
        (keep, "keep"),
        (skip_unavailable, "skip"),
    ] {
        button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            state,
            move |_| {
                if state.apply(&ui, decision) {
                    let count = if decision == "skip" {
                        &state.skipped
                    } else {
                        &state.processed
                    };
                    count.set(count.get() + 1);
                    state.index.set(state.index.get() + 1);
                    state.load(&ui);
                }
            }
        ));
    }
    for button in [exit.clone(), done] {
        button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                stop(&ui);
            }
        ));
    }
    retry.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        state,
        move |_| state.load(&ui)
    ));
    rescue.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        state,
        move |_| {
            if ui
                .request(json!({"op":"capture","body":state.draft(&state.note.borrow())}))
                .is_some()
            {
                state.skipped.set(state.skipped.get() + 1);
                state.index.set(state.index.get() + 1);
                state.load(&ui);
            }
        }
    ));
    ui.inbox.replace(Some(state.clone()));
    ui.layout.pages.set_visible_child_name("inbox");
    exit.grab_focus();
    state.load(ui);
}

pub(super) fn stop(ui: &Rc<Workspace>) -> bool {
    let active = ui.inbox.borrow().clone();
    let Some(state) = active else {
        return true;
    };
    if !state.apply(ui, "skip") {
        return false;
    }
    ui.inbox.take();
    for action in &state.paused {
        action.set_enabled(true);
    }
    if ui.current.borrow().is_null() {
        ui.layout.pages.set_visible_child_name("library");
    } else {
        ui.layout.pages.set_visible_child_name("note");
    }
    if let Some(view) = ui.layout.inbox.first_child() {
        ui.layout.inbox.remove(&view);
    }
    ui.refresh(true);
    true
}
