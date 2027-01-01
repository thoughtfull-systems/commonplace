//! Markdown for streamed chat answers and resources for the live note editor.
use super::*;
use commonplace_core::markdown::{Id, editor::display::LinkTitle};
use gtk::Orientation::{Horizontal, Vertical};
use std::collections::HashMap;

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
    Formula(&'a str, bool),
}

struct Answer;

impl Answer {
    fn inlines<'a>(content: &'a [Value], parts: &mut Vec<Inline<'a>>) {
        for node in content {
            let data = &node["data"];
            let kind = str_value(&node["type"]);
            let url = str_value(&data["url"]);
            let target = str_value(&data["target"]);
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
                Self::inlines(array(data), parts);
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
                        Self::inlines(array(&data["content"]), parts);
                        url.to_owned()
                    } else {
                        let id = target.split('#').next().unwrap_or_default();
                        if data["label"].is_array() {
                            Self::inlines(array(&data["label"]), parts);
                        } else {
                            let label = data["label"]
                                .as_str()
                                .filter(|v| !v.is_empty())
                                .unwrap_or(id);
                            parts.push(Inline::Text(escape(label).to_string()));
                        }
                        format!("commonplace:note/{target}")
                    };
                    if address.starts_with("https://") || address.starts_with("http://") {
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
        label
    }

    fn paragraph(&self, parent: &gtk::Box, content: &[Value], heading: bool) {
        let mut parts = vec![];
        Self::inlines(content, &mut parts);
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
                line.insert(
                    &self.label(&format!("<tt>{}</tt>", escape(source)), false),
                    -1,
                );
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
            if let Inline::Formula(source, true) = part {
                parent.append(&self.label(&format!("<tt>{}</tt>", escape(source)), false));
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
                Some("math" | "diagram") => {
                    parent.append(
                        &self.label(&format!("<tt>{}</tt>", escape(str_value(data))), false),
                    );
                }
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

/// Only locally resolved source buttons can navigate to the library.
pub(super) fn reply(panel: &gtk::Box, source: &str) {
    while let Some(child) = panel.first_child() {
        panel.remove(&child);
    }
    let page = commonplace_core::markdown::reply(source);
    Answer.blocks(panel, array(&page["blocks"]));
}

/// The editor tracks requested embeds and discards results after a note switch.
pub(super) fn load_media(
    ui: &Workspace,
    editor: &editor_widget::EditorWidget,
    titles: &HashMap<Id, LinkTitle>,
    reload: bool,
) {
    use super::tables;
    use commonplace_core::markdown::editing::Drawing;
    use commonplace_core::markdown::editor::display::ImageSize;

    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let session = editor.session();
    let (generation, images) = editor.image_requests(reload);
    for id in images {
        let core = ui.core.clone();
        let weak = editor.downgrade();
        glib::spawn_future_local(async move {
            let Ok(_permit) = WORKERS.acquire().await else {
                return;
            };
            if weak
                .upgrade()
                .is_none_or(|e| !e.wants_image(generation, id))
            {
                return;
            }
            let file = gio::spawn_blocking(move || {
                files::thumbnail(&core, &id.to_string(), false, (1920, 1280))
            })
            .await;
            let texture = file.ok().flatten().map(|image| image.texture().upcast());
            if let Some(editor) = weak.upgrade() {
                editor.set_image(generation, id, texture);
            }
        });
    }
    let (_, drawings) = editor.drawing_requests();
    for drawing in drawings {
        let (kind, source) = match &drawing {
            Drawing::InlineMath(source) => ("inline", source),
            Drawing::DisplayMath(source) => ("display", source),
            Drawing::Diagram(source) => ("diagram", source),
            Drawing::Embed(_) => continue,
            Drawing::Table(table) => {
                let revision = editor.table_revision();
                let titles = titles.clone();
                let weak = editor.downgrade();
                let table = table.clone();
                glib::spawn_future_local(async move {
                    let Ok(_permit) = WORKERS.acquire().await else {
                        return;
                    };
                    if weak.upgrade().is_none_or(|e| {
                        !e.wants_drawing(session, &drawing) || e.table_revision() != revision
                    }) {
                        return;
                    }
                    let images = gio::spawn_blocking(move || {
                        let mut images = std::collections::HashMap::new();
                        let mut bytes = 0;
                        for (kind, source) in tables::drawings(&table) {
                            if images.len() >= 48 || bytes >= 12 * 1024 * 1024 {
                                break;
                            }
                            let key = tables::drawing_key(kind, &source);
                            if !images.contains_key(&key)
                                && let Ok(image) =
                                    commonplace_core::markdown::render_drawing(kind, &source)
                            {
                                bytes += image.png.len();
                                images.insert(key, image);
                            }
                        }
                        images
                    })
                    .await
                    .unwrap_or_default();
                    if let Some(editor) = weak.upgrade() {
                        editor.set_table(
                            session,
                            revision,
                            drawing,
                            tables::Refs { titles, images },
                        );
                    }
                });
                continue;
            }
        };
        let source = source.clone();
        let weak = editor.downgrade();
        glib::spawn_future_local(async move {
            let Ok(_permit) = WORKERS.acquire().await else {
                return;
            };
            if weak
                .upgrade()
                .is_none_or(|e| !e.wants_drawing(session, &drawing))
            {
                return;
            }
            let image = gio::spawn_blocking(move || {
                commonplace_core::markdown::render_drawing(kind, &source)
            })
            .await;
            let Some(editor) = weak
                .upgrade()
                .filter(|e| e.wants_drawing(session, &drawing))
            else {
                return;
            };
            let drawn = image
                .map_err(|_| "Drawing interrupted".to_owned())
                .and_then(|r| r.map_err(|e| e.to_string()))
                .and_then(|image| {
                    let size = ImageSize {
                        width: image.width,
                        height: image.height,
                    };
                    let texture =
                        gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(image.png))
                            .map_err(|e| e.to_string())?;
                    Ok((texture, size))
                });
            editor.set_drawing(session, drawing, drawn);
        });
    }
}
