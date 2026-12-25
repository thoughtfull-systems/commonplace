//! Native continuous PDF reader. Poppler renders pages on demand and extracts
//! text for selections. Commonplace's core stores highlights and reading state.

use super::*;
use gtk::{cairo, gdk};
use poppler::{Document, Page, SelectionStyle};
use std::cell::OnceCell;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;

mod rendering;
mod selection;

const PAGE_MARGIN: i32 = 20;
const CACHE_BYTES: usize = 64 * 1024 * 1024;
const FRACTION: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Rect([u32; 4]);

impl Rect {
    fn from_fractions(edges: [f64; 4]) -> Option<Self> {
        if !edges.iter().all(|edge| edge.is_finite()) {
            return None;
        }
        let edges = edges.map(|edge| (edge.clamp(0.0, 1.0) * FRACTION).round() as u32);
        (edges[0] < edges[2] && edges[1] < edges[3]).then_some(Self(edges))
    }

    fn fractions(self) -> [f64; 4] {
        self.0.map(|edge| f64::from(edge) / FRACTION)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Selection {
    page: u32,
    quote: String,
    rectangles: Vec<Rect>,
}

struct Highlight {
    note: String,
    selection: Selection,
}

impl Highlight {
    fn parse(note: &Value) -> Option<Self> {
        let rectangles = note["pdf-rectangles"]
            .as_array()?
            .iter()
            .filter_map(|rectangle| {
                let values = rectangle.as_array()?;
                if values.len() != 4 {
                    return None;
                }
                Rect::from_fractions([
                    values[0].as_f64()? / FRACTION,
                    values[1].as_f64()? / FRACTION,
                    values[2].as_f64()? / FRACTION,
                    values[3].as_f64()? / FRACTION,
                ])
            })
            .collect();
        Some(Self {
            note: note["id"].as_str()?.to_owned(),
            selection: Selection {
                page: u32::try_from(note["pdf-page"].as_u64()?).ok()?,
                quote: note["pdf-quote"].as_str()?.to_owned(),
                rectangles,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReadingPosition {
    page: u32,
    top: u32,
}

impl ReadingPosition {
    fn new(page: u32, top: f64) -> Option<Self> {
        (page > 0 && top.is_finite()).then(|| Self {
            page,
            top: (top.clamp(0.0, 1.0) * FRACTION).round() as u32,
        })
    }

    fn page(self) -> u32 {
        self.page
    }
    fn top(self) -> f64 {
        f64::from(self.top) / FRACTION
    }
}

pub(super) fn is_pdf(note: &Value) -> bool {
    note["kind"] == "file"
        && (note["file-mime"].as_str().is_some_and(|mime| {
            mime.eq_ignore_ascii_case("application/pdf")
                || mime.eq_ignore_ascii_case("application/x-pdf")
        }) || note["file-name"]
            .as_str()
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".pdf")))
}

pub(super) fn open_source(ui: &Rc<Workspace>) {
    let note = ui.current.borrow();
    let target = note["pdf-source"]
        .as_str()
        .zip(note["id"].as_str())
        .map(|(source, id)| format!("{source}#highlight-{id}"));
    drop(note);
    if let Some(target) = target {
        ui.visit(&target);
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Source {
    id: String,
    blob: String,
}

pub(super) fn finish_rendering() {
    rendering::finish();
}

pub(super) struct Viewer {
    pub widget: gtk::Box,
    inner: Rc<ViewerState>,
}

struct ViewerState {
    container: gtk::Box,
    status: gtk::Label,
    source: RefCell<Option<Source>>,
    available: Cell<bool>,
    epoch: Cell<u64>,
    reader: RefCell<Option<Rc<Reader>>>,
    pending_highlight: RefCell<Option<String>>,
}

impl Viewer {
    pub fn new() -> Self {
        let widget = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .vexpand(true)
            .visible(false)
            .build();
        let status = gtk::Label::builder().wrap(true).vexpand(true).build();
        widget.append(&status);
        let inner = Rc::new(ViewerState {
            container: widget.clone(),
            status,
            source: RefCell::new(None),
            available: Cell::new(false),
            epoch: Cell::new(0),
            reader: RefCell::new(None),
            pending_highlight: RefCell::new(None),
        });
        Self { widget, inner }
    }

    pub fn display(&self, ui: &Rc<Workspace>, note: &Value) {
        let source = if is_pdf(note) && note["trashed"] != true {
            note["id"]
                .as_str()
                .zip(note["blob"].as_str())
                .map(|(id, blob)| Source {
                    id: id.to_owned(),
                    blob: blob.to_owned(),
                })
        } else {
            None
        };
        let available = source.is_some() && note["file-available"] == true;
        let same_source = *self.inner.source.borrow() == source;
        if !same_source || self.inner.available.get() != available {
            self.save_position();
            if let Some(reader) = self.inner.reader.take() {
                self.widget.remove(&reader.widget);
            }
            if !same_source {
                self.inner.pending_highlight.take();
            }
            self.inner.source.replace(source.clone());
            self.inner.available.set(available);
            self.inner.epoch.set(self.inner.epoch.get().wrapping_add(1));
            self.widget.set_visible(available);
            if let Some(source) = source.filter(|_| available) {
                self.inner.load(ui, source);
            }
        } else if available {
            if let Some(reader) = self.inner.reader.borrow().as_ref() {
                reader.refresh_highlights();
            }
        }
    }

    pub fn jump(&self, highlight: &str) {
        if let Some(reader) = self.inner.reader.borrow().as_ref() {
            reader.focus();
            reader.jump_to_highlight(highlight.to_owned());
        } else {
            self.inner
                .pending_highlight
                .replace(Some(highlight.to_owned()));
        }
    }

    pub fn save_position(&self) {
        let reader = self.inner.reader.borrow();
        if let Some(reader) = reader.as_ref()
            && let Some(position) = reader.reading_position()
            && let Err(error) = call(
                &reader.core,
                json!({"op":"pdf_position",
                "id":reader.source.id,"blob":reader.source.blob,"page":position.page,"top":position.top}),
            )
        {
            reader.toast(&format!("Couldn't save the PDF reading position: {error}"));
        }
    }
}

impl ViewerState {
    fn load(self: &Rc<Self>, ui: &Rc<Workspace>, source: Source) {
        self.status.set_text("Opening PDF…");
        self.status.set_visible(true);
        let epoch = self.epoch.get();
        let core = ui.core.clone();
        let workspace = Rc::downgrade(ui);
        let viewer = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let source_request = source.clone();
            let loading = core.clone();
            let result = gio::spawn_blocking(move || {
                let opened = call(
                    &loading,
                    json!({"op":"open_file","id":source_request.id,"local-only":true}),
                )?;
                let position = call(
                    &loading,
                    json!({"op":"pdf_position","id":source_request.id,"blob":source_request.blob}),
                )?;
                let path = opened["path"].as_str().ok_or("No local PDF path")?;
                let position = position["page"]
                    .as_u64()
                    .zip(position["top"].as_u64())
                    .and_then(|(page, top)| {
                        ReadingPosition::new(u32::try_from(page).ok()?, top as f64 / FRACTION)
                    });
                Ok::<_, String>((PathBuf::from(path), position))
            })
            .await
            .unwrap_or_else(|_| Err("PDF opening worker failed".into()));
            let opened = match result {
                Ok((path, position)) => {
                    let start = position.map(|position| (position.page - 1) as usize);
                    rendering::open(path, start)
                        .await
                        .map(|opened| (opened, position))
                }
                Err(error) => Err(error),
            };
            let Some(viewer) = viewer
                .upgrade()
                .filter(|viewer| viewer.epoch.get() == epoch)
            else {
                return;
            };
            let Some(ui) = workspace.upgrade() else {
                return;
            };
            match opened {
                Ok((opened, position)) => {
                    let highlight = viewer.pending_highlight.take();
                    let focus = highlight.is_some() || !ui.layout.file_notes_toggle.is_active();
                    let reader = Reader::new(
                        core,
                        workspace,
                        source,
                        opened,
                        highlight,
                        position,
                        ui.layout.toasts.clone(),
                    );
                    viewer.container.append(&reader.widget);
                    viewer.status.set_visible(false);
                    if focus {
                        reader.focus();
                    }
                    viewer.reader.replace(Some(reader));
                }
                Err(error) => viewer
                    .status
                    .set_text(&format!("Couldn't open the PDF: {error}")),
            }
        });
    }
}

struct Reader {
    widget: adw::ToolbarView,
    source: Source,
    core: Arc<Core>,
    ui: std::rc::Weak<Workspace>,
    path: PathBuf,
    selection_document: OnceCell<Option<Document>>,
    selection_page: RefCell<Option<Page>>,
    selection_drag: Cell<Option<SelectionDrag>>,
    paragraphs: RefCell<Option<(usize, ParagraphLayout)>>,
    pages: RefCell<Vec<ReaderPage>>,
    largest_page: Cell<rendering::PageSize>,
    sizes_ready: Cell<bool>,
    page_list: gtk::Fixed,
    views: RefCell<BTreeMap<usize, PageView>>,
    cache: RefCell<VecDeque<(usize, PageImage)>>,
    provisional_jump: Cell<Option<(ScrollTarget, f64)>>,
    requests: async_channel::Sender<rendering::Request>,
    rendering: Cell<Option<rendering::Request>>,
    render_target: Cell<Option<usize>>,
    viewport_queued: Cell<bool>,
    last_scroll: Cell<f64>,
    scrolling_down: Cell<bool>,
    document_width: Cell<f64>,
    document_height: Cell<f64>,
    current_page: Cell<i32>,
    pending_scroll: Cell<Option<ScrollTarget>>,
    pending_highlight: RefCell<Option<String>>,
    selection: RefCell<Option<Selection>>,
    highlights: RefCell<Vec<Highlight>>,
    refreshing: Cell<u64>,
    saving: Cell<bool>,
    manual_zoom: Cell<Option<f64>>,
    scale: Cell<f64>,
    scroll: gtk::ScrolledWindow,
    page_number: gtk::Entry,
    highlight: gtk::Button,
    open_highlight: gtk::Button,
    selected_highlight: RefCell<Option<String>>,
    toasts: adw::ToastOverlay,
}

#[derive(Clone, Copy)]
struct ReaderPage {
    size: rendering::PageSize,
    top: f64,
    width: i32,
    height: i32,
    failed: Option<(i32, i32)>,
}

struct PageView {
    canvas: gtk::DrawingArea,
    image: Option<PageImage>,
}

#[derive(Clone)]
struct PageImage {
    pixels: Option<(i32, i32)>,
    surface: cairo::ImageSurface,
    bytes: usize,
}

#[derive(Clone, Copy)]
enum SelectionUnit {
    Glyph,
    Paragraph,
    Word,
}

#[derive(Clone, Copy)]
struct SelectionDrag {
    index: usize,
    unit: SelectionUnit,
    from: (f64, f64),
    to: (f64, f64),
}

enum ParagraphLayout {
    Loading,
    Ready(Option<selection::Paragraphs>),
}

#[derive(Clone, Copy)]
struct ScrollTarget {
    page: usize,
    top: f64,
    kind: ScrollKind,
}

#[derive(Clone, Copy)]
enum ScrollKind {
    Highlight { left: f64 },
    Restore,
    Viewport,
}

impl Reader {
    fn new(
        core: Arc<Core>,
        ui: std::rc::Weak<Workspace>,
        source: Source,
        opened: rendering::Opened,
        highlight_target: Option<String>,
        position: Option<ReadingPosition>,
        toasts: adw::ToastOverlay,
    ) -> Rc<Self> {
        let rendering::Opened {
            count,
            first,
            events,
            path,
            requests,
            start,
        } = opened;
        let restore = position.and_then(|position| {
            let page = usize::try_from(position.page() - 1).ok()?;
            (page < count).then_some(ScrollTarget {
                page,
                top: position.top(),
                kind: ScrollKind::Restore,
            })
        });

        let digits = count.to_string().len().try_into().unwrap_or(4);
        let page_number = gtk::Entry::builder()
            .input_purpose(gtk::InputPurpose::Digits)
            .tooltip_text("Page number")
            .width_chars(digits)
            .max_width_chars(digits + 1)
            .xalign(1.0)
            .build();
        page_number.update_property(&[gtk::accessible::Property::Label("PDF page")]);
        let navigation = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        navigation.append(&page_number);
        navigation.append(&gtk::Label::new(Some(&format!("of {count}"))));
        let fit = icon("zoom-fit-best-symbolic", "Fit page width");
        let zoom_in = icon("zoom-in-symbolic", "Zoom in");
        let zoom_out = icon("zoom-out-symbolic", "Zoom out");
        let highlight = gtk::Button::with_label("Highlight");
        highlight.set_tooltip_text(Some("Highlight selected text (Ctrl+H)"));
        highlight.set_sensitive(false);

        let open_highlight = icon("document-open-symbolic", "Open highlight note");
        open_highlight.set_sensitive(false);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        actions.append(&highlight);
        actions.append(&open_highlight);
        let zoom = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        zoom.append(&zoom_out);
        zoom.append(&fit);
        zoom.append(&zoom_in);
        let toolbar = gtk::CenterBox::builder()
            .start_widget(&navigation)
            .center_widget(&zoom)
            .end_widget(&actions)
            .css_classes(["toolbar"])
            .build();

        let page_list = gtk::Fixed::builder()
            .focusable(true)
            .css_classes(["pdf-document"])
            .build();
        let mut pages = vec![
            ReaderPage {
                size: first,
                top: 0.0,
                width: 1,
                height: 1,
                failed: None
            };
            count
        ];
        if let Some((index, size)) = start {
            pages[index].size = size;
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&page_list)
            .css_classes(["pdf-document"])
            .vexpand(true)
            .build();
        if let Some(viewport) = scroll.child().and_downcast::<gtk::Viewport>() {
            viewport.set_scroll_to_focus(false);
        }
        let widget = adw::ToolbarView::new();
        widget.set_vexpand(true);
        widget.set_hexpand(true);
        widget.add_top_bar(&toolbar);
        widget.set_content(Some(&scroll));

        let reader = Rc::new(Self {
            widget,
            source,
            core,
            ui,
            path,
            selection_document: OnceCell::new(),
            selection_page: RefCell::new(None),
            selection_drag: Cell::new(None),
            paragraphs: RefCell::new(None),
            pages: RefCell::new(pages),
            largest_page: Cell::new(start.map_or(first, |(_, size)| first.covering(size))),
            sizes_ready: Cell::new(false),
            page_list,
            views: RefCell::default(),
            cache: RefCell::default(),
            provisional_jump: Cell::new(None),
            requests,
            rendering: Cell::new(None),
            render_target: Cell::new(None),
            viewport_queued: Cell::new(false),
            last_scroll: Cell::new(0.0),
            scrolling_down: Cell::new(true),
            document_width: Cell::new(0.0),
            document_height: Cell::new(0.0),
            current_page: Cell::new(0),
            pending_scroll: Cell::new(restore),
            pending_highlight: RefCell::new(highlight_target),
            selection: RefCell::new(None),
            highlights: RefCell::new(Vec::new()),
            refreshing: Cell::new(0),
            saving: Cell::new(false),
            manual_zoom: Cell::new(None),
            scale: Cell::new(0.0),
            scroll,
            page_number,
            highlight,
            open_highlight,
            selected_highlight: RefCell::new(None),
            toasts,
        });
        reader.resize_pages();
        reader.connect_controls(&fit, &zoom_in, &zoom_out);
        reader.connect_viewport();
        reader.connect_renderer(events);
        reader.refresh_highlights();
        reader
    }

    fn focus(&self) {
        self.page_list.grab_focus();
    }

    fn connect_controls(
        self: &Rc<Self>,
        fit: &gtk::Button,
        zoom_in: &gtk::Button,
        zoom_out: &gtk::Button,
    ) {
        let reader = self;
        self.page_number.connect_activate(glib::clone!(
            #[weak]
            reader,
            move |entry| {
                if let Ok(number) = entry.text().trim().parse::<i32>() {
                    reader.go_to_page(number);
                }
                entry.set_text(&reader.page_number().to_string());
            }
        ));
        fit.connect_clicked(glib::clone!(
            #[weak]
            reader,
            move |_| {
                reader.manual_zoom.set(None);
                reader.resize_pages();
            }
        ));
        for (button, factor) in [(zoom_in, 1.25), (zoom_out, 0.8)] {
            button.connect_clicked(glib::clone!(
                #[weak]
                reader,
                move |_| {
                    reader
                        .manual_zoom
                        .set(Some((reader.scale.get() * factor).clamp(0.2, 4.0)));
                    reader.resize_pages();
                }
            ));
        }
        self.highlight.connect_clicked(glib::clone!(
            #[weak]
            reader,
            move |_| {
                reader.save_highlight();
            }
        ));

        self.open_highlight.connect_clicked(glib::clone!(
            #[weak]
            reader,
            move |_| {
                let selected = reader.selected_highlight.borrow().clone();
                if let (Some(ui), Some(id)) = (reader.ui.upgrade(), selected) {
                    ui.visit(&id);
                }
            }
        ));

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            reader,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                if !modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                    return glib::Propagation::Proceed;
                }
                match key {
                    gdk::Key::c => {
                        if let Some(selection) = reader.selection.borrow().as_ref() {
                            reader.widget.clipboard().set_text(&selection.quote);
                        }
                    }
                    gdk::Key::h => reader.save_highlight(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        self.page_list.add_controller(keys);
    }

    fn connect_viewport(self: &Rc<Self>) {
        let reader = self;
        self.scroll.hadjustment().connect_changed(glib::clone!(
            #[weak]
            reader,
            move |_| reader.queue_viewport()
        ));
        let vertical = self.scroll.vadjustment();
        vertical.connect_value_changed(glib::clone!(
            #[weak]
            reader,
            move |_| reader.viewport_changed()
        ));
        vertical.connect_changed(glib::clone!(
            #[weak]
            reader,
            move |_| reader.viewport_changed()
        ));
        self.page_list.connect_map(glib::clone!(
            #[weak]
            reader,
            move |_| reader.viewport_changed()
        ));
        self.page_list.connect_scale_factor_notify(glib::clone!(
            #[weak]
            reader,
            move |_| reader.queue_viewport()
        ));
    }

    fn create_view(self: &Rc<Self>, index: usize, image: Option<PageImage>) -> PageView {
        let canvas = gtk::DrawingArea::new();
        canvas.add_css_class("pdf-sheet");
        canvas.set_cursor_from_name(Some("text"));
        let reader = self;
        canvas.set_draw_func(glib::clone!(
            #[weak]
            reader,
            move |_, cr, width, height| {
                reader.draw_page(index, cr, f64::from(width), f64::from(height));
            }
        ));
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak]
            reader,
            move |_, count, x, y| reader.begin_selection(index, count, x, y)
        ));
        canvas.add_controller(click);
        let drag = gtk::GestureDrag::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        drag.connect_drag_update(glib::clone!(
            #[weak]
            reader,
            move |drag, dx, dy| {
                reader.select_drag(index, drag, dx, dy);
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak]
            reader,
            move |drag, dx, dy| {
                reader.select_drag(index, drag, dx, dy);
            }
        ));
        canvas.add_controller(drag);
        PageView { canvas, image }
    }

    fn page_index(&self) -> usize {
        let adjustment = self.scroll.vadjustment();
        let bottom = adjustment.upper() - adjustment.page_size();
        let pages = self.pages.borrow();
        if bottom > 0.5 && adjustment.value() >= bottom - 0.5 {
            return pages.len() - 1;
        }
        let top = adjustment.value() + f64::from(PAGE_MARGIN) + 0.5;
        pages
            .partition_point(|page| page.top <= top)
            .saturating_sub(1)
    }

    fn page_count(&self) -> i32 {
        i32::try_from(self.pages.borrow().len()).unwrap_or(i32::MAX)
    }

    fn page_number(&self) -> i32 {
        i32::try_from(self.page_index() + 1).unwrap_or(self.page_count())
    }

    fn viewport_position(&self) -> ScrollTarget {
        let top = self.scroll.vadjustment().value() + f64::from(PAGE_MARGIN);
        let pages = self.pages.borrow();
        let index = pages
            .partition_point(|page| page.top <= top + 0.5)
            .saturating_sub(1);
        let page = pages[index];
        let offset = (top - page.top).max(0.0) / f64::from(page.height);
        ScrollTarget {
            page: index,
            top: offset,
            kind: ScrollKind::Viewport,
        }
    }

    fn provisional_jump(&self) -> Option<ScrollTarget> {
        let (target, offset) = self.provisional_jump.get()?;
        ((self.scroll.vadjustment().value() - offset).abs() < 0.5).then_some(target)
    }

    fn reading_position(&self) -> Option<ReadingPosition> {
        if !self.page_list.is_mapped()
            || self.pending_highlight.borrow().is_some()
            || self.provisional_jump().is_some()
        {
            return None;
        }
        let target = self
            .pending_scroll
            .get()
            .unwrap_or_else(|| self.viewport_position());
        if !matches!(target.kind, ScrollKind::Viewport) {
            return None;
        }
        ReadingPosition::new(u32::try_from(target.page + 1).ok()?, target.top)
    }

    fn go_to_page(self: &Rc<Self>, number: i32) {
        let page = usize::try_from(number.clamp(1, self.page_count()) - 1).unwrap_or(0);
        self.scroll_to(ScrollTarget {
            page,
            top: 0.0,
            kind: ScrollKind::Viewport,
        });
    }

    fn scroll_to(self: &Rc<Self>, target: ScrollTarget) {
        self.provisional_jump.set(None);
        self.render_target.set(None);
        self.pending_scroll.set(Some(target));
        self.viewport_changed();
    }

    fn fit_scale(&self) -> f64 {
        let rendering::PageSize { width, height } = self.largest_page.get();
        let available = self.scroll.hadjustment().page_size() - f64::from(2 * PAGE_MARGIN);
        let fit = if available > 0.0 {
            (available / width).min(4.0)
        } else {
            1.0
        };
        self.manual_zoom
            .get()
            .unwrap_or(fit)
            .min(16_384.0 / width.max(height))
    }

    fn resize_pages(self: &Rc<Self>) {
        let scale = self.fit_scale();
        if (self.scale.get() - scale).abs() > f64::EPSILON {
            self.layout_pages(scale);
        }
    }

    #[allow(clippy::cast_possible_truncation)] // Page edges are bounded before layout.
    fn layout_pages(self: &Rc<Self>, scale: f64) {
        let margin = f64::from(PAGE_MARGIN);
        if self.scale.replace(scale) > 0.0 && self.pending_scroll.get().is_none() {
            let target = self
                .provisional_jump()
                .unwrap_or_else(|| self.viewport_position());
            self.pending_scroll.set(Some(target));
        }

        let mut top = margin;
        let mut width = 0;
        for page in self.pages.borrow_mut().iter_mut() {
            page.top = top;
            page.width = (page.size.width * scale).ceil() as i32;
            page.height = (page.size.height * scale).ceil() as i32;
            width = width.max(page.width);
            top += f64::from(page.height) + margin;
        }
        let width = width + 2 * PAGE_MARGIN;
        self.document_width.set(f64::from(width));
        self.document_height.set(top);
        self.page_list.set_size_request(width, top as i32);
        self.position_views();
        self.viewport_changed();
    }

    fn page_left(&self, page: ReaderPage) -> f64 {
        let inner_width = self
            .document_width
            .get()
            .max(self.scroll.hadjustment().page_size());
        ((inner_width - f64::from(page.width)) / 2.0).floor()
    }

    fn apply_pending_scroll(&self) {
        let Some(target) = self.pending_scroll.get() else {
            return;
        };
        let vertical = self.scroll.vadjustment();
        let horizontal = self.scroll.hadjustment();
        let height = vertical.page_size();
        let width = horizontal.page_size();
        if width <= 0.0
            || (vertical.upper() - self.document_height.get().max(height)).abs() > 1.0
            || (horizontal.upper() - self.document_width.get().max(width)).abs() > 1.0
            || (matches!(target.kind, ScrollKind::Restore)
                && self.pending_highlight.borrow().is_some())
        {
            return;
        }
        self.pending_scroll.set(None);
        let page = self.pages.borrow()[target.page];
        let top = page.top + target.top * f64::from(page.height);
        let margin = f64::from(PAGE_MARGIN);
        let mut y = top - margin;
        if let ScrollKind::Highlight { left } = target.kind {
            y = (top - height / 4.0).max(page.top - margin);
            let x = self.page_left(page) + f64::from(page.width) * left;
            if x < horizontal.value() || x >= horizontal.value() + width {
                horizontal.set_value(x - width / 4.0);
            }
        }
        vertical.set_value(y);
        if !matches!(target.kind, ScrollKind::Viewport) {
            self.render_target.set(Some(target.page));
            // Keep the intended point when dimensions or the bottom scroll limit are estimates.
            let value = vertical.value();
            let provisional = !self.sizes_ready.get()
                && (matches!(target.kind, ScrollKind::Highlight { .. }) || value + 0.5 < y);
            self.provisional_jump
                .set(provisional.then_some((target, value)));
        }
    }

    fn viewport_changed(self: &Rc<Self>) {
        let vertical = self.scroll.vadjustment();
        let number = self.page_number();
        if self.current_page.replace(number) != number {
            self.page_number.set_text(&number.to_string());
        }
        let value = vertical.value();
        let previous = self.last_scroll.replace(value);
        if (value - previous).abs() > 0.5 {
            self.scrolling_down.set(value > previous);
        }
        self.queue_viewport();
    }

    fn queue_viewport(self: &Rc<Self>) {
        if self.viewport_queued.replace(true) {
            return;
        }
        // Adjustment signals can run during GTK allocation. Scroll and update widgets afterward.
        let reader = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(reader) = reader.upgrade() {
                reader.viewport_queued.set(false);
                reader.update_views();
            }
        });
    }

    fn visible_pages(&self) -> Range<usize> {
        let vertical = self.scroll.vadjustment();
        let top = vertical.value();
        let bottom = top + vertical.page_size();
        let pages = self.pages.borrow();
        let first = pages.partition_point(|page| page.top + f64::from(page.height) <= top);
        let last = pages.partition_point(|page| page.top < bottom);
        first..last
    }

    fn update_views(self: &Rc<Self>) {
        if !self.page_list.is_mapped() || self.scroll.vadjustment().page_size() <= 0.0 {
            return;
        }
        self.resize_pages();
        self.apply_pending_scroll();
        if self.pending_highlight.borrow().is_some()
            || self
                .pending_scroll
                .get()
                .is_some_and(|t| !matches!(t.kind, ScrollKind::Viewport))
        {
            return;
        }
        let visible = self.visible_pages();
        let nearby =
            visible.start.saturating_sub(1)..(visible.end + 1).min(self.pages.borrow().len());
        {
            let mut views = self.views.borrow_mut();
            views.retain(|index, view| {
                let keep = nearby.contains(index);
                if !keep {
                    self.page_list.remove(&view.canvas);
                }
                keep
            });
            let pages = self.pages.borrow();
            for index in nearby {
                views.entry(index).or_insert_with(|| {
                    let image = self.cached_page(index);
                    let view = self.create_view(index, image);
                    let page = pages[index];
                    view.canvas.set_size_request(page.width, page.height);
                    self.page_list
                        .put(&view.canvas, self.page_left(page), page.top);
                    view
                });
            }
        }
        self.position_views();
        self.request_render(visible);
    }

    fn position_views(&self) {
        let pages = self.pages.borrow();
        for (&index, view) in self.views.borrow().iter() {
            let page = pages[index];
            if view.canvas.width_request() != page.width
                || view.canvas.height_request() != page.height
            {
                view.canvas.set_size_request(page.width, page.height);
            }
            let position = (self.page_left(page), page.top);
            if self.page_list.child_position(&view.canvas) != position {
                self.page_list.move_(&view.canvas, position.0, position.1);
            }
        }
    }

    fn cached_page(&self, index: usize) -> Option<PageImage> {
        let mut cache = self.cache.borrow_mut();
        let position = cache.iter().position(|(page, _)| *page == index)?;
        let item = cache.remove(position)?;
        let image = item.1.clone();
        cache.push_back(item);
        Some(image)
    }

    fn request_render(&self, visible: Range<usize>) {
        if self.rendering.get().is_some() {
            return;
        }
        let factor = self.page_list.scale_factor();
        let pages = self.pages.borrow();
        let views = self.views.borrow();
        let before = visible.start.checked_sub(1);
        let after = (visible.end < pages.len()).then_some(visible.end);
        let ahead = if self.scrolling_down.get() {
            [after, before]
        } else {
            [before, after]
        };
        let start = self
            .render_target
            .take()
            .filter(|index| visible.contains(index));
        let request = start
            .into_iter()
            .chain(visible)
            .chain(ahead.into_iter().flatten())
            .find_map(|index| {
                let page = pages[index];
                let drawn = views.get(&index).and_then(|view| view.image.as_ref());
                let request =
                    rendering::Request::for_canvas(index, page.width, page.height, factor);
                let pixels = Some(request.pixels);
                (page.failed != pixels && drawn.is_none_or(|image| image.pixels != pixels))
                    .then_some(request)
            });
        if let Some(request) = request
            && self.requests.try_send(request).is_ok()
        {
            self.rendering.set(Some(request));
        }
    }

    fn connect_renderer(self: &Rc<Self>, events: async_channel::Receiver<rendering::Event>) {
        let reader = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(event) = events.recv().await {
                let Some(reader) = reader.upgrade() else {
                    break;
                };
                match event {
                    rendering::Event::Sizes(sizes) => reader.update_sizes(sizes),
                    rendering::Event::SizesReady => {
                        reader.sizes_ready.set(true);
                        reader.provisional_jump.set(None);
                        reader.queue_viewport();
                    }
                    rendering::Event::Rendered(request, result) => {
                        reader.rendering.set(None);
                        match result {
                            Ok(raster) => {
                                reader.store_raster(request.index, Some(request.pixels), raster);
                            }
                            Err(error) => {
                                reader.pages.borrow_mut()[request.index].failed =
                                    Some(request.pixels);
                                if reader.visible_pages().contains(&request.index) {
                                    reader.toast(&format!("Couldn't render page: {error}"));
                                }
                            }
                        }
                        reader.queue_viewport();
                    }
                }
            }
        });
    }

    fn update_sizes(
        self: &Rc<Self>,
        sizes: impl IntoIterator<Item = (usize, rendering::PageSize)>,
    ) {
        let mut changed = false;
        let mut largest = self.largest_page.get();
        {
            let mut pages = self.pages.borrow_mut();
            for (index, size) in sizes {
                if pages[index].size != size {
                    pages[index].size = size;
                    largest = largest.covering(size);
                    changed = true;
                }
            }
        }
        if changed {
            self.largest_page.set(largest);
            self.layout_pages(self.fit_scale());
        }
    }

    fn store_raster(
        self: &Rc<Self>,
        index: usize,
        pixels: Option<(i32, i32)>,
        raster: rendering::Raster,
    ) {
        self.update_sizes([(index, raster.size)]);
        let bytes = raster.pixels.as_ref().len();
        let image = PageImage {
            pixels,
            bytes,
            surface: raster.pixels.into_inner(),
        };
        if let Some(view) = self.views.borrow_mut().get_mut(&index) {
            view.image = Some(image.clone());
            view.canvas.queue_draw();
        }
        let mut cache = self.cache.borrow_mut();
        cache.retain(|(page, _)| *page != index);
        let mut used: usize = cache.iter().map(|(_, image)| image.bytes).sum();
        while used + bytes > CACHE_BYTES {
            let Some((_, evicted)) = cache.pop_front() else {
                break;
            };
            used -= evicted.bytes;
        }
        cache.push_back((index, image));
    }

    fn redraw_pages(&self) {
        for view in self.views.borrow().values() {
            view.canvas.queue_draw();
        }
    }

    fn draw_page(&self, index: usize, cr: &cairo::Context, width: f64, height: f64) {
        let views = self.views.borrow();
        let Some(image) = views.get(&index).and_then(|view| view.image.as_ref()) else {
            cr.set_source_rgb(1.0, 1.0, 1.0);
            let _ = cr.paint();
            return;
        };
        let _ = cr.save();
        cr.scale(
            width / f64::from(image.surface.width()),
            height / f64::from(image.surface.height()),
        );
        if cr.set_source_surface(&image.surface, 0.0, 0.0).is_ok() {
            let _ = cr.paint();
        }
        let _ = cr.restore();

        cr.set_source_rgba(1.0, 0.80, 0.12, 0.36);
        let number = u32::try_from(index + 1).unwrap_or_default();
        for highlight in self.highlights.borrow().iter() {
            if highlight.selection.page == number {
                paint_rectangles(cr, &highlight.selection.rectangles, width, height);
            }
        }
        if let Some(selection) = self
            .selection
            .borrow()
            .as_ref()
            .filter(|s| s.page == number)
        {
            cr.set_source_rgba(0.22, 0.49, 0.89, 0.30);
            paint_rectangles(cr, &selection.rectangles, width, height);
        }
    }

    fn begin_selection(self: &Rc<Self>, index: usize, count: i32, x: f64, y: f64) {
        self.focus();
        let unit = match count {
            2 => SelectionUnit::Word,
            3 => SelectionUnit::Paragraph,
            _ => SelectionUnit::Glyph,
        };
        let scale = self.scale.get();
        let from = (x / scale, y / scale);
        let page = self.pages.borrow()[index];
        let position = (from.0 / page.size.width, from.1 / page.size.height);
        let hit = self
            .highlights
            .borrow()
            .iter()
            .find(|highlight| {
                highlight.selection.page as usize == index + 1
                    && highlight.selection.rectangles.iter().any(|rect| {
                        let [left, top, right, bottom] = rect.fractions();
                        (left..=right).contains(&position.0) && (top..=bottom).contains(&position.1)
                    })
            })
            .map(|highlight| highlight.note.clone());
        self.set_selected_highlight(hit);
        self.selection_drag.set(Some(SelectionDrag {
            index,
            unit,
            from,
            to: from,
        }));
        if matches!(unit, SelectionUnit::Glyph) {
            self.set_selection(None);
        } else {
            self.update_selection();
        }
    }

    fn select_drag(self: &Rc<Self>, index: usize, drag: &gtk::GestureDrag, dx: f64, dy: f64) {
        let Some(mut selection) = self
            .selection_drag
            .get()
            .filter(|selection| selection.index == index)
        else {
            return;
        };
        let Some((x, y)) = drag.start_point() else {
            return;
        };
        let scale = self.scale.get();
        selection.to = ((x + dx) / scale, (y + dy) / scale);
        self.selection_drag.set(Some(selection));
        if matches!(selection.unit, SelectionUnit::Glyph) && dx.hypot(dy) < 3.0 {
            self.set_selection(None);
        } else {
            self.update_selection();
        }
    }

    fn update_selection(self: &Rc<Self>) {
        let Some(SelectionDrag {
            index,
            unit,
            from,
            to,
        }) = self.selection_drag.get()
        else {
            return;
        };
        let style = match unit {
            SelectionUnit::Glyph => SelectionStyle::Glyph,
            SelectionUnit::Word => SelectionStyle::Word,
            SelectionUnit::Paragraph => {
                let Some(page) = u32::try_from(index + 1).ok() else {
                    return;
                };
                let layouts = self.paragraphs.borrow();
                match layouts.as_ref().filter(|(current, _)| *current == index) {
                    Some((_, ParagraphLayout::Loading)) => return,
                    Some((_, ParagraphLayout::Ready(Some(paragraphs)))) => {
                        let size = self.pages.borrow()[index].size;
                        let normalized = |(x, y)| (x / size.width, y / size.height);
                        self.set_selection(paragraphs.select(
                            page,
                            normalized(from),
                            normalized(to),
                        ));
                        return;
                    }
                    Some((_, ParagraphLayout::Ready(None))) => SelectionStyle::Line,
                    None => {
                        drop(layouts);
                        self.set_selection(None);
                        self.load_paragraphs(index, page);
                        return;
                    }
                }
            }
        };
        self.set_selection(self.select(index, from, to, style));
    }

    fn load_paragraphs(self: &Rc<Self>, index: usize, page: u32) {
        self.paragraphs
            .replace(Some((index, ParagraphLayout::Loading)));
        let path = self.path.clone();
        let reader = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let layout = gio::spawn_blocking(move || selection::Paragraphs::read(&path, page))
                .await
                .ok()
                .flatten();
            let Some(reader) = reader.upgrade() else {
                return;
            };
            if reader
                .paragraphs
                .borrow()
                .as_ref()
                .is_some_and(|(current, _)| *current == index)
            {
                reader
                    .paragraphs
                    .replace(Some((index, ParagraphLayout::Ready(layout))));
                if reader.selection_drag.get().is_some_and(|selection| {
                    selection.index == index && matches!(selection.unit, SelectionUnit::Paragraph)
                }) {
                    reader.update_selection();
                }
            }
        });
    }

    fn select(
        &self,
        index: usize,
        from: (f64, f64),
        to: (f64, f64),
        style: SelectionStyle,
    ) -> Option<Selection> {
        let view = *self.pages.borrow().get(index)?;
        let index = i32::try_from(index).ok()?;
        let mut page = self.selection_page.borrow_mut();
        if page.as_ref().is_none_or(|page| page.index() != index) {
            let document = self
                .selection_document
                .get_or_init(|| rendering::open_document(&self.path).ok());
            *page = document.as_ref()?.page(index);
        }
        view.select(page.as_ref()?, from, to, style)
    }

    fn set_selection(&self, selection: Option<Selection>) {
        self.highlight
            .set_sensitive(selection.is_some() && !self.saving.get());
        self.selection.replace(selection);
        self.redraw_pages();
    }

    fn set_selected_highlight(&self, selected: Option<String>) {
        self.open_highlight.set_sensitive(selected.is_some());
        self.selected_highlight.replace(selected);
    }

    fn jump_to_highlight(self: &Rc<Self>, highlight: String) {
        self.pending_highlight.replace(Some(highlight));
        self.refresh_highlights();
    }

    fn reveal_highlight(self: &Rc<Self>, id: String) {
        let highlights = self.highlights.borrow();
        let highlight = highlights.iter().find(|highlight| highlight.note == id);
        let target = highlight.and_then(|highlight| {
            let selection = &highlight.selection;
            let page = usize::try_from(selection.page.checked_sub(1)?).ok()?;
            let edges = selection
                .rectangles
                .iter()
                .map(|rect| rect.fractions())
                .min_by(|a, b| a[1].total_cmp(&b[1]))?;
            (page < self.pages.borrow().len()).then_some(ScrollTarget {
                page,
                top: edges[1],
                kind: ScrollKind::Highlight { left: edges[0] },
            })
        });
        if let Some(target) = target {
            self.set_selected_highlight(Some(id));
            self.scroll_to(target);
        } else {
            self.toast("This highlight isn't available for this PDF");
            self.queue_viewport();
        }
    }

    fn refresh_highlights(self: &Rc<Self>) {
        let request = self.refreshing.get().wrapping_add(1);
        self.refreshing.set(request);
        let source = self.source.clone();
        let core = self.core.clone();
        let reader = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(move || {
                call(
                    &core,
                    json!({"op":"pdf_highlights","id":source.id,"blob":source.blob}),
                )
                .map(|reply| {
                    reply["notes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Highlight::parse)
                        .collect()
                })
            })
            .await
            .unwrap_or_else(|_| Err("PDF highlight worker failed".into()));
            let Some(reader) = reader
                .upgrade()
                .filter(|view| view.refreshing.get() == request)
            else {
                return;
            };
            match result {
                Ok(highlights) => {
                    reader.highlights.replace(highlights);
                    if reader
                        .selected_highlight
                        .borrow()
                        .as_ref()
                        .is_some_and(|id| {
                            !reader
                                .highlights
                                .borrow()
                                .iter()
                                .any(|highlight| &highlight.note == id)
                        })
                    {
                        reader.set_selected_highlight(None);
                    }
                    reader.redraw_pages();
                    if let Some(highlight) = reader.pending_highlight.take() {
                        reader.reveal_highlight(highlight);
                    }
                }
                Err(error) => {
                    reader.pending_highlight.replace(None);
                    reader.queue_viewport();
                    reader.toast(&format!("Couldn't load highlights: {error}"));
                }
            }
        });
    }

    fn save_highlight(self: &Rc<Self>) {
        let Some(selection) = self.selection.borrow().clone() else {
            return;
        };
        if self.saving.replace(true) {
            return;
        }
        self.highlight.set_sensitive(false);
        let source = self.source.clone();
        let core = self.core.clone();
        let reader = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let saving = selection.clone();
            let request = json!({"op":"pdf_highlight","id":source.id,"blob":source.blob,
                "page":saving.page,"quote":saving.quote,
                "rectangles":saving.rectangles.iter().map(|r|r.0).collect::<Vec<_>>()});
            let result = gio::spawn_blocking(move || {
                call(&core, request).and_then(|note| {
                    note["id"]
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("The highlight has no ID".into())
                })
            })
            .await
            .unwrap_or_else(|_| Err("PDF highlight worker failed".into()));
            let Some(reader) = reader.upgrade() else {
                return;
            };
            reader.saving.set(false);
            match result {
                Ok(highlight) => {
                    if reader.selection.borrow().as_ref() == Some(&selection) {
                        reader.set_selection(None);
                    }
                    reader.set_selected_highlight(Some(highlight.clone()));
                    reader.refresh_highlights();
                    let toast = adw::Toast::new("Highlight saved");
                    toast.set_button_label(Some("Copy link"));
                    let link = format!(
                        "[[{}#highlight-{}|{}]]",
                        source.id,
                        highlight,
                        if selection.quote.is_empty() {
                            format!("PDF highlight · page {}", selection.page)
                        } else {
                            selection
                                .quote
                                .replace('\\', "\\\\")
                                .replace(']', "\\]")
                                .replace('|', "\\|")
                                .replace(['\n', '\r'], " ")
                        }
                    );
                    let clipboard = reader.widget.clipboard();
                    toast.connect_button_clicked(move |_| clipboard.set_text(&link));
                    reader.toasts.add_toast(toast);
                }
                Err(error) => reader.toast(&format!("Couldn't save the highlight: {error}")),
            }
            reader
                .highlight
                .set_sensitive(reader.selection.borrow().is_some());
        });
    }

    fn toast(&self, text: &str) {
        let toast = adw::Toast::new(text);
        toast.set_use_markup(false);
        self.toasts.add_toast(toast);
    }
}

