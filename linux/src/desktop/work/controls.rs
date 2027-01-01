//! Fields between the first Markdown line and the rest of the document.
use super::*;

pub(super) struct Header {
    current: RefCell<Value>,
    pub(super) fields: gtk::Box,
    pub(super) ribbon: gtk::Box,
    pub(super) hint: gtk::Button,
}

pub(super) fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn button(label: &str, clicked: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder()
        .label(label)
        .css_classes(["flat"])
        .build();
    b.connect_clicked(move |_| clicked());
    b
}

impl Header {
    pub(super) fn new(editor: &EditorWidget, trailing: Option<&gtk::Box>) -> Self {
        let fields = gtk::Box::new(Vertical, 5);
        fields.add_css_class("cp-work-header");
        fields.set_visible(false);
        let ribbon = gtk::Box::new(Horizontal, 5);
        ribbon.add_css_class("cp-work-fields");
        let scroll = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&ribbon)
            .build();
        fields.append(&scroll);
        let hint = button(
            "",
            glib::clone!(
                #[weak]
                editor,
                move || editor.start_work_body()
            ),
        );
        hint.set_halign(gtk::Align::Start);
        hint.add_css_class("dim-label");
        fields.append(&hint);
        editor.set_work_controls(&fields, None, trailing);
        editor.set_work_hint(&hint);
        Self {
            current: RefCell::default(),
            fields,
            ribbon,
            hint,
        }
    }

    pub(super) fn show(
        &self,
        ui: &Rc<Workspace>,
        editor: &EditorWidget,
        note: &Value,
        inline: bool,
    ) {
        // Background refreshes must leave an open calendar or an in-progress
        // waiting reason alone. Markdown edits do not change these controls.
        let mut header = json!({});
        for key in [
            "id",
            "kind",
            "trashed",
            "skipped",
            "completed",
            "project",
            "series",
            "archived",
            "scheduled-on",
            "due-on",
            "status",
            "blocked-by",
            "waiting-for",
            "space",
        ] {
            header[key] = note[key].clone();
        }
        let parent = note["project"]
            .as_str()
            .and_then(|id| call(&ui.core, json!({"op":"get","id":id})).ok());
        if let Some(parent) = &parent {
            header["parent"] = json!([parent["title"], parent["scheduled-on"], parent["due-on"]]);
        }
        if *self.current.borrow() == header {
            return;
        }
        self.current.replace(header);
        let project = note["kind"] == "project";
        let visible = (project || note["kind"] == "task") && note["trashed"] != true;
        self.fields.set_visible(visible);
        clear(&self.ribbon);
        if !visible {
            return;
        }
        let row = &self.ribbon;
        let id = &note["id"];
        self.hint.set_label(if project {
            "Add project notes…"
        } else {
            "Add task notes…"
        });
        editor.update_work_hint();
        if note["skipped"] != true {
            let done = gtk::CheckButton::builder()
                .active(note["completed"] == true)
                .css_classes(["cp-task-box"])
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
        if note["archived"] != true {
            for (name, key) in [("Scheduled", "scheduled-on"), ("Due", "due-on")] {
                row.append(&date_control(ui, note, parent.as_ref(), name, key));
            }
        }
        row.append(&status_control(ui, note));
        if let Some(project) = parent.as_ref().filter(|_| !inline) {
            let target = project["id"].as_str().unwrap_or_default().to_owned();
            let open = gtk::Button::builder()
                .icon_name("go-up-symbolic")
                .css_classes(["flat"])
                .tooltip_text(format!("Open parent · {}", details::title(project)))
                .build();
            open.connect_clicked(glib::clone!(
                #[weak]
                ui,
                move |_| ui.visit(&target)
            ));
            row.append(&open);
        }
        if !project && note["series"].is_null() {
            row.append(&project_control(ui, note, parent.as_ref(), inline));
        }
        if let Some(series) = note["series"].as_str() {
            let target = series.to_owned();
            row.append(&button(
                "Recurring task",
                glib::clone!(
                    #[weak]
                    ui,
                    move || ui.visit(&target)
                ),
            ));
        } else if project && !inline && note["archived"] != true {
            row.append(
                &gtk::Button::builder()
                    .icon_name("media-playlist-repeat-symbolic")
                    .tooltip_text("New recurring task…")
                    .action_name("win.project-series")
                    .css_classes(["flat"])
                    .build(),
            );
        }
        let details = gtk::Button::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text("Details (Ctrl+D)")
            .css_classes(["flat"])
            .build();
        let target = id.clone();
        details.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if ui.save()
                    && let Some(note) = ui.request(json!({"op":"get","id":target}))
                {
                    forms::work_details(&ui, note);
                }
            }
        ));
        row.append(&details);
        editor.queue_resize();
    }
}

