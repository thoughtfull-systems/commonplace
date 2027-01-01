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
mod chat;
mod checkbox;
mod clipboard;
mod details;
mod editor_widget;
mod files;
mod forms;
mod inbox;
mod journal;
mod layout;
mod markdown;
mod pdf;
mod review;
mod spaces;
mod tables;
#[cfg(test)]
mod tests;
mod tray;
mod weekly;
mod work;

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
    pdf::finish_rendering();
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
    work: work::Area,
    capture: capture::Capture,
    inbox: RefCell<Option<Rc<inbox::Session>>>,
    workspace_views: Cell<[&'static str; 3]>,
    status: RefCell<Value>,
    notes: RefCell<Vec<Value>>,
    current: RefCell<Value>,
    conversation: RefCell<Option<Rc<chat::Panel>>>,
    save_after: Cell<Option<Instant>>,
    // True while replacing widgets' content programmatically.
    loading: Cell<bool>,
    dirty: Cell<bool>,
    ordinary_file_notes: Cell<bool>,
    history: RefCell<Vec<details::Location>>,
    today: Cell<chrono::NaiveDate>,
}

impl Workspace {
    fn new(app: &adw::Application, core: Arc<Core>) -> Rc<Self> {
        let (window, layout) = layout::build(app);
        let ui = Rc::new(Self {
            core,
            window,
            work: work::Area::new(&layout.editor),
            layout,
            capture: capture::Capture::new(app),
            inbox: RefCell::default(),
            workspace_views: Cell::new(["memos", "execute", "timeline"]),
            status: RefCell::default(),
            notes: RefCell::default(),
            current: RefCell::default(),
            conversation: RefCell::default(),
            save_after: Cell::default(),
            loading: Cell::default(),
            dirty: Cell::default(),
            ordinary_file_notes: Cell::new(true),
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
        ui.work.connect(ui);
        weekly::connect(ui);
        self.layout.file_notes_toggle.connect_toggled(glib::clone!(
            #[weak]
            ui,
            move |toggle| {
                if ui.loading.get() { return; }
                let note = ui.current.borrow();
                if pdf::is_pdf(&note) && note["trashed"] != true {
                    let request = json!({"op":"pdf_position","id":note["id"],"blob":note["blob"],"notes-visible":toggle.is_active()});
                    drop(note);
                    ui.request(request);
                } else if note["kind"] == "file" {
                    ui.ordinary_file_notes.set(toggle.is_active());
                }
            }
        ));
        action(
            w,
            "inbox-review",
            &["<Ctrl>i"],
            glib::clone!(
                #[weak]
                ui,
                move || inbox::start(&ui)
            ),
        );
        w.connect_close_request(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                if inbox::stop(&ui) && ui.save() {
                    ui.layout.pdf_viewer.save_position();
                    glib::Propagation::Proceed
                } else {
                    glib::Propagation::Stop
                }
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
                    if ui.show_library() {
                        ui.layout.search_open.set(true);
                        ui.layout.filters.set_visible(true);
                        ui.layout.search.grab_focus();
                    }
                }
            ),
        );
        action(
            w,
            "dictionary",
            &[],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    if ui.save()
                        && !ui.current.borrow().is_null()
                        && let Some(note) =
                            ui.request(ui.spelling_request("spelling_dictionary", None))
                    {
                        ui.open(note["id"].as_str());
                    }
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
            &[],
            glib::clone!(
                #[weak]
                ui,
                move || ui.process()
            ),
        );
        action(
            w,
            "chat",
            &["<Ctrl><Shift>j"],
            glib::clone!(
                #[weak]
                ui,
                move || chat::toggle(&ui)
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
        action(
            w,
            "apply-entry-dates",
            &[],
            glib::clone!(
                #[weak]
                ui,
                move || ui.filter_changed()
            ),
        );
        for date in [&l.entry_from, &l.entry_through] {
            date.connect_activate(glib::clone!(
                #[weak]
                ui,
                move |_| ui.filter_changed()
            ));
        }
        l.journal_picker.connect_selected_notify(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if !ui.loading.get() {
                    // Let the dropdown finish handling the selection before refreshing the list.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        ui,
                        move || {
                            if ui.layout.view() == "timeline" {
                                ui.filter_changed();
                            }
                        }
                    ));
                }
            }
        ));
        for (name, handler) in [
            ("choose-entry", journal::choose_entry as fn(&Rc<Workspace>)),
            ("timeline-chart", journal::timeline_chart),
        ] {
            action(
                w,
                name,
                &[],
                glib::clone!(
                    #[weak]
                    ui,
                    move || handler(&ui)
                ),
            );
        }
        l.scope.connect_selected_notify(glib::clone!(
            #[weak]
            ui,
            move |_| ui.filter_changed()
        ));
        for (index, tab) in l.workspaces.iter().enumerate() {
            tab.connect_clicked(glib::clone!(
                #[weak]
                ui,
                move |_| ui.show_view(ui.workspace_views.get()[index])
            ));
            action(
                w,
                ["show-memos", "show-tasks", "show-journals"][index],
                &[&format!("<Ctrl>{}", index + 1)],
                glib::clone!(
                    #[weak]
                    ui,
                    move || ui.show_view(ui.workspace_views.get()[index])
                ),
            );
        }
        for (index, tab) in l.modes.iter().enumerate() {
            tab.connect_toggled(glib::clone!(
                #[weak]
                ui,
                move |tab| if tab.is_active() && !ui.loading.get() {
                    ui.show_view(layout::VIEWS[index].0);
                }
            ));
            action(
                w,
                layout::VIEWS[index].0,
                &[],
                glib::clone!(
                    #[weak]
                    ui,
                    move || ui.show_view(layout::VIEWS[index].0)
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
                ui.layout.search_open.set(false);
                ui.layout.update_mode();
                ui.layout.list.grab_focus();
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
        l.empty_button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if !ui.layout.search.text().is_empty() {
                    ui.layout.search.set_text("");
                } else {
                    match ui.layout.view() {
                        "execute" => ui.layout.set_view("plan"),
                        "plan" | "review" => ui.layout.set_view("work"),
                        "trash" => ui.layout.set_view("memos"),
                        "timeline" => journal::choose_entry(&ui),
                        "recurrences" => {
                            let _ = gtk::prelude::WidgetExt::activate_action(
                                &ui.window,
                                "win.series",
                                None,
                            );
                        }
                        _ => forms::create(&ui),
                    }
                }
            }
        ));
        action(
            w,
            "open-link",
            &["<Ctrl>o"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    let editor = if ui.work.editing_task() {
                        &ui.work.editor
                    } else {
                        &ui.layout.editor
                    };
                    if !editor.is_focus() || !editor.follow_link_at_caret() {
                        let _ =
                            gtk::prelude::WidgetExt::activate_action(&ui.window, "win.find", None);
                    }
                }
            ),
        );
        l.editor.connect_open_link(glib::clone!(
            #[weak]
            ui,
            move |target| ui.follow_target(target)
        ));
        l.editor.connect_pick_link(glib::clone!(
            #[weak]
            ui,
            move |range| forms::pick_link(&ui, range)
        ));
        l.editor.connect_error(glib::clone!(
            #[weak]
            ui,
            move |message| ui.toast(&message)
        ));
        l.editor.connect_spelling_word(glib::clone!(
            #[weak]
            ui,
            move |action, word| {
                let op = match action {
                    editor_widget::SpellingAction::AddToSpace => "spelling_add",
                    editor_widget::SpellingAction::IgnoreInNote => "spelling_ignore",
                };
                if ui.request(ui.spelling_request(op, Some(word))).is_some() {
                    ui.refresh_spelling();
                }
            }
        ));
        l.editor.connect_edited(glib::clone!(
            #[weak]
            ui,
            move || {
                if !ui.loading.get() {
                    ui.layout.save_status.set_label("Editing…");
                    ui.dirty.set(true);
                    ui.save_after
                        .set(Some(Instant::now() + Duration::from_millis(450)));
                }
            }
        ));
    }

    fn follow_target(self: &Rc<Self>, target: commonplace_core::markdown::editing::LinkTarget) {
        use commonplace_core::markdown::editing::LinkTarget;
        match target {
            LinkTarget::Note(id) => self.visit(&id.to_string()),
            LinkTarget::NoteFragment(id, fragment) => self.visit(&format!("{id}#{fragment}")),
            LinkTarget::Web(url) => {
                if let Some(id) = url.strip_prefix("commonplace:note/") {
                    self.visit(id);
                } else if url.starts_with("http://") || url.starts_with("https://") {
                    gtk::UriLauncher::new(&url).launch(
                        Some(&self.window),
                        None::<&gio::Cancellable>,
                        |_| {},
                    );
                }
            }
        }
    }

    fn open(self: &Rc<Self>, id: Option<&str>) {
        self.window.present();
        if !self.save() {
            return;
        }
        if let Some(target_id) = id {
            let (id, fragment) = target_id.split_once('#').unwrap_or((target_id, ""));
            let highlight = fragment
                .strip_prefix("highlight-")
                .filter(|id| !id.is_empty());
            if !inbox::stop(self) {
                return;
            }
            let Some(target) = self.request(json!({"op":"get", "id":id})) else {
                return;
            };
            self.loading.set(true);
            self.layout.scope.set_selected(0);
            self.layout.search.set_text("");
            if target["kind"] == "entry" {
                self.layout.journal_picker.set_selected(0);
                self.layout.entry_from.set_text("");
                self.layout.entry_through.set_text("");
            }
            self.layout.set_view(if target["trashed"] == true {
                "trash"
            } else {
                match target["kind"].as_str() {
                    Some("task" | "project") => "work",
                    Some("journal") => "journals",
                    Some("entry") => "timeline",
                    Some("series") => "recurrences",
                    _ => "memos",
                }
            });
            self.loading.set(false);
            self.refresh(true);
            self.reload(Some(id));
            self.focus_editor();
            if let Some(highlight) = highlight {
                if !pdf::is_pdf(&target) || target["trashed"] == true {
                    self.toast("The source PDF is unavailable");
                } else {
                    self.layout.pdf_viewer.jump(highlight);
                    if self.current.borrow()["file-available"] != true {
                        files::download_current(self);
                    }
                }
            }
        } else {
            self.refresh(true);
        }
    }

    fn quit(self: &Rc<Self>) {
        if !inbox::stop(self) || !self.save() {
            self.window.present();
        } else if self.capture.has_draft() {
            self.capture.window.present();
            self.capture
                .notify("Save or discard your capture before quitting");
        } else if let Some(app) = self.window.application() {
            self.layout.pdf_viewer.save_position();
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

    fn show_library(self: &Rc<Self>) -> bool {
        if !self.save() {
            return false;
        }
        self.history.borrow_mut().clear();
        self.layout.pdf_viewer.save_position();
        self.current.take();
        self.layout.pages.set_visible_child_name("library");
        self.reload(None);
        true
    }

    fn show_view(self: &Rc<Self>, view: &str) {
        if !self.save() {
            self.loading.set(true);
            self.layout.set_view(self.layout.rendered_view.get());
            self.layout.update_mode();
            self.loading.set(false);
            return;
        }
        self.loading.set(true);
        if layout::workspace(view) != layout::workspace(self.layout.rendered_view.get()) {
            self.layout.search_open.set(false);
            self.layout.search.set_text("");
        }
        self.layout.set_view(view);
        self.loading.set(false);
        self.show_library();
    }

    fn filter_changed(self: &Rc<Self>) {
        if self.loading.get() || !self.save() {
            return;
        }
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
            && !self.work.dirty.get()
        {
            self.today.set(today);
            drop(status);
            let current = self.current.borrow()["id"].as_str().map(str::to_owned);
            self.reload(current.as_deref());
        }
    }

    fn reload(self: &Rc<Self>, desired: Option<&str>) {
        if !self.work.save(self) {
            return;
        }
        let l = &self.layout;
        let status = self.status.borrow();
        let view = l.view();
        if !matches!(view, "trash" | "review") {
            let mut workspace_views = self.workspace_views.get();
            workspace_views[layout::workspace(view)] = view;
            self.workspace_views.set(workspace_views);
        }
        l.update_mode();
        let mut request = match view {
            "memos" => {
                json!({"op":"list","kinds":["memo","file","highlight","article"],"inbox":false})
            }
            "journals" => json!({"op":"list","kind":"journal"}),
            "timeline" => json!({"op":"list","kind":"entry"}),
            "recurrences" => json!({"op":"list","kind":"series","inbox":false}),
            "work" => json!({"op":"list","kinds":["task","project"],"inbox":false}),
            _ => json!({"op":"list","view":view}),
        };
        if let Some(space) = l
            .scope
            .selected()
            .checked_sub(1)
            .and_then(|i| spaces(&status).get(i as usize))
        {
            request["space"] = space["id"].clone();
        }
        if view == "timeline" {
            journal::timeline_filters(self, &mut request);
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
        if view == "execute" {
            notes.sort_by_key(layout::do_group);
        }
        // Autosaving an edit can remove the last match from a note. Keep the
        // editor on that note until the next navigation or filter change so
        // subsequent keystrokes cannot silently edit another result.
        if let Some(id) = desired
            && !notes.iter().any(|note| note["id"] == id)
            && let Ok(note) = call(&self.core, json!({"op":"get","id":id}))
            && match view {
                "memos" | "work" | "journals" | "timeline" | "recurrences" => {
                    note["trashed"] != true
                        && (!query.trim().is_empty()
                            || note["inbox"] == true
                            || note["owner"].is_string())
                }
                "trash" => note["trashed"] == true,
                _ => self.current.borrow()["version"] == note["version"],
            }
            && (request_space.is_null() || note["space"] == request_space)
        {
            notes.insert(0, note);
        }
        let active = self.current.borrow();
        let id = desired.or_else(|| active["id"].as_str());
        let current_index = id.and_then(|id| notes.iter().position(|n| n["id"] == id));
        drop(active);
        let selected = current_index
            .map(|index| notes[index].clone())
            .unwrap_or_default();
        if *self.notes.borrow() != notes || view != l.rendered_view.get() {
            l.render_rows(self, &status, &notes);
            *self.notes.borrow_mut() = notes;
        }
        if self.current.borrow()["id"] != selected["id"]
            || self.current.borrow()["blob"] != selected["blob"]
            || self.current.borrow()["trashed"] != selected["trashed"]
        {
            l.pdf_viewer.save_position();
        }
        self.restore_notes_pane(&selected);
        l.display(&status, &selected, current_index, self.notes.borrow().len());
        journal::update_timeline_chart(self);
        if selected.is_null() && l.pages.visible_child_name().as_deref() == Some("note") {
            self.history.borrow_mut().clear();
            l.pages.set_visible_child_name("library");
        }
        self.loading.set(true);
        l.panel.display(self, &selected);
        self.loading.set(false);
        l.file_preview.display(&self.core, &selected);
        l.pdf_viewer.display(self, &selected);
        self.load(selected.clone());
        self.work.display(self, &selected);
    }

    fn restore_notes_pane(&self, selected: &Value) {
        let current = self.current.borrow();
        if current["id"] == selected["id"]
            && current["blob"] == selected["blob"]
            && current["trashed"] == selected["trashed"]
        {
            return;
        }
        drop(current);
        if selected["kind"] != "file" || selected["trashed"] == true {
            return;
        }
        let visible = if pdf::is_pdf(selected) {
            call(
                &self.core,
                json!({"op":"pdf_position","id":selected["id"],"blob":selected["blob"]}),
            )
            .ok()
            .and_then(|position| position["notes-visible"].as_bool())
            .unwrap_or(false)
        } else {
            self.ordinary_file_notes.get()
        };
        let was_loading = self.loading.replace(true);
        self.layout.file_notes_toggle.set_active(visible);
        self.loading.set(was_loading);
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

    fn chat_note_id(&self) -> Option<String> {
        if self.layout.pages.visible_child_name().as_deref() != Some("note") {
            return None;
        }
        self.current.borrow()["id"].as_str().map(str::to_owned)
    }

    fn focus_editor(&self) {
        if !self.current.borrow().is_null() {
            self.layout.pages.set_visible_child_name("note");
            if self.layout.note_pane.is_visible() {
                self.layout.editor.grab_focus();
            } else {
                self.layout.file_notes_toggle.grab_focus();
            }
        }
    }

    fn load(self: &Rc<Self>, note: Value) {
        let old = self.current.replace(note.clone());
        let work = matches!(note["kind"].as_str(), Some("task" | "project"));
        let was_work = self.layout.editor.has_css_class("cp-work-editor");
        if work != was_work {
            if work {
                self.layout.editor.add_css_class("cp-work-editor");
            } else {
                self.layout.editor.remove_css_class("cp-work-editor");
            }
        }
        if !note.is_null() && (old["id"] != note["id"] || old["body"] != note["body"]) {
            self.loading.set(true);
            let body = note["body"].as_str().unwrap_or_default();
            let mut editor = editor_widget::draft(body);
            if old["id"] == note["id"] {
                let selection = self.layout.editor.selection();
                editor.select(selection.anchor, selection.head);
            }
            self.layout.editor.set_editor(Some(editor));
            self.loading.set(false);
        } else if work != was_work && !note.is_null() {
            self.layout.editor.restyle_title();
        }
        if note.is_null() && !old.is_null() {
            self.layout.editor.set_editor(None);
        } else if !note.is_null() {
            self.refresh_spelling();
            self.refresh_editor_resources(true);
        }
    }

    fn spelling_request(&self, op: &str, word: Option<String>) -> Value {
        let note = self.current.borrow();
        let mut request = json!({"op":op,"id":note["id"],"space":note["space"]});
        if let Some(word) = word {
            request["word"] = word.into();
        }
        request
    }

    fn refresh_spelling(&self) {
        if self.current.borrow()["trashed"] == true {
            return;
        }
        self.configure_spelling(&self.layout.editor, &self.current.borrow());
    }

    fn configure_spelling(&self, editor: &editor_widget::EditorWidget, note: &Value) {
        let req = json!({"op":"spelling","id":note["id"],"space":note["space"]});
        if let Some(response) = self.request(req.clone()) {
            let words = response["words"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            editor.set_context(
                self.core.clone(),
                req["id"].as_str().unwrap_or_default().to_owned(),
                response["space"].as_str().unwrap_or_default().to_owned(),
                words,
                response["dictionary"] == true,
            );
        }
    }

    fn refresh_editor_resources(&self, reload: bool) {
        self.load_titles(&self.layout.editor, reload);
    }
    fn load_titles(&self, editor: &editor_widget::EditorWidget, reload: bool) {
        let body = editor.source();
        let names = if body.contains("[[") || body.contains("commonplace:note/") {
            commonplace_core::markdown::editor::titles(&body, |id| {
                call(&self.core, json!({"op":"get","id":id})).ok()
            })
        } else {
            Default::default()
        };
        editor.set_titles(names.clone());
        markdown::load_media(self, editor, &names, reload);
    }

    fn save(&self) -> bool {
        self.save_after.set(None);
        if !self.work.save(self) {
            return false;
        }
        if !self.dirty.get() {
            return true;
        }
        let current = self.current.borrow();
        let request = json!({"op":"edit","id":current["id"], "expected":current["version"],
            "body":self.layout.editor.source()});
        drop(current);
        if let Some(note) = self.request(request) {
            self.dirty.set(false);
            self.layout.save_status.set_label("Saved");
            self.layout.recover.set_visible(false);
            *self.current.borrow_mut() = note;
            self.refresh_editor_resources(false);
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
                    if choice == "cancel" || !ui.dirty.get() && !ui.work.dirty.get() {
                        return;
                    }
                    if choice == "copy"
                        && ui
                            .request(json!({
                                "op":"capture","body":if ui.work.dirty.get(){ui.work.editor.source()}else{ui.layout.editor.source()}
                            }))
                            .is_none()
                    {
                        return;
                    }
                    ui.save_after.set(None);
                    if ui.work.dirty.get() {
                        ui.work.discard_task();
                        if !ui.save() {return;}
                    }else {ui.dirty.set(false);}
                    ui.layout.recover.set_visible(false);
                    let id = ui.current.borrow()["id"].as_str().map(str::to_owned);
                    ui.current.take();
                    ui.refresh(true);
                    if let Some(id) = id {
                        ui.reload(Some(&id));
                        ui.focus_editor();
                    }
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
