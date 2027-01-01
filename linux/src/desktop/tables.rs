//! Native Markdown grids for pipe and fenced list tables in the live editor.

use std::collections::HashMap;
use std::fmt::Write as _;

use adw::prelude::*;
use commonplace_core::markdown::editor::display::LinkTitle;
use commonplace_core::markdown::markup::{self, Block, Inline, Item};
use commonplace_core::markdown::{Alignment, Id, Image, ListTable, note_uri_target};
use gtk::{gdk, glib, graphene};

/// The widest a column's text grows before it wraps, in characters.
const COLUMN_CHARS: i32 = 40;
/// The widest a diagram in a cell draws, in pixels.
const MAX_DIAGRAM_WIDTH: i32 = 480;

/// Resources for table cells: linked note titles and their archive states, and drawings by
/// `drawing_key`.
#[derive(Default)]
pub struct Refs {
    pub titles: HashMap<Id, LinkTitle>,
    pub images: HashMap<String, Image>,
}

/// The key of a drawing in `Refs::images`.
pub fn drawing_key(kind: &str, source: &str) -> String {
    format!("{kind}/{source}")
}

/// The math and diagrams in `table`'s cells, nested tables included, which the core draws. Math
/// draws when it's a paragraph of its own; inside a line of text it shows its source.
pub fn drawings(table: &ListTable) -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    for cell in table.rows.iter().flatten() {
        collect(&markup::parse(cell), &mut found);
    }
    found
}

fn collect(blocks: &[Block], found: &mut Vec<(&'static str, String)>) {
    for block in blocks {
        match block {
            Block::Math(source) => found.push(("display", source.clone())),
            Block::Diagram(source) => found.push(("diagram", source.clone())),
            Block::Paragraph(inlines) => found.extend(lone_math(inlines)),
            Block::Quote(blocks) => collect(blocks, found),
            Block::List { items, .. } => {
                for item in items {
                    collect(&item.blocks, found);
                }
            }
            Block::Table { rows, .. } => {
                for cell in rows.iter().flatten() {
                    collect(cell, found);
                }
            }
            _ => {}
        }
    }
}

/// The math that a paragraph holds and nothing else.
fn lone_math(inlines: &[Inline]) -> Option<(&'static str, String)> {
    let [Inline::Math { source, display }] = inlines else {
        return None;
    };
    Some((if *display { "display" } else { "inline" }, source.clone()))
}

/// A drawing the core made, or `None` when it couldn't, so the source shows instead.
fn picture(kind: &str, source: &str, refs: &Refs) -> Option<gtk::Widget> {
    let image = refs.images.get(&drawing_key(kind, source))?;
    let texture = gdk::Texture::from_bytes(&glib::Bytes::from(&image.png)).ok()?;
    let picture = gtk::Picture::for_paintable(&texture);
    picture.set_can_shrink(true);
    picture.set_halign(gtk::Align::Start);
    let (width, height) = (f64::from(image.width), f64::from(image.height));
    let scale = match kind {
        "diagram" => (f64::from(MAX_DIAGRAM_WIDTH) / width).min(1.0),
        _ => crate::desktop::editor_widget::math_scale(&picture),
    };
    #[allow(clippy::cast_possible_truncation)]
    let (width, height) = (
        (width * scale).round() as i32,
        (height * scale).round() as i32,
    );
    picture.set_size_request(width, height);
    // The texture is twice the size the picture shows at, for sharp text, and a picture's natural
    // size is its texture's. Held to its width, the picture takes the height that fits it.
    let clamp = adw::Clamp::builder()
        .maximum_size(width)
        .tightening_threshold(width)
        .halign(gtk::Align::Start)
        .child(&picture)
        .build();
    Some(clamp.upcast())
}

/// A grid of `table`'s cells, showing what they link to and the drawings from `refs`.
pub fn widget(table: &ListTable, refs: &Refs) -> gtk::Widget {
    let rows = table
        .rows
        .iter()
        .map(|row| row.iter().map(|cell| markup::parse(cell)).collect());
    let rows = rows.collect::<Vec<_>>();
    grid(
        &rows,
        table.header_rows,
        table.header_columns,
        &table.alignments,
        refs,
    )
}

/// A cell of a table: its row and column, then, for a cell of a table inside that cell, which table
/// it is among those directly in the cell, and its row and column, and so on, as
/// `body::table_cell_source` takes them.
pub type CellPath = (usize, usize, Vec<(usize, usize, usize)>);

/// The cell of the table `table` that holds `point`, in `relative_to`'s coordinates.
pub fn cell_at(
    table: &gtk::Widget,
    relative_to: &gtk::Widget,
    point: &graphene::Point,
) -> Option<CellPath> {
    let grid = table.downcast_ref::<gtk::Grid>()?;
    let contains = |widget: &gtk::Widget| {
        widget
            .compute_bounds(relative_to)
            .is_some_and(|bounds| bounds.contains_point(point))
    };
    if !contains(table) {
        return None;
    }
    let mut child = grid.first_child();
    while let Some(cell) = child {
        child = cell.next_sibling();
        if !contains(&cell) {
            continue;
        }
        let (column, row, _, _) = grid.query_child(&cell);
        let (row, column) = (usize::try_from(row).ok()?, usize::try_from(column).ok()?);
        let mut nested = Vec::new();
        let mut tables = (0..).zip(nested_tables(&cell));
        if let Some((index, inner)) = tables.find(|(_, inner)| contains(inner))
            && let Some((inner_row, inner_column, deeper)) = cell_at(&inner, relative_to, point)
        {
            nested.push((index, inner_row, inner_column));
            nested.extend(deeper);
        }
        return Some((row, column, nested));
    }
    None
}

fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
}

