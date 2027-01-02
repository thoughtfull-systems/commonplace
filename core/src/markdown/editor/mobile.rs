//! Compose keeps the native text field and its composition. A session owns the edit history,
//! raw Markdown and display rules across recompositions, including autosave notifications.
use super::{
    Body, Direction, Editor, ListKey, Selection, Unit,
    display::{LinkTitle, Look, Shape, Styled},
};
use crate::markdown::{
    Alignment, Id, ListTable,
    editing::{self, LinkTarget},
    markup::{self, Block, Inline},
};
use crate::markdown::{clipboard, spelling};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct SpellingMark {
    pub start: i32,
    pub end: i32,
    pub word: String,
}

#[cfg_attr(feature = "mobile", uniffi::export)]
pub fn spelling_marks(source: String, words: Vec<String>) -> Vec<SpellingMark> {
    let accepted = words.into_iter().collect();
    let offsets = Offsets::new(&source);
    spelling::base_dictionary()
        .misspellings(&source, &accepted)
        .into_iter()
        .map(|range| SpellingMark {
            start: offsets.0[range.start],
            end: offsets.0[range.end],
            word: source[range].to_owned(),
        })
        .collect()
}

#[cfg_attr(feature = "mobile", uniffi::export)]
pub fn spelling_choices(word: String) -> Vec<String> {
    spelling::base_dictionary()
        .suggestions(&word)
        .into_iter()
        .take(6)
        .collect()
}

#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct CopySelection {
    pub plain: String,
    pub markdown: String,
}

#[cfg_attr(feature = "mobile", derive(uniffi::Object))]
pub struct PasteAnchor {
    session: Arc<()>,
    target: super::EditTarget,
}

#[cfg_attr(feature = "mobile", derive(uniffi::Object))]
pub struct WritingSession(
    Mutex<Editor>,
    Mutex<HashMap<ListTable, Vec<WritingCell>>>,
    Arc<()>,
    Mutex<Option<(String, WritingView)>>,
);

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingStyle {
    pub start: i32,
    pub end: i32,
    pub look: Look,
}

/// Hidden syntax, live link labels and list markers all replace ranges of source.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct Substitution {
    pub start: i32,
    pub end: i32,
    pub label: String,
    pub styles: Vec<WritingStyle>,
    pub task: bool,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingIndent {
    pub start: i32,
    pub end: i32,
    pub prefix_end: i32,
    pub padding: i32,
    pub depth: i32,
    pub shaded: bool,
}

/// A path starts with row and column. Each nested level adds the index of the
/// table in the parent cell, then the inner row and column.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingCell {
    pub asset: Option<String>,
    pub path: Vec<i32>,
    pub label: String,
    pub header: bool,
    pub alignment: Alignment,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingTable {
    pub start: i32,
    pub end: i32,
    pub cursor: i32,
    pub last_line: i32,
    pub cells: Vec<WritingCell>,
}

/// A rendered slot is keyed by content, but its tap target always belongs to
/// the current UTF-16 source. The two keys can differ during an edit.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingDrawing {
    pub start: i32,
    pub end: i32,
    pub cursor: i32,
    pub last_line: i32,
    pub key: String,
    pub preview: Option<String>,
    pub block: bool,
    pub revealed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingView {
    pub drawings: Vec<WritingDrawing>,
    pub tables: Vec<WritingTable>,
    pub indents: Vec<WritingIndent>,
    pub styles: Vec<WritingStyle>,
    pub changes: Vec<Substitution>,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingResult {
    pub source: String,
    pub anchor: i32,
    pub head: i32,
    pub picker: Option<String>,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Enum))]
pub enum WritingKey {
    Enter,
    Continue,
    Indent,
    Outdent,
    MoveUp,
    MoveDown,
    Undo,
    Redo,
    Backspace,
    ForwardDelete,
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
    DeleteWordLeft,
    DeleteWordRight,
    Toggle,
    Link,
}

/// Map once per frame, even when hundreds of runs share the same paragraph.
struct Offsets(Vec<i32>);
impl Offsets {
    fn new(text: &str) -> Self {
        let mut at = 0;
        let mut units = Vec::with_capacity(text.len() + 1);
        for ch in text.chars() {
            units.extend(std::iter::repeat_n(at, ch.len_utf8()));
            at += ch.len_utf16() as i32;
        }
        units.push(at);
        Self(units)
    }
    fn style(&self, s: Styled) -> WritingStyle {
        WritingStyle {
            start: self.0[s.range.start],
            end: self.0[s.range.end],
            look: s.look,
        }
    }
    fn replacement(&self, range: Range<usize>, label: String, task: bool) -> Substitution {
        Substitution {
            start: self.0[range.start],
            end: self.0[range.end],
            label,
            styles: vec![],
            task,
        }
    }
}

fn byte(text: &str, at: i32) -> usize {
    let mut left = at.max(0) as usize;
    if text.is_ascii() {
        return left.min(text.len());
    }
    for (index, ch) in text.char_indices() {
        if left < ch.len_utf16() {
            return index;
        }
        left -= ch.len_utf16();
    }
    text.len()
}

#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingSelection {
    pub anchor: i32,
    pub head: i32,
}

fn positions(editor: &Editor) -> WritingSelection {
    let selection = editor.selection();
    let units = |at| {
        let prefix = &editor.text()[..at];
        if prefix.is_ascii() {
            at as i32
        } else {
            prefix.encode_utf16().count() as i32
        }
    };
    let anchor = units(selection.anchor);
    WritingSelection {
        anchor,
        head: if selection.is_empty() {
            anchor
        } else {
            units(selection.head)
        },
    }
}

fn result(editor: &Editor, picker: Option<Range<usize>>) -> WritingResult {
    let source = editor.text();
    let selection = positions(editor);
    WritingResult {
        source: source.to_owned(),
        anchor: selection.anchor,
        head: selection.head,
        picker: picker.map(|r| source[r].to_owned()),
    }
}

