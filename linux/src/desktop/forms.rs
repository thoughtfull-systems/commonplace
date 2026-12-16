//! Edits to typed fields are applied together on Save. Errors leave every
//! input in place. Dialogs always refer to the note they were opened for.
use super::*;
use gtk::Orientation::Vertical;

pub(super) fn present(
    ui: &Rc<Workspace>,
    title: &str,
    submit: &str,
    body: &gtk::Box,
    apply: impl Fn(&Rc<Workspace>) -> Result<(), String> + 'static,
) {
    layout::inset(body, 18, 16);
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(460)
        .build();
    let save = gtk::Button::builder()
        .label(submit)
        .css_classes(["suggested-action"])
        .build();
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_end_title_buttons(false);
    header.set_show_start_title_buttons(false);
    let cancel = gtk::Button::with_label("Cancel");
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    header.pack_start(&cancel);
    header.pack_end(&save);
    toolbar.add_top_bar(&header);
    let scroll = layout::scroll(body);
    scroll.set_max_content_height(510);
    scroll.set_propagate_natural_height(true);
    toolbar.set_content(Some(&scroll));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&toolbar));
    dialog.set_child(Some(&toasts));
    save.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        dialog,
        #[weak]
        toasts,
        move |_| {
            if !ui.save() {
                return;
            }
            match apply(&ui) {
                Ok(()) => {
                    dialog.close();
                }
                Err(error) => {
                    let toast = adw::Toast::new(&error);
                    toast.set_use_markup(false);
                    toasts.add_toast(toast);
                }
            }
        }
    ));
    dialog.set_default_widget(Some(&save));
    dialog.present(Some(&ui.window));
}

pub(super) fn group(body: &gtk::Box) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::new();
    body.append(&group);
    group
}

pub(super) fn choices(
    group: &adw::PreferencesGroup,
    label: &str,
    names: &[&str],
    index: u32,
) -> adw::ComboRow {
    let options = adw::ComboRow::builder()
        .title(label)
        .model(&gtk::StringList::new(names))
        .selected(index)
        .enable_search(names.len() > 5)
        .use_markup(false)
        .build();
    group.add(&options);
    options
}

pub(super) struct Picker {
    pub(super) row: adw::ComboRow,
    ids: Vec<Value>,
}

impl Picker {
    pub(super) fn new(
        group: &adw::PreferencesGroup,
        label: &str,
        options: impl Iterator<Item = (Value, String)>,
        current: &Value,
    ) -> Self {
        let (mut ids, mut labels): (Vec<_>, Vec<_>) = options.unzip();
        // An offline device may lack the space containing the prerequisite.
        // Saving a date on this device must not clear that relationship.
        if current.is_string() && !ids.contains(current) {
            ids.push(current.clone());
            labels.push("Unavailable on this device".into());
        }
        let index = ids.iter().position(|id| id == current).unwrap_or(0);
        let names = labels.iter().map(String::as_str).collect::<Vec<_>>();
        let row = choices(group, label, &names, index as u32);
        Self { row, ids }
    }

    pub(super) fn value(&self) -> Value {
        self.ids
            .get(self.row.selected() as usize)
            .cloned()
            .unwrap_or_default()
    }
}

pub(super) fn notes(ui: &Workspace) -> Vec<Value> {
    let mut result = ui
        .request(json!({"op":"list","view":"all"}))
        .unwrap_or_default();
    match result["notes"].take() {
        Value::Array(values) => values,
        _ => vec![],
    }
}

pub(super) fn note_option(ui: &Workspace, n: &Value) -> (Value, String) {
    let status = ui.status.borrow();
    let name = space_name(&status, &n["space"]);
    (n["id"].clone(), format!("{}  ·  {name}", details::title(n)))
}

pub(super) fn create(ui: &Rc<Workspace>) {
    if layout::workspace(ui.layout.view()) == 2 {
        journal::configure(ui, None);
    } else {
        new_note(ui, None);
    }
}

pub(super) fn add_task(ui: &Rc<Workspace>) {
    let parent = ui.current.borrow().clone();
    if parent["kind"] == "project" && parent["trashed"] != true && parent["archived"] != true {
        new_note(ui, Some(parent));
    }
}