/// Collect direct table descendants through quote and list containers, stopping at each grid.
fn nested_tables(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut tables = Vec::new();
    for child in children(widget) {
        if child.has_css_class("cp-table") {
            tables.push(child);
        } else {
            tables.extend(nested_tables(&child));
        }
    }
    tables
}

fn grid(
    rows: &[Vec<Vec<Block>>],
    header_rows: usize,
    header_columns: usize,
    alignments: &[Alignment],
    refs: &Refs,
) -> gtk::Widget {
    let grid = gtk::Grid::new();
    grid.add_css_class("cp-table");
    for (row, cells) in (0..).zip(rows) {
        for (column, blocks) in (0..).zip(cells) {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 6);
            cell.add_css_class("cp-table-cell");
            cell.set_hexpand(true);
            let header = usize::try_from(row).is_ok_and(|r| r < header_rows)
                || usize::try_from(column).is_ok_and(|c| c < header_columns);
            if header {
                cell.add_css_class("cp-table-header");
            }
            append_blocks(&cell, blocks, refs);
            let alignment = usize::try_from(column).ok().and_then(|c| alignments.get(c));
            align(&cell, alignment.copied().unwrap_or_default());
            grid.attach(&cell, column, row, 1, 1);
        }
    }
    grid.upcast()
}

/// Places the blocks of a cell to follow its column's alignment, with each line of their text too.
fn align(cell: &gtk::Box, alignment: Alignment) {
    let (halign, xalign, justify) = match alignment {
        Alignment::None | Alignment::Left => return,
        Alignment::Center => (gtk::Align::Center, 0.5, gtk::Justification::Center),
        Alignment::Right => (gtk::Align::End, 1.0, gtk::Justification::Right),
    };
    for child in children(cell.upcast_ref()) {
        child.set_halign(halign);
        if let Some(label) = child.downcast_ref::<gtk::Label>() {
            label.set_xalign(xalign);
            label.set_justify(justify);
        }
    }
}

fn append_blocks(container: &gtk::Box, blocks: &[Block], refs: &Refs) {
    for block in blocks {
        container.append(&block_widget(block, refs));
    }
}

fn block_widget(block: &Block, refs: &Refs) -> gtk::Widget {
    match block {
        Block::Paragraph(inlines) => lone_math(inlines)
            .and_then(|(kind, source)| picture(kind, &source, refs))
            .unwrap_or_else(|| text(&markup_of(inlines, refs)).upcast()),
        Block::Heading { content, .. } => {
            text(&format!("<b>{}</b>", markup_of(content, refs))).upcast()
        }
        Block::Quote(blocks) => {
            let quote = gtk::Box::new(gtk::Orientation::Vertical, 6);
            quote.add_css_class("cp-table-quote");
            append_blocks(&quote, blocks, refs);
            quote.upcast()
        }
        Block::List { start, items } => list(*start, items, refs),
        Block::Diagram(source) if let Some(drawn) = picture("diagram", source, refs) => drawn,
        Block::Math(source) if let Some(drawn) = picture("display", source, refs) => drawn,
        Block::Code { text: source, .. } | Block::Diagram(source) | Block::Math(source) => {
            let label = text(&glib::markup_escape_text(source.trim_end()));
            label.add_css_class("monospace");
            label.add_css_class("cp-table-code");
            label.upcast()
        }
        Block::Table {
            header_rows,
            header_columns,
            alignments,
            rows,
        } => grid(rows, *header_rows, *header_columns, alignments, refs),
        Block::Rule => gtk::Separator::new(gtk::Orientation::Horizontal).upcast(),
        Block::Html(html) => text(&glib::markup_escape_text(html)).upcast(),
    }
}