/// Flatten grids for UniFFI while keeping the same nested table order as cell selection.
fn project_cell(
    cells: &mut Vec<WritingCell>,
    path: Vec<i32>,
    blocks: &[Block],
    header: bool,
    alignment: Alignment,
    editor: &Editor,
) {
    let mut parts = Vec::new();
    let mut nested = 0;
    let mut pending: Vec<_> = blocks.iter().rev().collect();
    while let Some(block) = pending.pop() {
        match block {
            Block::Heading { content, .. } | Block::Paragraph(content) => {
                let mut text = content.clone();
                for span in &mut text {
                    if let Inline::WikiLink {
                        target,
                        label: None,
                    } = span
                        && let Ok(id) = target.parse()
                        && let Some(title) = editor.titles.get(&id)
                    {
                        target.clone_from(&title.markdown);
                    }
                }
                parts.push(markup::flatten_text(&text));
            }
            Block::Quote(children) => pending.extend(children.iter().rev()),
            Block::List { items, .. } => {
                pending.extend(items.iter().flat_map(|item| &item.blocks).rev())
            }
            Block::Table {
                rows,
                header_rows,
                header_columns,
                alignments,
            } => {
                for (row, items) in rows.iter().enumerate() {
                    for (column, blocks) in items.iter().enumerate() {
                        let mut inner = path.clone();
                        inner.extend([nested, row as i32, column as i32]);
                        let header = row < *header_rows || column < *header_columns;
                        project_cell(
                            cells,
                            inner,
                            blocks,
                            header,
                            alignments.get(column).copied().unwrap_or_default(),
                            editor,
                        );
                    }
                }
                nested += 1;
            }
            Block::Code { text, .. }
            | Block::Math(text)
            | Block::Diagram(text)
            | Block::Html(text) => parts.push(text.clone()),
            Block::Rule => parts.push("―".into()),
        }
    }
    let asset = match blocks {
        [Block::Math(source)] => Some(format!("display/{source}")),
        [Block::Diagram(source)] => Some(format!("diagram/{source}")),
        [Block::Paragraph(spans)] => match spans.as_slice() {
            [Inline::Math { source, display }] => Some(format!(
                "{}/{source}",
                if *display { "display" } else { "inline" }
            )),
            _ => None,
        },
        _ => None,
    };
    cells.push(WritingCell {
        asset,
        path,
        label: parts.join("\n"),
        header,
        alignment,
    });
}

fn media_key(source: &editing::Drawing) -> Option<String> {
    use editing::Drawing;
    Some(match source {
        Drawing::InlineMath(s) => format!("inline/{s}"),
        Drawing::DisplayMath(s) => format!("display/{s}"),
        Drawing::Diagram(s) => format!("diagram/{s}"),
        Drawing::Embed(id) => format!("image/{id}"),
        Drawing::Table(_) => return None,
    })
}

