//! Journal definitions keep stable IDs. Entry forms use the snapshot stored
//! with each entry so older questions remain readable after a journal changes.
use super::*;
use forms::{Picker, choices, date, group, optional, present};
use gtk::Orientation::Vertical;
use weekly::field;

const TYPES: [&str; 8] = [
    "prose", "text", "number", "yes-no", "scale", "duration", "time", "choice",
];
const NAMES: [&str; 8] = [
    "Markdown heading",
    "Short text",
    "Number",
    "Yes or no",
    "Scale",
    "Minutes",
    "Time",
    "Choice",
];

fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

struct Question {
    group: adw::PreferencesGroup,
    initial: Value,
    label: adw::EntryRow,
    kind: adw::ComboRow,
    min: adw::EntryRow,
    max: adw::EntryRow,
    options: adw::EntryRow,
}

fn removable(body: &gtk::Box, title: &str) -> adw::PreferencesGroup {
    let group = group(body);
    group.set_title(title);
    let button = gtk::Button::builder()
        .icon_name("list-remove-symbolic")
        .tooltip_text("Remove from future entries")
        .css_classes(["flat"])
        .build();
    button.connect_clicked(glib::clone!(
        #[weak]
        group,
        move |_| group.set_visible(false)
    ));
    group.set_header_suffix(Some(&button));
    group
}

impl Question {
    fn new(body: &gtk::Box, q: &Value) -> Self {
        let g = removable(body, "Question");
        let label = field(&g, "Label", q["label"].as_str().unwrap_or_default());
        let kind = choices(
            &g,
            "Answer",
            &NAMES,
            TYPES.iter().position(|t| q["type"] == *t).unwrap_or(0) as u32,
        );
        let min = field(&g, "Minimum", &q["min"].as_i64().unwrap_or(1).to_string());
        let max = field(&g, "Maximum", &q["max"].as_i64().unwrap_or(5).to_string());
        let opts = items(q, "choices")
            .iter()
            .filter_map(|c| c["label"].as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let options = field(&g, "Choices, separated by commas", &opts);
        let show = glib::clone!(
            #[strong]
            min,
            #[strong]
            max,
            #[strong]
            options,
            move |row: &adw::ComboRow| {
                min.set_visible(row.selected() == 4);
                max.set_visible(row.selected() == 4);
                options.set_visible(row.selected() == 7);
            }
        );
        show(&kind);
        kind.connect_selected_notify(show);
        Self {
            group: g,
            initial: q.clone(),
            label,
            kind,
            min,
            max,
            options,
        }
    }

    fn value(&self) -> Result<Value, String> {
        let kind = TYPES[self.kind.selected() as usize];
        let mut q = json!({"label":self.label.text().trim(),"type":kind});
        if self.initial["id"].is_string() {
            q["id"] = self.initial["id"].clone();
        }
        if kind == "scale" {
            for (key, input) in [("min", &self.min), ("max", &self.max)] {
                q[key] = input
                    .text()
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| "Enter whole numbers for scale limits")?
                    .into();
            }
        } else if kind == "choice" {
            let old = items(&self.initial, "choices");
            let input = self.options.text();
            let labels = input
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            let mut choices = vec![];
            for (i, name) in labels.iter().enumerate() {
                let mut choice = json!({"label":name});
                let same = old.iter().find(|c| c["label"] == *name);
                let renamed = old.get(i).filter(|v| {
                    old.len() == labels.len()
                        && !labels.contains(&v["label"].as_str().unwrap_or_default())
                });
                if let Some(original) = same.or(renamed) {
                    choice["id"] = original["id"].clone();
                }
                choices.push(choice);
            }
            q["choices"] = choices.into();
        }
        Ok(q)
    }
}

struct Prompt {
    group: adw::PreferencesGroup,
    id: Value,
    time: adw::EntryRow,
    until: adw::EntryRow,
}

