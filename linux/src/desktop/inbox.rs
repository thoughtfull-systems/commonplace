//! A fixed Inbox pass. Incoming captures wait for the next pass.
use super::*;
use gtk::Orientation::{Horizontal, Vertical};

// Compact fields below the editor use the same draft until an action is chosen.
fn field(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(Horizontal, 8);
    row.set_valign(gtk::Align::Center);
    row.append(&layout::label(label, "dimmed"));
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(label)]);
    row.append(widget);
    row
}

struct Picker {
    widget: gtk::DropDown,
    values: Vec<Value>,
}

impl Picker {
    fn new(options: impl Iterator<Item = (Value, String)>, current: &Value) -> Self {
        let (mut values, mut labels): (Vec<_>, Vec<_>) = options.unzip();
        if !current.is_null() && !values.contains(current) {
            values.push(current.clone());
            labels.push("Unavailable on this device".into());
        }
        let strings = labels.iter().map(String::as_str).collect::<Vec<_>>();
        let widget = gtk::DropDown::from_strings(&strings);
        widget.set_enable_search(strings.len() > 5);
        widget.set_selected(
            values
                .iter()
                .position(|value| value == current)
                .unwrap_or(0) as u32,
        );
        Self { widget, values }
    }

    fn value(&self) -> Value {
        self.values
            .get(self.widget.selected() as usize)
            .cloned()
            .unwrap_or_default()
    }
}

fn date_field(label: &str, value: &Value) -> (gtk::Box, gtk::Entry) {
    let entry = gtk::Entry::builder()
        .text(value.as_str().unwrap_or_default())
        .placeholder_text("YYYY-MM-DD")
        .build();
    entry.set_widget_name(&format!("inbox-{}", label.to_ascii_lowercase()));
    let button = gtk::MenuButton::builder().build();
    button.set_widget_name(&format!("inbox-{}-picker", label.to_ascii_lowercase()));
    let update_label = glib::clone!(
        #[weak]
        button,
        move |entry: &gtk::Entry| {
            let value = entry.text();
            button.set_label(if value.is_empty() {
                "None"
            } else {
                value.as_str()
            });
        }
    );
    update_label(&entry);
    entry.connect_changed(update_label);
    let calendar = gtk::Calendar::new();
    let popup = gtk::Popover::new();
    let content = gtk::Box::new(Vertical, 6);
    content.append(&entry);
    content.append(&calendar);
    let clear = gtk::Button::with_label("Clear");
    content.append(&clear);
    popup.set_child(Some(&content));
    button.set_popover(Some(&popup));
    popup.connect_visible_notify(glib::clone!(
        #[weak]
        entry,
        #[weak]
        calendar,
        move |popup| {
            if popup.is_visible()
                && let Ok(day) = glib::DateTime::from_iso8601(
                    &format!("{}T12:00:00Z", entry.text().trim()),
                    None,
                )
                .or_else(|_| glib::DateTime::now_local())
            {
                calendar.select_day(&day);
            }
        }
    ));
    forms::connect_calendar_selection(
        &calendar,
        glib::clone!(
            #[weak]
            entry,
            #[weak]
            calendar,
            #[weak]
            popup,
            move || {
                if let Ok(date) = calendar.date().format("%Y-%m-%d") {
                    entry.set_text(&date);
                    popup.popdown();
                }
            }
        ),
    );
    clear.connect_clicked(glib::clone!(
        #[weak]
        entry,
        #[weak]
        popup,
        move |_| {
            entry.set_text("");
            popup.popdown();
        }
    ));
    entry.connect_activate(glib::clone!(
        #[weak]
        popup,
        move |_| popup.popdown()
    ));
    (field(label, &button), entry)
}

struct WorkFields {
    kind: Picker,
    status: gtk::DropDown,
    completed: gtk::CheckButton,
    parent: Option<forms::NoteSearch>,
    scheduled: gtk::Entry,
    due: gtk::Entry,
    waiting: gtk::DropDown,
    reason: gtk::Entry,
    blocker: forms::NoteSearch,
}

