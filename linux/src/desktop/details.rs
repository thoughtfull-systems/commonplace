//! Note actions and project context. Keep the editor in place when a child
//! changes, and save its draft before leaving the current note.
use super::*;
use gtk::Orientation::{Horizontal, Vertical};

pub(super) fn title(note: &Value) -> &str {
    note["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
}

pub(super) fn summary(core: &Core, note: &Value) -> String {
    let mut parts = Vec::new();
    if note["kind"] == "file" {
        if note["owner"].is_string() {
            parts.push("Article image".into());
        }
        parts.push(files::summary(note));
    }
    if note["kind"] == "article" {
        let authors = note["authors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        if !authors.is_empty() {
            parts.push(authors);
        }
        if let Some(day) = note["published-on"].as_str() {
            parts.push(day.into());
        }
    }
    if note["kind"] == "highlight"
        && let Some(page) = note["pdf-page"].as_u64()
    {
        parts.push(format!("PDF page {page}"));
    }
    if let Some(day) = note["entry-on"].as_str() {
        parts.push(day.into());
    }
    if let Some(day) = note["recurrence-on"].as_str() {
        parts.push(format!("Cycle {day}"));
    }
    if note["skipped"] == true {
        parts.push("Skipped".into());
    }
    if let Some(comment) = note["comment"].as_str() {
        parts.push(comment.to_owned());
    }
    if note["kind"] == "series" {
        parts.push(weekly::rule(note));
    }
    for (key, label) in [
        ("archived", "Archived"),
        ("completed", "Completed"),
        ("planning", "In Plan"),
    ] {
        if note[key] == true {
            parts.push(label.to_string());
        }
    }
    match note["status"].as_str() {
        Some("maybe") => parts.push("Maybe".to_string()),
        Some("someday") => parts.push("Someday".to_string()),
        _ => (),
    }
    if let Some(why) = note["waiting-for"].as_str() {
        parts.push(format!("Waiting for {why}"));
    } else if let Some(id) = note["blocked-by"].as_str() {
        let wait = match call(core, json!({"op":"get","id":id})) {
            Ok(task) if task["completed"] == true => "Prerequisite complete".into(),
            Ok(task) => format!("Waiting for {}", title(&task)),
            Err(_) => "Waiting for unavailable task".into(),
        };
        parts.push(wait);
    }
    for (key, label) in [("scheduled-on", "Start"), ("due-on", "Due")] {
        if let Some(day) = note[key].as_str() {
            parts.push(format!("{label} {day}"));
        }
    }
    parts.join("  ·  ")
}

pub(super) struct Location {
    cursor: commonplace_core::markdown::editor::Selection,
    scroll: f64,
    id: String,
    query: String,
    view: &'static str,
    scope: u32,
    journal: Option<String>,
    from: String,
    through: String,
}

impl Workspace {
    fn remember(&self) {
        if let Some(id) = self.current.borrow()["id"].as_str() {
            self.history.borrow_mut().push(Location {
                cursor: self.layout.editor.selection(),
                scroll: self
                    .layout
                    .editor
                    .scroll_parent()
                    .map(|(scroll, _)| scroll)
                    .map_or(0.0, |w| w.vadjustment().value()),
                id: id.to_owned(),
                query: self.layout.search.text().to_string(),
                view: self.layout.view(),
                scope: self.layout.scope.selected(),
                journal: journal::selected_journal(&self.layout),
                from: self.layout.entry_from.text().into(),
                through: self.layout.entry_through.text().into(),
            });
        }
    }

    pub(super) fn visit(self: &Rc<Self>, id: &str) {
        if self.save() {
            let canonical = id.split('#').next().unwrap_or_default();
            if let Ok(note) = call(&self.core, json!({"op":"get","id":canonical})) {
                if note["trashed"] == true {
                    self.toast("This note is in Trash");
                    return;
                }
            } else {
                self.toast("Linked note unavailable");
                return;
            }
            let current = self.current.borrow();
            let highlight = if !id.contains('#')
                && current["kind"] == "highlight"
                && current["pdf-source"] == id
            {
                current["id"]
                    .as_str()
                    .map(|highlight| format!("{id}#highlight-{highlight}"))
            } else {
                None
            };
            drop(current);
            let id = highlight.as_deref().unwrap_or(id);
            let note_id = id.split('#').next().unwrap_or(id);
            if self.current.borrow()["id"] != note_id {
                self.remember();
                self.open(Some(id));
            } else if id.contains("#highlight-") {
                self.open(Some(id));
            }
        }
    }

    fn back(self: &Rc<Self>) {
        if !self.save() {
            return;
        }
        let previous = self.history.borrow_mut().pop();
        let Some(location) = previous else {
            if self.layout.pages.visible_child_name().as_deref() == Some("note") {
                self.show_library();
                self.layout.list.grab_focus();
            }
            return;
        };
        self.loading.set(true);
        self.layout.search.set_text(&location.query);
        self.layout.set_view(location.view);
        self.layout.scope.set_selected(location.scope);
        self.layout.entry_from.set_text(&location.from);
        self.layout.entry_through.set_text(&location.through);
        if location.view == "timeline" {
            let space = location.scope.checked_sub(1).and_then(|i| {
                spaces(&self.status.borrow())
                    .get(i as usize)
                    .map(|space| space["id"].clone())
            });
            journal::timeline_filters(self, &mut json!({"space":space,"journal":location.journal}));
        }
        self.loading.set(false);
        self.reload(Some(&location.id));
        if self.current.borrow()["id"] == location.id {
            let editor = &self.layout.editor;
            editor.select(location.cursor);
            self.focus_editor();
            let session = editor.session();
            editor.add_tick_callback(move |widget, _| {
                if widget.session() == session
                    && let Some(scroller) = widget.scroll_parent().map(|(scroll, _)| scroll)
                {
                    scroller.vadjustment().set_value(location.scroll);
                }
                glib::ControlFlow::Break
            });
        }
    }

    pub(super) fn change(self: &Rc<Self>, mut request: Value) {
        if !self.save() || self.current.borrow().is_null() {
            return;
        }
        if !request["id"].is_string() {
            request["id"] = self.current.borrow()["id"].clone();
        }
        let Some(note) = self.request(request.clone()) else {
            return;
        };
        match request["op"].as_str() {
            Some("copy" | "move" | "convert") => {
                if let Some(id) = note["id"].as_str() {
                    self.remember();
                    self.open(Some(id));
                }
            }
            _ if self.current.borrow()["kind"] == "project"
                && request["id"] != self.current.borrow()["id"] =>
            {
                let project = self.current.borrow()["id"].clone();
                self.reload(project.as_str());
            }
            _ => self.reload(None),
        }
    }

    fn confirm_trash(self: &Rc<Self>) {
        if !self.save() || self.current.borrow().is_null() {
            return;
        }
        let note = self.current.borrow();
        let id = note["id"].clone();
        let body = if note["kind"] == "project" {
            "The project and its tasks will move to Trash. Restore the project to bring them back."
        } else {
            "You can restore this note from Trash."
        };
        let dialog = adw::AlertDialog::new(Some("Move to Trash?"), Some(body));
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("trash", "Move to Trash");
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("trash", adw::ResponseAppearance::Destructive);
        let ui = self;
        dialog.connect_response(
            Some("trash"),
            glib::clone!(
                #[weak]
                ui,
                move |_, _| {
                    ui.change(json!({"op":"update","id":id,"trashed":true}));
                }
            ),
        );
        dialog.present(Some(&self.window));
    }
}

pub(super) fn connect(ui: &Rc<Workspace>) {
    let w = &ui.window;
    ui.layout.panel.done.connect_toggled(glib::clone!(
        #[weak]
        ui,
        move |button| {
            if !ui.loading.get() {
                ui.change(json!({"op":"update","completed":button.is_active()}));
            }
        }
    ));
    for (name, keys, handler) in [
        (
            "back",
            &["<Alt>Left"][..],
            Workspace::back as fn(&Rc<Workspace>),
        ),
        ("details", &["<Ctrl>d"], forms::details),
        ("insert-link", &["<Ctrl><Shift>l"], forms::link),
        ("move", &[], forms::move_note),
        ("create", &["<Ctrl><Shift>n"], forms::create),
        ("import-file", &[], files::import),
        ("open-file", &[], files::open_current),
        ("open-pdf-source", &[], pdf::open_source),
        ("download-file", &[], files::download_current),
        ("add-task", &["<Ctrl>t"], forms::add_task),
        ("trash-note", &[], Workspace::confirm_trash),
    ] {
        action(
            w,
            name,
            keys,
            glib::clone!(
                #[weak]
                ui,
                move || handler(&ui)
            ),
        );
    }
    for (name, request) in [
        ("to-task", json!({"op":"convert","kind":"task"})),
        ("to-project", json!({"op":"convert","kind":"project"})),
        ("copy", json!({"op":"copy"})),
        ("restore", json!({"op":"update","trashed":false})),
        ("promote-image", json!({"op":"promote_image"})),
    ] {
        action(
            w,
            name,
            &[],
            glib::clone!(
                #[weak]
                ui,
                move || ui.change(request.clone())
            ),
        );
    }
    for (name, field) in [
        ("finish", "completed"),
        ("archive", "archived"),
        ("plan-note", "planning"),
    ] {
        action(
            w,
            name,
            if name == "finish" {
                &["<Ctrl><Shift>Return"]
            } else {
                &[]
            },
            glib::clone!(
                #[weak]
                ui,
                move || {
                    if ui.current.borrow()["trashed"] == true {
                        return;
                    }
                    if field == "completed"
                        && !matches!(
                            ui.current.borrow()["kind"].as_str(),
                            Some("task" | "project")
                        )
                    {
                        return;
                    }
                    let value = ui.current.borrow()[field] != true;
                    ui.change(json!({"op":"update",field:value}));
                }
            ),
        );
    }
}

pub(super) struct Panel {
    pub heading: gtk::Box,
    pub related: gtk::ScrolledWindow,
    pub tasks: gtk::Box,
    pub back: gtk::Button,
    rows: gtk::Box,
    menu: gtk::MenuButton,
    state: gtk::Label,
    source: gtk::LinkButton,
    details: gtk::Button,
    attachment: gtk::Button,
    add: gtk::Button,
    restore: gtk::Button,
    done: gtk::CheckButton,
}

fn labeled(label: &str, action: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .action_name(action)
        .css_classes(["flat"])
        .build()
}

impl Panel {
    pub fn new() -> Self {
        let heading = gtk::Box::new(Horizontal, 4);
        heading.add_css_class("note-tools");
        let back = layout::button("go-previous-symbolic", "Back (Alt+Left)", "win.back");
        let state = layout::label("", "secondary");
        state.set_hexpand(true);
        let source = gtk::LinkButton::builder()
            .label("Source")
            .visible(false)
            .build();
        let done = gtk::CheckButton::builder()
            .css_classes(["cp-task-box"])
            .tooltip_text("Toggle completion (Ctrl+Shift+Enter)")
            .build();
        let details = labeled("Details", "win.details");
        let attachment = labeled("Open file", "win.open-file");
        details.set_tooltip_text(Some("Dates, status and waiting (Ctrl+D)"));
        let add = labeled("Add task", "win.add-task");
        add.set_tooltip_text(Some("Add a task to this project (Ctrl+T)"));
        let restore = labeled("Restore", "win.restore");
        let menu = gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Note actions")
            .css_classes(["flat"])
            .build();
        heading.append(&done);
        heading.append(&state);
        heading.append(&source);
        for button in [&add, &restore, &details, &attachment] {
            heading.append(button);
        }
        heading.append(&menu);
        let rows = gtk::Box::new(Vertical, 2);
        rows.add_css_class("related-notes");
        let related = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(220)
            .propagate_natural_height(true)
            .child(&rows)
            .build();
        Self {
            heading,
            tasks: gtk::Box::builder()
                .orientation(Vertical)
                .spacing(6)
                .css_classes(["cp-task-list"])
                .build(),
            related,
            back,
            rows,
            menu,
            state,
            source,
            details,
            attachment,
            add,
            restore,
            done,
        }
    }

    pub fn display(&self, ui: &Rc<Workspace>, note: &Value) {
        if note.is_null() {
            return;
        }
        let trashed = note["trashed"] == true;
        let archived = note["archived"] == true;
        let memo = note["kind"] == "memo";
        let file = note["kind"] == "file";
        let highlight = note["kind"] == "highlight";
        let task = note["kind"] == "task";
        let project = note["kind"] == "project";
        let kind = if project {
            "Project"
        } else if task {
            "Task"
        } else {
            match note["kind"].as_str() {
                Some("journal") => "Journal",
                Some("entry") => "Entry",
                Some("series") => "Series",
                Some("file") => "File",
                Some("article") => "Article",
                Some("highlight") => "Highlight",
                _ => "Memo",
            }
        };
        self.done
            .set_visible(!trashed && (task || project) && note["skipped"] != true);
        self.done.set_label(Some(kind));
        self.done.set_active(note["completed"] == true);
        let mut state = summary(&ui.core, note);
        if (!project && !task) || trashed {
            state = if state.is_empty() {
                kind.into()
            } else {
                format!("{kind}  ·  {state}")
            };
        }
        self.state.set_label(&state);
        self.state.set_tooltip_text(Some(&state));
        let url = note["source-url"]
            .as_str()
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
        self.source.set_visible(url.is_some());
        if let Some(url) = url {
            self.source.set_uri(url);
            self.source.set_tooltip_text(Some(url));
        }
        let journal = note["kind"] == "journal";
        self.add
            .set_visible((project || journal) && !trashed && !archived);
        self.add
            .set_action_name(Some(if journal { "win.entry" } else { "win.add-task" }));
        self.add
            .set_label(if journal { "New entry" } else { "Add task" });
        self.add.set_tooltip_text(Some(if journal {
            "Write an entry (Ctrl+J)"
        } else {
            "Add task (Ctrl+T)"
        }));
        self.details.set_label(match note["kind"].as_str() {
            Some("series") => "Edit rule",
            Some("journal") => "Questions",
            Some("entry") => "Answers",
            _ => "Details",
        });
        self.details
            .set_visible(!memo && !file && !highlight && note["kind"] != "article" && !trashed);
        self.attachment.set_visible((file || highlight) && !trashed);
        self.attachment.set_action_name(Some(if highlight {
            "win.open-pdf-source"
        } else {
            "win.open-file"
        }));
        self.attachment.set_label(if highlight {
            "View in PDF"
        } else if pdf::is_pdf(note) && note["file-available"] == true {
            "Open externally"
        } else if note["file-available"] == true {
            "Open file"
        } else {
            "Download and open"
        });
        self.restore.set_visible(trashed);
        let menu = gio::Menu::new();
        if journal && !trashed {
            menu.append(Some("Daily chart"), Some("win.chart"));
        }
        menu.append(Some("Copy note link"), Some("win.link"));
        if !trashed {
            if note["owner"].is_string() {
                menu.append(Some("Make standalone image"), Some("win.promote-image"));
            }
            if project && !archived {
                menu.append(Some("New recurring task…"), Some("win.project-series"));
            }
            if task
                && note["series"].is_string()
                && note["skipped"] != true
                && note["completed"] != true
            {
                menu.append(Some("Complete with comment…"), Some("win.finish-comment"));
                menu.append(Some("Skip occurrence…"), Some("win.skip-occurrence"));
            }

            if memo {
                menu.append(Some("Make task"), Some("win.to-task"));
                menu.append(Some("Start project"), Some("win.to-project"));
            }
            if !note["owner"].is_string() {
                menu.append(
                    Some(if note["inbox"] == true {
                        "Clear Inbox flag"
                    } else {
                        "Send to Inbox"
                    }),
                    Some("win.process"),
                );

                menu.append(
                    Some(if note["suspended"] == true {
                        "Resume spaced review"
                    } else {
                        "Suspend spaced review"
                    }),
                    Some("win.suspend"),
                );
                menu.append(Some("Review history"), Some("win.history"));
            }
            if task && note["series"].is_null() {
                menu.append(Some("Turn into project"), Some("win.to-project"));
            }
            if !note["owner"].is_string() {
                menu.append(
                    Some(if note["planning"] == true {
                        "Remove from Plan"
                    } else {
                        "Add to Plan"
                    }),
                    Some("win.plan-note"),
                );
                menu.append(Some("Move to space…"), Some("win.move"));
            }
            menu.append(Some("Make a copy"), Some("win.copy"));
            if !note["owner"].is_string() {
                menu.append(
                    Some(if archived { "Unarchive" } else { "Archive" }),
                    Some("win.archive"),
                );
                menu.append(Some("Move to Trash…"), Some("win.trash-note"));
            }
        }
        self.menu.set_menu_model(Some(&menu));
        ui.layout.editor.set_read_only(trashed);
        if (project || task) && !trashed {
            self.done.set_visible(false);
            self.details.set_visible(false);
            self.add.set_visible(false);
            self.state
                .set_label(if project { "Project" } else { "Task" });
        }
        self.relations(ui, note);
    }

    fn group(&self, name: &str) {
        let label = layout::label(name, "heading");
        label.set_margin_start(6);
        label.set_margin_top(6);
        self.rows.append(&label);
    }

    fn relations(&self, ui: &Rc<Workspace>, note: &Value) {
        while let Some(row) = self.rows.first_child() {
            self.rows.remove(&row);
        }
        if note["trashed"] != true && matches!(note["kind"].as_str(), Some("journal" | "series")) {
            let series = note["kind"] == "series";
            if series
                && let Ok(data) = call(&ui.core, json!({"op":"preview","id":note["id"],"count":4}))
            {
                let dates = weekly::preview_dates(&data);
                if !dates.is_empty() {
                    self.group("Future dates");
                    self.rows.append(&layout::label(&dates, "secondary"));
                }
            }
            let field = if series { "series" } else { "journal" };
            let result = ui
                .request(json!({"op":"list",field:note["id"]}))
                .unwrap_or_default();
            if let Some(children) = result["notes"].as_array() {
                self.group(if series { "Occurrences" } else { "Entries" });
                for child in children {
                    self.relation(ui, child, None);
                }
            }
        }
        if note["kind"] == "entry" {
            for line in journal::answers(note) {
                let value = layout::label(&line, "body");
                value.set_tooltip_text(Some(&line));
                self.rows.append(&value);
            }
        }
        for (key, label) in [
            ("journal", "Journal"),
            ("series", "Recurring series"),
            ("project", "Project"),
            ("blocked-by", "Prerequisite"),
        ] {
            if let Some(id) = note[key].as_str() {
                self.group(label);
                self.reference(ui, id);
            }
        }
        if let Some(links) = note["links"].as_array().filter(|list| !list.is_empty()) {
            self.group("Links");
            for id in links.iter().filter_map(Value::as_str) {
                self.reference(ui, id);
            }
        }
        let result = ui
            .request(json!({"op":"list","backlinks":note["id"]}))
            .unwrap_or_default();
        if let Some(referring) = result["notes"].as_array().filter(|list| !list.is_empty()) {
            self.group("Backlinks");
            for linked in referring {
                self.relation(ui, linked, None);
            }
        }
        self.related.set_visible(self.rows.first_child().is_some());
    }

    fn reference(&self, ui: &Rc<Workspace>, id: &str) {
        if let Ok(note) = call(&ui.core, json!({"op":"get", "id":id})) {
            self.relation(ui, &note, None);
        } else {
            self.rows
                .append(&layout::label("Unavailable on this device", "secondary"));
        }
    }

    pub(super) fn relation(
        &self,
        ui: &Rc<Workspace>,
        note: &Value,
        member: Option<(usize, usize)>,
    ) {
        let id = &note["id"];
        let row = gtk::Box::new(Horizontal, 4);
        if member.is_some() {
            let done = gtk::CheckButton::builder()
                .css_classes(["cp-task-box"])
                .sensitive(note["skipped"] != true)
                .active(note["completed"] == true)
                .tooltip_text("Toggle completion")
                .build();
            let id = id.clone();
            done.connect_toggled(glib::clone!(
                #[weak]
                ui,
                move |b| ui.change(json!({"op":"update","id":id,"completed":b.is_active()}))
            ));
            row.append(&done);
        }
        let label = layout::label(title(note), "body");
        label.add_css_class("cp-task-title");
        let subtitle = summary(&ui.core, note);
        let content = gtk::Box::new(Vertical, 2);
        content.append(&label);
        if !subtitle.is_empty() {
            content.append(&layout::label(&subtitle, "secondary"));
        }
        let open = gtk::Button::builder()
            .child(&content)
            .hexpand(true)
            .css_classes(["flat"])
            .tooltip_text(title(note))
            .build();
        label.connect_label_notify(glib::clone!(
            #[weak]
            open,
            move |label| open.set_tooltip_text(Some(&label.text()))
        ));
        if member.is_some() {
            row.append(&ui.work.title_widget(ui, note, &open));
        } else {
            let target = id.as_str().unwrap_or_default().to_owned();
            open.connect_clicked(glib::clone!(
                #[weak]
                ui,
                move |_| ui.visit(&target)
            ));
            row.append(&open);
        }
        if let Some((index, len)) = member.filter(|(_, len)| *len > 1) {
            for (direction, icon, available) in [
                ("up", "go-up-symbolic", index > 0),
                ("down", "go-down-symbolic", index + 1 < len),
            ] {
                let button = gtk::Button::builder()
                    .icon_name(icon)
                    .css_classes(["flat"])
                    .tooltip_text(format!("Move {direction}"))
                    .sensitive(available)
                    .build();
                let id = id.clone();
                button.connect_clicked(glib::clone!(
                    #[weak]
                    ui,
                    move |_| ui.change(json!({"op":"reorder","id":id,"direction":direction}))
                ));
                row.append(&button);
            }
        }
        if member.is_some() {
            self.tasks.append(&row);
        } else {
            self.rows.append(&row);
        }
    }
}
