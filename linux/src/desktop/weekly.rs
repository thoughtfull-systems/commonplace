//! Local routine shortcuts. The core chooses when a prompt is due and
//! generates recurring tasks. Merely showing a preview creates no tasks.
use super::*;
use forms::{choices, date, group, optional, present};
use gtk::Orientation::{Horizontal, Vertical};

pub(super) const KINDS: [&str; 7] = [
    "All kinds",
    "Memos",
    "Tasks",
    "Projects",
    "Series",
    "Journals",
    "Entries",
];
pub(super) fn kind(i: u32) -> Option<&'static str> {
    i.checked_sub(1).and_then(|i| {
        ["memo", "task", "project", "series", "journal", "entry"]
            .get(i as usize)
            .copied()
    })
}

pub(super) fn field(group: &adw::PreferencesGroup, name: &str, initial: &str) -> adw::EntryRow {
    let entry = adw::EntryRow::builder()
        .title(name)
        .use_markup(false)
        .text(initial)
        .build();
    group.add(&entry);
    entry
}

pub(super) fn dialog(
    ui: &Workspace,
    title: &str,
    child: &impl IsA<gtk::Widget>,
    width: i32,
    height: i32,
) -> adw::Dialog {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(child));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(width)
        .content_height(height)
        .child(&view)
        .build();
    dialog.present(Some(&ui.window));
    dialog
}

pub(super) struct Routines {
    pub actions: gtk::Box,
    prompt: gtk::Button,
    next: Cell<Option<Instant>>,
    due: RefCell<Vec<Value>>,
    notify: Cell<bool>,
}

fn config() -> Option<std::path::PathBuf> {
    crate::home()
        .ok()
        .map(|p| p.join("desktop-prompt-notifications"))
}

impl Routines {
    pub fn new() -> Self {
        let actions = gtk::Box::new(Vertical, 6);
        actions.set_margin_start(12);
        actions.set_margin_end(12);
        let prompt = gtk::Button::builder()
            .visible(false)
            .action_name("win.prompts")
            .css_classes(["suggested-action"])
            .build();
        actions.append(&prompt);
        let shortcuts = gtk::Box::new(Horizontal, 6);
        let menu = gio::Menu::new();
        for (title, action) in [
            ("New recurring task…", "win.series"),
            ("Recurring series", "win.show-series"),
            ("New journal…", "win.journal"),
            ("Journals", "win.journals"),
            ("Entry timeline", "win.timeline"),
            ("Journal prompts", "win.prompts"),
        ] {
            menu.append(Some(title), Some(action));
        }
        let routines = gtk::MenuButton::builder()
            .label("Routines")
            .menu_model(&menu)
            .hexpand(true)
            .build();
        let spaced = gtk::Button::builder()
            .label("Spaced review")
            .action_name("win.spaced")
            .tooltip_text("Start a writing or learning session (Ctrl+R)")
            .hexpand(true)
            .build();
        shortcuts.append(&routines);
        shortcuts.append(&spaced);
        actions.append(&shortcuts);
        Self {
            actions,
            prompt,
            next: Cell::default(),
            due: RefCell::default(),
            notify: Cell::new(config().is_some_and(|p| p.is_file())),
        }
    }

    pub fn refresh(&self, ui: &Workspace, force: bool) {
        let now = Instant::now();
        if !force && self.next.get().is_some_and(|next| next > now) {
            return;
        }
        self.next.set(Some(now + Duration::from_secs(30)));
        let Ok(mut result) = call(&ui.core, json!({"op":"prompts"})) else {
            return;
        };
        let Value::Array(due) = result["prompts"].take() else {
            return;
        };
        self.prompt.set_visible(!due.is_empty());
        self.prompt
            .set_label(&format!("Journal prompts   ·   {}", due.len()));
        if self.notify.get()
            && let Some(app) = ui.window.application()
        {
            for p in &due {
                if !self.due.borrow().iter().any(|old| old["id"] == p["id"]) {
                    let notification = gio::Notification::new("Journal prompt");
                    notification.set_body(p["title"].as_str());
                    notification.set_default_action("app.prompts");
                    app.send_notification(p["id"].as_str(), &notification);
                }
            }
            for old in self.due.borrow().iter() {
                if !due.iter().any(|p| p["id"] == old["id"])
                    && let Some(id) = old["id"].as_str()
                {
                    app.withdraw_notification(id);
                }
            }
        }
        self.due.replace(due);
    }

    pub fn background(&self, ui: &Workspace) {
        if self.notify.get() {
            self.refresh(ui, false);
        }
    }
}

