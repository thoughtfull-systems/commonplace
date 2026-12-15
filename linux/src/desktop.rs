//! GTK owns the windows on the main thread, with a single shared core for the
//! desktop, CLI and tray. Neither opening Quick Capture nor closing the last
//! window changes the current view or the lifetime of the sync service.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use adw::prelude::*;
use chrono::{DateTime, Local};
use commonplace_core::Core;
use gtk::{gio, glib};
use serde_json::{Value, json};

mod capture;
mod chart;
mod details;
mod forms;
mod journal;
mod layout;
mod review;
mod spaces;
#[cfg(test)]
mod tests;
mod tray;
mod weekly;

const APP_ID: &str = if cfg!(feature = "production") {
    "systems.thoughtfull.CommonplaceNext"
} else {
    "systems.thoughtfull.CommonplaceNext.Dev"
};
const TITLE: &str = if cfg!(feature = "production") {
    "Commonplace"
} else {
    "Commonplace Dev"
};

pub fn run(core: Arc<Core>, commands: mpsc::Receiver<String>) {
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let (tx, tray_commands) = mpsc::channel();
    let tray = tray::start(tx);
    let commands = Rc::new(commands);
    let tray_commands = Rc::new(tray_commands);
    app.connect_startup(move |app| {
        layout::install_style();
        let ui = Workspace::new(app, core.clone());
        let commands = commands.clone();
        let tray = tray_commands.clone();
        let mut next_refresh = Instant::now();
        let poll = glib::timeout_add_local(Duration::from_millis(75), move || {
            for command in commands.try_iter().chain(tray.try_iter()) {
                match command.as_str() {
                    "stop" => ui.quit(),
                    "capture" => ui.capture(),
                    other => ui.open(other.strip_prefix("commonplace:note/")),
                }
            }
            let now = Instant::now();
            if ui.save_after.get().is_some_and(|deadline| now >= deadline) {
                ui.save();
            }
            if now >= next_refresh {
                if ui.window.is_visible() {
                    ui.refresh(false);
                } else {
                    ui.layout.routines.background(&ui);
                }
                next_refresh = now + Duration::from_millis(750);
            }
            glib::ControlFlow::Continue
        });
        let poll = Cell::new(Some(poll));
        app.connect_shutdown(move |_| {
            if let Some(poll) = poll.take() {
                poll.remove();
            }
        });
    });
    // The first activation is delivered on the same queue as subsequent commands.
    app.connect_activate(|_| {});
    app.run_with_args::<&str>(&[]);
    tray.abort();
}

fn call(core: &Core, request: Value) -> Result<Value, String> {
    let response = core.call(request);
    if let Some(err) = response["error"].as_str() {
        return Err(err.to_owned());
    }
    Ok(response)
}

fn spaces(status: &Value) -> &[Value] {
    status["spaces"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn space_name<'a>(status: &'a Value, id: &Value) -> &'a str {
    spaces(status)
        .iter()
        .find(|s| s["id"] == *id)
        .and_then(|s| s["name"].as_str())
        .unwrap_or("Unknown space")
}

fn timestamp(value: &Value) -> String {
    let Some(time) = value
        .as_i64()
        .filter(|&ms| ms > 0)
        .and_then(DateTime::from_timestamp_millis)
    else {
        return "Never".into();
    };
    let time = time.with_timezone(&Local);
    let fmt = if time.date_naive() == Local::now().date_naive() {
        "%H:%M"
    } else {
        "%b %-d, %Y"
    };
    time.format(fmt).to_string()
}

fn action(window: &adw::ApplicationWindow, name: &str, keys: &[&str], f: impl Fn() + 'static) {
    let act = gio::SimpleAction::new(name, None);
    act.connect_activate(move |_, _| f());
    window.add_action(&act);
    window
        .application()
        .unwrap()
        .set_accels_for_action(&format!("win.{name}"), keys);
}

fn text(editor: &gtk::TextView) -> String {
    let b = editor.buffer();
    b.text(&b.start_iter(), &b.end_iter(), true).into()
}

struct Workspace {
    core: Arc<Core>,
    window: adw::ApplicationWindow,
    layout: layout::Layout,
    capture: capture::Capture,
    status: RefCell<Value>,
    notes: RefCell<Vec<Value>>,
    current: RefCell<Value>,
    save_after: Cell<Option<Instant>>,
    // True while replacing widgets' content programmatically.
    loading: Cell<bool>,
    dirty: Cell<bool>,
    skipped: RefCell<Vec<String>>,
    history: RefCell<Vec<details::Location>>,
    today: Cell<chrono::NaiveDate>,
}

