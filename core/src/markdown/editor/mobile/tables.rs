//! Keep the desktop grid's block order and formatting. Only the source cell path
//! crosses back on a tap; styled labels and drawing keys are display data.
use super::*;
use crate::markdown::note_uri_target;

#[derive(Default)]
struct Label {
    text: String,
    runs: Vec<Styled>,
}

impl Label {
    fn mark(&mut self, start: usize, look: Look) {
        if start < self.text.len() {
            self.runs.push(Styled {
                range: start..self.text.len(),
                look,
            });
        }
    }

    fn link(&mut self, target: &str, label: Option<&[Inline]>, editor: &Editor) {
        let start = self.text.len();
        let title = target
            .split('#')
            .next()
            .and_then(|s| s.trim().parse().ok())
            .and_then(|id: Id| editor.titles.get(&id));
        if let Some(label) = label {
            self.append(label, editor);
        } else {
            self.text.push_str(title.map_or(target, |t| &t.markdown));
        }
        if title.is_some_and(|t| t.archived) {
            self.mark(start, Look::Emphasis);
        }
        self.mark(start, Look::Link);
    }

    fn append(&mut self, spans: &[Inline], editor: &Editor) {
        for span in spans {
            let start = self.text.len();
            let (children, style) = match span {
                Inline::Strong(c) => (c, Look::Strong),
                Inline::Emphasis(c) => (c, Look::Emphasis),
                Inline::Strikethrough(c) => (c, Look::Strikethrough),
                Inline::Underline(c) => (c, Look::Underline),
                Inline::Highlight(c) => (c, Look::Highlight),
                Inline::Link { url, content } => {
                    if let Some(id) = note_uri_target(url) {
                        self.link(&id.to_string(), Some(content), editor);
                        continue;
                    }
                    (content, Look::Link)
                }
                Inline::WikiLink { target, label } => {
                    self.link(target, label.as_deref(), editor);
                    continue;
                }
                Inline::Embed { target, label } => {
                    let caption = label.as_ref().map(|s| [Inline::Text(s.clone())]);
                    self.link(target, caption.as_ref().map(|a| a.as_slice()), editor);
                    continue;
                }
                Inline::Code(code) => {
                    self.text.push_str(code);
                    self.mark(start, Look::Code);
                    continue;
                }
                Inline::Math { source, .. } => {
                    self.text.push_str(source);
                    self.mark(start, Look::Emphasis);
                    continue;
                }
                Inline::Text(text) | Inline::Image { alt: text, .. } => {
                    self.text.push_str(text);
                    continue;
                }
                Inline::SoftBreak | Inline::HardBreak => {
                    self.text.push(if matches!(span, Inline::HardBreak) {
                        '\n'
                    } else {
                        ' '
                    });
                    continue;
                }
            };
            self.append(children, editor);
            self.mark(start, style);
        }
    }
}

struct Cell<'a> {
    editor: &'a Editor,
    cells: &'a mut Vec<WritingCell>,
    path: Vec<i32>,
    parts: Vec<WritingBlock>,
    prefixes: Vec<String>,
    nested: i32,
}

impl Cell<'_> {
    fn append(&mut self, blocks: &[Block]) {
        for block in blocks {
            let mut label = Label::default();
            let mut asset = None;
            let mut grid = None;
            match block {
                Block::Heading { content, .. } => {
                    label.append(content, self.editor);
                    label.mark(0, Look::Strong);
                }
                Block::Paragraph(content) => {
                    label.append(content, self.editor);
                    if let [Inline::Math { source, display }] = content.as_slice() {
                        asset = Some(format!(
                            "{}/{source}",
                            if *display { "display" } else { "inline" }
                        ));
                    }
                }
                Block::Quote(children) => {
                    self.prefixes.push(">".into());
                    self.append(children);
                    self.prefixes.pop();
                    continue;
                }
                Block::List { start, items } => {
                    for (index, item) in items.iter().enumerate() {
                        let marker = match (item.checked, start) {
                            (Some(true), _) => "☑".into(),
                            (Some(false), _) => "☐".into(),
                            (None, Some(n)) => format!("{}.", n.saturating_add(index as u64)),
                            _ => "•".into(),
                        };
                        self.prefixes.push(marker);
                        self.append(&item.blocks);
                        self.prefixes.pop();
                    }
                    continue;
                }
                Block::Table {
                    rows,
                    header_rows,
                    header_columns,
                    alignments,
                } => {
                    grid = Some(self.nested);
                    for (row, columns) in rows.iter().enumerate() {
                        for (column, children) in columns.iter().enumerate() {
                            let mut path = self.path.clone();
                            path.extend([self.nested, row as i32, column as i32]);
                            project_cell(
                                self.cells,
                                path,
                                children,
                                row < *header_rows || column < *header_columns,
                                alignments.get(column).copied().unwrap_or_default(),
                                self.editor,
                            );
                        }
                    }
                    self.nested += 1;
                }
                Block::Math(text) | Block::Diagram(text) | Block::Code { text, .. } => {
                    label.text = text.trim_end().to_owned();
                    label.mark(0, Look::Monospace);
                    asset = match block {
                        Block::Math(_) => Some(format!("display/{text}")),
                        Block::Diagram(_) => Some(format!("diagram/{text}")),
                        _ => None,
                    };
                }
                Block::Html(text) => label.text.clone_from(text),
                Block::Rule => {}
            }
            let offsets = Offsets::new(&label.text);
            self.parts.push(WritingBlock {
                text: label.text,
                styles: label.runs.into_iter().map(|s| offsets.style(s)).collect(),
                prefixes: self.prefixes.clone(),
                asset,
                grid,
                rule: matches!(block, Block::Rule),
            });
            // Continuation blocks keep the indentation, but never repeat a bullet.
            for prefix in &mut self.prefixes {
                if prefix != ">" {
                    prefix.clear();
                }
            }
        }
    }
}

