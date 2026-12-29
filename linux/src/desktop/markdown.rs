//! Offline Markdown preview built from the shared Markdown parser and drawings.
use super::*;
use gtk::Orientation::{Horizontal, Vertical};

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn str_value(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn escape(value: &str) -> glib::GString {
    glib::markup_escape_text(value)
}

enum Inline<'a> {
    Text(String),
    Image(&'a str, &'a str),
    Formula(&'a str, bool),
}

struct ArticleImage {
    button: glib::WeakRef<gtk::Button>,
    alt: String,
}

struct Preview<'a> {
    page: &'a Value,
    ui: &'a Rc<Workspace>,
    images: RefCell<std::collections::BTreeMap<String, Vec<ArticleImage>>>,
}

impl Preview<'_> {
    fn inlines<'a>(&self, content: &'a [Value], parts: &mut Vec<Inline<'a>>) {
        for node in content {
            let data = &node["data"];
            let kind = str_value(&node["type"]);
            let url = str_value(&data["url"]);
            let target = str_value(&data["target"]);
            let id = match kind {
                "image" => url.strip_prefix("commonplace:note/"),
                "embed" => Some(target),
                _ => None,
            }
            .and_then(|value| value.split('#').next());
            if let Some(id) = id
                && self.page["embeds"][id].is_object()
            {
                let alt = data[if kind == "embed" { "label" } else { "alt" }]
                    .as_str()
                    .unwrap_or_default();
                parts.push(Inline::Image(id, alt));
                continue;
            }
            let wrap = match kind {
                "strong" => Some(("b", "")),
                "emphasis" => Some(("i", "")),
                "strikethrough" => Some(("s", "")),
                "underline" => Some(("u", "")),
                "highlight" => Some(("span", r##" background="#edaf6d" foreground="#21190e""##)),
                _ => None,
            };
            if let Some((tag, attributes)) = wrap {
                let start = parts.len();
                self.inlines(array(data), parts);
                for part in &mut parts[start..] {
                    if let Inline::Text(text) = part {
                        *text = format!("<{tag}{attributes}>{text}</{tag}>");
                    }
                }
                continue;
            }
            match kind {
                "math" => parts.push(Inline::Formula(
                    str_value(&data["source"]),
                    data["display"] == true,
                )),
                "code" => parts.push(Inline::Text(format!(
                    "<tt>{}</tt>",
                    escape(str_value(data))
                ))),
                "soft-break" => parts.push(Inline::Text(" ".into())),
                "hard-break" => parts.push(Inline::Text("\n".into())),
                "link" | "wiki-link" | "embed" => {
                    let start = parts.len();
                    let address = if kind == "link" {
                        self.inlines(array(&data["content"]), parts);
                        url.to_owned()
                    } else {
                        let id = target.split('#').next().unwrap_or_default();
                        let title = self.page["titles"][id]
                            .as_str()
                            .filter(|t| !t.is_empty())
                            .unwrap_or(id);
                        if data["label"].is_array() {
                            self.inlines(array(&data["label"]), parts);
                        } else {
                            let label = data["label"]
                                .as_str()
                                .filter(|v| !v.is_empty())
                                .unwrap_or(title);
                            parts.push(Inline::Text(escape(label).to_string()));
                        }
                        format!("commonplace:note/{target}")
                    };
                    if address.starts_with("https://")
                        || address.starts_with("http://")
                        || (self.page["titles"].is_object()
                            && address.starts_with("commonplace:note/"))
                    {
                        for part in &mut parts[start..] {
                            if let Inline::Text(label) = part {
                                *label = format!("<a href=\"{}\">{label}</a>", escape(&address));
                            }
                        }
                    }
                }
                "image" => parts.push(Inline::Text(escape(str_value(&data["alt"])).to_string())),
                _ => parts.push(Inline::Text(escape(str_value(data)).to_string())),
            }
        }
    }

    fn image(&self, id: &str, alt: &str) -> gtk::Button {
        let alt = if alt.is_empty() {
            self.page["embeds"][id]["file-name"]
                .as_str()
                .unwrap_or("Image")
        } else {
            alt
        };
        let button = gtk::Button::builder()
            .halign(gtk::Align::Center)
            .css_classes(["flat"])
            .tooltip_text(alt)
            .child(&layout::label("Loading image…", "secondary"))
            .build();
        button.update_property(&[gtk::accessible::Property::Label(alt)]);
        let ui = self.ui;
        let target = id.to_owned();
        button.connect_clicked(glib::clone!(
            #[weak]
            ui,
            move |_| {
                if let Some(dialog) = ui.window.visible_dialog() {
                    dialog.close();
                }
                ui.visit(&target);
            }
        ));
        self.images
            .borrow_mut()
            .entry(id.to_owned())
            .or_default()
            .push(ArticleImage {
                button: button.downgrade(),
                alt: alt.to_owned(),
            });
        button
    }

    fn load_images(&self) {
        // Peer downloads and image decodes are bounded even on long articles.
        // Copies of the same embed share one decoded texture. Leaving Preview
        // drops the weak buttons, so subsequent requests can be skipped.
        static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
        let images = self.images.take();
        for (id, targets) in images {
            let core = self.ui.core.clone();
            glib::spawn_future_local(async move {
                let Ok(_permit) = WORKERS.acquire().await else {
                    return;
                };
                if targets
                    .iter()
                    .all(|target| target.button.upgrade().is_none())
                {
                    return;
                }
                let image =
                    gio::spawn_blocking(move || files::thumbnail(&core, &id, false, (820, 640)))
                        .await;
                let texture = image.ok().flatten().map(|preview| preview.texture());
                for target in targets {
                    let Some(button) = target.button.upgrade() else {
                        continue;
                    };
                    if let Some(texture) = texture.as_ref() {
                        let picture = gtk::Picture::for_paintable(texture);
                        picture.set_can_shrink(true);
                        picture.set_alternative_text(Some(&target.alt));
                        button.set_child(Some(&picture));
                    } else {
                        let label = layout::label(
                            &format!("{} · Image unavailable", target.alt),
                            "secondary",
                        );
                        button.set_child(Some(&label));
                    }
                }
            });
        }
    }

    fn label(&self, markup: &str, heading: bool) -> gtk::Label {
        let label = gtk::Label::builder()
            .use_markup(true)
            .label(markup)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .xalign(0.0)
            .build();
        if heading {
            label.add_css_class("title-3");
        }
        let ui = self.ui;
        label.connect_activate_link(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Stop,
            move |_, url| {
                if let Some(id) = url.strip_prefix("commonplace:note/") {
                    if let Some(dialog) = ui.window.visible_dialog() {
                        dialog.close();
                    }
                    ui.visit(id);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        label
    }

    fn draw(&self, kind: &str, source: &str) -> gtk::Widget {
        let drawing = &self.page["drawings"][format!("{kind}/{source}")];
        if let Some(png) = drawing["png"].as_str()
            && let Ok(image) =
                gtk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(glib::base64_decode(png)))
        {
            let width = drawing["width"].as_i64().unwrap_or(80) as i32;
            let height = drawing["height"].as_i64().unwrap_or(30) as i32;
            let scale = if kind == "inline" {
                (21. / f64::from(height.max(1))).min(1.)
            } else {
                (650. / f64::from(width.max(1))).min(1.)
            };
            let width = ((f64::from(width) * scale).round() as i32).max(1);
            let height = ((f64::from(height) * scale).round() as i32).max(1);
            let image = if kind == "diagram" {
                Some(image)
            } else {
                image.scale_simple(width, height, gtk::gdk_pixbuf::InterpType::Hyper)
            };
            if let Some(image) = image {
                let texture = gtk::gdk::Texture::for_pixbuf(&image);
                let picture = gtk::Picture::for_paintable(&texture);
                picture.set_content_fit(gtk::ContentFit::Contain);
                picture.set_halign(gtk::Align::Start);
                picture.set_tooltip_text(Some(source));
                picture.add_css_class("preview-drawing");
                return picture.upcast();
            }
        }
        let label = self.label(&format!("<tt>{}</tt>", escape(source)), false);
        label.set_tooltip_text(drawing["error"].as_str());
        label.upcast()
    }

    fn paragraph(&self, parent: &gtk::Box, content: &[Value], heading: bool) {
        let mut parts = vec![];
        self.inlines(content, &mut parts);
        let mixed = parts
            .iter()
            .any(|part| matches!(part, Inline::Formula(_, false)));
        let mut line = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(4)
            .row_spacing(2)
            .max_children_per_line(100)
            .build();
        let mut text = String::new();
        for part in parts.into_iter().chain([Inline::Text(String::new())]) {
            if let Inline::Text(value) = &part
                && !value.is_empty()
            {
                text.push_str(value);
                continue;
            }
            if !text.trim().is_empty() {
                let label = self.label(text.trim(), heading);
                if mixed {
                    line.insert(&label, -1);
                } else {
                    parent.append(&label);
                }
            }
            text.clear();
            if let Inline::Formula(source, false) = part {
                line.insert(&self.draw("inline", source), -1);
                continue;
            }
            if line.first_child().is_some() {
                parent.append(&line);
                line = gtk::FlowBox::builder()
                    .selection_mode(gtk::SelectionMode::None)
                    .column_spacing(4)
                    .row_spacing(2)
                    .max_children_per_line(100)
                    .build();
            }
            match part {
                Inline::Formula(source, true) => parent.append(&self.draw("display", source)),
                Inline::Image(id, alt) => parent.append(&self.image(id, alt)),
                _ => (),
            }
        }
    }

    fn blocks(&self, parent: &gtk::Box, nodes: &[Value]) {
        for node in nodes {
            let data = &node["data"];
            match node["type"].as_str() {
                Some("heading") => self.paragraph(parent, array(&data["content"]), true),
                Some("paragraph") => self.paragraph(parent, array(data), false),
                Some("code") => {
                    let label = self.label(
                        &format!("<tt>{}</tt>", escape(str_value(&data["text"]))),
                        false,
                    );
                    label.add_css_class("preview-code");
                    parent.append(&label);
                }
                Some("html") => parent.append(&self.label(&escape(str_value(data)), false)),
                Some("rule") => parent.append(&gtk::Separator::new(Horizontal)),
                Some("math") => parent.append(&self.draw("display", str_value(data))),
                Some("diagram") => parent.append(&self.draw("diagram", str_value(data))),
                Some("quote") => {
                    let quote = gtk::Box::new(Vertical, 6);
                    quote.add_css_class("preview-quote");
                    self.blocks(&quote, array(data));
                    parent.append(&quote);
                }
                Some("list") => {
                    for (i, item) in array(&data["items"]).iter().enumerate() {
                        let row = gtk::Box::new(Horizontal, 10);
                        let content = gtk::Box::new(Vertical, 6);
                        content.set_hexpand(true);
                        self.blocks(&content, array(&item["blocks"]));
                        let marker = match (item["checked"].as_bool(), data["start"].as_u64()) {
                            (Some(true), _) => "☑".into(),
                            (Some(false), _) => "☐".into(),
                            (_, Some(number)) => format!("{}.", number.saturating_add(i as u64)),
                            _ => "•".into(),
                        };
                        let bullet = layout::label(&marker, "secondary");
                        bullet.set_valign(gtk::Align::Start);
                        row.append(&bullet);
                        row.append(&content);
                        parent.append(&row);
                    }
                }
                Some("table") => {
                    let grid = gtk::Grid::new();
                    grid.set_column_homogeneous(true);
                    grid.set_column_spacing(1);
                    grid.set_row_spacing(1);
                    grid.add_css_class("preview-table");
                    for (r, row) in array(&data["rows"]).iter().enumerate() {
                        for (c, blocks) in array(row).iter().enumerate() {
                            let cell = gtk::Box::new(Vertical, 6);
                            cell.add_css_class("preview-cell");
                            if r < data["header_rows"].as_u64().unwrap_or_default() as usize
                                || c < data["header_columns"].as_u64().unwrap_or_default() as usize
                            {
                                cell.add_css_class("heading");
                            }
                            self.blocks(&cell, array(blocks));
                            grid.attach(&cell, c as i32, r as i32, 1, 1);
                        }
                    }
                    parent.append(&grid);
                }
                _ => (),
            }
        }
    }
}

pub(super) fn show(ui: &Rc<Workspace>) {
    if ui.current.borrow().is_null() {
        return;
    }
    if ui.layout.file_notes_toggle.is_visible() {
        ui.layout.file_notes_toggle.set_active(true);
    }
    if ui.layout.note_preview_tab.is_active() {
        ui.layout.note_write_tab.set_active(true);
    } else {
        ui.layout.note_preview_tab.set_active(true);
    }
}

/// Start in reading mode for articles and local embeds, leaving ordinary
/// links in the editor.
pub(super) fn opens_in_preview(note: &Value) -> bool {
    let body = str_value(&note["body"]);
    note["kind"] == "article"
        || (body.contains("![")
            && array(&note["links"])
                .iter()
                .filter_map(Value::as_str)
                .any(|id| {
                    body.contains(&format!("![[{id}"))
                        || body.contains(&format!("](commonplace:note/{id}"))
                }))
}

/// Use the note preview widgets for the entire answer, including its first
/// line. Only locally resolved source buttons can navigate to the library.
pub(super) fn reply(ui: &Rc<Workspace>, panel: &gtk::Box, source: &str) {
    while let Some(child) = panel.first_child() {
        panel.remove(&child);
    }
    let page = commonplace_core::markdown::reply(source);
    let preview = Preview {
        page: &page,
        ui,
        images: RefCell::default(),
    };
    preview.blocks(panel, array(&page["blocks"]));
}

pub(super) fn render(ui: &Rc<Workspace>) {
    if ui.current.borrow().is_null() {
        return;
    }
    let mut source = text(&ui.layout.editor);
    if matches!(
        ui.current.borrow()["kind"].as_str(),
        Some("memo" | "article")
    ) {
        let (title, rest) = source.split_once('\n').unwrap_or((&source, ""));
        // A first-line picture cannot be represented by the plain-text title.
        if !title.contains("![") {
            source = rest.to_owned();
        }
    }
    let core = ui.core.clone();
    let host = &ui.layout.note_preview;
    while let Some(child) = host.first_child() {
        host.remove(&child);
    }
    let panel = gtk::Box::new(Vertical, 12);
    let loading = gtk::Spinner::new();
    loading.start();
    panel.append(&loading);
    host.append(&panel);
    ui.layout.note_view.set_visible_child_name("preview");
    let handle = gio::spawn_blocking(move || call(&core, json!({"op":"markdown","body":source})));
    let ui = Rc::downgrade(ui);
    let panel = panel.downgrade();
    glib::spawn_future_local(async move {
        let result = handle.await;
        if let (Some(ui), Some(panel)) = (ui.upgrade(), panel.upgrade()) {
            panel.remove(&loading);
            match result {
                Ok(Ok(page)) => {
                    let preview = Preview {
                        page: &page,
                        ui: &ui,
                        images: RefCell::default(),
                    };
                    preview.blocks(&panel, array(&page["blocks"]));
                    preview.load_images();
                }
                Ok(Err(err)) => panel.append(&layout::label(&err, "secondary")),
                Err(_) => {
                    panel.append(&layout::label("Could not render this preview", "secondary"))
                }
            }
        }
    });
}
