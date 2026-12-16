//! Zibaldone body syntax for Commonplace Markdown previews.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// The markdown options of the dialect that the note bodies specification defines. Zib's own
/// additions are found separately.
pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_MATH
}

/// A wikilink or embed in a body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WikiLink {
    /// The byte range of the whole link in the body, from `[[` or `![[` through `]]`.
    pub range: Range<usize>,
    pub embed: bool,
    pub target: String,
    /// The label, with its escapes removed, if the link has one.
    pub label: Option<String>,
}

/// The byte ranges of code spans, code blocks, and HTML, where Zib's additions don't apply.
pub(crate) fn code_ranges(body: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut block: Option<usize> = None;
    for (event, range) in Parser::new_ext(body, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock) => block = Some(range.start),
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                if let Some(start) = block.take() {
                    ranges.push(start..range.end);
                }
            }
            Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => ranges.push(range),
            _ => {}
        }
    }
    ranges
}

/// Every wikilink and embed in `body`, in order, outside code.
pub fn wikilinks(body: &str) -> Vec<WikiLink> {
    let code = code_ranges(body);
    let in_code = |at: usize| code.iter().any(|r| r.contains(&at));
    let bytes = body.as_bytes();
    let mut links = Vec::new();
    let mut at = 0;
    while let Some(found) = body[at..].find("[[") {
        let open = at + found;
        at = open + 2;
        if in_code(open) || (open > 0 && bytes[open - 1] == b'\\') {
            continue;
        }
        let Some((inner, close)) = scan_inner(body, open + 2) else {
            continue;
        };
        let embed = open > 0 && bytes[open - 1] == b'!' && !(open > 1 && bytes[open - 2] == b'\\');
        let Some(link) = read_inner(&inner) else {
            continue;
        };
        let start = if embed { open - 1 } else { open };
        links.push(WikiLink {
            range: start..close,
            embed,
            ..link
        });
        at = close;
    }
    links
}

/// The raw text between `[[` and the `]]` that ends it, and the byte after that `]]`.
fn scan_inner(body: &str, from: usize) -> Option<(String, usize)> {
    let bytes = body.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => return None,
            b'\\' if i + 1 < bytes.len() && matches!(bytes[i + 1], b'\\' | b']' | b'|') => i += 2,
            b']' if bytes.get(i + 1) == Some(&b']') => {
                return Some((body[from..i].to_owned(), i + 2));
            }
            _ => i += 1,
        }
    }
    None
}

/// Splits the inside of a wikilink at its first unescaped `|`, and removes escapes.
fn read_inner(inner: &str) -> Option<WikiLink> {
    let mut parts = [String::new(), String::new()];
    let mut part = 0;
    let mut has_label = false;
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some('\\' | ']' | '|')) => {
                parts[part].push(chars.next().expect("peeked"));
            }
            '|' if part == 0 => {
                part = 1;
                has_label = true;
            }
            _ => parts[part].push(c),
        }
    }
    let target = parts[0].trim();
    let id = target.split('#').next()?.trim();
    if !crate::storage::valid_id(id) {
        return None;
    }
    let target = target.to_owned();
    let label = has_label.then(|| parts[1].trim().to_owned());
    Some(WikiLink {
        range: 0..0,
        embed: false,
        target,
        label,
    })
}

/// What a run of `=` marks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    Underline,
    Highlight,
    Both,
}

impl Mark {
    fn from_len(len: usize) -> Option<Self> {
        match len {
            1 => Some(Self::Underline),
            2 => Some(Self::Highlight),
            3 => Some(Self::Both),
            _ => None,
        }
    }
}

/// A span that a pair of `=` runs marks, with the byte ranges of its opening and closing runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkedSpan {
    pub mark: Mark,
    pub open: Range<usize>,
    pub close: Range<usize>,
}

/// The underlines and highlights of `body`, paired within each block. A pair's runs lie in the
/// same element, such as a paragraph, an emphasis, or a link's text, so the marks of `==**a**==`
/// pair around the strong emphasis, but a pair never crosses an element's edge. The marks in a
/// wikilink's label pair among themselves, and code and math hold none.
pub fn marks(body: &str) -> Vec<MarkedSpan> {
    let links = wikilinks(body);
    let mut runs = Vec::new();
    let mut elements = vec![0];
    let mut next = 1;
    let mut in_code_block = false;
    for (event, range) in Parser::new_ext(body, options()).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                in_code_block |= matches!(tag, Tag::CodeBlock(_));
                elements.push(next);
                next += 1;
            }
            Event::End(end) => {
                in_code_block &= end != TagEnd::CodeBlock;
                elements.pop();
            }
            Event::Text(_) if !in_code_block => {
                let element = *elements.last().unwrap_or(&0);
                let start = runs.len();
                mark_runs(body, range, element, &mut runs);
                // Element numbers count up from 0, and wikilinks' count down from the top.
                for run in &mut runs[start..] {
                    if let Some(i) = links
                        .iter()
                        .position(|l| l.range.contains(&run.range.start))
                    {
                        run.element = usize::MAX - i;
                    }
                }
            }
            _ => {}
        }
    }
    pair_marks(runs)
}

/// A run of `=`, the element it lies in, and whether it can open and close a mark.
struct MarkRun {
    range: Range<usize>,
    element: usize,
    open: bool,
    close: bool,
}