fn new_note(ui: &Rc<Workspace>, project: Option<Value>) {
    if !ui.save() {
        return;
    }
    let body = gtk::Box::new(Vertical, 12);
    let fields = group(&body);
    let work = layout::workspace(ui.layout.view()) == 1;
    let kind =
        (project.is_none() && work).then(|| choices(&fields, "Kind", &["Task", "Project"], 0));
    let status = ui.status.borrow();
    let context = match &project {
        Some(note) => format!("In {}", details::title(note)),
        None => format!("In {}", space_name(&status, &status["default"])),
    };
    fields.set_description(Some(&glib::markup_escape_text(&context)));
    let entry = adw::EntryRow::builder()
        .title("Title")
        .activates_default(true)
        .build();
    fields.add(&entry);
    let title = if project.is_some() {
        "Add task"
    } else if work {
        "New work"
    } else {
        "New memo"
    };
    let focus = entry.clone();
    present(ui, title, "Create", &body, move |ui| {
        let default_kind = if project.is_some() || work {
            "task"
        } else {
            "memo"
        };
        let kind = kind
            .as_ref()
            .map_or(default_kind, |k| ["task", "project"][k.selected() as usize]);
        let text = entry.text();
        let mut request = json!({"op":"create","kind":kind,"body":text.trim()});
        if let Some(parent) = &project {
            request["project"] = parent["id"].clone();
        }
        let note = call(&ui.core, request)?;
        if project.is_some() {
            ui.reload(None);
        } else if let Some(id) = note["id"].as_str() {
            ui.visit(id);
            let buffer = ui.layout.editor.buffer();
            buffer.place_cursor(&buffer.end_iter());
        }
        Ok(())
    });
    if let Some(dialog) = ui.window.visible_dialog() {
        dialog.set_focus(Some(&focus));
    }
    focus.grab_focus();
}

pub(super) fn move_note(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let note = ui.current.borrow().clone();
    if note.is_null() || note["trashed"] == true {
        return;
    }
    if note["series"].is_string() || note["journal"].is_string() {
        ui.toast("Move the whole journal or recurring series instead");
        return;
    }
    if note["project"].is_string() {
        ui.toast("Remove this task from its project in Details before moving it");
        return;
    }
    let body = gtk::Box::new(Vertical, 16);
    let group = group(&body);
    let status = ui.status.borrow();
    let choices = spaces(&status)
        .iter()
        .filter(|s| s["id"] != note["space"])
        .map(|s| {
            (
                s["id"].clone(),
                s["name"].as_str().unwrap_or_default().to_string(),
            )
        });
    let target = Picker::new(&group, "Destination", choices, &Value::Null);
    if target.ids.is_empty() {
        ui.toast("Create or join another space first");
        return;
    }
    group.set_description(Some(if note["kind"] == "project" {
        "All project tasks move with it, including completed tasks. Links keep working."
    } else if matches!(note["kind"].as_str(), Some("journal" | "series")) {
        "All entries or occurrences move with this note. Existing links keep working."
    } else {
        "Existing links keep working on devices with the destination space."
    }));
    present(ui, "Move to space", "Move", &body, move |ui| {
        let moved = call(
            &ui.core,
            json!({"op":"move","id":note["id"],"space":target.value()}),
        )?;
        ui.open(moved["id"].as_str());
        Ok(())
    });
}

pub(super) fn link(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let source = ui.current.borrow().clone();
    if source.is_null() || source["trashed"] == true {
        return;
    }
    let body = gtk::Box::new(Vertical, 12);
    let all = notes(ui);
    let candidates = all
        .iter()
        .filter(|n| n["id"] != source["id"])
        .map(|n| note_option(ui, n));
    let target = Picker::new(&group(&body), "Link to", candidates, &Value::Null);
    if target.ids.is_empty() {
        ui.toast("Create another note to link to first");
        return;
    }
    present(ui, "Insert link", "Insert", &body, move |ui| {
        if ui.current.borrow()["id"] != source["id"] {
            return Err("The selected note changed".into());
        }
        let target = target.value();
        let id = target.as_str().ok_or("Choose a note")?;
        let buffer = ui.layout.editor.buffer();
        buffer.begin_user_action();
        let label = if let Some((mut start, mut end)) = buffer.selection_bounds() {
            let text = buffer.text(&start, &end, true).to_string();
            buffer.delete(&mut start, &mut end);
            text
        } else {
            String::new()
        };
        let link = if label.trim().is_empty() {
            format!("[[{id}]]")
        } else {
            let label = label
                .replace('\\', "\\\\")
                .replace('[', "\\[")
                .replace(']', "\\]");
            format!("[{label}](commonplace:note/{id})")
        };
        buffer.insert_at_cursor(&link);
        buffer.end_user_action();
        ui.save();
        ui.refresh(true);
        Ok(())
    });
}

pub(super) fn date(group: &adw::PreferencesGroup, label: &str, value: &Value) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(label)
        .text(value.as_str().unwrap_or_default())
        .build();
    let button = gtk::MenuButton::builder()
        .icon_name("x-office-calendar-symbolic")
        .tooltip_text("Pick a date")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let popup = gtk::Popover::new();
    let calendar = gtk::Calendar::new();
    if let Some(day) = value.as_str()
        && let Ok(dt) = glib::DateTime::from_iso8601(&format!("{day}T12:00:00Z"), None)
    {
        calendar.select_day(&dt);
    }
    calendar.connect_day_selected(glib::clone!(
        #[weak]
        row,
        #[weak]
        popup,
        move |cal| {
            if let Ok(value) = cal.date().format("%Y-%m-%d") {
                row.set_text(&value);
            }
            popup.popdown();
        }
    ));
    popup.set_child(Some(&calendar));
    button.set_popover(Some(&popup));
    row.add_suffix(&button);
    group.add(&row);
    row
}

pub(super) fn optional(row: &adw::EntryRow) -> Value {
    let value = row.text();
    if value.trim().is_empty() {
        Value::Null
    } else {
        json!(value.trim())
    }
}