impl Prompt {
    fn new(body: &gtk::Box, p: &Value) -> Self {
        let g = removable(body, "Daily prompt");
        let time = field(&g, "Time (HH:MM)", p["time"].as_str().unwrap_or("08:00"));
        let until = field(
            &g,
            "Random window end (optional)",
            p["until"].as_str().unwrap_or_default(),
        );
        Self {
            group: g,
            id: p["id"].clone(),
            time,
            until,
        }
    }
    fn value(&self) -> Value {
        let mut p = json!({"time":self.time.text().trim()});
        if self.id.is_string() {
            p["id"] = self.id.clone();
        }
        if let Some(end) = optional(&self.until).as_str() {
            p["until"] = end.into();
        }
        p
    }
}

pub(super) fn configure(ui: &Rc<Workspace>, current: Option<Value>) {
    let editing = current.is_some();
    let note = current.unwrap_or_default();
    let body = gtk::Box::new(Vertical, 16);
    let title = if editing {
        None
    } else {
        Some(field(&group(&body), "Journal title", ""))
    };
    let question_box = gtk::Box::new(Vertical, 8);
    body.append(&question_box);
    let questions = Rc::new(RefCell::new(
        items(&note, "questions")
            .iter()
            .map(|q| Question::new(&question_box, q))
            .collect::<Vec<_>>(),
    ));
    let add = gtk::Button::with_label("Add question");
    add.connect_clicked(glib::clone!(
        #[weak]
        question_box,
        #[strong]
        questions,
        move |_| {
            let q = Question::new(&question_box, &Value::Null);
            q.label.grab_focus();
            questions.borrow_mut().push(q);
        }
    ));
    body.append(&add);
    let prompt_box = gtk::Box::new(Vertical, 8);
    body.append(&prompt_box);
    let prompts = Rc::new(RefCell::new(
        items(&note, "prompts")
            .iter()
            .map(|p| Prompt::new(&prompt_box, p))
            .collect::<Vec<_>>(),
    ));
    let schedule = gtk::Button::with_label("Add daily prompt");
    schedule.connect_clicked(glib::clone!(
        #[weak]
        prompt_box,
        #[strong]
        prompts,
        move |_| {
            let p = Prompt::new(&prompt_box, &Value::Null);
            p.time.grab_focus();
            prompts.borrow_mut().push(p);
        }
    ));
    body.append(&schedule);
    present(
        ui,
        if editing {
            "Journal settings"
        } else {
            "New journal"
        },
        "Save",
        &body,
        move |ui| {
            let questions = questions
                .borrow()
                .iter()
                .filter(|q| q.group.get_visible())
                .map(Question::value)
                .collect::<Result<Vec<_>, _>>()?;
            let prompts = prompts
                .borrow()
                .iter()
                .filter(|p| p.group.get_visible())
                .map(Prompt::value)
                .collect::<Vec<_>>();
            let mut req = json!({"op":"journal","questions":questions,"prompts":prompts});
            if let Some(label) = &title {
                req["body"] = label.text().trim().into();
            } else {
                req["id"] = note["id"].clone();
            }
            let saved = call(&ui.core, req)?;
            if editing {
                ui.refresh(true);
            } else if let Some(id) = saved["id"].as_str() {
                ui.visit(id);
            }
            Ok(())
        },
    );
}

enum Answer {
    Typed(adw::EntryRow, String),
    Select(Picker),
}