/// A pure operation. Rendering on a worker must never hold the writing session
/// mutex, even for a complicated diagram.
#[cfg_attr(feature = "mobile", uniffi::export)]
pub fn render_writing_drawing(key: String) -> WritingBitmap {
    let render = || {
        let (kind, source) = key.split_once('/').ok_or("Missing drawing type")?;
        if !matches!(kind, "inline" | "display" | "diagram") {
            return Err("Unknown drawing type".into());
        }
        crate::markdown::render_drawing(kind, source)
    };
    match std::panic::catch_unwind(render).unwrap_or_else(|_| Err("Drawing interrupted".into())) {
        Ok(image) => WritingBitmap {
            png: image.png,
            error: None,
        },
        Err(error) => WritingBitmap {
            png: Vec::new(),
            error: Some(error.to_string()),
        },
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingBitmap {
    pub png: Vec<u8>,
    pub error: Option<String>,
}

#[cfg_attr(feature = "mobile", uniffi::export)]
impl WritingSession {
    #[cfg_attr(feature = "mobile", uniffi::constructor)]
    pub fn new(source: String) -> Self {
        Self(
            Mutex::new(Editor::new(Body::detached(&source))),
            Mutex::default(),
            Arc::new(()),
            Mutex::default(),
        )
    }

    pub fn copy_range(&self, start: i32, end: i32) -> Option<CopySelection> {
        let e = self.0.lock().unwrap();
        let range = byte(e.text(), start)..byte(e.text(), end);
        if range.is_empty() {
            return None;
        }
        Some(CopySelection {
            plain: e.text()[range.clone()].to_owned(),
            markdown: clipboard::formatted_selection(e.text(), range),
        })
    }

    pub fn paste_anchor(&self, start: i32, end: i32) -> Option<Arc<PasteAnchor>> {
        let e = self.0.lock().unwrap();
        let range = byte(e.text(), start)..byte(e.text(), end);
        Some(Arc::new(PasteAnchor {
            session: self.2.clone(),
            target: e.edit_target_for(range)?,
        }))
    }

    pub fn accepts_clip(&self, anchor: Arc<PasteAnchor>) -> bool {
        Arc::ptr_eq(&self.2, &anchor.session) && self.0.lock().unwrap().can_paste(&anchor.target)
    }

    pub fn paste_clip(&self, anchor: Arc<PasteAnchor>, text: String) -> Option<WritingResult> {
        let mut editor = self.0.lock().unwrap();
        (Arc::ptr_eq(&self.2, &anchor.session) && editor.paste(&anchor.target, &text))
            .then(|| result(&editor, None))
    }

    pub fn targets(&self) -> Vec<String> {
        super::editor_targets(self.0.lock().unwrap().text())
    }

    pub fn titles(&self, names: HashMap<String, String>, archived: Vec<String>) {
        let mut editor = self.0.lock().unwrap();
        if editor.set_titles(
            names
                .into_iter()
                .filter_map(|(key, markdown)| {
                    Some((
                        key.parse().ok()?,
                        LinkTitle {
                            markdown: super::title_markdown(&markdown),
                            archived: archived.contains(&key),
                        },
                    ))
                })
                .collect(),
        ) {
            self.1.lock().unwrap().clear();
        }
    }

    /// Resolve against the current Markdown only when tapped. Mapping every cell
    /// back to source during caret movement would reparse a large table per cell.
    pub fn select_cell(&self, start: i32, path: Vec<i32>) -> Option<WritingResult> {
        if start < 0 {
            return None;
        }
        let mut e = self.0.lock().unwrap();
        let at = byte(e.text(), start);
        let block = e
            .parsed()
            .drawings
            .iter()
            .find(|d| d.range.start == at && matches!(d.drawing, editing::Drawing::Table(_)))?
            .range
            .clone();
        let [row, column, rest @ ..] = path.as_slice() else {
            return None;
        };
        let (triples, remainder) = rest.as_chunks::<3>();
        if !remainder.is_empty() || path.iter().any(|i| *i < 0) {
            return None;
        }
        let nested: Vec<_> = triples
            .iter()
            .map(|&[grid, row, column]| (grid as usize, row as usize, column as usize))
            .collect();
        e.select_table_cell(block, *row as usize, *column as usize, &nested)
            .then(|| result(&e, None))
    }

    /// Only publish dimensions after Compose has decoded the pixels. An async
    /// completion cannot introduce a drawing into a draft which no longer uses it.
    pub fn media_ready(&self, key: String, width: u32, height: u32, error: Option<String>) -> bool {
        let mut editor = self.0.lock().unwrap();
        let Some(source) = editor
            .parsed()
            .drawings
            .iter()
            .find(|d| media_key(&d.drawing).as_ref() == Some(&key))
            .map(|d| d.drawing.clone())
        else {
            return false;
        };
        use super::display::{ImageSize, Rendered};
        let size = ImageSize { width, height };
        if let editing::Drawing::Embed(id) = source {
            if width > 0 && height > 0 {
                editor.images.insert(id, size);
            } else {
                editor.images.remove(&id);
            }
        } else {
            let rendered = match error {
                Some(message) => Rendered::Error(message),
                None if width > 0 && height > 0 => Rendered::Image(size),
                _ => return false,
            };
            editor.set_drawing(source, rendered);
        }
        true
    }

    /// Synchronize even when the displayed runs can be reused: the next typing,
    /// drag or undo command still needs the directed selection. Compare against
    /// the last *displayed* range, not the session's already advanced caret.
    pub fn reuse_view(&self, previous_a: i32, previous_h: i32, anchor: i32, head: i32) -> bool {
        let mut editor = self.0.lock().unwrap();
        let selection = |a, h| {
            let anchor = byte(editor.text(), a);
            Selection {
                anchor,
                head: if a == h {
                    anchor
                } else {
                    byte(editor.text(), h)
                },
            }
        };
        let before = selection(previous_a, previous_h).range();
        let after = selection(anchor, head);
        if editor.selection() != after {
            editor.select(after.anchor, after.head);
        }
        editor.reveal_changes(&before, &after.range()).is_none()
    }

    pub fn show(&self, anchor: i32, head: i32, focused: bool) -> WritingView {
        self.project(&mut self.0.lock().unwrap(), anchor, head, focused)
    }

    /// Compare actual parsed runs, including markup changes a long way from
    /// the edit. Ordinary typing can reuse the phone's styled paragraphs
    /// without serializing every span and replacement through UniFFI.
    pub fn refresh_view(
        &self,
        anchor: i32,
        head: i32,
        focused: bool,
        reset: bool,
    ) -> WritingRefresh {
        let mut editor = self.0.lock().unwrap();
        let view = self.project(&mut editor, anchor, head, focused);
        let text = editor.text();
        let mut saved = self.3.lock().unwrap();
        let mut splice = None;
        if !reset && let Some((previous, old)) = saved.as_ref() {
            splice = literal_edit(previous, text).filter(|edit| old.rebases(&view, edit));
        }
        let full = splice.is_none().then(|| view.clone());
        *saved = Some((text.to_owned(), view));
        WritingRefresh { full, splice }
    }
}

impl WritingSession {
    fn project(&self, editor: &mut Editor, anchor: i32, head: i32, focused: bool) -> WritingView {
        let a = byte(editor.text(), anchor);
        let h = if anchor == head {
            a
        } else {
            byte(editor.text(), head)
        };
        if editor.selection() != (Selection { anchor: a, head: h }) {
            editor.select(a, h);
        }
        let outside = editor.text().len() + 1;
        let selection = if focused {
            editor.selection().range()
        } else {
            outside..outside
        };
        let view = editor.parsed().show(
            editor.text(),
            &selection,
            &mut |id| editor.titles.get(&id).map(|t| t.markdown.clone()),
            &mut |id| editor.images.get(&id).copied(),
            &mut |source| {
                if matches!(source, editing::Drawing::Table(_)) {
                    Some(super::display::Rendered::Table)
                } else {
                    editor.drawings.get(source).cloned()
                }
            },
            &mut |range, source| {
                editor
                    .previews
                    .iter()
                    .find(|p| p.range == *range && p.source == *source)
                    .and_then(|p| p.settled.clone())
            },
        );
        let units = Offsets::new(editor.text());
        let mut styles: Vec<_> = view.styles.into_iter().map(|s| units.style(s)).collect();
        // A generated title owns its entire source. Nested label syntax can only hide
        // outside that range. Sweep sorted ranges once instead of rescanning every link.
        let mut changes = Vec::new();
        let mut hidden = view.hidden.into_iter().peekable();
        for label in view.labels {
            while hidden.peek().is_some_and(|r| r.end <= label.range.start) {
                changes.push(units.replacement(hidden.next().unwrap(), String::new(), false));
            }
            while hidden.peek().is_some_and(|r| r.start < label.range.end) {
                hidden.next();
            }
            let local = Offsets::new(&label.text);
            let mut change = units.replacement(label.range, label.text, false);
            change.styles = label.styles.into_iter().map(|s| local.style(s)).collect();
            changes.push(change);
        }
        changes.extend(hidden.map(|r| units.replacement(r, String::new(), false)));
        for marker in view.markers {
            let (mark, task) = match marker.shape {
                Shape::Bullet(_) => ("•", false),
                Shape::TaskBox(true) => ("☑ ", true),
                Shape::TaskBox(false) => ("☐ ", true),
            };
            changes.push(units.replacement(marker.range, mark.to_owned(), task));
        }
        for range in &view.shaded {
            styles.push(units.style(Styled {
                range: range.clone(),
                look: Look::Code,
            }));
        }
        changes.sort_by_key(|r| r.start);
        // Compose accepts a single paragraph style per line. A quoted list item can
        // have indentation from three different sources, all measured before hiding syntax.
        let text = editor.text();
        let mut lines = std::collections::BTreeMap::new();
        let indent = |start: usize| {
            let end = text[start..]
                .find('\n')
                .map_or(text.len(), |n| start + n + 1);
            WritingIndent {
                start: units.0[start],
                end: units.0[end],
                prefix_end: units.0[start],
                padding: 0,
                depth: 0,
                shaded: false,
            }
        };
        for line in view.shaded {
            lines
                .entry(line.start)
                .or_insert_with(|| indent(line.start))
                .shaded = true;
        }
        for (line, columns) in view.pads {
            lines
                .entry(line.start)
                .or_insert_with(|| indent(line.start))
                .padding = columns as i32;
        }
        for quote in view.quotes {
            lines
                .entry(quote.line.start)
                .or_insert_with(|| indent(quote.line.start))
                .depth = quote.depth as i32;
        }
        for prefix in view.prefixes {
            lines
                .entry(prefix.start)
                .or_insert_with(|| indent(prefix.start))
                .prefix_end = units.0[prefix.end];
        }
        // Selection changes are frequent. Keep parsed labels for the visible tables
        // across frames, dropping grids removed from the document.
        let mut cache = self.1.lock().unwrap();
        let mut previous = std::mem::take(&mut *cache);
        let mut drawings = Vec::new();
        for drawing in &view.drawings {
            let Some(key) = media_key(&drawing.source) else {
                continue;
            };
            let error = match &drawing.rendered {
                Some(super::display::Rendered::Error(message)) => Some(message.clone()),
                _ => None,
            };
            drawings.push(WritingDrawing {
                start: units.0[drawing.range.start],
                end: units.0[drawing.range.end],
                cursor: units.0[drawing.cursor],
                last_line: units.0[drawing.last_line],
                key,
                preview: drawing.preview.as_ref().and_then(media_key),
                revealed: drawing.revealed,
                block: drawing.block,
                error,
            });
        }
        // Include unavailable embeds, so the platform can load them or show a
        // navigable placeholder. Table interiors belong to their grid.
        for item in &editor.parsed().drawings {
            let editing::Drawing::Embed(id) = item.drawing else {
                continue;
            };
            let key = format!("image/{id}");
            let image = view.images.iter().find(|image| image.range == item.range);
            let start = units.0[item.range.start];
            drawings.push(WritingDrawing {
                start,
                end: units.0[item.range.end],
                cursor: start,
                last_line: start,
                preview: image.map(|_| key.clone()),
                key,
                block: false,
                revealed: item.touches(&selection),
                error: None,
            });
        }
        for d in &drawings {
            if d.preview.is_some() && d.error.is_none() {
                changes.retain(|c| c.end <= d.start || c.start >= d.end);
                styles.retain(|s| s.end <= d.start || s.start >= d.end);
            }
        }
        let mut tables = Vec::new();
        for drawing in view.drawings.into_iter().filter(|d| d.collapsed()) {
            let editing::Drawing::Table(table) = drawing.source else {
                continue;
            };
            let cells = cache
                .entry(table.clone())
                .or_insert_with(|| {
                    if let Some(cells) = previous.remove(&table) {
                        return cells;
                    }
                    let mut cells = Vec::new();
                    for (row, columns) in table.rows.iter().enumerate() {
                        for (column, source) in columns.iter().enumerate() {
                            let alignment =
                                table.alignments.get(column).copied().unwrap_or_default();
                            let header = row < table.header_rows || column < table.header_columns;
                            project_cell(
                                &mut cells,
                                vec![row as i32, column as i32],
                                &markup::parse(source),
                                header,
                                alignment,
                                editor,
                            );
                        }
                    }
                    cells
                })
                .clone();
            let start = units.0[drawing.range.start];
            let end = units.0[drawing.range.end];
            changes.retain(|c| c.end <= start || c.start >= end);
            styles.retain(|s| s.end <= start || s.start >= end);
            lines.retain(|_, line| line.start < start || line.start >= end);
            tables.push(WritingTable {
                start,
                end,
                cells,
                cursor: units.0[drawing.cursor],
                last_line: units.0[drawing.last_line],
            });
        }
        WritingView {
            drawings,
            tables,
            styles,
            changes,
            indents: lines.into_values().collect(),
        }
    }
}

#[cfg_attr(feature = "mobile", uniffi::export)]
impl WritingSession {
    pub fn link_at(&self, at: i32) -> Option<String> {
        let editor = self.0.lock().unwrap();
        let text = editor.text();
        match editing::link_at(text, byte(text, at))? {
            LinkTarget::Note(id) => Some(id.to_string()),
            LinkTarget::NoteFragment(id, fragment) => Some(format!("{id}#{fragment}")),
            LinkTarget::Web(url) => Some(url),
        }
    }

    /// Apply the replacement supplied by the IME. Autocorrection and ongoing composition
    /// replace their precise range verbatim, even when the text contains delimiters.
    pub fn input(&self, from: i32, to: i32, typed: String, structural: bool) -> WritingResult {
        let mut e = self.0.lock().unwrap();
        let start = byte(e.text(), from);
        let end = if from == to {
            start
        } else {
            byte(e.text(), to)
        };
        if end < start {
            return result(&e, None);
        }
        if e.selection().range() != (start..end) {
            e.select(start, end);
        }
        let mut picker = None;
        if structural && typed == "\n" {
            e.newline(false);
        } else if structural && typed == "[[" {
            for _ in 0..2 {
                picker = e.type_text("[");
            }
        } else if structural {
            picker = e.type_text(&typed);
        } else {
            e.insert(&typed);
        }
        result(&e, picker)
    }

    /// Extend a double/triple-click from the original word or line, even
    /// after reversing direction. The editable text uses UTF-16 on Android.
    pub fn select_run(&self, origin: i32, to: i32, line: bool) -> WritingSelection {
        let mut editor = self.0.lock().unwrap();
        let at = byte(editor.text(), origin);
        let head = byte(editor.text(), to);
        let showing = editor.selection().range();
        let (range, unit) = if line {
            (editor.line_at(at), Unit::Line)
        } else {
            (editor.word_at(at), Unit::Word)
        };
        editor.select_by_unit(range, head, unit);
        editor.take_in_syntax(&showing);
        positions(&editor)
    }

    /// Compose sends source offsets for touch handles. Use the selection
    /// that produced the current display to include hidden closing syntax,
    /// just as a mouse drag in the GTK editor does.
    pub fn drag_selection(&self, anchor: i32, head: i32) -> Option<WritingResult> {
        let mut editor = self.0.lock().unwrap();
        let showing = editor.selection().range();
        let at = byte(editor.text(), anchor);
        let to = byte(editor.text(), head);
        editor.select(at, to);
        editor.take_in_syntax(&showing);
        (editor.selection().head != to).then(|| result(&editor, None))
    }

    /// Up/Down keep the original horizontal position even across short rows.
    /// Compose supplies the nearest source position in each shaped line.
    pub fn vertical_goal(&self) -> Option<f64> {
        self.0.lock().unwrap().goal()
    }

    pub fn vertical_move(&self, at: i32, goal: f64, extend: bool) -> WritingSelection {
        let mut editor = self.0.lock().unwrap();
        let offset = byte(editor.text(), at);
        editor.move_vertically(offset, goal, extend);
        positions(&editor)
    }

    /// Hardware navigation only changes two UTF-16 positions. Returning a
    /// whole draft here copies it through UniFFI for every repeated key.
    pub fn navigate(&self, key: WritingKey, extend: bool) -> Option<WritingSelection> {
        let mut editor = self.0.lock().unwrap();
        move_caret(&mut editor, key, extend).then(|| positions(&editor))
    }

    pub fn command(
        &self,
        key: WritingKey,
        extend: bool,
        at: i32,
        target: String,
        expected: String,
    ) -> Option<WritingResult> {
        let mut e = self.0.lock().unwrap();
        let handled = match key {
            WritingKey::Undo => e.undo(),
            WritingKey::Redo => e.redo(),
            WritingKey::Indent => e.table_key(false) || e.list_key(ListKey::Tab),
            WritingKey::Outdent => e.table_key(true) || e.list_key(ListKey::ShiftTab),
            WritingKey::MoveUp => e.list_key(ListKey::MoveUp),
            WritingKey::MoveDown => e.list_key(ListKey::MoveDown),
            WritingKey::Toggle => {
                let offset = byte(e.text(), at);
                e.toggle_task(offset)
            }
            WritingKey::Link => {
                let id = target.parse::<Id>().ok()?;
                let range = if at >= 0 {
                    let start = byte(e.text(), at);
                    start..start + expected.len()
                } else {
                    e.selection().range()
                };
                let expected = if at >= 0 {
                    expected
                } else {
                    e.selected_text().to_owned()
                };
                e.insert_link(range, &expected, id)
            }
            WritingKey::Left
            | WritingKey::Right
            | WritingKey::WordLeft
            | WritingKey::WordRight
            | WritingKey::Start
            | WritingKey::End => move_caret(&mut e, key, extend),
            WritingKey::DeleteWordLeft | WritingKey::DeleteWordRight => {
                let direction = if matches!(key, WritingKey::DeleteWordLeft) {
                    Direction::Back
                } else {
                    Direction::Forward
                };
                e.delete(Unit::Word, direction);
                true
            }
            WritingKey::Backspace => {
                e.backspace();
                true
            }
            WritingKey::ForwardDelete => {
                e.delete(Unit::Grapheme, Direction::Forward);
                true
            }
            WritingKey::Enter | WritingKey::Continue => {
                e.newline(matches!(key, WritingKey::Continue));
                true
            }
        };
        handled.then(|| result(&e, None))
    }
}

#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct WritingRefresh {
    pub full: Option<WritingView>,
    pub splice: Option<LiteralEdit>,
}

#[cfg_attr(feature = "mobile", derive(uniffi::Record))]
pub struct LiteralEdit {
    pub start: i32,
    pub old_end: i32,
    pub new_end: i32,
}

fn literal_edit(before: &str, after: &str) -> Option<LiteralEdit> {
    let prefix = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    if prefix == before.len() && prefix == after.len() {
        return None;
    }
    let start = before.floor_char_boundary(prefix);
    let tail = before[start..]
        .bytes()
        .rev()
        .zip(after[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = before.ceil_char_boundary(before.len() - tail);
    let new_end = after.len() - (before.len() - old_end);
    let units = before[..start].encode_utf16().count() as i32;
    Some(LiteralEdit {
        start: units,
        old_end: units + before[start..old_end].encode_utf16().count() as i32,
        new_end: units + after[start..new_end].encode_utf16().count() as i32,
    })
}

impl WritingView {
    fn rebases(&self, newer: &Self, edit: &LiteralEdit) -> bool {
        // Slots, hanging indents and link/checkbox hits carry extra source
        // coordinates. Rebuild them whenever the document changes.
        let simple =
            |v: &Self| v.drawings.is_empty() && v.tables.is_empty() && v.indents.is_empty();
        let shifted = |a: i32, b: i32, c: i32, d: i32| {
            if b <= edit.start {
                a == c && b == d
            } else {
                a >= edit.old_end && c - a == edit.new_end - edit.old_end && d - b == c - a
            }
        };
        simple(self)
            && simple(newer)
            && self.styles.len() == newer.styles.len()
            && self.changes.len() == newer.changes.len()
            && self.styles.iter().zip(&newer.styles).all(|(a, b)| {
                a.look != Look::Link && a.look == b.look && shifted(a.start, a.end, b.start, b.end)
            })
            && self.changes.iter().zip(&newer.changes).all(|(a, b)| {
                !a.task
                    && !b.task
                    && a.label == b.label
                    && a.styles == b.styles
                    && shifted(a.start, a.end, b.start, b.end)
            })
    }
}

fn move_caret(editor: &mut Editor, key: WritingKey, extend: bool) -> bool {
    let (unit, direction) = match key {
        WritingKey::Left => (Unit::Grapheme, Direction::Back),
        WritingKey::Right => (Unit::Grapheme, Direction::Forward),
        WritingKey::WordLeft => (Unit::Word, Direction::Back),
        WritingKey::WordRight => (Unit::Word, Direction::Forward),
        WritingKey::Start => (Unit::Text, Direction::Back),
        WritingKey::End => (Unit::Text, Direction::Forward),
        _ => return false,
    };
    editor.move_by(unit, direction, extend);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_motion_reuses_runs_until_it_exposes_syntax() {
        let source = "🧭 first words **strong** then $x$\n- [ ] tail";
        let session = WritingSession::new(source.into());
        session.show(3, 3, true);
        let moved = session.navigate(WritingKey::Right, true).unwrap();
        assert_eq!((moved.anchor, moved.head), (3, 4));
        assert!(session.reuse_view(3, 3, 3, 4));
        assert!(session.reuse_view(3, 4, 8, 3));
        assert_eq!(
            session.input(3, 8, "last".into(), true).source,
            source.replace("first", "last")
        );

        let session = WritingSession::new(source.into());
        for (a, b) in [
            (4, 6),
            (7, 16),
            (16, 21),
            (21, 26),
            (31, 32),
            (36, 38),
            (44, 4),
        ] {
            let before = session.show(a, a, true);
            let reuse = session.reuse_view(a, a, b, b);
            let after = session.show(b, b, true);
            if reuse {
                assert_eq!(before.changes, after.changes);
                assert_eq!(before.drawings, after.drawings);
            }
            if a == 7 || a == 21 {
                assert!(!reuse);
            }
        }
    }

    #[test]
    fn typing_rebases_literal_runs_but_rechecks_distant_markdown() {
        let e = WritingSession::new("one **thing**\n\nother".into());
        assert!(e.refresh_view(1, 1, true, true).full.is_some());
        let typed = e.input(1, 1, "🪴".into(), true);
        let patch = e
            .refresh_view(typed.head, typed.head, true, false)
            .splice
            .unwrap();
        assert_eq!((patch.start, patch.old_end, patch.new_end), (1, 1, 3));
        let changed = e.input(0, 0, "~~~\n".into(), false);
        assert!(
            e.refresh_view(changed.head, changed.head, true, false)
                .full
                .is_some()
        );
    }

    #[test]
    fn dragging_by_whole_words_or_lines_keeps_the_origin_when_reversed() {
        let e = WritingSession::new("our 🌱\none two three\nlast".to_owned());
        let word = e.select_run(11, 11, false);
        assert_eq!((word.anchor, word.head), (11, 14));
        let back = e.select_run(11, 7, false);
        assert_eq!((back.anchor, back.head), (14, 7));
        let line = e.select_run(11, 11, true);
        assert_eq!((line.anchor, line.head), (7, 21));
        let both = e.select_run(11, 0, true);
        assert_eq!((both.anchor, both.head), (21, 0));
    }

    #[test]
    fn touch_handles_include_hidden_syntax_in_both_directions() {
        let source = "🌱 some **task** end";
        let start = source.find("task").unwrap();
        let start = i32::try_from(source[..start].encode_utf16().count()).unwrap();
        let end = i32::try_from(source.encode_utf16().count()).unwrap();
        let e = WritingSession::new(source.to_owned());
        e.show(0, 0, true);
        let forward = e.drag_selection(0, start + 4).unwrap();
        assert_eq!((forward.anchor, forward.head), (0, start + 6));
        e.show(end, end, true);
        let backward = e.drag_selection(end, start).unwrap();
        assert_eq!((backward.anchor, backward.head), (end, start - 2));
        e.show(start, start, true);
        assert!(e.drag_selection(0, start + 4).is_none());
        assert!(
            e.command(WritingKey::Undo, false, -1, String::new(), String::new())
                .is_none()
        );
    }

    #[test]
    fn shared_zibaldone_examples_restore_source_and_directed_selection() {
        fn marked(source: &str, reversed: bool) -> WritingResult {
            let start = source.find('|').unwrap();
            let end = source.rfind('|').unwrap();
            let a = source[..start].encode_utf16().count() as i32;
            let b = source[..end].replace('|', "").encode_utf16().count() as i32;
            let (anchor, head) = if reversed { (b, a) } else { (a, b) };
            WritingResult {
                source: source.replace('|', ""),
                anchor,
                head,
                picker: None,
            }
        }
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../../../tests/fixtures/editor.json")).unwrap();
        for case in cases {
            let reverse = case["reverse"] == true;
            let before = marked(case["before"].as_str().unwrap(), reverse);
            let after = marked(case["after"].as_str().unwrap(), reverse);
            let e = WritingSession::new(before.source.clone());
            let view = e.show(before.anchor, before.head, true);
            if let Some(visible) = case["visible"].as_str() {
                let mut shown = before.source.clone();
                for change in view.changes.into_iter().rev() {
                    let start = byte(&before.source, change.start);
                    let end = byte(&before.source, change.end);
                    shown.replace_range(start..end, &change.label);
                }
                assert_eq!(shown, visible, "{case}");
            }
            let check = |actual: WritingResult, want: &WritingResult| {
                assert_eq!(
                    (actual.source.as_str(), actual.anchor, actual.head),
                    (want.source.as_str(), want.anchor, want.head),
                    "{case}"
                );
            };
            let action = case["key"].as_str().unwrap();
            let edit = if action == "TYPE" {
                e.input(
                    before.anchor.min(before.head),
                    before.anchor.max(before.head),
                    case["text"].as_str().unwrap().into(),
                    true,
                )
            } else {
                let key = match action {
                    "ENTER" => WritingKey::Enter,
                    "CONTINUE" => WritingKey::Continue,
                    "INDENT" => WritingKey::Indent,
                    "OUTDENT" => WritingKey::Outdent,
                    "MOVE_UP" => WritingKey::MoveUp,
                    "MOVE_DOWN" => WritingKey::MoveDown,
                    "BACKSPACE" => WritingKey::Backspace,
                    "DELETE_WORD_LEFT" => WritingKey::DeleteWordLeft,
                    "DELETE_WORD_RIGHT" => WritingKey::DeleteWordRight,
                    _ => panic!("Unrecognized test key {action}"),
                };
                command(&e, key)
            };
            check(edit, &after);
            check(command(&e, WritingKey::Undo), &before);
            check(command(&e, WritingKey::Redo), &after);
        }
    }

    #[test]
    fn math_and_diagrams_use_live_previews_and_keep_history_clean() {
        for (body, kind) in [
            ("🙂 before $x+y$ after\nend", "inline/"),
            ("$$\nx+y\n$$\nend", "display/"),
            ("~~~math\nx+y\n~~~\nend", "display/"),
            ("~~~mermaid\nflowchart LR\nx-->y\n~~~\nend", "diagram/"),
        ] {
            let session = WritingSession::new(body.into());
            let preview = |focused| session.show(-1, -1, focused).drawings.remove(0);
            let original = preview(false);
            assert!(original.preview.is_none());
            assert_eq!(original.block, kind != "inline/");
            assert!((original.start..original.end).contains(&original.cursor));
            assert!(original.last_line >= original.cursor);
            assert!(original.key.starts_with(kind));
            assert!(session.media_ready(original.key.clone(), 80, 32, None));
            let shown = preview(false);
            assert_eq!(shown.preview.as_ref(), Some(&original.key));
            assert!(!shown.revealed);
            let x = body.split_once('x').unwrap().0.encode_utf16().count() as i32;
            assert!(session.show(x, x, true).drawings[0].revealed);
            let new = session.input(x, x + 1, "z".into(), false);
            let pending = preview(false);
            assert_eq!(pending.preview, shown.preview);
            assert_ne!(pending.key, original.key);
            assert!(!session.media_ready(original.key, 30, 12, None));
            assert!(session.media_ready(pending.key, 0, 0, Some("bad expression".into())));
            let error = preview(false);
            assert_eq!(error.error.as_deref(), Some("bad expression"));
            assert!(new.source.contains('z'));
            assert_eq!(command(&session, WritingKey::Undo).source, body);
        }
    }

    #[test]
    fn embedded_images_share_targets_and_keep_utf16_offsets_and_links_on_failure() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        let source = format!("🙂 A ![[{id}|label]] B ![alt](commonplace:note/{id}) end");
        let session = WritingSession::new(source.clone());
        let unloaded = session.show(0, 0, true);
        assert_eq!(unloaded.drawings.len(), 2);
        let first = &unloaded.drawings[0];
        assert_eq!(first.start, 5);
        assert_eq!(session.link_at(first.start), Some(id.to_owned()));
        assert_eq!(first.key, unloaded.drawings[1].key);
        assert!(session.media_ready(first.key.clone(), 120, 80, None));
        for _ in 0..4 {
            let before = session.show(0, 0, true);
            assert!(
                before
                    .drawings
                    .iter()
                    .all(|d| d.preview.is_some() && !d.revealed)
            );
            let inside = session.show(first.start, first.start, true);
            assert!(inside.drawings[0].revealed && !inside.drawings[1].revealed);
            assert_eq!(inside.drawings[0].preview, Some(first.key.clone()));
        }
        assert!(session.media_ready(first.key.clone(), 0, 0, None));
        assert!(session.show(0, 0, true).drawings[0].preview.is_none());
        assert_eq!(
            session.link_at(unloaded.drawings[1].start),
            Some(id.to_owned())
        );
        session.input(
            0,
            source.encode_utf16().count() as i32,
            "another memo".into(),
            false,
        );
        assert!(!session.media_ready(first.key.clone(), 120, 80, None));
        assert!(session.show(0, 0, true).drawings.is_empty());
    }

    #[test]
    fn offline_renderer_and_fenced_table_cells_use_identical_source_keys() {
        let session = WritingSession::new("~~~table\n- - $x^2$\n  - math\n~~~\nend".into());
        let view = session.show(0, 0, false);
        assert!(view.drawings.is_empty());
        let key = view.tables[0].cells[0].asset.clone().unwrap();
        assert_eq!(key, "inline/x^2");
        assert!(render_writing_drawing(key).png.starts_with(b"\x89PNG"));
        assert!(
            render_writing_drawing("diagram/not a diagram".into())
                .error
                .is_some()
        );
    }

    #[test]
    fn failed_math_reveals_every_delimiter_and_only_a_new_draft_can_accept_another_render() {
        let session = WritingSession::new("before $x+$ and $y$ after".into());
        let start = session.show(0, 0, true);
        let key = start.drawings[0].key.clone();
        assert!(session.media_ready(key.clone(), 0, 0, Some("bad operand".into())));
        let failed = session.show(0, 0, true);
        let atom = &failed.drawings[0];
        assert_eq!(atom.error.as_deref(), Some("bad operand"));
        assert!(
            failed
                .changes
                .iter()
                .all(|change| change.start >= atom.end || change.end <= atom.start)
        );
        assert!(
            failed
                .styles
                .iter()
                .any(|s| matches!(s.look, Look::Error) && s.start == atom.start)
        );
        let other = WritingSession::new("another note".into());
        assert!(!other.media_ready(key, 120, 40, None));
        assert!(other.show(0, 0, false).drawings.is_empty());
    }

    #[test]
    fn quoted_embeds_enter_at_the_file_link_and_keep_their_literal_label() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        for embed in [
            format!("![[{id}|Lake]]"),
            format!("![🌻 lake](commonplace:note/{id})"),
        ] {
            let body = format!("> {embed}\n\nend");
            let session = WritingSession::new(body.clone());
            let shown = session.show(0, 0, false);
            let image = &shown.drawings[0];
            assert_eq!(image.start, 2);
            assert_eq!(image.end, 2 + embed.encode_utf16().count() as i32);
            assert_eq!(session.link_at(3), Some(id.into()));
            assert!(session.media_ready(image.key.clone(), 1200, 480, None));
            assert!(session.show(0, 0, true).drawings[0].preview.is_some());
            let editing = session.show(5, 5, true);
            assert!(editing.drawings[0].revealed);
            assert!(
                editing
                    .changes
                    .iter()
                    .all(|s| s.start >= image.end || s.end <= image.start)
            );
        }
    }

    #[test]
    fn grids_use_utf16_coordinates_and_reveal_the_selected_markdown() {
        let source = "🌳\n\n| h | other |\n|---|---:|\n| 🦉 | **a \\| b** |\n\nend";
        let session = WritingSession::new(source.into());
        let mut view = session.show(0, 0, true);
        let grid = view.tables.remove(0);
        assert_eq!((grid.start, grid.cursor), (4, 4));
        assert_eq!(grid.end, source.encode_utf16().count() as i32 - 5);
        assert_eq!(
            grid.last_line,
            source.split("| 🦉").next().unwrap().encode_utf16().count() as i32
        );
        assert_eq!(grid.cells.len(), 4);
        assert!(grid.cells[0].header);
        assert!(!grid.cells[3].header);
        assert_eq!(grid.cells[3].alignment, Alignment::Right);
        assert_eq!(grid.cells[3].label, "a | b");
        assert!(
            view.changes
                .iter()
                .all(|c| c.end <= grid.start || c.start >= grid.end)
        );
        let edit = session
            .select_cell(grid.start, grid.cells[3].path.clone())
            .unwrap();
        assert_eq!(
            &edit.source[byte(source, edit.anchor)..byte(source, edit.head)],
            "**a \\| b**"
        );
        assert!(session.show(edit.anchor, edit.head, true).tables.is_empty());
        let left = command(&session, WritingKey::Outdent);
        assert_eq!(
            &left.source[byte(&left.source, left.anchor)..byte(&left.source, left.head)],
            "🦉"
        );
        let undo = command(&session, WritingKey::Undo);
        assert_eq!(undo.source, source);
        assert_eq!((undo.anchor, undo.head), (edit.anchor, edit.head));
    }

    #[test]
    fn fenced_table_titles_refresh_while_the_markdown_stays_literal() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        let body = format!("~~~table\n- - [[{id}]]\n~~~\nend");
        let e = WritingSession::new(body.clone());
        assert_eq!(e.targets(), [id]);
        for title in ["First", "Updated"] {
            e.titles([(id.to_owned(), title.to_owned())].into(), vec![]);
            let grid = e.show(0, 0, false).tables.remove(0);
            assert_eq!(grid.cells[0].label, title);
            let edit = e
                .select_cell(grid.start, grid.cells[0].path.clone())
                .unwrap();
            assert_eq!(
                &body[edit.anchor as usize..edit.head as usize],
                format!("[[{id}]]")
            );
        }
    }

    #[test]
    fn mobile_nested_grid_paths_use_the_shared_cell_mapper() {
        let source =
            "~~~table header-columns=1\n- - outer\n  - | inner | value |\n    |---|---|\n~~~\nend";
        let session = WritingSession::new(source.into());
        let table = session.show(0, 0, false).tables.remove(0);
        assert!(table.cells.iter().any(|c| c.path == [0, 0] && c.header));
        let cell = table.cells.iter().find(|c| c.label == "value").unwrap();
        assert_eq!(cell.path, [0, 1, 0, 0, 1]);
        let edit = session.select_cell(table.start, cell.path.clone()).unwrap();
        assert_eq!(&source[edit.anchor as usize..edit.head as usize], "value");
        assert!(session.select_cell(table.start, vec![0, 1, 0]).is_none());
    }

    // Zibaldone's movement and deletion examples, exercised through the
    // same UTF-16 boundary as a physical keyboard on Android.
    #[test]
    fn word_navigation_and_deletion_follow_the_display_and_preserve_undo() {
        let e = WritingSession::new("🌿 one two, three".into());
        let run = |key, extend| {
            e.command(key, extend, -1, String::new(), String::new())
                .unwrap()
        };
        e.show(7, 7, true);
        assert_eq!(run(WritingKey::WordRight, false).head, 10);
        assert_eq!(run(WritingKey::WordRight, false).head, 17);
        assert_eq!(run(WritingKey::WordLeft, false).head, 12);
        let erased = run(WritingKey::DeleteWordLeft, false);
        assert_eq!((erased.source.as_str(), erased.head), ("🌿 one three", 7));
        assert_eq!(run(WritingKey::DeleteWordRight, false).source, "🌿 one ");
        assert_eq!(run(WritingKey::Undo, false).source, "🌿 one three");
        assert_eq!(run(WritingKey::Undo, false).head, 12);
        let back = run(WritingKey::Start, true);
        assert_eq!((back.anchor, back.head), (12, 0));
        let forward = run(WritingKey::End, true);
        assert_eq!((forward.anchor, forward.head), (12, 17));
    }

    #[test]
    fn short_visual_rows_preserve_horizontal_goal_until_the_next_nonvertical_edit() {
        let e = WritingSession::new("🌱 hello\nx\n12345678".into());
        e.show(7, 7, true);
        let row = e.vertical_move(10, 67.5, true);
        e.show(row.anchor, row.head, true);
        assert_eq!(e.vertical_goal(), Some(67.5));
        let last = e.vertical_move(16, 67.5, true);
        assert_eq!((last.anchor, last.head), (7, 16));
        e.vertical_move(10, 67.5, false);
        assert_eq!(e.vertical_goal(), Some(67.5));
        assert_eq!(command(&e, WritingKey::Left).head, 9);
        assert_eq!(e.vertical_goal(), None);
        e.vertical_move(16, 40.0, false);
        e.input(16, 16, "!".into(), false);
        assert_eq!(e.vertical_goal(), None);
    }

    #[test]
    fn utf16_clipboard_targets_follow_changes_and_belong_to_one_editor() {
        let text = "😀 **sample**";
        let e = WritingSession::new(text.into());
        let selected = e.copy_range(6, 9).unwrap();
        assert_eq!(selected.plain, "amp");
        assert_eq!(selected.markdown, "**amp**");
        let anchor = e.paste_anchor(5, 11).unwrap();
        let other = WritingSession::new(text.into());
        assert!(!other.accepts_clip(anchor.clone()));
        assert!(other.paste_clip(anchor.clone(), "changed".into()).is_none());
        e.input(0, 0, "Before ".into(), false);
        assert!(e.accepts_clip(anchor.clone()));
        let result = e.paste_clip(anchor.clone(), "example".into()).unwrap();
        assert_eq!(result.source, "Before 😀 **example**");
        assert!(!e.accepts_clip(anchor));
        assert_eq!(command(&e, WritingKey::Undo).source, "Before 😀 **sample**");
    }

    #[test]
    fn spelling_has_utf16_offsets_and_excludes_source() {
        let marks = spelling_marks("😀 speling and `speling`".into(), vec![]);
        assert_eq!(marks.len(), 1);
        assert_eq!((marks[0].start, marks[0].end), (3, 10));
        assert_eq!(marks[0].word, "speling");
        assert!(spelling_choices(marks[0].word.clone()).contains(&"spelling".into()));
    }

    fn command(e: &WritingSession, key: WritingKey) -> WritingResult {
        e.command(key, false, -1, String::new(), String::new())
            .unwrap()
    }

    #[test]
    fn compose_replacements_utf16_history_and_live_labels() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        let e = WritingSession::new("🌻 **abc**\n".into());
        assert!(e.show(0, 0, false).styles.iter().any(|s| s.start < s.end));
        let hidden = e.show(0, 0, true).changes;
        assert_eq!(
            hidden.iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(),
            [(3, 5), (8, 10)]
        );
        let showing = e.show(5, 8, true);
        assert!(showing.changes.is_empty());
        assert!(showing.styles.iter().any(|s| s.look == Look::Strong));
        let typed = e.input(5, 8, "=".into(), true);
        assert_eq!((typed.anchor, typed.head), (6, 9));
        assert_eq!(typed.source, "🌻 **=abc=**\n");
        let original = command(&e, WritingKey::Undo);
        assert_eq!((original.anchor, original.head), (5, 8));
        let open = e.input(11, 11, "[[".into(), true);
        assert_eq!(open.picker.as_deref(), Some("[["));
        let saved = e
            .command(WritingKey::Link, false, 11, id.into(), "[[".into())
            .unwrap();
        assert_eq!(saved.source, format!("🌻 **abc**\n[[{id}]]"));
        assert_eq!(e.targets(), [id]);
        assert_eq!(e.link_at(15).as_deref(), Some(id));
        e.titles([(id.to_owned(), "# **🦉**".into())].into(), vec![]);
        let label = e
            .show(0, 0, false)
            .changes
            .into_iter()
            .find(|c| c.start == 11)
            .unwrap();
        assert_eq!(label.label, "🦉");
        assert_eq!((label.styles[0].start, label.styles[0].end), (0, 2));
        assert_eq!(command(&e, WritingKey::Undo).source, open.source);
    }

    #[test]
    fn paragraph_indents_share_utf16_coordinates_with_the_text_field() {
        let e = WritingSession::new("🌱\n\n9. food\n10. tea\n\n> quote".into());
        let view = e.show(0, 0, false);
        let line = &view.indents[0];
        assert_eq!((line.start, line.prefix_end, line.end), (4, 7, 12));
        assert_eq!(line.padding, 1);
        assert_eq!(view.indents.last().unwrap().depth, 1);
    }

    #[test]
    fn ime_composition_is_literal_and_task_taps_keep_selection() {
        let e = WritingSession::new("- [ ] a\n🌷".into());
        let view = e.show(10, 10, true);
        let task = view.changes.iter().find(|r| r.task).unwrap();
        let checked = e
            .command(
                WritingKey::Toggle,
                false,
                task.start,
                String::new(),
                String::new(),
            )
            .unwrap();
        assert_eq!(checked.source, "- [x] a\n🌷");
        assert_eq!(checked.head, 10);
        assert_eq!(command(&e, WritingKey::Undo).source, "- [ ] a\n🌷");
        assert_eq!(e.input(8, 10, "**".into(), false).source, "- [ ] a\n**");
        assert_eq!(e.input(8, 10, "東京".into(), false).source, "- [ ] a\n東京");
        assert_eq!(
            e.input(10, 10, "\n".into(), true).source,
            "- [ ] a\n東京\n- [ ] "
        );
    }

    #[test]
    fn tab_commands_arrows_and_redo_keep_valid_boundaries() {
        let e = WritingSession::new("- a\n- b".into());
        e.show(7, 7, true);
        let indented = command(&e, WritingKey::Indent);
        assert_eq!(command(&e, WritingKey::Outdent).source, "- a\n- b");
        assert_eq!(command(&e, WritingKey::Undo).source, indented.source);
        assert_eq!(command(&e, WritingKey::Redo).source, "- a\n- b");
        assert_eq!(command(&e, WritingKey::Left).head, 6);
        assert_eq!(command(&e, WritingKey::Right).head, 7);
        assert_eq!(command(&e, WritingKey::Continue).source, "- a\n- b\n  ");
        let e = WritingSession::new("- a\n- b".into());
        e.show(2, 2, true);
        assert_eq!(command(&e, WritingKey::MoveDown).source, "- b\n- a");
        e.show(0, 0, true);
        assert_eq!(command(&e, WritingKey::ForwardDelete).source, " b\n- a");
    }

    #[test]
    fn toolbar_structural_edits_and_deletion_share_the_core_history() {
        let e = WritingSession::new("1. bread\n2. milk".into());
        e.show(11, 11, true);
        let moved = command(&e, WritingKey::MoveUp);
        assert_eq!(moved.source, "1. milk\n2. bread");
        assert_eq!(command(&e, WritingKey::Undo).source, "1. bread\n2. milk");
        e.show(16, 16, true);
        assert_eq!(
            command(&e, WritingKey::Enter).source,
            "1. bread\n2. milk\n3. "
        );
        assert_eq!(command(&e, WritingKey::Undo).source, "1. bread\n2. milk");
        let e = WritingSession::new("e\u{301}!".into());
        e.show(2, 2, true);
        assert_eq!(command(&e, WritingKey::Backspace).source, "!");
    }
}
