//! Import file notes and open a materialized attachment with the desktop's
//! default application. The potentially slow core operations run off GTK.
use super::*;

/// Local image previews are bounded and decoded outside the GTK thread.
pub(super) struct ImagePreview {
    pub(super) widget: gtk::Picture,
    current: Rc<RefCell<Option<(String, String)>>>,
    size: (i32, i32),
}

impl ImagePreview {
    pub fn new() -> Self {
        Self::with_size(640, 240)
    }

    pub fn with_size(width: i32, height: i32) -> Self {
        let widget = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .visible(false)
            .build();
        widget.set_widget_name("file-image-preview");
        Self {
            widget,
            current: Rc::default(),
            size: (width, height),
        }
    }

    pub fn display(&self, core: &Arc<Core>, note: &Value) {
        let key = if note["kind"] == "file"
            && !pdf::is_pdf(note)
            && note["file-available"] == true
            && note["file-mime"]
                .as_str()
                .is_some_and(|mime| mime.starts_with("image/"))
        {
            note["id"]
                .as_str()
                .zip(note["blob"].as_str())
                .map(|(id, hash)| (id.to_owned(), hash.to_owned()))
        } else {
            None
        };
        if *self.current.borrow() == key {
            return;
        }
        self.current.replace(key.clone());
        self.widget.set_visible(false);
        self.widget.set_paintable(gtk::gdk::Paintable::NONE);
        let Some(key) = key else {
            return;
        };
        let core = core.clone();
        let picture = self.widget.clone();
        let current = self.current.clone();
        let (width, height) = self.size;
        glib::spawn_future_local(async move {
            let id = key.0.clone();
            let thumbnail = gio::spawn_blocking(move || {
                let reply =
                    call(&core, json!({"op":"open_file","id":id,"local-only":true})).ok()?;
                let path = reply["path"].as_str()?;
                let pixbuf =
                    gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, width, height, true).ok()?;
                pixbuf.save_to_bufferv("png", &[]).ok()
            })
            .await;
            if *current.borrow() == Some(key)
                && let Ok(Some(bytes)) = thumbnail
                && let Ok(texture) = gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes))
            {
                picture.set_paintable(Some(&texture));
                picture.set_visible(true);
            }
        });
    }
}

pub(super) fn summary(note: &Value) -> String {
    let name = note["file-name"].as_str().unwrap_or("Attachment");
    let size = note["file-size"]
        .as_u64()
        .map(glib::format_size)
        .map(|size| format!(" · {size}"))
        .unwrap_or_default();
    let availability = if note["file-available"] == true {
        "Available offline"
    } else {
        "Download on open"
    };
    format!("{name}{size} · {availability}")
}

pub(super) fn import(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let dialog = gtk::FileDialog::builder()
        .title("Import files")
        .accept_label("Import")
        .build();
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        let files = match dialog.open_multiple_future(Some(&ui.window)).await {
            Ok(files) => files,
            Err(err) => {
                if !err.matches(gtk::DialogError::Dismissed) {
                    ui.toast(&err.to_string());
                }
                return;
            }
        };
        let mut requests = Vec::new();
        for file in files.iter::<gio::File>().flatten() {
            let Some(path) = file.path() else {
                ui.toast("Choose a local file");
                continue;
            };
            let Some(source) = path.to_str() else {
                ui.toast("This file name cannot be represented as text");
                continue;
            };
            let (content_type, _) = gio::content_type_guess(Some(&path), None::<&[u8]>);
            let mut request = json!({"op":"import_file","path":source});
            if let Some(mime) = gio::content_type_get_mime_type(&content_type) {
                request["mime"] = json!(mime.to_string());
            }
            requests.push(request);
        }
        if requests.is_empty() {
            return;
        }
        ui.toast("Importing files…");
        let core = ui.core.clone();
        match tokio::task::spawn_blocking(move || {
            requests
                .into_iter()
                .map(|request| call(&core, request))
                .collect::<Vec<_>>()
        })
        .await
        {
            Ok(results) => {
                let imported = results.iter().filter(|r| r.is_ok()).count();
                if imported > 0 {
                    ui.refresh(true);
                    ui.toast(&format!(
                        "{imported} file{} imported",
                        if imported == 1 { "" } else { "s" }
                    ));
                }
                for error in results.into_iter().filter_map(Result::err) {
                    ui.toast(&error);
                }
            }
            Err(error) => ui.toast(&error.to_string()),
        }
    });
}

pub(super) fn open_current(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let note = ui.current.borrow();
    if note["kind"] == "file"
        && let Some(id) = note["id"].as_str()
    {
        open(ui, id.to_owned());
    }
}

pub(super) fn open(ui: &Rc<Workspace>, id: String) {
    prepare(ui, id, true);
}

pub(super) fn download_current(ui: &Rc<Workspace>) {
    if !ui.save() {
        return;
    }
    let note = ui.current.borrow();
    if note["kind"] == "file"
        && let Some(id) = note["id"].as_str()
    {
        prepare(ui, id.to_owned(), false);
    }
}

fn prepare(ui: &Rc<Workspace>, id: String, launch: bool) {
    let core = ui.core.clone();
    let ui = ui.clone();
    ui.toast("Preparing attachment…");
    glib::spawn_future_local(async move {
        let requested = id.clone();
        let task =
            tokio::task::spawn_blocking(move || call(&core, json!({"op":"open_file","id":id})));
        match task.await.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(reply) => {
                ui.refresh(true);
                if let Some(inbox) = ui.inbox.borrow().as_ref() {
                    inbox.file_available(&ui.core, &requested);
                }
                if !launch {
                    ui.toast("Attachment available offline");
                    return;
                }
                let Some(path) = reply["path"].as_str() else {
                    ui.toast("Missing attachment path");
                    return;
                };
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                if let Err(error) = launcher.launch_future(Some(&ui.window)).await {
                    ui.toast(&error.to_string());
                }
            }
            Err(error) => ui.toast(&error),
        }
    });
}