impl Workspace {
    fn new(app: &adw::Application, core: Arc<Core>) -> Rc<Self> {
        let (window, layout) = layout::build(app);
        let ui = Rc::new(Self {
            core,
            window,
            layout,
            capture: capture::Capture::new(app),
            status: RefCell::default(),
            notes: RefCell::default(),
            current: RefCell::default(),
            save_after: Cell::default(),
            loading: Cell::default(),
            dirty: Cell::default(),
            skipped: RefCell::default(),
            history: RefCell::default(),
            today: Cell::new(Local::now().date_naive()),
        });
        ui.connect();
        ui
    }

    fn connect(self: &Rc<Self>) {
        let ui = self;
        let l = &self.layout;
        let w = &self.window;
        self.capture.connect(ui);
        details::connect(ui);
        weekly::connect(ui);
        w.connect_close_request(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| if ui.save() {
                glib::Propagation::Proceed
            } else {
                glib::Propagation::Stop
            }
        ));
        action(
            w,
            "new",
            &["<Ctrl>n"],
            glib::clone!(
                #[weak]
                ui,
                move || ui.capture()
            ),
        );
        action(
            w,
            "quit",
            &["<Ctrl>q"],
            glib::clone!(
                #[weak]
                ui,
                move || ui.quit()
            ),
        );
        action(
            w,
            "save",
            &["<Ctrl>s"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    ui.save();
                }
            ),
        );
        action(
            w,
            "find",
            &["<Ctrl>f", "<Ctrl>k"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    ui.layout.split.set_show_sidebar(true);
                    ui.layout.search.grab_focus();
                }
            ),
        );
        action(
            w,
            "sidebar",
            &["<Ctrl>b"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    let split = &ui.layout.split;
                    split.set_show_sidebar(!split.shows_sidebar());
                }
            ),
        );
        action(
            w,
            "link",
            &["<Ctrl><Shift>c"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    if let Some(id) = ui.current.borrow()["id"].as_str() {
                        ui.window
                            .clipboard()
                            .set_text(&format!("commonplace:note/{id}"));
                        ui.toast("Note link copied");
                    }
                }
            ),
        );
        action(
            w,
            "process",
            &["<Ctrl>Return", "<Ctrl>KP_Enter"],
            glib::clone!(
                #[weak]
                ui,
                move || ui.process()
            ),
        );
        action(
            w,
            "spaces",
            &["<Ctrl>comma"],
            glib::clone!(
                #[weak]
                ui,
                move || spaces::show(&ui)
            ),
        );
        action(
            w,
            "sync",
            &["F5"],
            glib::clone!(
                #[weak]
                ui,
                move || ui.sync()
            ),
        );
        l.kind.connect_selected_notify(glib::clone!(
            #[weak]
            ui,
            move |_| ui.filter_changed()
        ));
        l.scope.connect_selected_notify(glib::clone!(
            #[weak]
            ui,
            move |_| ui.filter_changed()
        ));
        for (index, tab) in l.modes.iter().enumerate() {
            tab.connect_toggled(glib::clone!(
                #[weak]
                ui,
                move |tab| if tab.is_active() {
                    ui.filter_changed()
                }
            ));
            action(
                w,
                layout::VIEWS[index].0,
                &[&format!("<Ctrl>{}", index + 1)],
                glib::clone!(
                    #[weak]
                    tab,
                    move || tab.set_active(true)
                ),
            );
        }
        l.search.connect_search_changed(glib::clone!(
            #[weak]
            ui,
            move |_| ui.filter_changed()
        ));
        l.search.connect_activate(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if ui.layout.list.row_at_index(0).is_some() {
                    ui.select(0);
                }
            }
        ));
        l.search.connect_stop_search(glib::clone!(
            #[weak]
            ui,
            move |search| {
                search.set_text("");
                ui.layout.editor.grab_focus();
            }
        ));
        l.list.connect_row_activated(glib::clone!(
            #[weak]
            ui,
            move |_, row| ui.select(row.index())
        ));
        l.recover.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| ui.resolve()
        ));
        l.skip.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if ui.save() {
                    if let Some(id) = ui.current.borrow()["id"].as_str() {
                        ui.skipped.borrow_mut().push(id.into());
                    }
                    ui.reload(None);
                }
            }
        ));
        l.empty_button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if !ui.skipped.borrow().is_empty() {
                    ui.filter_changed();
                } else if !ui.layout.search.text().is_empty() {
                    ui.layout.search.set_text("");
                } else {
                    match ui.layout.view() {
                        "execute" => ui.layout.set_view("plan"),
                        "plan" | "review" | "trash" => ui.layout.set_view("all"),
                        _ => ui.capture(),
                    }
                }
            }
        ));
        l.editor.buffer().connect_changed(glib::clone!(
            #[weak]
            ui,
            move |buffer| {
                if !ui.loading.get() {
                    layout::style_title(buffer);
                    ui.layout.save_status.set_label("Editing…");
                    ui.dirty.set(true);
                    ui.save_after
                        .set(Some(Instant::now() + Duration::from_millis(450)));
                }
            }
        ));
    }

    fn open(self: &Rc<Self>, id: Option<&str>) {
        self.window.present();
        if !self.save() {
            return;
        }
        if let Some(id) = id {
            let Some(target) = self.request(json!({"op":"get", "id":id})) else {
                return;
            };
            self.loading.set(true);
            self.layout.scope.set_selected(0);
            self.layout.kind.set_selected(0);
            self.layout.search.set_text("");
            self.layout.set_view(if target["trashed"] == true {
                "trash"
            } else {
                "all"
            });
            self.loading.set(false);
            self.skipped.borrow_mut().clear();
            self.refresh(true);
            self.reload(Some(id));
            self.focus_editor();
        } else {
            self.refresh(true);
        }
    }

    fn quit(&self) {
        if !self.save() {
            self.window.present();
        } else if self.capture.has_draft() {
            self.capture.window.present();
            self.capture
                .notify("Save or discard your capture before quitting");
        } else if let Some(app) = self.window.application() {
            app.quit();
        }
    }

    fn capture(&self) {
        let Some(status) = self.request(json!({"op":"status"})) else {
            return;
        };
        self.capture.open(space_name(&status, &status["default"]));
    }

    fn toast(&self, message: &str) {
        let toast = adw::Toast::new(message);
        toast.set_use_markup(false);
        self.layout.toasts.add_toast(toast);
    }

    fn request(&self, request: Value) -> Option<Value> {
        match call(&self.core, request) {
            Ok(value) => Some(value),
            Err(err) => {
                self.toast(&err);
                None
            }
        }
    }

    fn sync(self: &Rc<Self>) {
        if self.save() && self.request(json!({"op":"sync"})).is_some() {
            self.toast("Sync requested");
            self.refresh(true);
        }
    }

    fn filter_changed(self: &Rc<Self>) {
        if self.loading.get() || !self.save() {
            return;
        }
        self.skipped.borrow_mut().clear();
        self.reload(None);
    }

    fn refresh(self: &Rc<Self>, force: bool) {
        let Some(new) = self.request(json!({"op":"status"})) else {
            return;
        };
        let old = self.status.replace(new);
        let status = self.status.borrow();
        if *status != old || force {
            self.loading.set(true);
            self.layout.update_spaces(&old, &status);
            self.loading.set(false);
        }
        self.layout
            .routines
            .refresh(self, force || status["generation"] != old["generation"]);
        let today = Local::now().date_naive();
        if (force || status["generation"] != old["generation"] || self.today.get() != today)
            && !self.dirty.get()
        {
            self.today.set(today);
            drop(status);
            let current = self.current.borrow()["id"].as_str().map(str::to_owned);
            self.reload(current.as_deref());
        }
    }

    fn reload(self: &Rc<Self>, desired: Option<&str>) {
        let l = &self.layout;
        let status = self.status.borrow();
        let view = l.view();
        let mut request = json!({"op":"list", "view":view});
        l.kind.set_visible(view == "all");
        if view == "all"
            && let Some(kind) = weekly::kind(l.kind.selected())
        {
            request["kind"] = kind.into();
        }
        if let Some(space) = l
            .scope
            .selected()
            .checked_sub(1)
            .and_then(|i| spaces(&status).get(i as usize))
        {
            request["space"] = space["id"].clone();
        }
        let query = l.search.text();
        if !query.trim().is_empty() {
            request["query"] = query.trim().into();
        }
        let request_space = request["space"].clone();
        let Some(mut result) = self.request(request) else {
            return;
        };
        let notes = result["notes"].take();
        let Value::Array(mut notes) = notes else {
            return;
        };
        // Autosaving an edit can remove the last match from a note. Keep the
        // editor on that note until the next navigation or filter change so
        // subsequent keystrokes cannot silently edit another result.
        if !query.trim().is_empty()
            && let Some(id) = desired
            && !notes.iter().any(|note| note["id"] == id)
            && let Ok(note) = call(&self.core, json!({"op":"get","id":id}))
            && match view {
                "inbox" => note["inbox"] == true && note["trashed"] != true,
                "all" => note["trashed"] != true,
                "trash" => note["trashed"] == true,
                _ => self.current.borrow()["version"] == note["version"],
            }
            && (request_space.is_null() || note["space"] == request_space)
        {
            notes.insert(0, note);
        }
        notes.retain(|note| !self.skipped.borrow().iter().any(|id| note["id"] == *id));
        let active = self.current.borrow();
        let id = desired.or_else(|| active["id"].as_str());
        let current_index = notes
            .iter()
            .position(|n| n["id"].as_str() == id)
            .unwrap_or(0);
        drop(active);
        let selected = notes.get(current_index).cloned().unwrap_or_default();
        if *self.notes.borrow() != notes || view != l.rendered_view.get() {
            l.render_rows(&self.core, &status, &notes);
            *self.notes.borrow_mut() = notes;
        }
        l.display(
            &status,
            &selected,
            current_index,
            self.notes.borrow().len(),
            !self.skipped.borrow().is_empty(),
        );
        self.loading.set(true);
        l.panel.display(self, &selected);
        self.loading.set(false);
        self.load(selected);
    }

    fn select(self: &Rc<Self>, index: i32) {
        if !self.save() {
            return;
        }
        let Some(note) = self.notes.borrow().get(index as usize).cloned() else {
            return;
        };
        if let Some(id) = note["id"].as_str() {
            self.reload(Some(id));
        }
        self.focus_editor();
    }

    fn focus_editor(&self) {
        if self.layout.split.is_collapsed() {
            self.layout.split.set_show_sidebar(false);
        }
        self.layout.editor.grab_focus();
    }

    fn load(&self, note: Value) {
        let old = self.current.replace(note.clone());
        if !note.is_null() && (old["id"] != note["id"] || old["body"] != note["body"]) {
            self.loading.set(true);
            let b = self.layout.editor.buffer();
            b.begin_irreversible_action();
            b.set_text(note["body"].as_str().unwrap_or_default());
            b.end_irreversible_action();
            layout::style_title(&b);
            b.place_cursor(&b.start_iter());
            self.layout
                .editor
                .scroll_to_iter(&mut b.start_iter(), 0.0, true, 0.0, 0.0);
            self.loading.set(false);
        }
    }

    fn save(&self) -> bool {
        self.save_after.set(None);
        if !self.dirty.get() {
            return true;
        }
        let current = self.current.borrow();
        let request = json!({"op":"edit","id":current["id"], "expected":current["version"],
            "body":text(&self.layout.editor)});
        drop(current);
        if let Some(note) = self.request(request) {
            self.dirty.set(false);
            self.layout.save_status.set_label("Saved");
            self.layout.recover.set_visible(false);
            *self.current.borrow_mut() = note;
            true
        } else {
            self.layout.save_status.set_label("Unsaved");
            self.layout.recover.set_visible(true);
            false
        }
    }

    fn resolve(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::new(
            Some("Unsaved edits"),
            Some(
                "Keep your draft as a separate memo in the default Inbox, or reload the stored version and discard your edits.",
            ),
        );
        dialog.add_response("cancel", "Keep editing");
        dialog.add_response("reload", "Discard edits");
        dialog.add_response("copy", "Save copy");
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("reload", adw::ResponseAppearance::Destructive);
        let ui = self;
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak]
                ui,
                move |_, choice| {
                    if choice == "cancel" || !ui.dirty.get() {
                        return;
                    }
                    if choice == "copy"
                        && ui
                            .request(json!({
                                "op":"capture","body":text(&ui.layout.editor)
                            }))
                            .is_none()
                    {
                        return;
                    }
                    ui.save_after.set(None);
                    ui.dirty.set(false);
                    ui.layout.recover.set_visible(false);
                    ui.current.take();
                    ui.refresh(true);
                }
            ),
        );
        dialog.present(Some(&self.window));
    }

    fn process(self: &Rc<Self>) {
        if !self.save() || self.current.borrow().is_null() || self.layout.view() == "trash" {
            return;
        }
        let note = self.current.borrow();
        let to_inbox = note["inbox"] != true;
        let request = json!({"op":"process","id":note["id"],"inbox":to_inbox});
        drop(note);
        if self.request(request).is_some() {
            self.toast(if to_inbox {
                "Returned to Inbox"
            } else {
                "Processed"
            });
            self.reload(None);
        }
    }
}