fn list(start: Option<u64>, items: &[Item], refs: &Refs) -> gtk::Widget {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    for (number, item) in (start.unwrap_or(1)..).zip(items) {
        let marker = match (item.checked, start) {
            (Some(true), _) => "☑".to_owned(),
            (Some(false), _) => "☐".to_owned(),
            (None, Some(_)) => format!("{number}."),
            (None, None) => "•".to_owned(),
        };
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(
            &gtk::Label::builder()
                .label(marker)
                .valign(gtk::Align::Start)
                .build(),
        );
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        append_blocks(&content, &item.blocks, refs);
        row.append(&content);
        list.append(&row);
    }
    list.upcast()
}

/// A label for Pango markup that wraps within its column.
fn text(markup: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(markup)
        .use_markup(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(COLUMN_CHARS)
        .xalign(0.0)
        .build()
}

/// Inline markdown as Pango markup.
fn markup_of(inlines: &[Inline], refs: &Refs) -> String {
    let mut out = String::new();
    for inline in inlines {
        write_inline(&mut out, inline, refs);
    }
    out
}

fn write_inline(out: &mut String, inline: &Inline, refs: &Refs) {
    let mut wrapped = |open: &str, close: &str, inlines: &[Inline]| {
        let _ = write!(out, "{open}{}{close}", markup_of(inlines, refs));
    };
    match inline {
        Inline::Text(text) => out.push_str(&glib::markup_escape_text(text)),
        Inline::Code(code) => {
            let _ = write!(out, "{CODE}{}</span>", glib::markup_escape_text(code));
        }
        Inline::Math { source, .. } => {
            let _ = write!(out, "<i>{}</i>", glib::markup_escape_text(source));
        }
        Inline::Emphasis(inlines) => wrapped("<i>", "</i>", inlines),
        Inline::Strong(inlines) => wrapped("<b>", "</b>", inlines),
        Inline::Strikethrough(inlines) => wrapped("<s>", "</s>", inlines),
        Inline::Underline(inlines) => wrapped("<u>", "</u>", inlines),
        Inline::Highlight(inlines) => {
            wrapped(
                "<span background=\"#f5d42e\" bgalpha=\"45%\">",
                "</span>",
                inlines,
            );
        }
        Inline::Link { url, content } => {
            if let Some(target) = note_uri_target(url) {
                note_link(
                    out,
                    &target.to_string(),
                    Some(markup_of(content, refs)),
                    refs,
                );
            } else {
                wrapped(LINK, "</span>", content);
            }
        }
        Inline::Image { alt, .. } => out.push_str(&glib::markup_escape_text(alt)),
        Inline::WikiLink { target, label } => {
            note_link(
                out,
                target,
                label.as_ref().map(|label| markup_of(label, refs)),
                refs,
            );
        }
        Inline::Embed { target, label } => {
            note_link(
                out,
                target,
                label
                    .as_ref()
                    .map(|label| glib::markup_escape_text(label).into()),
                refs,
            );
        }
        Inline::SoftBreak => out.push(' '),
        Inline::HardBreak => out.push('\n'),
    }
}

fn note_link(out: &mut String, target: &str, label: Option<String>, refs: &Refs) {
    let id = target
        .split('#')
        .next()
        .unwrap_or_default()
        .trim()
        .parse()
        .ok();
    let title = id.and_then(|id: Id| refs.titles.get(&id));
    let label = label.unwrap_or_else(|| {
        title.map_or_else(
            || glib::markup_escape_text(target).into(),
            |title| glib::markup_escape_text(&title.markdown).into(),
        )
    });
    let (open, close) = if title.is_some_and(|title| title.archived) {
        ("<i>", "</i>")
    } else {
        ("", "")
    };
    let _ = write!(out, "{LINK}{open}{label}{close}</span>");
}

/// The look of inline code, as in the editor.
const CODE: &str = "<span font_family=\"monospace\" background=\"#808080\" bgalpha=\"15%\">";
/// The look of links, as in the editor.
const LINK: &str = "<span foreground=\"#3584e4\" underline=\"single\">";