impl ReaderPage {
    fn select(
        &self,
        page: &Page,
        from: (f64, f64),
        to: (f64, f64),
        style: SelectionStyle,
    ) -> Option<Selection> {
        let mut area = poppler::Rectangle::new();
        area.set_x1(from.0.clamp(0.0, self.size.width));
        area.set_y1(from.1.clamp(0.0, self.size.height));
        area.set_x2(to.0.clamp(0.0, self.size.width));
        area.set_y2(to.1.clamp(0.0, self.size.height));

        let quote = page
            .selected_text(style, &mut area)
            .map(|text| text.trim().to_owned())
            .unwrap_or_default();
        if quote.is_empty() {
            if style != SelectionStyle::Glyph {
                return None;
            }
            let rectangle = Rect::from_fractions([
                from.0.min(to.0) / self.size.width,
                from.1.min(to.1) / self.size.height,
                from.0.max(to.0) / self.size.width,
                from.1.max(to.1) / self.size.height,
            ])?;
            return Some(Selection {
                page: u32::try_from(page.index() + 1).ok()?,
                quote,
                rectangles: vec![rectangle],
            });
        }
        // The region stores integer coordinates. A larger scale preserves sub-point precision.
        let precision = 16.0;
        let region = page.selected_region(precision, style, &mut area)?;
        let rectangles: Vec<_> = (0..region.num_rectangles())
            .take(16_384)
            .filter_map(|index| {
                let rect = region.rectangle(index);
                let left = f64::from(rect.x());
                let top = f64::from(rect.y());
                Rect::from_fractions([
                    left / (self.size.width * precision),
                    top / (self.size.height * precision),
                    (left + f64::from(rect.width())) / (self.size.width * precision),
                    (top + f64::from(rect.height())) / (self.size.height * precision),
                ])
            })
            .collect();
        let page = u32::try_from(page.index() + 1).ok()?;
        (!rectangles.is_empty() && quote.len() <= 128 * 1024).then_some(Selection {
            page,
            quote,
            rectangles,
        })
    }
}