fn menu(label: &str, hint: &str) -> (gtk::MenuButton, gtk::Popover, gtk::Box) {
    let body = gtk::Box::new(Vertical, 4);
    let popup = gtk::Popover::new();
    popup.set_child(Some(&body));
    let control = gtk::MenuButton::builder()
        .label(label)
        .tooltip_text(hint)
        .popover(&popup)
        .valign(gtk::Align::Center)
        .build();
    control.update_property(&[gtk::accessible::Property::Label(hint)]);
    (control, popup, body)
}

fn apply(ui: &Rc<Workspace>, popup: &gtk::Popover, fields: Value) {
    popup.popdown();
    ui.change(fields);
}

fn parse_day(text: &str) -> Option<glib::DateTime> {
    let date = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    glib::DateTime::from_iso8601(&format!("{date}T12:00:00Z"), None).ok()
}

fn date_control(
    ui: &Rc<Workspace>,
    note: &Value,
    parent: Option<&Value>,
    label: &str,
    key: &'static str,
) -> gtk::MenuButton {
    let own = note[key].as_str();
    let inherited = parent.and_then(|p| p[key].as_str());
    let display = match (own, inherited) {
        (Some(day), _) => day.to_owned(),
        (_, Some(day)) => format!("({day})"),
        _ => "—".into(),
    };
    let mut tooltip = format!("{label} date · {display}");
    if own.is_none()
        && inherited.is_some()
        && let Some(parent) = parent
    {
        tooltip.push_str(&format!(" · Inherited from {}", details::title(parent)));
    }
    let (control, popup, body) = menu(&display, &tooltip);
    control.add_css_class("cp-work-date");
    let line = gtk::Box::new(Horizontal, 4);
    line.append(&gtk::Image::from_icon_name(if key == "due-on" {
        "alarm-symbolic"
    } else {
        "x-office-calendar-symbolic"
    }));
    line.append(&gtk::Label::new(Some(&display)));
    control.set_child(Some(&line));
    let id = note["id"].clone();
    let save = glib::clone!(
        #[weak]
        ui,
        #[weak]
        popup,
        move |day: Value| apply(&ui, &popup, json!({"op":"update","id":id,key:day}))
    );
    let input = gtk::Entry::builder()
        .placeholder_text("YYYY-MM-DD")
        .text(own.unwrap_or_default())
        .build();
    input.set_tooltip_text(Some("Enter a date and press Enter to save"));
    input.update_property(&[gtk::accessible::Property::Label("Date")]);
    let accept = save.clone();
    input.connect_activate(move |field| {
        let candidate = field.text();
        if candidate.trim().is_empty() || parse_day(candidate.trim()).is_some() {
            accept(forms::optional(field));
        } else {
            field.add_css_class("error");
            field.set_tooltip_text(Some("Enter a date as YYYY-MM-DD"));
        }
    });
    body.append(&input);
    let calendar = gtk::Calendar::new();
    if let Some(day) = own.or(inherited).and_then(parse_day) {
        calendar.select_day(&day);
    }
    input.connect_changed(glib::clone!(
        #[weak]
        calendar,
        move |input| {
            let text = input.text();
            if let Some(day) = parse_day(text.trim()) {
                input.remove_css_class("error");
                calendar.select_day(&day);
            } else if text.is_empty() {
                input.remove_css_class("error");
            }
        }
    ));
    calendar.connect_day_selected(glib::clone!(
        #[weak]
        input,
        move |calendar| {
            if let Ok(date) = calendar.date().format("%Y-%m-%d")
                && input.text().as_str() != date.as_str()
            {
                input.set_text(&date);
            }
        }
    ));
    let pick = save.clone();
    forms::connect_calendar_selection(
        &calendar,
        glib::clone!(
            #[weak]
            calendar,
            move || {
                if let Ok(date) = calendar.date().format("%Y-%m-%d") {
                    pick(json!(date.as_str()))
                }
            }
        ),
    );
    body.append(&calendar);
    let today = save.clone();
    body.append(&button("Today", move || {
        today(json!(Local::now().date_naive().to_string()))
    }));
    let reset = if inherited.is_some() {
        "Inherited"
    } else {
        "Clear date"
    };
    let reset = button(reset, move || save(Value::Null));
    reset.set_sensitive(own.is_some());
    body.append(&reset);
    control
}

