//! Spaced review is independent from the GTD Review view. Keep the shuffled
//! queue fixed until the session ends. The core owns the one schedule per note.
use super::*;
use forms::{Picker, choices, group, note_option, notes, optional, present};
use gtk::Orientation::{Horizontal, Vertical};

pub(super) fn choose(ui: &Rc<Workspace>) {
    let Some(saved) = ui.request(json!({"op":"filters"})) else {
        return;
    };
    let options = saved["filters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str())
        .collect::<Vec<_>>();
    let body = gtk::Box::new(Vertical, 12);
    let filter = group(&body);
    let names = std::iter::once("New filter")
        .chain(options.iter().copied())
        .collect::<Vec<_>>();
    let saved_row = choices(&filter, "Saved filter", &names, 0);
    let remove = gtk::Button::with_label("Delete saved filter");
    remove.add_css_class("destructive-action");
    remove.set_visible(false);
    body.append(&remove);
    let custom = group(&body);
    let query = weekly::field(&custom, "Find text", &ui.layout.search.text());
    let kind = choices(
        &custom,
        "Note kind",
        &weekly::KINDS,
        match ui.layout.view() {
            "memos" => 1,
            "recurrences" => 4,
            "journals" => 5,
            "timeline" => 6,
            _ => 0,
        },
    );
    let space = {
        let status = ui.status.borrow();
        let all = spaces(&status);
        let current = ui
            .layout
            .scope
            .selected()
            .checked_sub(1)
            .and_then(|i| all.get(i as usize))
            .map(|s| s["id"].clone())
            .unwrap_or_default();
        Picker::new(
            &custom,
            "Space",
            std::iter::once((Value::Null, "All spaces".to_owned())).chain(all.iter().map(|s| {
                (
                    s["id"].clone(),
                    s["name"].as_str().unwrap_or_default().to_owned(),
                )
            })),
            &current,
        )
    };
    let all = notes(ui);
    let picker = |name: &str, any: &str, projects: bool| {
        Picker::new(
            &custom,
            name,
            std::iter::once((Value::Null, any.to_owned())).chain(
                all.iter()
                    .filter(|n| !projects || n["kind"] == "project")
                    .map(|n| note_option(ui, n)),
            ),
            &Value::Null,
        )
    };
    let project = picker("Project", "Any project", true);
    let linked = picker("Linked from", "Any note", false);
    let dated = adw::SwitchRow::builder()
        .title("Include dated tasks")
        .build();
    custom.add(&dated);
    let name = weekly::field(&custom, "Save filter as (optional)", "");
    custom.set_description(Some(
        "Saved filters stay on this device. A note keeps the same review date in every filter.",
    ));
    let saved_names = Rc::new(RefCell::new(
        options.into_iter().map(str::to_owned).collect::<Vec<_>>(),
    ));
    saved_row.connect_selected_notify(glib::clone!(
        #[weak]
        custom,
        #[weak]
        remove,
        move |row| {
            let use_saved = row.selected() > 0;
            custom.set_visible(!use_saved);
            remove.set_visible(use_saved);
        }
    ));
    remove.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        saved_row,
        #[strong]
        saved_names,
        move |_| {
            let Some(index) = saved_row.selected().checked_sub(1) else {
                return;
            };
            let Some(name) = saved_names.borrow().get(index as usize).cloned() else {
                return;
            };
            if ui
                .request(json!({"op":"delete_filter","name":name}))
                .is_some()
            {
                saved_row.set_selected(0);
                saved_names.borrow_mut().remove(index as usize);
                if let Some(model) = saved_row
                    .model()
                    .and_then(|m| m.downcast::<gtk::StringList>().ok())
                {
                    model.remove(index + 1);
                }
            }
        }
    ));
    present(ui, "Spaced review", "Start", &body, move |ui| {
        let mut req = if let Some(index) = saved_row.selected().checked_sub(1) {
            let names = saved_names.borrow();
            let saved = names.get(index as usize).ok_or("Choose a filter")?;
            json!({"saved":saved})
        } else {
            let mut filter = json!({});
            for (key, value) in [
                ("query", optional(&query)),
                ("space", space.value()),
                ("project", project.value()),
                ("linked-from", linked.value()),
            ] {
                if !value.is_null() {
                    filter[key] = value;
                }
            }
            if let Some(k) = weekly::kind(kind.selected()) {
                filter["kind"] = k.into();
            }
            if dated.is_active() {
                filter["include-dated"] = true.into();
            }
            if let Some(name) = optional(&name).as_str() {
                call(
                    &ui.core,
                    json!({"op":"save_filter","name":name,"filter":filter}),
                )?;
            }
            filter
        };
        req["op"] = "queue".into();
        let mut result = call(&ui.core, req)?;
        match result["notes"].take() {
            Value::Array(queue) if !queue.is_empty() => {
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    ui,
                    move || session(&ui, queue)
                ));
            }
            _ => ui.toast("Nothing due in this filter"),
        }
        Ok(())
    });
}