pub(super) fn connect(ui: &Rc<Workspace>) {
    for (name, kind) in [("journals", 5), ("timeline", 6), ("show-series", 4)] {
        action(
            &ui.window,
            name,
            &[],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    if !ui.save() {
                        return;
                    }
                    ui.loading.set(true);
                    ui.layout.search.set_text("");
                    ui.layout.kind.set_selected(kind);
                    ui.layout.set_view("all");
                    ui.loading.set(false);
                    ui.filter_changed();
                }
            ),
        );
    }
    for name in [
        "series",
        "project-series",
        "journal",
        "entry",
        "chart",
        "finish-comment",
        "skip-occurrence",
        "spaced",
        "history",
        "suspend",
        "prompts",
    ] {
        action(
            &ui.window,
            name,
            match name {
                "spaced" => &["<Ctrl>r"],
                "entry" => &["<Ctrl>j"],
                _ => &[],
            },
            glib::clone!(
                #[weak]
                ui,
                move || activate(&ui, name)
            ),
        );
    }
    let show = gio::SimpleAction::new("prompts", None);
    show.connect_activate(glib::clone!(
        #[weak]
        ui,
        move |_, _| {
            ui.open(None);
            prompts(&ui);
        }
    ));
    ui.window.application().unwrap().add_action(&show);
}

fn activate(ui: &Rc<Workspace>, name: &str) {
    if !ui.save() {
        return;
    }
    let note = ui.current.borrow().clone();
    match name {
        "series" => series(ui, None),
        "project-series" => series(ui, Some(json!({"project":note["id"]}))),
        "journal" => journal::configure(ui, None),
        "entry"
            if note["kind"] == "journal" && note["trashed"] != true && note["archived"] != true =>
        {
            journal::write(ui, note["id"].clone(), None, None)
        }
        "entry" => ui.toast("Open an active journal to write an entry"),
        "chart" => chart::show(ui, &note),
        "finish-comment" | "skip-occurrence" => finish(ui, &note, name == "skip-occurrence"),
        "spaced" => review::choose(ui),
        "history" => review::history(ui, &note),
        "suspend" => {
            if ui
                .request(
                    json!({"op":"suspend","id":note["id"],"suspended":note["suspended"]!=true}),
                )
                .is_some()
            {
                ui.refresh(true);
                ui.toast(if note["suspended"] == true {
                    "Spaced review resumed"
                } else {
                    "Spaced review suspended"
                });
            }
        }
        "prompts" => prompts(ui),
        _ => (),
    }
}

fn prompts(ui: &Rc<Workspace>) {
    let bar = &ui.layout.routines;
    bar.refresh(ui, true);
    let body = gtk::Box::new(Vertical, 12);
    layout::inset(&body, 18, 16);
    let dialog = dialog(ui, "Journal prompts", &layout::scroll(&body), 450, 390);
    if bar.due.borrow().is_empty() {
        body.append(&layout::label("No prompts due right now", "heading"));
    }
    for p in bar.due.borrow().iter() {
        let heading = layout::label(
            &format!(
                "{}   ·   {}",
                p["time"].as_str().unwrap_or_default(),
                details::title(p)
            ),
            "heading",
        );
        body.append(&heading);
        let buttons = gtk::Box::new(Horizontal, 6);
        for (label, action) in [
            ("Answer", "answer"),
            ("Snooze 15 min", "snooze"),
            ("Skip", "skip"),
        ] {
            let button = gtk::Button::with_label(label);
            if action == "answer" {
                button.add_css_class("suggested-action");
            }
            let prompt = p.clone();
            button.connect_clicked(glib::clone!(#[weak] ui,#[weak] dialog,move |_| {
                if action=="answer" {
                    dialog.close();
                    journal::write(&ui,prompt["journal"].clone(),None,Some(prompt.clone()));
                } else {
                    let mut req=json!({"op":"prompt","action":action,"journal":prompt["journal"],"prompt":prompt["id"]});
                    if action=="snooze" {req["minutes"]=15.into();}
                    dialog.close();
                    if ui.request(req).is_some() {ui.refresh(true);}
                }
            }));
            buttons.append(&button);
        }
        body.append(&buttons);
    }
    let notify = adw::SwitchRow::builder()
        .title("Desktop notifications")
        .subtitle("On this device while Commonplace is running")
        .active(bar.notify.get())
        .build();
    notify.connect_active_notify(glib::clone!(
        #[weak]
        ui,
        move |switch| {
            let bar = &ui.layout.routines;
            if switch.is_active() == bar.notify.get() {
                return;
            }
            let Some(path) = config() else {
                return;
            };
            let result = if switch.is_active() {
                std::fs::write(path, "enabled")
            } else {
                std::fs::remove_file(path)
            };
            if let Err(err) = result {
                switch.set_active(bar.notify.get());
                ui.toast(&err.to_string());
            } else {
                bar.notify.set(switch.is_active());
            }
        }
    ));
    group(&body).add(&notify);
}

