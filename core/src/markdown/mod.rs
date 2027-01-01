//! Render the Markdown dialect shared with Zibaldone for both clients.
pub(crate) mod body;
pub use body::{Alignment, Id, ListTable, note_uri_target};
pub use render::{Image, math_scale};
pub mod clipboard;
pub mod editing;
pub mod editor;
mod pipe_tables;
pub mod spelling;
pub(crate) use body::wikilinks;
mod lists;
pub use lists::{ListKey, list_edit};
pub mod markup;
mod render;

use crate::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use markup::{Block, Inline};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Render a single formula or diagram while a note is being edited.
pub fn render_drawing(kind: &str, source: &str) -> Result<render::Image> {
    if source.len() > 48 * 1024 {
        return Err("Drawing source is too large".into());
    }
    if kind == "diagram" {
        render::mermaid_svg(source)
    } else {
        render::math_svg(source, kind == "display")
    }
    .and_then(|svg| render::rasterize(&svg))
}

/// Chat can reparse a partial answer on every stream update. Keep this
/// independent of the note index, attachment loading and diagram rendering.
pub fn reply(source: &str) -> Value {
    json!({"blocks":markup::parse(source)})
}

pub(crate) fn preview(source: &str, titles: BTreeMap<String, String>) -> Result<Value> {
    let blocks = markup::parse(source);
    let mut drawings = Drawings::default();
    drawings.blocks(&blocks);
    Ok(json!({"blocks":blocks,"drawings":drawings.images,"titles":titles}))
}

#[derive(Default)]
struct Drawings {
    images: BTreeMap<String, Value>,
    bytes: usize,
}

impl Drawings {
    fn blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            match block {
                Block::Math(source) => self.draw("display", source),
                Block::Diagram(source) => self.draw("diagram", source),
                Block::Heading { content, .. } | Block::Paragraph(content) => self.inlines(content),
                Block::Quote(blocks) => self.blocks(blocks),
                Block::List { items, .. } => {
                    for item in items {
                        self.blocks(&item.blocks);
                    }
                }
                Block::Table { rows, .. } => {
                    for cells in rows {
                        for blocks in cells {
                            self.blocks(blocks);
                        }
                    }
                }
                _ => (),
            }
        }
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        for inline in inlines {
            match inline {
                Inline::Math { source, display } => {
                    self.draw(if *display { "display" } else { "inline" }, source)
                }
                Inline::Emphasis(inlines)
                | Inline::Strong(inlines)
                | Inline::Strikethrough(inlines)
                | Inline::Underline(inlines)
                | Inline::Highlight(inlines)
                | Inline::Link {
                    content: inlines, ..
                }
                | Inline::WikiLink {
                    label: Some(inlines),
                    ..
                } => self.inlines(inlines),
                _ => (),
            }
        }
    }

    fn draw(&mut self, kind: &str, source: &str) {
        if self.images.len() >= 48 || self.bytes >= 12 * 1024 * 1024 || source.len() > 48 * 1024 {
            return;
        }
        let key = format!("{kind}/{source}");
        if self.images.contains_key(&key) {
            return;
        }
        let outcome = render_drawing(kind, source);
        match outcome {
            Ok(img) => {
                self.bytes += img.png.len();
                self.images.insert(
                    key,
                    json!({"png":STANDARD.encode(img.png), "width":img.width, "height":img.height}),
                );
            }
            Err(error) => {
                self.images.insert(key, json!({"error":error.to_string()}));
            }
        }
    }
}

/// Apply an editor key using the UTF-16 offsets expected by Android text fields.
#[cfg(feature = "mobile")]
#[uniffi::export]
pub fn markdown_list_key(body: String, offset: u32, key: String) -> Option<String> {
    use std::iter::once;
    if body.len() > 128 * 1024 {
        return None;
    }
    let key = match key.as_str() {
        "enter" => ListKey::Enter,
        "continue" => ListKey::ShiftEnter,
        "indent" => ListKey::Tab,
        "outdent" => ListKey::ShiftTab,
        "up" => ListKey::MoveUp,
        "down" => ListKey::MoveDown,
        _ => return None,
    };
    let mut units = 0;
    let at = body
        .char_indices()
        .map(|(i, ch)| (i, ch.len_utf16()))
        .chain(once((body.len(), 0)))
        .find_map(|(i, width)| {
            let found = units == offset as usize;
            units += width;
            found.then_some(i)
        })?;
    let edit = list_edit(&body, at, key)?;
    let mut result = body;
    for (range, text) in edit.replacements() {
        result.replace_range(range.clone(), text);
    }
    let cursor = result.get(..edit.cursor())?.encode_utf16().count();
    Some(json!({"body":result,"cursor":cursor}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_reply_keeps_first_line_citations_and_literal_code() {
        let source = "- **A heading.** A case for *care*. [1][3]";
        let page = reply(source);
        let items = &page["blocks"][0]["data"]["items"];
        let text = &items[0]["blocks"][0]["data"];
        assert_eq!(text[0]["type"], "strong");
        assert_eq!(text[0]["data"][0]["data"], "A heading.");
        assert!(
            text.as_array()
                .unwrap()
                .iter()
                .any(|node| node["type"] == "emphasis")
        );
        // A second partial update completes the original list.
        let page = reply(&format!(
            "{source}\n- `**code**`\n\n![example](https://example.com/pixel.png)"
        ));
        let items = &page["blocks"][0]["data"]["items"];
        assert_eq!(
            items[1]["blocks"][0]["data"][0],
            json!({"type":"code","data":"**code**"})
        );
        assert!(page.get("embeds").is_none() && page.get("titles").is_none());
    }

    #[test]
    fn preview_renders_zibaldone_tables_and_drawings_and_retains_bad_sources() -> Result<()> {
        let page = preview(
            concat!(
                "# Example\n\nThis is =underlined=, ==highlighted== and $x^2$.\n\n",
                "```table header-columns=1\n- - Step\n  - Result\n- - Count\n  - **Two**\n```\n\n",
                "```mermaid\nflowchart LR\n  A[Test] --> B[Done]\n```\n\n",
                "```math\n\\frac{1}{2}\n```\n\n```mermaid\ninvalid\n```",
            ),
            BTreeMap::new(),
        )?;
        let blocks = page["blocks"].as_array().unwrap();
        assert_eq!(blocks[2]["type"], "table");
        assert_eq!(blocks[2]["data"]["header_columns"], 1);
        assert_eq!(
            blocks[2]["data"]["rows"][1][1][0]["data"][0]["type"],
            "strong"
        );
        for key in [
            "inline/x^2",
            "display/\\frac{1}{2}\n",
            "diagram/flowchart LR\n  A[Test] --> B[Done]\n",
        ] {
            assert!(
                page["drawings"][key]["png"]
                    .as_str()
                    .is_some_and(|p| p.starts_with("iVBOR")),
                "{key}: {}",
                page["drawings"][key]["error"]
            );
        }
        assert!(page["drawings"]["diagram/invalid\n"]["error"].is_string());
        assert_eq!(blocks.last().unwrap()["data"], "invalid\n");
        Ok(())
    }
}