/// Adds the runs of `=` in the `within` part of `text` to `runs`. The characters around `within`
/// decide whether a run at its edge opens or closes a mark, and whether a backslash escapes it.
fn mark_runs(text: &str, within: Range<usize>, element: usize, runs: &mut Vec<MarkRun>) {
    let bytes = text.as_bytes();
    let mut i = within.start;
    while i < within.end {
        if bytes[i] != b'=' {
            i += 1;
            continue;
        }
        let backslashes = bytes[..i].iter().rev().take_while(|b| **b == b'\\').count();
        if backslashes % 2 == 1 {
            i += 1;
            continue;
        }
        let start = i;
        while i < within.end && bytes[i] == b'=' {
            i += 1;
        }
        let before = text[..start].chars().next_back();
        let after = text[i..].chars().next();
        let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let punct = |c: Option<char>| c.is_some_and(|c| c.is_ascii_punctuation());
        let open = !space(after) && (!punct(after) || space(before) || punct(before));
        let close = !space(before) && (!punct(before) || space(after) || punct(after));
        runs.push(MarkRun {
            range: start..i,
            element,
            open,
            close,
        });
    }
}

/// Pairs runs of `=` of the same length in the same element, as `CommonMark` pairs `*`.
fn pair_marks(runs: Vec<MarkRun>) -> Vec<MarkedSpan> {
    let mut spans = Vec::new();
    let mut openers: Vec<MarkRun> = Vec::new();
    for run in runs {
        let len = run.range.len();
        let Some(mark) = Mark::from_len(len) else {
            continue;
        };
        let opener = openers
            .iter()
            .rposition(|o| o.range.len() == len && o.element == run.element);
        if run.close
            && let Some(pos) = opener
        {
            let open = openers.remove(pos).range;
            openers.truncate(pos);
            spans.push(MarkedSpan {
                mark,
                open,
                close: run.range,
            });
            continue;
        }
        if run.open {
            openers.push(run);
        }
    }

    spans.sort_by_key(|span| span.open.start);
    spans
}

/// Where the text of a table's column sits in its cells, as a pipe table's delimiter row says.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Alignment {
    /// The delimiter row says nothing, so the text sits at the start.
    #[default]
    None,
    Left,
    Center,
    Right,
}

/// A list table, as the note bodies specification defines it, or a pipe table read the same way.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ListTable {
    pub header_rows: usize,
    pub header_columns: usize,
    /// Each column's alignment, which only pipe tables set. Columns past its end sit at the start.
    pub alignments: Vec<Alignment>,
    /// Each row's cells, as markdown, padded with empty cells to the longest row.
    pub rows: Vec<Vec<String>>,
}

/// Reads a fenced `table` block from its info string and content, or `None` when its content
/// isn't a list of lists, so the block shows as code.
pub fn list_table(info: &str, content: &str) -> Option<ListTable> {
    let mut words = info.split_whitespace();
    if words.next() != Some("table") {
        return None;
    }
    let mut table = ListTable {
        header_rows: 1,
        header_columns: 0,
        alignments: Vec::new(),
        rows: Vec::new(),
    };
    for word in words {
        if let Some((name, value)) = word.split_once('=') {
            let Ok(value) = value.parse() else { continue };
            match name {
                "header-rows" => table.header_rows = value,
                "header-columns" => table.header_columns = value,
                _ => {}
            }
        }
    }
    let items = cell_items(content)?;
    table.rows = items
        .iter()
        .map(|row| {
            row.iter()
                .map(|item| cell_text(content, item.clone()))
                .collect()
        })
        .collect();
    let width = table.rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut table.rows {
        row.resize(width, String::new());
    }
    Some(table)
}

/// The byte range of each cell's list item in a list table's `content`, row by row, or `None` when
/// the content isn't a list of lists.
fn cell_items(content: &str) -> Option<Vec<Vec<Range<usize>>>> {
    let mut rows: Vec<Vec<Range<usize>>> = Vec::new();
    let mut depth = 0;
    let mut cell_start: Option<usize> = None;
    for (event, range) in Parser::new_ext(content, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::List(_)) => depth += 1,
            Event::End(TagEnd::List(_)) => depth -= 1,
            Event::Start(Tag::Item) if depth == 1 => rows.push(Vec::new()),
            Event::Start(Tag::Item) if depth == 2 => cell_start = Some(range.start),
            Event::End(TagEnd::Item) if depth == 2 => {
                let start = cell_start.take()?;
                rows.last_mut()?.push(start..range.end);
            }
            // Anything outside the list makes the block code. A row's content outside its list of
            // cells, such as a label, is ignored.
            Event::Start(_) | Event::Text(_) if depth == 0 => return None,
            _ => {}
        }
    }
    if rows.is_empty() || rows.iter().any(Vec::is_empty) {
        return None;
    }
    Some(rows)
}

/// A list item's markdown without its marker, with its continuation lines unindented to the
/// column where its content starts.
fn cell_text(content: &str, range: Range<usize>) -> String {
    let line_start = content[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let column = range.start - line_start;
    let item = &content[range];
    let marker = item.chars().next().map_or(0, char::len_utf8);
    let first = item[marker..].strip_prefix(' ').unwrap_or(&item[marker..]);
    let indent = column + marker + 1;
    let mut lines = first.lines();
    let mut out = lines.next().unwrap_or("").to_owned();
    for line in lines {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        out.push('\n');
        out.push_str(&line[spaces.min(indent)..]);
    }
    out.trim_end().to_owned()
}