impl Answer {
    fn new(fields: &adw::PreferencesGroup, q: &Value, value: &Value) -> Self {
        let label = q["label"].as_str().unwrap_or_default();
        let kind = q["type"].as_str().unwrap_or_default();
        if matches!(kind, "yes-no" | "choice") {
            let options = if kind == "yes-no" {
                vec![
                    (json!(true), "Yes".to_owned()),
                    (json!(false), "No".to_owned()),
                ]
            } else {
                items(q, "choices")
                    .iter()
                    .map(|o| {
                        (
                            o["id"].clone(),
                            o["label"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect()
            };
            return Self::Select(Picker::new(
                fields,
                label,
                std::iter::once((Value::Null, "No answer".to_owned())).chain(options),
                value,
            ));
        }
        let name = match kind {
            "duration" => format!("{label} (minutes)"),
            "time" => format!("{label} (HH:MM)"),
            "scale" => format!("{label} ({}–{})", q["min"], q["max"]),
            _ => label.to_owned(),
        };
        let initial = if value.is_null() {
            String::new()
        } else {
            display_answer(q, value)
        };
        Self::Typed(field(fields, &name, &initial), kind.to_owned())
    }

    fn value(&self) -> Result<Value, String> {
        match self {
            Self::Select(p) => Ok(p.value()),
            Self::Typed(input, kind) => {
                let raw = optional(input);
                let Some(s) = raw.as_str() else {
                    return Ok(Value::Null);
                };
                let invalid = || format!("Check the answer to {}", input.title());
                match kind.as_str() {
                    "duration" | "scale" => {
                        s.parse::<i64>().map(Value::from).map_err(|_| invalid())
                    }
                    "number" => s
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .map(Value::from)
                        .ok_or_else(invalid),
                    _ => Ok(raw),
                }
            }
        }
    }
}

fn display_answer(q: &Value, value: &Value) -> String {
    if let Some(choice) = items(q, "choices").iter().find(|c| c["id"] == *value) {
        return choice["label"].as_str().unwrap_or_default().to_owned();
    }
    match value {
        Value::Bool(v) => if *v { "Yes" } else { "No" }.into(),
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

pub(super) fn answers(note: &Value) -> Vec<String> {
    items(note, "questions")
        .iter()
        .filter_map(|q| {
            let answer = &note["answers"][q["id"].as_str()?];
            if answer.is_null() {
                return None;
            }
            Some(format!(
                "{}   ·   {}",
                q["label"].as_str()?,
                display_answer(q, answer)
            ))
        })
        .collect()
}

pub(super) fn write(
    ui: &Rc<Workspace>,
    journal: Value,
    editing: Option<Value>,
    prompt: Option<Value>,
) {
    let today = Local::now().date_naive().to_string();
    let day = editing
        .as_ref()
        .or(prompt.as_ref())
        .and_then(|n| n["entry-on"].as_str())
        .unwrap_or(&today)
        .to_owned();
    let existing = editing.is_some();
    let draft = match editing {
        Some(note) => note,
        None => {
            let Some(draft) = ui.request(json!({"op":"draft","journal":journal,"entry-on":day}))
            else {
                return;
            };
            draft
        }
    };
    let body = gtk::Box::new(Vertical, 12);
    let date = date(&group(&body), "Entry date", &json!(day));
    let editor = layout::editor("Reflection");
    editor
        .buffer()
        .set_text(draft["body"].as_str().unwrap_or_default());
    let scroll = layout::scroll(&editor);
    scroll.set_height_request(155);
    scroll.add_css_class("card");
    body.append(&scroll);
    let mut inputs = Vec::new();
    let fields = group(&body);
    for q in items(&draft, "questions")
        .iter()
        .filter(|q| q["type"] != "prose")
    {
        let Some(id) = q["id"].as_str() else { continue };
        inputs.push((
            id.to_string(),
            Answer::new(&fields, q, &draft["answers"][id]),
        ));
    }
    present(
        ui,
        if existing { "Edit entry" } else { "New entry" },
        "Save",
        &body,
        move |ui| {
            let mut answers = json!({});
            for (id, input) in &inputs {
                let value = input.value()?;
                if !value.is_null() {
                    answers[id] = value;
                }
            }
            let mut text = text(&editor);
            let selected = date.text().trim().to_string();
            if !existing && day != selected && text.lines().next() == Some(&day) {
                text.replace_range(..day.len(), &selected);
            }
            let mut req = json!({"op":"entry","journal":journal,"entry-on":selected,"body":text,"answers":answers});
            if existing {
                req["id"] = draft["id"].clone();
                req["expected"] = draft["version"].clone();
            }
            if let Some(prompt) = &prompt {
                req["prompt"] = prompt["id"].clone();
            }
            let result = call(&ui.core, req)?;
            if existing {
                ui.refresh(true);
            } else if let Some(id) = result["id"].as_str() {
                ui.visit(id);
            }
            Ok(())
        },
    );
}

pub(super) fn selected_journal(layout: &layout::Layout) -> Option<String> {
    let index = layout.journal_picker.selected().checked_sub(1)?;
    layout
        .journal_choices
        .borrow()
        .get(index as usize)
        .map(|(id, _)| id.clone())
}

pub(super) fn entry_dates(layout: &layout::Layout, request: &mut Value) {
    for (name, input) in [
        ("entry-from", &layout.entry_from),
        ("entry-through", &layout.entry_through),
    ] {
        if !input.text().trim().is_empty() {
            request[name] = input.text().trim().into();
        }
    }
}

pub(super) fn timeline_filters(ui: &Workspace, request: &mut Value) {
    let mut filter = json!({"op":"list","kind":"journal"});
    if request["space"].is_string() {
        filter["space"] = request["space"].clone();
    }
    if let Ok(result) = call(&ui.core, filter) {
        let journals = items(&result, "notes");
        let selected = match request.get("journal") {
            Some(id) => id.as_str().map(str::to_owned),
            None => selected_journal(&ui.layout),
        };
        let choices: Vec<_> = journals
            .iter()
            .filter_map(|n| Some((n["id"].as_str()?.to_owned(), details::title(n).to_owned())))
            .collect();
        let layout = &ui.layout;
        let next = selected
            .as_ref()
            .and_then(|id| choices.iter().position(|(candidate, _)| candidate == id))
            .map_or(0, |i| i as u32 + 1);
        // Refreshing entries after a selection normally leaves the choices alone.
        // Resetting the model also resets GTK's selection and emits more notifications.
        let choices_changed = *layout.journal_choices.borrow() != choices;
        let loading = ui.loading.replace(true);
        if choices_changed {
            let labels = std::iter::once("All journals")
                .chain(choices.iter().map(|(_, title)| title.as_str()))
                .collect::<Vec<_>>();
            let model = gtk::StringList::new(&labels);
            layout.journal_choices.replace(choices);
            layout.journal_picker.set_model(Some(&model));
        }
        if layout.journal_picker.selected() != next {
            layout.journal_picker.set_selected(next);
        }
        ui.loading.set(loading);
    }
    request["journal"] = json!(selected_journal(&ui.layout));
    entry_dates(&ui.layout, request);
}

pub(super) fn timeline_chart(ui: &Rc<Workspace>) {
    let open = &ui.layout.chart_open;
    open.set(!open.get());
    update_timeline_chart(ui);
}

pub(super) fn update_timeline_chart(ui: &Workspace) {
    let layout = &ui.layout;
    let selected = layout.view() == "timeline" && selected_journal(layout).is_some();
    let open = selected && layout.chart_open.get();
    layout
        .chart_toggle
        .set_label(if open { "Hide chart" } else { "Daily chart" });
    layout.chart_toggle.set_sensitive(selected);
    layout.chart_host.set_visible(open);
    if open {
        chart::render_inline(&layout.chart_host, &ui.notes.borrow());
    }
}

pub(super) fn choose_entry(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    if ui.current.borrow()["kind"] == "journal" && ui.current.borrow()["archived"] != true {
        let journal = ui.current.borrow().clone();
        write(ui, journal, None, None);
        return;
    }
    if ui.layout.view() == "timeline"
        && let Some(id) = selected_journal(&ui.layout)
        && let Some(journal) = ui.request(json!({"op":"get","id":id}))
        && journal["archived"] != true
    {
        write(ui, journal, None, None);
        return;
    }
    let Some(result) = ui.request(json!({"op":"list","kind":"journal"})) else {
        return;
    };
    let journals = items(&result, "notes")
        .iter()
        .filter(|n| n["archived"] != true)
        .cloned()
        .collect::<Vec<_>>();
    if journals.is_empty() {
        ui.toast("Create a journal to add an entry");
        return;
    }
    let body = gtk::Box::new(Vertical, 8);
    let choices = journals.iter().map(details::title).collect::<Vec<_>>();
    let select = forms::choices(&forms::group(&body), "Journal", &choices, 0);
    drop(choices);
    present(ui, "New entry", "Continue", &body, move |ui| {
        if let Some(journal) = journals.get(select.selected() as usize).cloned() {
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                ui,
                move || write(&ui, journal, None, None)
            ));
        }
        Ok(())
    });
}
