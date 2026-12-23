//! Offline memo preview built from the shared Markdown parser and drawings.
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

struct Preview<'a> {
    page: &'a Value,
    ui: &'a Rc<Workspace>,
}

impl Preview<'_> {
    fn markup(&self, content: &[Value]) -> String {
        let mut out = String::new();
        use std::fmt::Write;
        for node in content {
            let data = &node["data"];
            let tag = match node["type"].as_str() {
                Some("strong") => "<b>",
                Some("emphasis") => "<i>",
                Some("strikethrough") => "<s>",
                Some("underline") => "<u>",
                Some("highlight") => "<span background=\"#edaf6d\" foreground=\"#21190e\">",
                _ => "",
            };
            if !tag.is_empty() {
                let closing = tag[1..].split([' ', '>']).next().unwrap();
                let _ = write!(out, "{tag}{}</{closing}>", self.markup(array(data)));
                continue;
            }
            let link = |url: &str, label: String| {
                if url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("commonplace:note/")
                {
                    format!("<a href=\"{}\">{label}</a>", escape(url))
                } else {
                    label
                }
            };
            match node["type"].as_str() {
                Some("code") => {
                    let _ = write!(out, "<tt>{}</tt>", escape(str_value(data)));
                }
                Some("soft-break") => out.push(' '),
                Some("hard-break") => out.push('\n'),
                Some("link") => out.push_str(&link(
                    str_value(&data["url"]),
                    self.markup(array(&data["content"])),
                )),
                Some("wiki-link" | "embed") => {
                    let target = str_value(&data["target"]);
                    let id = target.split('#').next().unwrap_or_default();
                    let title = self.page["titles"][id]
                        .as_str()
                        .filter(|title| !title.is_empty())
                        .unwrap_or(id);
                    let label = if let Some(text) = data["label"].as_str() {
                        escape(text).to_string()
                    } else if data["label"].is_array() {
                        self.markup(array(&data["label"]))
                    } else {
                        escape(title).to_string()
                    };
                    out.push_str(&link(&format!("commonplace:note/{target}"), label));
                }
                Some("image") => out.push_str(&escape(str_value(&data["alt"]))),
                Some("math") => {
                    let _ = write!(out, "<tt>{}</tt>", escape(str_value(&data["source"])));
                }
                _ => out.push_str(&escape(str_value(data))),
            }
        }
        out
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
                    ui.visit(id.split('#').next().unwrap_or(id));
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
        if !content.iter().any(|v| v["type"] == "math") {
            parent.append(&self.label(&self.markup(content), heading));
            return;
        }
        let flow = || {
            gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .column_spacing(4)
                .row_spacing(2)
                .max_children_per_line(100)
                .build()
        };
        let mut line = flow();
        for chunk in content.chunk_by(|a, b| a["type"] != "math" && b["type"] != "math") {
            let node = &chunk[0];
            if node["type"] == "math" {
                let data = &node["data"];
                let source = str_value(&data["source"]);
                if data["display"] == true {
                    if line.first_child().is_some() {
                        parent.append(&line);
                        line = flow();
                    }
                    parent.append(&self.draw("display", source));
                } else {
                    line.insert(&self.draw("inline", source), -1);
                }
            } else {
                line.insert(&self.label(&self.markup(chunk), heading), -1);
            }
        }
        if line.first_child().is_some() {
            parent.append(&line);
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

pub(super) fn render(ui: &Rc<Workspace>) {
    if ui.current.borrow().is_null() {
        return;
    }
    let mut source = text(&ui.layout.editor);
    if ui.current.borrow()["kind"] == "memo" {
        source = source
            .split_once('\n')
            .map(|(_, body)| body.to_owned())
            .unwrap_or_default();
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
                Ok(Ok(page)) => Preview {
                    page: &page,
                    ui: &ui,
                }
                .blocks(&panel, array(&page["blocks"])),
                Ok(Err(err)) => panel.append(&layout::label(&err, "secondary")),
                Err(_) => {
                    panel.append(&layout::label("Could not render this preview", "secondary"))
                }
            }
        }
    });
}