pub(super) fn rule(note: &Value) -> String {
    let n = note["every"].as_u64().unwrap_or(1);
    let unit = note["unit"].as_str().unwrap_or("day");
    let mode = note["mode"].as_str().unwrap_or("keep");
    if n == 1 {
        format!("Every {unit} · {mode}")
    } else {
        format!("Every {n} {unit}s · {mode}")
    }
}

pub(super) fn preview_dates(result: &Value) -> String {
    result["dates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("   ·   ")
}

pub(super) fn series(ui: &Rc<Workspace>, initial: Option<Value>) {
    let note = initial.unwrap_or_default();
    let editing = note["id"].is_string();
    let body = gtk::Box::new(Vertical, 14);
    let main = group(&body);
    let title = if editing {
        None
    } else {
        Some(field(&main, "Task title", ""))
    };
    let today = Local::now().date_naive().to_string();
    let start = date(
        &main,
        "First cycle",
        &json!(note["start-on"].as_str().unwrap_or(&today)),
    );
    start.set_sensitive(!editing);
    let every = field(
        &main,
        "Repeat every",
        &note["every"].as_u64().unwrap_or(1).to_string(),
    );
    let units = ["day", "week", "month", "year"];
    let modes = ["keep", "jump", "interval"];
    let unit = choices(
        &main,
        "Unit",
        &["Days", "Weeks", "Months", "Years"],
        units.iter().position(|u| note["unit"] == *u).unwrap_or(1) as u32,
    );
    let mode = choices(
        &main,
        "Mode",
        &[
            "Keep missed cycles",
            "Jump to next cycle",
            "Interval from completion",
        ],
        modes.iter().position(|m| note["mode"] == *m).unwrap_or(0) as u32,
    );
    let offsets = group(&body);
    offsets.set_description(Some("Days from each cycle. Use −2 for two days earlier, 0 for that day, or leave blank for no date."));
    let offset = |label, key: &str| {
        field(
            &offsets,
            label,
            &note[key]
                .as_i64()
                .map(|v| v.to_string())
                .unwrap_or_default(),
        )
    };
    let scheduled = offset("Scheduled offset", "scheduled-offset");
    let due = offset("Due offset", "due-offset");
    let preview = gtk::Button::with_label("Preview dates");
    let dates = gtk::Label::builder().wrap(true).xalign(0.).build();
    body.append(&preview);
    body.append(&dates);
    let data = move || -> Result<Value, String> {
        let n = every
            .text()
            .trim()
            .parse::<u32>()
            .map_err(|_| "Enter a positive repeat interval")?;
        Ok(
            json!({"mode":modes[mode.selected() as usize],"unit":units[unit.selected() as usize],"every":n,"start-on":start.text().trim()}),
        )
    };
    preview.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[weak]
        dates,
        #[strong]
        data,
        move |_| {
            let result = data().and_then(|mut req| {
                req["op"] = "preview".into();
                req["count"] = 4.into();
                call(&ui.core, req)
            });
            dates.set_label(
                &result
                    .map(|v| preview_dates(&v))
                    .unwrap_or_else(|error| error),
            );
        }
    ));
    present(
        ui,
        if editing {
            "Edit recurrence"
        } else {
            "Recurring task"
        },
        "Save",
        &body,
        move |ui| {
            let mut req = data()?;
            req["op"] = "series".into();
            for (key, row) in [("scheduled-offset", &scheduled), ("due-offset", &due)] {
                req[key] = match optional(row).as_str() {
                    Some(s) => s
                        .replace('−', "-")
                        .parse::<i64>()
                        .map(Value::from)
                        .map_err(|_| "Use whole days for offsets")?,
                    None => Value::Null,
                };
            }
            if let Some(title) = &title {
                req["body"] = title.text().trim().into();
            }
            if editing {
                req["id"] = note["id"].clone();
            } else if note["project"].is_string() {
                req["project"] = note["project"].clone();
            }
            let series = call(&ui.core, req)?;
            if editing {
                ui.refresh(true);
            } else if let Some(id) = series["id"].as_str() {
                ui.visit(id);
            }
            Ok(())
        },
    );
}

fn finish(ui: &Rc<Workspace>, note: &Value, skip: bool) {
    let body = gtk::Box::new(Vertical, 12);
    let comment = field(&group(&body), "Comment (optional)", "");
    let id = note["id"].clone();
    present(
        ui,
        "Occurrence",
        if skip { "Skip" } else { "Complete" },
        &body,
        move |ui| {
            let mut req = if skip {
                json!({"op":"skip","id":id})
            } else {
                json!({"op":"update","id":id,"completed":true})
            };
            if let Some(s) = optional(&comment).as_str() {
                req["comment"] = s.into();
            }
            call(&ui.core, req)?;
            ui.refresh(true);
            Ok(())
        },
    );
}
