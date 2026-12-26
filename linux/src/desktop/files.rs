//! Import file notes and open a materialized attachment with the desktop's
//! default application. The potentially slow core operations run off GTK.
use super::*;
use gtk::gdk_pixbuf::Pixbuf;

/// Pixels can travel from a worker thread to a GTK texture without encoding and
/// decoding another image. The worker owns all file and network access.
pub(super) struct Thumbnail {
    pixels: glib::Bytes,
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
}

impl Thumbnail {
    pub(super) fn texture(&self) -> gtk::gdk::MemoryTexture {
        let format = if self.alpha {
            gtk::gdk::MemoryFormat::R8g8b8a8
        } else {
            gtk::gdk::MemoryFormat::R8g8b8
        };
        gtk::gdk::MemoryTexture::new(self.width, self.height, format, &self.pixels, self.stride)
    }
}

pub(super) fn thumbnail(
    core: &Core,
    id: &str,
    local: bool,
    (width, height): (i32, i32),
) -> Option<Thumbnail> {
    let reply = call(core, json!({"op":"open_file","id":id,"local-only":local})).ok()?;
    let path = reply["path"].as_str()?;
    let image = if reply["file-mime"] == "image/webp" {
        // GdkPixbuf does not include WebP on all desktop installations.
        let mut decoder =
            image_webp::WebPDecoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?))
                .ok()?;
        decoder.set_memory_limit(64 * 1024 * 1024);
        let bytes = decoder
            .output_buffer_size()
            .filter(|n| *n <= 64 * 1024 * 1024)?;
        let mut pixels = vec![0; bytes];
        decoder.read_image(&mut pixels).ok()?;
        let (w, h) = decoder.dimensions();
        let (w, h) = (i32::try_from(w).ok()?, i32::try_from(h).ok()?);
        let alpha = decoder.has_alpha();
        let decoded = Pixbuf::from_bytes(
            &glib::Bytes::from_owned(pixels),
            gtk::gdk_pixbuf::Colorspace::Rgb,
            alpha,
            8,
            w,
            h,
            w * if alpha { 4 } else { 3 },
        );
        let scale = (f64::from(width) / f64::from(w)).min(f64::from(height) / f64::from(h));
        if scale < 1. {
            decoded.scale_simple(
                (f64::from(w) * scale).round().max(1.) as i32,
                (f64::from(h) * scale).round().max(1.) as i32,
                gtk::gdk_pixbuf::InterpType::Bilinear,
            )?
        } else {
            decoded
        }
    } else {
        let (format, w, h) = Pixbuf::file_info(path)?;
        if !local && !matches!(format.name().as_deref(), Some("png" | "jpeg" | "gif")) {
            return None;
        }
        Pixbuf::from_file_at_scale(path, width.min(w), height.min(h), true).ok()?
    };
    Some(Thumbnail {
        pixels: image.read_pixel_bytes(),
        width: image.width(),
        height: image.height(),
        stride: image.rowstride() as usize,
        alpha: image.has_alpha(),
    })
}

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
        let size = self.size;
        glib::spawn_future_local(async move {
            let id = key.0.clone();
            let image = gio::spawn_blocking(move || thumbnail(&core, &id, true, size)).await;
            if *current.borrow() == Some(key)
                && let Ok(Some(thumb)) = image
            {
                picture.set_paintable(Some(&thumb.texture()));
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