fn status_control(ui: &Rc<Workspace>, note: &Value) -> gtk::MenuButton {
    let label = match note["status"].as_str() {
        Some("someday") => "Someday".to_owned(),
        Some("maybe") => "Maybe".to_owned(),
        _ if note["waiting-for"].is_string() => {
            format!("Waiting for {}", note["waiting-for"].as_str().unwrap())
        }
        _ if note["blocked-by"].is_string() => "Waiting for task".into(),
        _ => "Active".into(),
    };
    let (control, popup, body) = menu(&label, "Status");

    for (value, name) in [
        ("active", "Active"),
        ("someday", "Someday"),
        ("maybe", "Maybe"),
    ] {
        let id = note["id"].clone();
        body.append(&button(name,glib::clone!(#[weak] ui,#[weak] popup, move ||{
            apply(&ui,&popup,json!({"op":"update","id":id,"status":value,"waiting-for":null,"blocked-by":null}));
        })));
    }
    let reason = gtk::Entry::builder()
        .placeholder_text("Waiting for…")
        .text(note["waiting-for"].as_str().unwrap_or_default())
        .build();
    let id = note["id"].clone();
    reason.connect_activate(glib::clone!(#[weak] ui,#[weak] popup,move |entry| {
        if let Some(text)=forms::optional(entry).as_str() {
            apply(&ui,&popup,json!({"op":"update","id":id,"status":"active","waiting-for":text,"blocked-by":null}));
        }
    }));
    body.append(&reason);
    // Use the same searchable prerequisite chooser and cycle checks as Details.
    let id = note["id"].clone();
    let skip = id.clone();
    let blocker = forms::NoteSearch::new(
        ui,
        &note["blocked-by"],
        "Prerequisite",
        "Search tasks",
        json!({"op":"list","kind":"task"}),
        move |n| n["id"] != skip,
    );
    body.append(&blocker.widget);
    body.append(&button(
        "Wait for task",
        glib::clone!(
            #[weak]
            ui,
            #[weak]
            popup,
            move || {
                let selected = blocker.value();
                if selected.is_string() {
                    apply(
                        &ui,
                        &popup,
                        json!({
                            "op":"update","id":id,"status":"active","waiting-for":null,
                            "blocked-by":selected
                        }),
                    );
                } else {
                    ui.toast("Select a prerequisite task");
                }
            }
        ),
    ));
    control
}

fn project_control(
    ui: &Rc<Workspace>,
    note: &Value,
    parent: Option<&Value>,
    inline: bool,
) -> gtk::MenuButton {
    let label = if inline {
        "Move…"
    } else {
        parent.map_or("No project", details::title)
    };
    let (control, popup, body) = menu(label, "Move…");
    let picker = forms::NoteSearch::new(
        ui,
        &note["project"],
        "Standalone",
        "Search projects",
        json!({"op":"list","kind":"project","space":note["space"]}),
        |n| n["archived"] != true,
    );
    body.append(&picker.widget);
    let id = note["id"].clone();
    body.append(&button(
        "Move",
        glib::clone!(
            #[weak]
            ui,
            #[weak]
            popup,
            move || {
                apply(
                    &ui,
                    &popup,
                    json!({"op":"update","id":id,"project":picker.value()}),
                );
            }
        ),
    ));
    control
}