pub(super) fn details(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let note = ui.current.borrow().clone();
    if note["trashed"] != true {
        match note["kind"].as_str() {
            Some("series") => return weekly::series(ui, Some(note)),
            Some("journal") => return journal::configure(ui, Some(note)),
            Some("entry") => return journal::write(ui, note["journal"].clone(), Some(note), None),
            _ => {}
        }
    }
    if !matches!(note["kind"].as_str(), Some("task" | "project")) || note["trashed"] == true {
        return;
    }
    let body = gtk::Box::new(Vertical, 16);
    let fields = group(&body);
    let status = choices(
        &fields,
        "Status",
        &["Active", "Someday", "Maybe"],
        match note["status"].as_str() {
            Some("someday") => 1,
            Some("maybe") => 2,
            _ => 0,
        },
    );
    let all = notes(ui);
    let project = if note["kind"] == "task" && note["series"].is_null() {
        let options = all
            .iter()
            .filter(|n| {
                n["kind"] == "project"
                    && n["space"] == note["space"]
                    && (n["archived"] != true || n["id"] == note["project"])
            })
            .map(|n| (n["id"].clone(), details::title(n).to_owned()));
        Some(Picker::new(
            &fields,
            "Project",
            std::iter::once((Value::Null, "Standalone".to_owned())).chain(options),
            &note["project"],
        ))
    } else {
        None
    };
    let dates = group(&body);
    let start = date(&dates, "Scheduled", &note["scheduled-on"]);
    let due = date(&dates, "Due", &note["due-on"]);
    dates.set_description(Some(
        "Use YYYY-MM-DD or pick a date. Clear a field to remove the date.",
    ));
    let wait = group(&body);
    let mode = choices(
        &wait,
        "Waiting",
        &["Not waiting", "For something", "For a task"],
        if note["blocked-by"].is_string() {
            2
        } else {
            u32::from(note["waiting-for"].is_string())
        },
    );
    let reason = adw::EntryRow::builder()
        .title("Waiting for")
        .text(note["waiting-for"].as_str().unwrap_or_default())
        .build();
    wait.add(&reason);
    let mut past: Vec<_> = all
        .iter()
        .filter_map(|n| n["waiting-for"].as_str())
        .collect();
    past.sort_unstable();
    past.dedup();
    if !past.is_empty() {
        let menu = gtk::MenuButton::builder()
            .icon_name("document-open-recent-symbolic")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .tooltip_text("Previous reasons")
            .build();
        let popup = gtk::Popover::new();
        let list = gtk::Box::new(Vertical, 2);
        for text in past {
            let item = gtk::Button::builder()
                .child(&layout::label(text, "body"))
                .css_classes(["flat"])
                .build();
            let value = text.to_string();
            item.connect_clicked(glib::clone!(
                #[weak]
                popup,
                #[weak]
                reason,
                move |_| {
                    reason.set_text(&value);
                    popup.popdown();
                }
            ));
            list.append(&item);
        }
        let scroll = layout::scroll(&list);
        scroll.set_size_request(240, 160);
        popup.set_child(Some(&scroll));
        menu.set_popover(Some(&popup));
        reason.add_suffix(&menu);
    }
    let tasks = all
        .iter()
        .filter(|n| n["kind"] == "task" && n["id"] != note["id"])
        .map(|n| note_option(ui, n));
    let prerequisite = Picker::new(
        &wait,
        "Prerequisite",
        std::iter::once((Value::Null, "Choose a task".to_owned())).chain(tasks),
        &note["blocked-by"],
    );
    let toggle = glib::clone!(
        #[strong]
        reason,
        #[strong(rename_to=picker)]
        prerequisite.row,
        move |mode: &adw::ComboRow| {
            reason.set_visible(mode.selected() == 1);
            picker.set_visible(mode.selected() == 2);
        }
    );
    toggle(&mode);
    mode.connect_selected_notify(toggle);
    let title = if note["kind"] == "task" {
        "Task details"
    } else {
        "Project details"
    };
    present(ui, title, "Save", &body, move |ui| {
        let mut fields = json!({
            "op":"update","id":note["id"],
            "status":(["active","someday","maybe"][status.selected() as usize]),
            "scheduled-on":optional(&start), "due-on":optional(&due),
            "waiting-for":null, "blocked-by":null,
        });
        if let Some(picker) = &project {
            fields["project"] = picker.value();
        }
        match mode.selected() {
            1 => {
                fields["waiting-for"] = optional(&reason);
                if fields["waiting-for"].is_null() {
                    return Err("Enter what you’re waiting for".into());
                }
            }
            2 => {
                fields["blocked-by"] = prerequisite.value();
                if fields["blocked-by"].is_null() {
                    return Err("Choose a prerequisite task".into());
                }
            }
            _ => {}
        }
        // Retain unseen relationships and avoid rewriting unchanged fields.
        fields
            .as_object_mut()
            .unwrap()
            .retain(|k, value| k == "op" || k == "id" || note[k] != *value);
        call(&ui.core, fields)?;
        ui.reload(None);
        Ok(())
    });
}