impl WorkFields {
    fn build(ui: &Workspace, host: &gtk::Box, note: &Value) -> Self {
        let types: &[(&str, &str)] = if note["series"].is_string() {
            &[("task", "Task")]
        } else {
            &[("memo", "Memo"), ("task", "Task"), ("project", "Project")]
        };
        let kind = Picker::new(
            types
                .iter()
                .map(|(value, label)| (json!(value), (*label).into())),
            &note["kind"],
        );
        kind.widget.set_widget_name("inbox-type");
        kind.widget.set_sensitive(types.len() > 1);
        let top = gtk::Box::new(Horizontal, 12);
        top.append(&field("Type", &kind.widget));
        host.append(&top);
        let state = gtk::Box::new(Horizontal, 12);
        top.append(&state);
        let content = gtk::Box::new(Vertical, 8);
        host.append(&content);
        let memo_index = types.iter().position(|(value, _)| *value == "memo");
        let task_index = types.iter().position(|(value, _)| *value == "task");
        let show_work = glib::clone!(
            #[weak]
            content,
            #[weak]
            state,
            move |widget: &gtk::DropDown| {
                let work = Some(widget.selected() as usize) != memo_index;
                content.set_visible(work);
                state.set_visible(work);
            }
        );
        show_work(&kind.widget);
        kind.widget.connect_selected_notify(show_work);
        let status = gtk::DropDown::from_strings(&["Active", "Someday", "Maybe"]);
        status.set_widget_name("inbox-status");
        status.set_selected(match note["status"].as_str() {
            Some("someday") => 1,
            Some("maybe") => 2,
            _ => 0,
        });
        state.append(&field("Status", &status));
        let completed = gtk::CheckButton::with_label("Completed");
        completed.set_active(note["completed"] == true);
        state.append(&completed);

        let dates = gtk::Box::new(Horizontal, 12);
        content.append(&dates);
        let (due_field, due) = date_field("Due", &note["due-on"]);
        dates.append(&due_field);
        let (scheduled_field, scheduled) = date_field("Scheduled", &note["scheduled-on"]);
        dates.append(&scheduled_field);
        let parent = note["series"].is_null().then(|| {
            let id = note["id"].clone();
            let mut request = json!({"op":"list","kind":"project"});
            if note["project"].is_string() {
                request["space"] = note["space"].clone();
            }
            let picker = forms::NoteSearch::new(
                ui,
                &note["project"],
                "Top level",
                "Search projects",
                request,
                move |n| n["id"] != id && n["completed"] != true && n["archived"] != true,
            );
            picker.button.set_widget_name("inbox-parent-search");
            let row = field("In", &picker.widget);
            picker.widget.set_hexpand(true);
            row.set_hexpand(true);
            content.append(&row);
            let show_parent = glib::clone!(
                #[weak]
                row,
                move |widget: &gtk::DropDown| row
                    .set_visible(Some(widget.selected() as usize) == task_index)
            );
            show_parent(&kind.widget);
            kind.widget.connect_selected_notify(show_parent);
            picker
        });
        let wait = gtk::Box::new(Horizontal, 8);
        content.append(&wait);
        let waiting = gtk::DropDown::from_strings(&["Not waiting", "For something", "For a task"]);
        waiting.set_widget_name("inbox-waiting");
        waiting.set_selected(if note["blocked-by"].is_string() {
            2
        } else {
            u32::from(note["waiting-for"].is_string())
        });
        wait.append(&field("Waiting", &waiting));
        let reason = gtk::Entry::builder()
            .placeholder_text("Who or what")
            .text(note["waiting-for"].as_str().unwrap_or_default())
            .hexpand(true)
            .build();
        reason.set_widget_name("inbox-reason");
        wait.append(&reason);
        let id = note["id"].clone();
        let blocker = forms::NoteSearch::new(
            ui,
            &note["blocked-by"],
            "Choose a task",
            "Search tasks",
            json!({"op":"list","kind":"task"}),
            move |n| n["id"] != id && n["archived"] != true,
        );
        blocker.button.set_widget_name("inbox-blocker-search");
        blocker.widget.set_hexpand(true);
        wait.append(&blocker.widget);
        let toggle = glib::clone!(
            #[weak]
            reason,
            #[weak(rename_to=widget)]
            blocker.widget,
            move |waiting: &gtk::DropDown| {
                reason.set_visible(waiting.selected() == 1);
                widget.set_visible(waiting.selected() == 2);
            }
        );
        toggle(&waiting);
        waiting.connect_selected_notify(toggle);
        Self {
            kind,
            status,
            completed,
            parent,
            scheduled,
            due,
            waiting,
            reason,
            blocker,
        }
    }

