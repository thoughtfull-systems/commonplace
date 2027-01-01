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

/// A selected note and an indexed search, with the selection kept in the form's draft.
pub(super) struct NoteSearch {
    pub(super) widget: gtk::Box,
    pub(super) button: gtk::MenuButton,
    selected: Rc<RefCell<Value>>,
}

impl NoteSearch {
    pub(super) fn new(
        ui: &Workspace,
        current: &Value,
        empty_label: &str,
        prompt: &str,
        request: Value,
        eligible: impl Fn(&Value) -> bool + Clone + 'static,
    ) -> Self {
        let selected = Rc::new(RefCell::new(current.clone()));
        let core = ui.core.clone();
        let status = ui.status.borrow().clone();
        let caption = move |note: &Value| {
            format!(
                "{}  ·  {}",
                details::title(note),
                space_name(&status, &note["space"])
            )
        };
        let initial = if current.is_null() {
            empty_label.to_owned()
        } else {
            call(&core, json!({"op":"get","id":current}))
                .map(|note| caption(&note))
                .unwrap_or_else(|_| "Unavailable on this device".into())
        };
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        widget.set_hexpand(true);
        let title = layout::label(&initial, "body");
        title.set_hexpand(true);
        title.set_max_width_chars(36);
        widget.append(&title);
        let button = gtk::MenuButton::builder()
            .label("Search…")
            .tooltip_text(prompt)
            .build();
        button.update_property(&[gtk::accessible::Property::Label(prompt)]);
        widget.append(&button);
        let clear = gtk::Button::with_label("Clear");
        clear.set_visible(!current.is_null());
        widget.append(&clear);

        let set_selection = glib::clone!(
            #[strong]
            selected,
            #[weak]
            title,
            #[weak]
            clear,
            move |id: Value, label: &str| {
                clear.set_visible(!id.is_null());
                selected.replace(id);
                title.set_label(label);
            }
        );
        let clear_selection = set_selection.clone();
        let empty = empty_label.to_owned();
        clear.connect_clicked(move |_| clear_selection(Value::Null, &empty));

        let popup = gtk::Popover::new();
        let contents = gtk::Box::new(Vertical, 8);
        let search = gtk::SearchEntry::builder().placeholder_text(prompt).build();
        contents.append(&search);
        let results = gtk::Box::new(Vertical, 2);
        let scroll = layout::scroll(&results);
        scroll.set_min_content_width(320);
        scroll.set_max_content_height(300);
        scroll.set_propagate_natural_height(true);
        contents.append(&scroll);
        let message = layout::label("", "dimmed");
        message.set_wrap(true);
        message.set_ellipsize(gtk::pango::EllipsizeMode::None);
        contents.append(&message);
        popup.set_child(Some(&contents));
        button.set_popover(Some(&popup));

        let refresh = glib::clone!(
            #[weak]
            results,
            #[weak]
            message,
            #[weak]
            popup,
            move |search: &gtk::SearchEntry| {
                while let Some(child) = results.first_child() {
                    results.remove(&child);
                }
                let mut request = request.clone();
                request["query"] = json!(search.text().trim());
                let response = match call(&core, request) {
                    Ok(response) => response,
                    Err(error) => {
                        message.set_label(&error);
                        message.set_visible(true);
                        return;
                    }
                };
                let mut notes = response["notes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|note| eligible(note));
                let mut shown = 0;
                for note in notes.by_ref().take(50) {
                    let label = caption(note);
                    let id = note["id"].clone();
                    let item = gtk::Button::with_label(&label);
                    item.add_css_class("flat");
                    if let Some(child) = item.child().and_downcast::<gtk::Label>() {
                        child.set_xalign(0.0);
                        child.set_ellipsize(gtk::pango::EllipsizeMode::End);
                        child.set_max_width_chars(42);
                    }
                    let select = set_selection.clone();
                    item.connect_clicked(glib::clone!(
                        #[weak]
                        popup,
                        move |_| {
                            select(id.clone(), &label);
                            popup.popdown();
                        }
                    ));
                    results.append(&item);
                    shown += 1;
                }
                let text = if shown == 0 {
                    "No matching notes"
                } else if notes.next().is_some() {
                    "Enter more search terms to narrow the results."
                } else {
                    ""
                };
                message.set_label(text);
                message.set_visible(!text.is_empty());
            }
        );
        search.connect_search_changed(refresh.clone());
        popup.connect_map(glib::clone!(
            #[weak]
            search,
            move |_| {
                search.set_text("");
                refresh(&search);
                search.grab_focus();
            }
        ));
        Self {
            widget,
            button,
            selected,
        }
    }

    pub(super) fn value(&self) -> Value {
        self.selected.borrow().clone()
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
        new_note(ui);
    }
}

pub(super) fn add_task(ui: &Rc<Workspace>) {
    let project = ui.current.borrow();
    if project["kind"] == "project" && project["trashed"] != true && project["archived"] != true {
        ui.work.reveal_entry();
    }
}

fn new_note(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let body = gtk::Box::new(Vertical, 12);
    let fields = group(&body);
    let work = layout::workspace(ui.layout.view()) == 1;
    let kind = work.then(|| choices(&fields, "Kind", &["Task", "Project"], 0));
    let status = ui.status.borrow();
    let context = format!("In {}", space_name(&status, &status["default"]));
    fields.set_description(Some(&glib::markup_escape_text(&context)));
    let entry = adw::EntryRow::builder()
        .title("Title")
        .activates_default(true)
        .build();
    fields.add(&entry);
    let title = if work { "New work" } else { "New memo" };
    let focus = entry.clone();
    present(ui, title, "Create", &body, move |ui| {
        let default_kind = if work { "task" } else { "memo" };
        let kind = kind
            .as_ref()
            .map_or(default_kind, |k| ["task", "project"][k.selected() as usize]);
        let text = entry.text();
        let note = call(
            &ui.core,
            json!({"op":"create","kind":kind,"body":text.trim()}),
        )?;
        if let Some(id) = note["id"].as_str() {
            ui.visit(id);
            ui.layout.editor.end();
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
    if ui.work.editor.is_focus() {
        let note = ui.work.task.borrow().clone();
        editor_picker(ui, &ui.work.editor, &note, ui.work.editor.link_bounds());
    } else {
        pick_link(ui, ui.layout.editor.link_bounds());
    }
}

pub(super) fn pick_link(ui: &Rc<Workspace>, range: std::ops::Range<usize>) {
    let note = ui.current.borrow().clone();
    if ui.layout.file_notes_toggle.is_visible() {
        ui.layout.file_notes_toggle.set_active(true);
    }
    editor_picker(ui, &ui.layout.editor, &note, range);
}

pub(super) fn editor_picker(
    ui: &Rc<Workspace>,
    editor: &editor_widget::EditorWidget,
    note: &Value,
    range: std::ops::Range<usize>,
) {
    if note.is_null() || note["trashed"] == true || !ui.save() {
        return;
    }
    let session = editor.session();
    let source = json!({"id":note["id"],"space":note["space"]});
    let text = editor.source();
    let Some(expected) = text.get(range.clone()).map(str::to_owned) else {
        return;
    };
    let typed = expected.starts_with("[[");
    let label = if typed {
        expected
            .strip_prefix("[[")
            .and_then(|v| v.strip_suffix("]]"))
            .unwrap_or_default()
    } else {
        &expected
    };

    let popup = gtk::Popover::builder()
        .pointing_to(&editor.cursor_rectangle())
        .position(gtk::PositionType::Bottom)
        .build();
    let body = gtk::Box::new(Vertical, 6);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Link to a note")
        .text(label)
        .build();
    let results = gtk::ListBox::new();
    results.add_css_class("navigation-sidebar");
    let scroller = gtk::ScrolledWindow::builder()
        .child(&results)
        .width_request(360)
        .min_content_height(240)
        .max_content_height(320)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    body.append(&search);
    body.append(&scroller);
    popup.set_child(Some(&body));

    // A changed search invalidates its old rows immediately. If Enter arrives
    // before the library replies, activate the default for the new query.
    let waiting = Rc::new(Cell::new(true));
    let submitted = Rc::new(Cell::new(false));
    let generation = Rc::new(Cell::new(0u64));
    let choices = Rc::new(RefCell::new(Vec::<LinkChoice>::new()));
    let refresh = glib::clone!(
        #[weak]
        ui,
        #[weak]
        editor,
        #[weak]
        results,
        #[strong]
        choices,
        #[strong]
        generation,
        #[strong]
        submitted,
        #[strong]
        waiting,
        #[strong]
        source,
        move |entry: &gtk::SearchEntry| {
            results.remove_all();
            choices.borrow_mut().clear();
            waiting.set(true);
            submitted.set(false);
            let query = entry.text().trim().to_owned();
            let mine = generation.get().wrapping_add(1);
            generation.set(mine);
            let core = ui.core.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                ui,
                #[weak]
                results,
                #[weak]
                editor,
                #[strong]
                choices,
                #[strong]
                generation,
                #[strong]
                submitted,
                #[strong]
                waiting,
                #[strong]
                source,
                async move {
                    let request = json!({"op":"list","link-picker":true,"query":query});
                    let reply = gtk::gio::spawn_blocking(move || call(&core, request)).await;
                    if generation.get() != mine
                        || !results.is_visible()
                        || editor.session() != session
                    {
                        return;
                    }
                    waiting.set(false);
                    let reply = match reply {
                        Ok(Ok(reply)) => reply,
                        Ok(Err(error)) => {
                            ui.toast(&error);
                            return;
                        }
                        Err(_) => {
                            ui.toast("Note search was interrupted");
                            return;
                        }
                    };
                    populate_links(
                        &ui,
                        &results,
                        &mut choices.borrow_mut(),
                        &source,
                        &query,
                        &reply,
                    );
                    if submitted.take()
                        && let Some(row) = results.selected_row()
                    {
                        results.emit_by_name::<()>("row-activated", &[&row]);
                    }
                }
            ));
        }
    );
    refresh(&search);
    search.connect_changed(refresh);
    search.connect_stop_search(glib::clone!(
        #[weak]
        popup,
        move |_| popup.popdown()
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        results,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            let step = match key {
                gtk::gdk::Key::Up => -1,
                gtk::gdk::Key::Down => 1,
                _ => return glib::Propagation::Proceed,
            };
            let at = results.selected_row().map_or(0, |r| r.index());
            if let Some(row) = results.row_at_index(at + step) {
                results.select_row(Some(&row));
                if let Some(scroll) = results
                    .ancestor(gtk::ScrolledWindow::static_type())
                    .and_downcast::<gtk::ScrolledWindow>()
                    && let Some(bounds) = row.compute_bounds(&results)
                {
                    scroll.vadjustment().clamp_page(
                        f64::from(bounds.y()),
                        f64::from(bounds.y() + bounds.height()),
                    );
                }
            }
            glib::Propagation::Stop
        }
    ));
    search.add_controller(keys);
    search.connect_activate(glib::clone!(
        #[weak]
        results,
        move |_| {
            if waiting.get() {
                submitted.set(true);
            } else if let Some(row) = results.selected_row() {
                results.emit_by_name::<()>("row-activated", &[&row]);
            }
        }
    ));
    results.connect_row_activated(glib::clone!(
        #[weak]
        ui,
        #[weak]
        editor,
        #[weak]
        popup,
        move |_, row| {
            if editor.session() != session
                || !editor.editing_note(&source)
                || editor.source().get(range.clone()) != Some(expected.as_str())
            {
                popup.popdown();
                return;
            }
            let Some(choice) = usize::try_from(row.index())
                .ok()
                .and_then(|i| choices.borrow().get(i).cloned())
            else {
                return;
            };
            let target = match choice {
                LinkChoice::Existing(id) => id,
                LinkChoice::Create(title) => {
                    let Some(note) = ui.request(json!({
                        "op": "create",
                        "kind": "memo",
                        "space": source["space"],
                        "body": format!("# {title}")
                    })) else {
                        return;
                    };
                    let Some(id) = note["id"].as_str() else {
                        return;
                    };
                    id.to_owned()
                }
            };
            if let Ok(id) = target.parse() {
                editor.insert_link(range.clone(), &expected, id);
                popup.popdown();
                ui.save();
            }
        }
    ));
    editor.show_link_picker(&popup);
    search.grab_focus();
    if !typed {
        search.select_region(0, -1);
    }
}

#[derive(Clone)]
enum LinkChoice {
    Create(String),
    Existing(String),
}

fn populate_links(
    ui: &Workspace,
    results: &gtk::ListBox,
    choices: &mut Vec<LinkChoice>,
    source: &Value,
    query: &str,
    reply: &Value,
) {
    let row = |title: &str, space: &Value, note: Option<&Value>| {
        let item = adw::ActionRow::builder()
            .title(title)
            .subtitle(space_name(&ui.status.borrow(), space))
            .use_markup(false)
            .title_lines(1)
            .subtitle_lines(1)
            .build();
        if let Some(note) = note {
            if note["archived"] == true {
                item.add_css_class("cp-archived");
            }
            let kind = note["kind"].as_str().unwrap_or("memo");
            let badge = gtk::Label::new(Some(kind));
            badge.add_css_class("cp-type-pill");
            badge.set_valign(gtk::Align::Center);
            item.add_suffix(&badge);
            if note["series"].is_string() || kind == "series" {
                let repeat = gtk::Image::from_icon_name("media-playlist-repeat-symbolic");
                repeat.set_tooltip_text(Some("Recurring task"));
                repeat.update_property(&[gtk::accessible::Property::Label("Recurring task")]);
                item.add_suffix(&repeat);
            }
        }
        item.set_activatable(true);
        results.append(&item);
    };
    if !query.is_empty() {
        row(&format!("Create note “{query}”"), &source["space"], None);
        choices.push(LinkChoice::Create(query.to_owned()));
    }
    let first_note = i32::from(!choices.is_empty());
    let hits = reply["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|n| n["id"] != source["id"] && n["trashed"] != true);
    for n in hits.take(20) {
        let Some(id) = n["id"].as_str() else { continue };
        row(details::title(n), &n["space"], Some(n));
        choices.push(LinkChoice::Existing(id.to_owned()));
    }
    results.select_row(
        results
            .row_at_index(first_note)
            .or_else(|| results.row_at_index(0))
            .as_ref(),
    );
}

pub(super) fn date(group: &adw::PreferencesGroup, label: &str, value: &Value) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(label)
        .text(value.as_str().unwrap_or_default())
        .build();
    row.add_css_class("date-row");
    let button = gtk::MenuButton::builder()
        .icon_name("x-office-calendar-symbolic")
        .tooltip_text("Pick a date")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let popup = gtk::Popover::new();
    let calendar = gtk::Calendar::new();
    popup.connect_visible_notify(glib::clone!(
        #[weak]
        row,
        #[weak]
        calendar,
        move |popup| {
            if popup.is_visible()
                && let Ok(day) =
                    glib::DateTime::from_iso8601(&format!("{}T12:00:00Z", row.text().trim()), None)
                        .or_else(|_| glib::DateTime::now_local())
            {
                calendar.select_day(&day);
            }
        }
    ));
    connect_calendar_selection(
        &calendar,
        glib::clone!(
            #[weak]
            row,
            #[weak]
            popup,
            #[weak]
            calendar,
            move || {
                if let Ok(value) = calendar.date().format("%Y-%m-%d") {
                    row.set_text(&value);
                }
                popup.popdown();
            }
        ),
    );
    popup.set_child(Some(&calendar));
    button.set_popover(Some(&popup));
    row.add_suffix(&button);
    group.add(&row);
    row
}

// GtkCalendar changes the selected day on press, but clicking the selected
// day again does not emit day-selected. Commit the date on release instead.
pub(super) fn connect_calendar_selection(
    calendar: &gtk::Calendar,
    pick: impl Fn() + Clone + 'static,
) {
    let click = gtk::GestureClick::new();
    click.set_name(Some("calendar-date-selection"));
    let pick_day = pick.clone();
    click.connect_released(glib::clone!(
        #[weak]
        calendar,
        move |_, _, x, y| {
            if calendar
                .pick(x, y, gtk::PickFlags::DEFAULT)
                .is_some_and(|day| day.has_css_class("day-number"))
            {
                pick_day();
            }
        }
    ));
    calendar.add_controller(click);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |controller, key, _, modifiers| {
        use gtk::gdk::{Key, ModifierType};
        if controller
            .widget()
            .is_some_and(|calendar| calendar.has_focus())
            && matches!(key, Key::Return | Key::KP_Enter | Key::space)
            && !modifiers.intersects(
                ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK,
            )
        {
            pick();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    calendar.add_controller(keys);
}

pub(super) fn optional(row: &impl IsA<gtk::Editable>) -> Value {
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
    if ui.work.editing_task() {
        return work_details(ui, ui.work.task.borrow().clone());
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
    work_details(ui, note);
}

pub(super) fn work_details(ui: &Rc<Workspace>, note: Value) {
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
        let current = note["project"].clone();
        let picker = NoteSearch::new(
            ui,
            &note["project"],
            "Standalone",
            "Search projects",
            json!({"op":"list","kind":"project","space":note["space"]}),
            move |n| n["archived"] != true || n["id"] == current,
        );
        let row = adw::ActionRow::builder().title("Project").build();
        row.add_suffix(&picker.widget);
        fields.add(&row);
        Some(picker)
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
    let id = note["id"].clone();
    let prerequisite = NoteSearch::new(
        ui,
        &note["blocked-by"],
        "Choose a task",
        "Search tasks",
        json!({"op":"list","kind":"task"}),
        move |n| n["id"] != id,
    );
    let prerequisite_row = adw::ActionRow::builder().title("Prerequisite").build();
    prerequisite_row.add_suffix(&prerequisite.widget);
    wait.add(&prerequisite_row);
    let toggle = glib::clone!(
        #[strong]
        reason,
        #[strong]
        prerequisite_row,
        move |mode: &adw::ComboRow| {
            reason.set_visible(mode.selected() == 1);
            prerequisite_row.set_visible(mode.selected() == 2);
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
        let active = ui.current.borrow()["id"].clone();
        ui.reload(active.as_str());
        Ok(())
    });
}