fn paint_rectangles(cr: &cairo::Context, rectangles: &[Rect], width: f64, height: f64) {
    for rect in rectangles {
        let [left, top, right, bottom] = rect.fractions();
        cr.rectangle(
            left * width,
            top * height,
            (right - left) * width,
            (bottom - top) * height,
        );
    }
    let _ = cr.fill();
}

fn icon(name: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(name);
    button.set_tooltip_text(Some(tooltip));
    button
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    fn fixture(path: &Path) {
        let first = "BT /F1 24 Tf 40 500 Td (Reading notes) Tj 0 -26 Td (with context) Tj 0 -75 Td (Next paragraph) Tj ET\n";
        let second = "1 0 0 rg 40 40 320 520 re f\n";
        let stream = |content: &str| {
            format!(
                "<< /Length {} >>\nstream\n{content}endstream",
                content.len()
            )
        };
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] /Contents 7 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            stream(first),
            stream(second),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            writeln!(pdf, "{} 0 obj\n{body}\nendobj", index + 1).unwrap();
        }
        let xref = pdf.len();
        writeln!(pdf, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1).unwrap();
        for offset in offsets {
            writeln!(pdf, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            pdf,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )
        .unwrap();
        std::fs::write(path, pdf).unwrap();
    }

    #[test]
    fn pdf_render_and_selection_use_display_coordinates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reading.pdf");
        fixture(&path);
        let document = rendering::open_document(&path).unwrap();
        assert_eq!(document.n_pages(), 2);
        let request = rendering::Request::for_canvas(1, 400, 600, 1);
        let raster = rendering::render(&document, request).unwrap();
        assert_eq!((raster.size.width, raster.size.height), (400.0, 600.0));
        let mut surface = raster.pixels.into_inner();
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let centre = 300 * stride + 200 * 4;
        let color = u32::from_ne_bytes(data[centre..centre + 4].try_into().unwrap());
        assert_eq!(color & 0x00ff_ffff, 0x00ff_0000);
        let page = ReaderPage {
            size: raster.size,
            top: 0.0,
            width: 400,
            height: 600,
            failed: None,
        };
        let selected = page
            .select(
                &document.page(0).unwrap(),
                (40.0, 88.0),
                (130.0, 101.0),
                SelectionStyle::Glyph,
            )
            .unwrap();
        assert!(selected.quote.contains("Reading"));
        assert!(!selected.rectangles.is_empty());
        let word = page
            .select(
                &document.page(0).unwrap(),
                (55.0, 91.0),
                (55.0, 91.0),
                SelectionStyle::Word,
            )
            .unwrap();
        assert_eq!(word.quote, "Reading");
        let area = page
            .select(
                &document.page(1).unwrap(),
                (280.0, 480.0),
                (80.0, 180.0),
                SelectionStyle::Glyph,
            )
            .unwrap();
        assert!(area.quote.is_empty());
        assert_eq!(area.rectangles, [Rect([200000, 300000, 700000, 800000])]);
        let paragraphs = selection::Paragraphs::read(&path, 1).unwrap();
        let first = paragraphs.select(1, (0.15, 0.15), (0.15, 0.15)).unwrap();
        assert_eq!(first.quote, "Reading notes\nwith context");
        let both = paragraphs.select(1, (0.15, 0.15), (0.15, 0.32)).unwrap();
        assert!(both.quote.contains("Next paragraph"));
        assert!(both.rectangles.len() > first.rectangles.len());
    }

    fn until(condition: impl Fn() -> bool) {
        let context = glib::MainContext::default();
        let deadline = Instant::now() + Duration::from_secs(8);
        while !condition() && Instant::now() < deadline {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(condition(), "PDF reader did not reach the expected state");
    }

    fn late_page_sizes_keep_highlight_in_view(ui: &Rc<Workspace>, source: Source) {
        let (updates, events) = async_channel::bounded(2);
        let (requests, work) = async_channel::bounded(1);
        let first = rendering::PageSize {
            width: 600.0,
            height: 800.0,
        };
        let opened = rendering::Opened {
            count: 3,
            first,
            events,
            path: PathBuf::new(),
            requests,
            start: None,
        };
        let reader = Reader::new(
            ui.core.clone(),
            Rc::downgrade(ui),
            source,
            opened,
            None,
            None,
            adw::ToastOverlay::new(),
        );
        reader.scroll_to(ScrollTarget {
            page: 2,
            top: 0.83,
            kind: ScrollKind::Highlight { left: 0.20 },
        });
        let window = gtk::Window::builder()
            .default_width(700)
            .default_height(500)
            .child(&reader.widget)
            .build();
        window.present();
        until(|| !work.is_empty());
        assert_eq!(work.try_recv().unwrap().index, 2);
        assert!(!reader.views.borrow().contains_key(&0));
        assert!(!reader.sizes_ready.get());
        updates
            .try_send(rendering::Event::Sizes(vec![
                (
                    1,
                    rendering::PageSize {
                        width: 1200.0,
                        height: 950.0,
                    },
                ),
                (
                    2,
                    rendering::PageSize {
                        width: 400.0,
                        height: 300.0,
                    },
                ),
            ]))
            .unwrap();
        updates.try_send(rendering::Event::SizesReady).unwrap();
        until(|| reader.sizes_ready.get() && reader.pending_scroll.get().is_none());
        let page = reader.pages.borrow()[2];
        let vertical = reader.scroll.vadjustment();
        let top = page.top + f64::from(page.height) * 0.83;
        assert!(vertical.value() > 0.0);
        assert!((vertical.value()..vertical.value() + vertical.page_size()).contains(&top));
        window.destroy();
    }

    pub(crate) fn viewer_highlight_roundtrip(ui: &Rc<Workspace>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reading.pdf");
        fixture(&path);
        let pdf = call(
            &ui.core,
            json!({"op":"import_file","path":path,"mime":"application/pdf"}),
        )
        .unwrap();
        let source = pdf["id"].as_str().unwrap();
        late_page_sizes_keep_highlight_in_view(
            ui,
            Source {
                id: source.to_owned(),
                blob: pdf["blob"].as_str().unwrap().to_owned(),
            },
        );
        ui.open(Some(source));
        let viewer = &ui.layout.pdf_viewer;
        until(|| {
            viewer.inner.reader.borrow().as_ref().is_some_and(|r| {
                r.views
                    .borrow()
                    .get(&0)
                    .is_some_and(|view| view.image.is_some())
            })
        });
        let reader = viewer.inner.reader.borrow().clone().unwrap();
        assert!(viewer.widget.is_visible());
        assert!(!ui.layout.note_pane.is_visible());
        assert_eq!(reader.page_count(), 2);
        assert!(reader.page_list.has_css_class("pdf-document"));
        assert!(reader.views.borrow()[&0].canvas.has_css_class("pdf-sheet"));
        let [first, next] = reader.pages.borrow()[..2] else {
            unreachable!()
        };
        assert!(next.top - first.top - f64::from(first.height) >= 16.0);
        let scale = reader.scale.get();
        reader.begin_selection(0, 2, 55.0 * scale, 91.0 * scale);
        assert_eq!(reader.selection.borrow().as_ref().unwrap().quote, "Reading");
        let mut drag = reader.selection_drag.get().unwrap();
        drag.to = (170.0, 91.0);
        reader.selection_drag.set(Some(drag));
        reader.update_selection();
        assert_eq!(
            reader.selection.borrow().as_ref().unwrap().quote,
            "Reading notes"
        );
        reader.begin_selection(0, 3, 55.0 * scale, 91.0 * scale);
        until(|| reader.selection.borrow().is_some());
        assert!(
            reader
                .selection
                .borrow()
                .as_ref()
                .unwrap()
                .quote
                .contains("with context")
        );
        let mut drag = reader.selection_drag.get().unwrap();
        drag.to = (60.0, 192.0);
        reader.selection_drag.set(Some(drag));
        reader.update_selection();
        assert!(
            reader
                .selection
                .borrow()
                .as_ref()
                .unwrap()
                .quote
                .ends_with("Next paragraph")
        );
        reader.go_to_page(2);
        until(|| {
            reader
                .views
                .borrow()
                .get(&1)
                .is_some_and(|v| v.image.is_some())
        });
        let area = reader
            .select(1, (80.0, 180.0), (280.0, 480.0), SelectionStyle::Glyph)
            .unwrap();
        reader.set_selection(Some(area));
        reader.save_highlight();
        until(|| reader.selected_highlight.borrow().is_some());
        let highlight = reader.selected_highlight.borrow().clone().unwrap();
        let note = call(&ui.core, json!({"op":"get","id":highlight})).unwrap();
        assert_eq!(note["kind"], "highlight");
        assert_eq!(note["pdf-page"], 2);
        assert_eq!(note["pdf-source"], source);
        assert!(reader.open_highlight.is_sensitive());
        until(|| reader.sizes_ready.get() && reader.pending_scroll.get().is_none());
        let before_toggle = reader.viewport_position();
        ui.layout.file_notes_toggle.set_active(true);
        assert!(viewer.widget.is_visible());
        assert!(ui.layout.note_pane.is_visible());
        assert!(Rc::ptr_eq(
            &reader,
            viewer.inner.reader.borrow().as_ref().unwrap()
        ));
        until(|| {
            reader.pending_scroll.get().is_none()
                && reader.scale.get() < scale
                && reader.viewport_position().page == before_toggle.page
        });
        reader.open_highlight.emit_clicked();
        assert_eq!(ui.current.borrow()["id"], highlight);
        assert!(!viewer.widget.is_visible());
        open_source(ui);
        until(|| {
            viewer.inner.reader.borrow().as_ref().is_some_and(|r| {
                r.selected_highlight.borrow().as_deref() == Some(highlight.as_str())
                    && r.views
                        .borrow()
                        .get(&1)
                        .is_some_and(|view| view.image.is_some())
            })
        });
        assert_eq!(ui.current.borrow()["id"], source);
        assert!(ui.layout.note_pane.is_visible());
        let reader = viewer.inner.reader.borrow().clone().unwrap();
        let page = reader.pages.borrow()[1];
        let vertical = reader.scroll.vadjustment();
        let target = page.top + f64::from(page.height) * 0.3;
        assert!((vertical.value()..vertical.value() + vertical.page_size()).contains(&target));
        viewer.save_position();
        ui.visit(&highlight);
        let other = call(
            &ui.core,
            json!({"op":"import_file","path":path,"body":"Other PDF","mime":"application/pdf"}),
        )
        .unwrap();
        ui.open(other["id"].as_str());
        assert!(!ui.layout.note_pane.is_visible());
        ui.open(Some(source));
        assert!(ui.layout.note_pane.is_visible());
        until(|| {
            viewer.inner.reader.borrow().as_ref().is_some_and(|reader| {
                reader
                    .views
                    .borrow()
                    .get(&1)
                    .is_some_and(|view| view.image.is_some())
            })
        });
    }
}