    fn changes(&self, note: &Value) -> Result<Value, String> {
        let kind = self.kind.value();
        if kind == "memo" {
            return Ok(if note["kind"] == "memo" {
                json!({})
            } else {
                json!({"kind":"memo"})
            });
        }
        let status = ["active", "someday", "maybe"][self.status.selected() as usize];
        let mut fields = json!({
            "scheduled-on":forms::optional(&self.scheduled), "due-on":forms::optional(&self.due),
            "kind":kind, "status":status,
            "completed":self.completed.is_active(),
        });
        if let Some(parent) = &self.parent {
            fields["project"] = if kind == "project" {
                Value::Null
            } else {
                parent.value()
            };
        }
        fields["waiting-for"] = if self.waiting.selected() == 1 {
            let reason = forms::optional(&self.reason);
            if reason.is_null() {
                return Err("Enter what you’re waiting for".into());
            }
            reason
        } else {
            Value::Null
        };
        fields["blocked-by"] = if self.waiting.selected() == 2 {
            let blocker = self.blocker.value();
            if blocker.is_null() {
                return Err("Choose a prerequisite task".into());
            }
            blocker
        } else {
            Value::Null
        };
        fields
            .as_object_mut()
            .unwrap()
            .retain(|key, value| note[key] != *value);
        Ok(fields)
    }
}

pub(super) struct Session {
    queue: Vec<Value>,
    index: Cell<usize>,
    processed: Cell<usize>,
    skipped: Cell<usize>,
    note: RefCell<Value>,
    editor: gtk::TextView,
    heading: gtk::Label,
    progress: gtk::Label,
    position: gtk::Label,
    feedback: gtk::Label,
    actions: gtk::Box,
    work_host: gtk::Box,
    file_row: gtk::Box,
    file_info: gtk::Label,
    file_open: gtk::Button,
    file_preview: files::ImagePreview,
    fields: RefCell<Option<WorkFields>>,
    done: gtk::Button,
    retry: gtk::Button,
    skip: gtk::Button,
    rescue: gtk::Button,
    editor_page: gtk::ScrolledWindow,
    scroll: gtk::ScrolledWindow,
    paused: Vec<gio::SimpleAction>,
}

impl Session {
    pub(super) fn file_available(&self, core: &Arc<Core>, id: &str) {
        let mut note = self.note.borrow_mut();
        if note["id"] == id && note["kind"] == "file" {
            note["file-available"] = true.into();
            self.file_info.set_label(&files::summary(&note));
            self.file_open.set_label("Open file");
            self.file_preview.display(core, &note);
        }
    }

