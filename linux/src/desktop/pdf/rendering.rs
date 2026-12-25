//! Owns the Poppler document and renders pages off the GTK thread.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

use async_channel::{Receiver, Sender, WeakReceiver, WeakSender};
use gtk::{cairo, gio, prelude::*};
use poppler::Document;

// Four bytes per pixel, capped at about 16 MiB per page.
const MAX_PIXELS: f64 = 4_194_304.0;
const SIZE_BATCH: usize = 24;
static WORKERS: Mutex<Option<Vec<Worker>>> = Mutex::new(Some(Vec::new()));

struct Worker {
    events: WeakReceiver<Event>,
    requests: WeakSender<Request>,
    thread: JoinHandle<()>,
}

fn start_worker(
    requests: &Sender<Request>,
    events: &Receiver<Event>,
    run: impl FnOnce() + Send + 'static,
) -> Result<(), String> {
    let mut workers = WORKERS.lock().expect("PDF worker registry is unpoisoned");
    let workers = workers
        .as_mut()
        .ok_or("The PDF renderer is shutting down")?;
    workers.retain(|worker| !worker.thread.is_finished());
    let thread = thread::Builder::new()
        .name("commonplace-pdf".into())
        .spawn(run)
        .map_err(|error| error.to_string())?;
    workers.push(Worker {
        events: events.downgrade(),
        requests: requests.downgrade(),
        thread,
    });
    Ok(())
}

/// Shut down workers before process exit tears down Poppler's shared state.
pub(super) fn finish() {
    let workers = WORKERS
        .lock()
        .expect("PDF worker registry is unpoisoned")
        .take()
        .unwrap_or_default();
    for worker in &workers {
        if let Some(requests) = worker.requests.upgrade() {
            requests.close();
        }
        if let Some(events) = worker.events.upgrade() {
            events.close();
        }
    }
    for worker in workers {
        let _ = worker.thread.join();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct PageSize {
    pub width: f64,
    pub height: f64,
}

impl PageSize {
    pub fn covering(self, other: Self) -> Self {
        Self {
            width: self.width.max(other.width),
            height: self.height.max(other.height),
        }
    }

    fn read(page: &poppler::Page) -> Result<Self, String> {
        let (width, height) = page.size();
        if width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0 {
            Ok(Self { width, height })
        } else {
            Err("The PDF has an invalid page size".into())
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Request {
    pub index: usize,
    pub pixels: (i32, i32),
}

impl Request {
    #[allow(clippy::cast_possible_truncation)] // The raster dimensions are rounded and capped.
    pub fn for_canvas(index: usize, width: i32, height: i32, factor: i32) -> Self {
        let width = f64::from(width) * f64::from(factor);
        let height = f64::from(height) * f64::from(factor);
        let scale = (MAX_PIXELS / (width * height))
            .sqrt()
            .min(4096.0 / width.max(height))
            .min(1.0);
        let pixels = (
            (width * scale).floor().max(1.0) as i32,
            (height * scale).floor().max(1.0) as i32,
        );
        Self { index, pixels }
    }
}

pub(super) struct Raster {
    pub size: PageSize,
    pub pixels: cairo::ImageSurfaceDataOwned,
}

pub(super) enum Event {
    Sizes(Vec<(usize, PageSize)>),
    SizesReady,
    Rendered(Request, Result<Raster, String>),
}

pub(super) struct Opened {
    pub count: usize,
    pub first: PageSize,
    pub events: Receiver<Event>,
    pub path: PathBuf,
    pub requests: Sender<Request>,
    pub start: Option<(usize, PageSize)>,
}

pub(super) fn open_document(path: &Path) -> Result<Document, String> {
    Document::from_file(&gio::File::for_path(path).uri(), None)
        .map_err(|error| error.message().to_owned())
}

pub(super) async fn open(path: PathBuf, saved_page: Option<usize>) -> Result<Opened, String> {
    let (requests, work) = async_channel::bounded(1);
    let (updates, events) = async_channel::bounded(2);
    let (ready, opened) = tokio::sync::oneshot::channel();
    let worker_path = path.clone();
    start_worker(&requests, &events, move || {
        let result = open_document(&worker_path).and_then(|document| {
            let count = usize::try_from(document.n_pages()).unwrap_or(0);
            if count == 0 {
                return Err("The PDF has no pages".into());
            }
            let page = document.page(0).ok_or("Couldn't open the first page")?;
            let first = PageSize::read(&page)?;
            let saved_page = saved_page.filter(|index| (1..count).contains(index));
            let start = saved_page.and_then(|index| {
                let page = document.page(i32::try_from(index).ok()?)?;
                Some((index, PageSize::read(&page).ok()?))
            });
            Ok((document, count, first, start))
        });
        match result {
            Ok((document, count, first, start)) => {
                if ready.send(Ok((count, first, start))).is_ok() {
                    run(&document, count, first, &work, &updates);
                }
            }
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        }
    })?;
    let (count, first, start) = opened.await.map_err(|error| error.to_string())??;
    Ok(Opened {
        count,
        first,
        events,
        path,
        requests,
        start,
    })
}

fn run(
    document: &Document,
    count: usize,
    first: PageSize,
    work: &Receiver<Request>,
    updates: &Sender<Event>,
) {
    let mut next = 1;
    let mut sizes_ready = false;
    while !work.is_closed() {
        if next == count && !sizes_ready {
            if updates.send_blocking(Event::SizesReady).is_err() {
                break;
            }
            sizes_ready = true;
        }
        let request = if next < count {
            work.try_recv().ok()
        } else {
            work.recv_blocking().ok()
        };
        if let Some(request) = request {
            if updates
                .send_blocking(Event::Rendered(request, render(document, request)))
                .is_err()
            {
                break;
            }
        } else if next < count {
            let end = (next + SIZE_BATCH).min(count);
            let sizes: Vec<_> = (next..end)
                .filter_map(|index| {
                    let page = document.page(i32::try_from(index).ok()?)?;
                    let size = PageSize::read(&page).ok()?;
                    (size != first).then_some((index, size))
                })
                .collect();
            next = end;
            if !sizes.is_empty() && updates.send_blocking(Event::Sizes(sizes)).is_err() {
                break;
            }
        } else {
            break;
        }
    }
}

pub(super) fn render(document: &Document, request: Request) -> Result<Raster, String> {
    let page = i32::try_from(request.index)
        .ok()
        .and_then(|index| document.page(index))
        .ok_or("Couldn't open this page")?;
    let size = PageSize::read(&page)?;
    let (width, height) = request.pixels;
    let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, width, height)
        .map_err(|error| error.to_string())?;
    {
        let cr = cairo::Context::new(&surface).map_err(|error| error.to_string())?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().map_err(|error| error.to_string())?;
        cr.scale(
            f64::from(width) / size.width,
            f64::from(height) / size.height,
        );
        page.render(&cr);
        cr.status().map_err(|error| error.to_string())?;
    }
    let pixels = surface.take_data().map_err(|error| error.to_string())?;
    Ok(Raster { size, pixels })
}