pub(super) fn project_cell(
    cells: &mut Vec<WritingCell>,
    path: Vec<i32>,
    blocks: &[Block],
    header: bool,
    alignment: Alignment,
    editor: &Editor,
) {
    let mut cell = Cell {
        cells,
        path,
        editor,
        parts: Vec::new(),
        prefixes: Vec::new(),
        nested: 0,
    };
    cell.append(blocks);
    cell.cells.push(WritingCell {
        path: cell.path,
        blocks: cell.parts,
        header,
        alignment,
    });
}

#[cfg(test)]
mod tests {
    use super::super::WritingSession;
    use super::*;

    #[test]
    fn headers_keep_nested_styles_and_utf16_links() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        let body = format!("| 🦉 **one *two*** | [[{id}]] |\n|---|---:|\n| `a` | ~~b~~ |\n\nend");
        let session = WritingSession::new(body.clone());
        session.titles(
            [(id.to_owned(), "Garden".to_owned())].into(),
            vec![id.to_owned()],
        );
        let grid = session.show(0, 0, false).tables.remove(0);
        let header = &grid.cells[0].blocks[0];
        assert_eq!(header.text, "🦉 one two");
        assert!(
            header
                .styles
                .iter()
                .any(|r| r.start == 3 && r.end == 10 && r.look == Look::Strong)
        );
        assert!(
            header
                .styles
                .iter()
                .any(|r| r.start == 7 && r.end == 10 && r.look == Look::Emphasis)
        );
        let link = &grid.cells[1].blocks[0];
        assert_eq!(link.text, "Garden");
        assert!(link.styles.iter().any(|r| r.look == Look::Link));
        assert!(link.styles.iter().any(|r| r.look == Look::Emphasis));
        assert_eq!(grid.cells[2].blocks[0].styles[0].look, Look::Code);
        assert_eq!(grid.cells[3].blocks[0].styles[0].look, Look::Strikethrough);
        assert_eq!(
            session.select_cell(grid.start, vec![0, 0]).unwrap().source,
            body
        );
    }

    #[test]
    fn mixed_cells_keep_block_order_prefixes_and_all_drawing_keys() {
        let body = r#"~~~table
- - # Supplies

    > 3. [x] seeds
    > 4. pots

    $x^2$

    ```mermaid
    graph LR
    a-->b
    ```

    | inside | row |
    |---|---|

    after
~~~
end"#;
        let session = WritingSession::new(body.into());
        let grid = session.show(0, 0, false).tables.remove(0);
        let cell = grid.cells.iter().find(|c| c.path == [0, 0]).unwrap();
        let parts = &cell.blocks;
        assert_eq!(parts[0].text, "Supplies");
        assert_eq!(parts[0].styles[0].look, Look::Strong);
        assert_eq!(parts[1].prefixes, [">", "☑"]);
        assert_eq!(parts[2].prefixes, [">", "4."]);
        assert_eq!(parts[3].asset.as_deref(), Some("inline/x^2"));
        assert!(
            parts[4]
                .asset
                .as_ref()
                .unwrap()
                .starts_with("diagram/graph LR")
        );
        assert_eq!(parts[5].grid, Some(0));
        assert_eq!(parts[6].text, "after");
        assert_eq!(grid.cells[0].path, [0, 0, 0, 0, 0]);
    }

    #[test]
    fn mixed_math_stays_italic_and_a_hard_break_stays_a_line_break() {
        let mut label = Label::default();
        let session = WritingSession::new(String::new());
        label.append(
            &[
                Inline::Text("before ".into()),
                Inline::Math {
                    source: "y".into(),
                    display: false,
                },
                Inline::HardBreak,
                Inline::Highlight(vec![Inline::Text("after".into())]),
            ],
            &session.0.lock().unwrap(),
        );
        assert_eq!(label.text, "before y\nafter");
        assert_eq!(label.runs[0].look, Look::Emphasis);
        assert_eq!(label.runs[1].look, Look::Highlight);
    }
}