    fn load(&self, ui: &Workspace) {
        self.feedback.set_visible(false);
        self.rescue.set_visible(false);
        self.retry.set_visible(false);
        while let Some(original) = self.queue.get(self.index.get()) {
            let remaining = self.queue.len() - self.index.get();
            self.progress.set_label(&if remaining == 1 {
                "Last one".into()
            } else {
                format!("{} more", remaining - 1)
            });
            match call(&ui.core, json!({"op":"get","id":original["id"]})) {
                Ok(note) if note["inbox"] == true && note["trashed"] != true => {
                    self.heading.set_label("Sort the inbox");
                    self.position
                        .set_label(&space_name(&ui.status.borrow(), &note["space"]));
                    self.progress.set_visible(true);
                    self.actions.set_visible(true);
                    self.editor_page.set_visible(true);
                    self.skip.set_visible(false);
                    while let Some(child) = self.work_host.first_child() {
                        self.work_host.remove(&child);
                    }
                    let work = matches!(note["kind"].as_str(), Some("memo" | "task" | "project"));
                    self.fields
                        .replace(work.then(|| WorkFields::build(ui, &self.work_host, &note)));
                    self.work_host.set_visible(work);
                    let file = note["kind"] == "file";
                    self.file_row.set_visible(file);
                    self.file_preview.display(&ui.core, &note);
                    if file {
                        self.file_info.set_label(&files::summary(&note));
                        self.file_open.set_label(if note["file-available"] == true {
                            "Open file"
                        } else {
                            "Download and open"
                        });
                    }
                    let buffer = self.editor.buffer();
                    buffer.begin_irreversible_action();
                    let source = note["body"].as_str().unwrap_or_default();
                    buffer.set_text(source);
                    buffer.end_irreversible_action();
                    buffer.set_modified(false);
                    buffer.place_cursor(&buffer.start_iter());
                    self.editor
                        .scroll_to_iter(&mut buffer.start_iter(), 0.0, false, 0.0, 0.0);
                    self.note.replace(note);
                    self.editor.grab_focus();
                    self.scroll.vadjustment().set_value(0.0);
                    return;
                }
                Err(error) if error != "Note not found" => {
                    self.note.take();
                    self.heading.set_label("Unable to load this item");
                    self.progress.set_visible(true);
                    self.editor_page.set_visible(false);
                    self.actions.set_visible(false);
                    self.work_host.set_visible(false);
                    self.file_row.set_visible(false);
                    self.file_preview.display(&ui.core, &Value::Null);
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
        self.progress.set_label("");
        self.heading.set_label(if self.queue.is_empty() {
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
        self.work_host.set_visible(false);
        self.file_row.set_visible(false);
        self.file_preview.display(&ui.core, &Value::Null);
        self.editor_page.set_visible(false);
        self.skip.set_visible(false);
        self.done.set_visible(true);
        self.done.grab_focus();
    }

    fn apply(&self, ui: &Workspace, decision: &str) -> bool {
        let note = self.note.borrow();
        if note.is_null() {
            return true;
        }
        let draft = text(&self.editor);
        let edited = note["body"] != draft;
        let mut request = json!({"op":"triage","id":note["id"],"expected":note["version"],
            "decision": if matches!(decision, "skip" | "trash") { decision } else { "keep" }, "body":draft});
        if decision != "trash" {
            if let Some(work) = self.fields.borrow().as_ref() {
                match work.changes(&note) {
                    Ok(fields) => request
                        .as_object_mut()
                        .unwrap()
                        .extend(fields.as_object().unwrap().clone()),
                    Err(error) => {
                        self.feedback.set_label(&error);
                        self.feedback.set_visible(true);
                        return false;
                    }
                }
            }
        }
        if decision == "archive" {
            request["archived"] = true.into();
        }
        if decision == "skip" && !edited && request.as_object().unwrap().len() == 5 {
            return true;
        }
        let result = call(&ui.core, request);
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

    fn advance(&self, ui: &Workspace, decision: &str) {
        if self.apply(ui, decision) {
            let count = if decision == "skip" {
                &self.skipped
            } else {
                &self.processed
            };
            count.set(count.get() + 1);
            self.index.set(self.index.get() + 1);
            self.load(ui);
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

    let body = gtk::Box::new(Vertical, 18);
    layout::inset(&body, 12, 24);
    body.set_vexpand(true);
    let progress = layout::label("", "secondary");
    let heading = layout::label("Sort the inbox", "title-3");
    let heading_row = gtk::CenterBox::builder()
        .start_widget(&heading)
        .end_widget(&progress)
        .build();
    body.append(&heading_row);
    let file_preview = files::ImagePreview::new();
    body.append(&file_preview.widget);
    let editor = layout::editor("Inbox note");
    editor.set_top_margin(12);
    editor.set_bottom_margin(12);
    editor.set_left_margin(13);
    editor.set_right_margin(13);
    let editor_page = layout::scroll(&editor);
    editor_page.add_css_class("inbox-editor");
    editor_page.set_min_content_height(180);
    editor_page.set_vexpand(true);
    body.append(&editor_page);

    let work_host = gtk::Box::new(Vertical, 8);
    body.append(&work_host);
    let file_row = gtk::Box::new(Horizontal, 8);
    let file_info = layout::label("", "secondary");
    file_info.set_hexpand(true);
    file_info.set_wrap(true);
    let file_open = gtk::Button::with_label("Open file");
    file_row.append(&file_info);
    file_row.append(&file_open);
    file_row.set_visible(false);
    body.append(&file_row);
    let feedback = layout::label("", "secondary");
    feedback.set_wrap(true);
    feedback.set_ellipsize(gtk::pango::EllipsizeMode::None);
    body.append(&feedback);
    let rescue = gtk::Button::with_label("Save draft as a new capture");
    rescue.set_visible(false);
    body.append(&rescue);
    let retry = gtk::Button::with_label("Retry");
    let skip_unavailable = gtk::Button::with_label("Skip item");

    let mut commands = Vec::new();
    let make = |label: &str, primary: bool| {
        let button = gtk::Button::with_label(label);
        button.add_css_class("classic-button");
        button.add_css_class(if primary {
            "suggested-action"
        } else {
            "classic-outline"
        });
        button
    };
    let actions = gtk::Box::new(Horizontal, 8);
    actions.add_css_class("inbox-footer");
    actions.set_halign(gtk::Align::Fill);
    let process = make("Process", true);
    let skip = make("Skip", false);
    let archive = make("Archive", false);
    let trash = make("Trash", false);
    trash.add_css_class("classic-danger");
    let spacer = gtk::Box::new(Horizontal, 0);
    spacer.set_hexpand(true);
    for button in [&process, &archive, &trash] {
        actions.append(button);
    }
    actions.append(&spacer);
    actions.append(&skip);
    commands.extend([
        (process.clone(), "keep"),
        (archive, "archive"),
        (trash, "trash"),
        (skip, "skip"),
    ]);
    let done = make("Close review", true);
    done.set_halign(gtk::Align::End);
    done.set_visible(false);
    let recovery = gtk::Box::new(Horizontal, 8);
    recovery.append(&retry);
    recovery.append(&skip_unavailable);
    body.append(&recovery);
    body.append(&actions);
    body.append(&done);
    let clamp = adw::Clamp::builder().maximum_size(720).child(&body).build();
    let scroll = layout::scroll(&clamp);
    view.set_content(Some(&scroll));
    ui.layout.inbox.append(&view);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        ui,
        #[weak]
        process,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, modifiers| {
            use gtk::gdk::{Key, ModifierType};
            if gtk::prelude::GtkWindowExt::focus(&ui.window)
                .is_some_and(|widget| widget.ancestor(gtk::Popover::static_type()).is_some())
            {
                return glib::Propagation::Proceed;
            }
            if key == Key::Escape {
                stop(&ui);
                return glib::Propagation::Stop;
            }
            if matches!(key, Key::Return | Key::KP_Enter)
                && modifiers.contains(ModifierType::CONTROL_MASK)
                && !modifiers.intersects(
                    ModifierType::SHIFT_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK,
                )
                && process.is_mapped()
            {
                process.emit_clicked();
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
        editor_page,
        scroll,
        heading,
        progress,
        position,
        feedback,
        actions: actions.clone(),
        work_host,
        file_row,
        file_info,
        file_open: file_open.clone(),
        file_preview,
        fields: RefCell::default(),
        done: done.clone(),
        retry: retry.clone(),
        skip: skip_unavailable.clone(),
        paused,
        rescue: rescue.clone(),
    });

    commands.push((skip_unavailable, "skip"));
    file_open.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        state,
        move |_| {
            let note = state.note.borrow();
            if note["kind"] == "file"
                && let Some(id) = note["id"].as_str()
            {
                files::open(&ui, id.to_owned());
            }
        }
    ));
    for (button, decision) in commands {
        button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            state,
            move |_| state.advance(&ui, decision)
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
                .request(json!({"op":"capture","body":text(&state.editor)}))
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