pub(super) fn history(ui: &Rc<Workspace>, note: &Value) {
    let Some(data) = ui.request(json!({"op":"history","id":note["id"]})) else {
        return;
    };
    let body = gtk::Box::new(Vertical, 10);
    layout::inset(&body, 18, 16);
    let due = note["review-on"].as_str().unwrap_or("Today");
    body.append(&layout::label(
        &format!("Next review   ·   {due}"),
        "heading",
    ));
    if note["suspended"] == true {
        body.append(&layout::label("Suspended", "accent"));
    }
    let rows = group(&body);
    let items = data["history"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if items.is_empty() {
        body.append(&layout::label("No ratings yet", "secondary"));
    }
    for entry in items {
        let date = entry["on"]
            .as_str()
            .or_else(|| entry["reviewed-on"].as_str())
            .unwrap_or_default();
        let response = entry["response"].as_str().unwrap_or_default();
        let mode = entry["mode"].as_str().unwrap_or_default();
        let row = adw::ActionRow::builder()
            .title(format!("{date}   ·   {response}"))
            .subtitle(format!(
                "{}   ·   Next {}",
                mode,
                entry["review-on"].as_str().unwrap_or_default()
            ))
            .use_markup(false)
            .build();
        rows.add(&row);
    }
    weekly::dialog(ui, "Review history", &layout::scroll(&body), 420, 400);
}

struct Session {
    queue: Vec<Value>,
    index: Cell<usize>,
    version: RefCell<Value>,
    editor: gtk::TextView,
    header: gtk::Label,
    bar: gtk::ProgressBar,
    feedback: gtk::Label,
    learning: gtk::ToggleButton,
    rescue: gtk::Button,
    file_open: gtk::Button,
    file_row: gtk::Box,
    file_info: gtk::Label,
}

impl Session {
    fn load(&self) {
        let i = self.index.get();
        let note = &self.queue[i];
        let date = note["review-date"].as_str().unwrap_or("Today");
        self.header
            .set_label(&format!("{} of {}    ·    {date}", i + 1, self.queue.len()));
        self.bar.set_fraction(i as f64 / self.queue.len() as f64);
        self.version.replace(note["version"].clone());
        let b = self.editor.buffer();
        b.set_text(note["body"].as_str().unwrap_or_default());
        b.place_cursor(&b.start_iter());
        b.set_modified(false);
        layout::style_title(&b);
        self.editor
            .scroll_to_iter(&mut b.start_iter(), 0.0, true, 0., 0.);
        self.rescue.set_visible(false);
        self.feedback.set_label("");
        self.file_row.set_visible(note["kind"] == "file");
        if note["kind"] == "file" {
            self.file_info.set_label(&files::summary(note));
        }
    }

    fn save(&self, ui: &Workspace) -> bool {
        if !self.editor.buffer().is_modified() {
            return true;
        }
        let note = &self.queue[self.index.get()];
        let expected = self.version.borrow().clone();
        match call(
            &ui.core,
            json!({"op":"edit","id":note["id"],"expected":expected,"body":text(&self.editor)}),
        ) {
            Ok(saved) => {
                self.version.replace(saved["version"].clone());
                self.editor.buffer().set_modified(false);
                self.rescue.set_visible(false);
                self.feedback.set_label("Saved");
                true
            }
            Err(error) => {
                self.feedback.set_label(&error);
                self.rescue.set_visible(true);
                false
            }
        }
    }

    fn advance(&self, ui: &Rc<Workspace>, dialog: &adw::Dialog, button: usize) {
        if !self.save(ui) {
            return;
        }
        let i = self.index.get();
        let note = &self.queue[i];
        if button != 1 {
            let (mode, responses) = if self.learning.is_active() {
                ("learning", ["easy", "", "hard"])
            } else {
                ("writing", ["fruitful", "", "unfruitful"])
            };
            if let Err(err) = call(
                &ui.core,
                json!({"op":"rate","id":note["id"],"mode":mode,"response":responses[button]}),
            ) {
                self.feedback.set_label(&err);
                return;
            }
        }
        if i + 1 == self.queue.len() {
            dialog.force_close();
            ui.toast("End of this review session");
        } else {
            self.index.set(i + 1);
            self.load();
        }
    }
}

pub(super) fn session(ui: &Rc<Workspace>, queue: Vec<Value>) {
    let body = gtk::Box::new(Vertical, 10);
    layout::inset(&body, 18, 14);
    let status = gtk::Box::new(Horizontal, 8);
    let header = layout::label("", "heading");
    header.set_hexpand(true);
    let elapsed = layout::label("00:00", "secondary");
    status.append(&header);
    status.append(&elapsed);
    body.append(&status);
    let bar = gtk::ProgressBar::new();
    body.append(&bar);
    let file_row = gtk::Box::new(Horizontal, 8);
    let file_info = layout::label("", "secondary");
    file_info.set_hexpand(true);
    file_info.set_wrap(true);
    let file_open = gtk::Button::with_label("Open file");
    file_row.append(&file_info);
    file_row.append(&file_open);
    file_row.set_visible(false);
    body.append(&file_row);
    let editor = layout::editor("Review and edit Markdown");
    editor.buffer().connect_changed(layout::style_title);
    let scroll = layout::scroll(&editor);
    scroll.add_css_class("card");
    body.append(&scroll);
    let modes = gtk::Box::new(Horizontal, 0);
    modes.set_homogeneous(true);
    modes.add_css_class("linked");
    modes.add_css_class("memo-modes");
    let writing = gtk::ToggleButton::with_label("Writing");
    let learning = gtk::ToggleButton::with_label("Learning");
    learning.set_group(Some(&writing));
    writing.set_active(true);
    modes.append(&writing);
    modes.append(&learning);
    body.append(&modes);
    let buttons = gtk::Box::new(Horizontal, 8);
    buttons.set_homogeneous(true);
    let first = gtk::Button::with_label("Fruitful");
    let skip = gtk::Button::with_label("Skip");
    let last = gtk::Button::with_label("Unfruitful");
    first.add_css_class("suggested-action");
    learning.connect_toggled(glib::clone!(
        #[weak]
        first,
        #[weak]
        last,
        move |mode| {
            let learning = mode.is_active();
            first.set_label(if learning { "Easy" } else { "Fruitful" });
            last.set_label(if learning { "Hard" } else { "Unfruitful" });
            first.set_tooltip_text(Some(if learning {
                "Review later"
            } else {
                "Review sooner"
            }));
            last.set_tooltip_text(Some(if learning {
                "Review sooner"
            } else {
                "Review later"
            }));
        }
    ));
    first.set_tooltip_text(Some("Review sooner"));
    last.set_tooltip_text(Some("Review later"));
    let rescue = gtk::Button::with_label("Save draft as an Inbox memo and exit");
    let feedback = gtk::Label::builder()
        .wrap(true)
        .css_classes(["secondary"])
        .build();
    body.append(&buttons);
    body.append(&feedback);
    body.append(&rescue);
    let dialog = weekly::dialog(ui, "Spaced review", &body, 660, 630);
    dialog.set_can_close(false);
    let state = Rc::new(Session {
        queue,
        index: Cell::new(0),
        version: RefCell::default(),
        editor,
        header,
        bar,
        feedback,
        learning,
        rescue,
        file_open: file_open.clone(),
        file_row,
        file_info,
    });
    state.load();
    state.file_open.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        state,
        move |_| {
            if state.save(&ui)
                && let Some(id) = state.queue[state.index.get()]["id"].as_str()
            {
                files::open(&ui, id.to_owned());
            }
        }
    ));
    for (i, btn) in [first, skip, last].into_iter().enumerate() {
        btn.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            dialog,
            #[weak]
            state,
            move |_| state.advance(&ui, &dialog, i)
        ));
        buttons.append(&btn);
    }
    state.rescue.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        dialog,
        #[weak]
        state,
        move |_| {
            if ui
                .request(json!({"op":"capture","body":text(&state.editor)}))
                .is_some()
            {
                dialog.force_close();
            }
        }
    ));
    dialog.connect_close_attempt(glib::clone!(
        #[weak]
        ui,
        #[strong]
        state,
        move |dialog| {
            if state.save(&ui) {
                dialog.force_close();
            }
        }
    ));
    let start = Instant::now();
    let timer = glib::timeout_add_local(
        Duration::from_secs(1),
        glib::clone!(
            #[weak]
            ui,
            #[weak]
            state,
            #[weak]
            elapsed,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let t = start.elapsed().as_secs();
                elapsed.set_label(&format!("{:02}:{:02}", t / 60, t % 60));
                if !state.rescue.get_visible() {
                    state.save(&ui);
                }
                glib::ControlFlow::Continue
            }
        ),
    );
    let timer = Cell::new(Some(timer));
    dialog.connect_closed(glib::clone!(
        #[weak]
        ui,
        move |_| {
            if let Some(timer) = timer.take() {
                timer.remove();
            }
            ui.refresh(true);
        }
    ));
}
