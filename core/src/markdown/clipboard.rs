//! The clipboard fragment that carries a Markdown selection and the pictures it embeds.

mod html;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::Id;
use super::body;
use super::editing::{self, Span, Style};
use crate::Result;

pub use html::{HtmlRefs, html};

pub const MIME: &str = "application/vnd.commonplace.fragment+cbor";
pub const MAX_BYTES: usize = 128 * 1024 * 1024;

/// The exact selection stays available as plain text. Rich targets also get the formatting
/// delimiters outside the selection when an edge falls in the middle of a formatted span.
pub fn formatted_selection(body: &str, range: Range<usize>) -> String {
    let selected = &body[range.clone()];
    if selected.is_empty() || range == (0..body.len()) {
        return selected.to_owned();
    }
    let mut before = Vec::new();
    let mut after = Vec::new();
    for Span { style, syntax, .. } in editing::spans(body) {
        if !matches!(
            style,
            Style::Code
                | Style::Emphasis
                | Style::Heading(_)
                | Style::Highlight
                | Style::Strikethrough
                | Style::Strong
                | Style::Underline
        ) {
            continue;
        }
        let [open, close] = syntax.as_slice() else {
            continue;
        };
        if range.start < close.start && range.end > open.end {
            if open.start < range.start && open.end <= range.start {
                before.push(open.clone());
            }
            if close.end > range.end && close.start >= range.end {
                after.push(close.clone());
            }
        }
    }
    let mut markdown = String::new();
    before.sort_unstable_by_key(|r| r.start);
    after.sort_unstable_by_key(|r| r.start);
    for prefix in before {
        markdown.push_str(&body[prefix]);
    }
    markdown.push_str(selected);
    for suffix in after {
        markdown.push_str(&body[suffix]);
    }
    markdown
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Fragment {
    pub markdown: String,
    pub images: Vec<Picture>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Picture {
    pub note: Id,
    pub title: String,
    pub media_type: String,
    #[serde(with = "serde_bytes")]
    pub bytes: Vec<u8>,
}

/// Derive the type from the bytes before exposing them to another app.
pub fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        b if b.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        b if b.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
        b if b.starts_with(b"GIF89a") || b.starts_with(b"GIF87a") => Some("image/gif"),
        b if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") => Some("image/webp"),
        b if b.starts_with(b"BM") => Some("image/bmp"),
        b if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") => Some("image/tiff"),
        b if matches!(b.get(4..12), Some(b"ftypavif" | b"ftypavis")) => Some("image/avif"),
        b if matches!(b.get(4..12), Some(b"ftypheic" | b"ftypheix")) => Some("image/heic"),
        _ => None,
    }
}

impl Fragment {
    pub fn html(&self, mut refs: HtmlRefs) -> String {
        use base64::{Engine, engine::general_purpose::STANDARD};
        for image in &self.images {
            if let Some(mime) = picture_type(&image.bytes) {
                refs.images.insert(
                    image.note,
                    format!("data:{mime};base64,{}", STANDARD.encode(&image.bytes)),
                );
            }
        }
        html(&self.markdown, &refs)
    }

    /// A texture from a system clipboard has no source note. Its temporary
    /// target only lives in this fragment and is resolved before insertion.
    pub fn image(bytes: Vec<u8>, media_type: String) -> Result<Self> {
        check_size(bytes.len())?;
        if bytes.is_empty() || !media_type.starts_with("image/") {
            return Err("Invalid image".into());
        }
        let note = crate::storage::clipboard_id();
        let extension = match media_type.as_str() {
            "image/jpeg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            "image/avif" => "avif",
            "image/heic" => "heic",
            "image/tiff" => "tiff",
            "image/bmp" => "bmp",
            _ => "png",
        };
        Ok(Self {
            markdown: format!("![[{note}]]"),
            images: vec![Picture {
                note,
                title: format!("Pasted image.{extension}"),
                media_type,
                bytes,
            }],
        })
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        ciborium::into_writer(self, &mut bytes).map_err(|error| error.to_string())?;
        check_size(bytes.len())?;
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        check_size(bytes.len())?;
        let mut reader = bytes;
        let fragment: Self =
            ciborium::from_reader(&mut reader).map_err(|error| error.to_string())?;
        let embeds = image_targets(&fragment.markdown);
        let mut seen = BTreeSet::new();
        if !reader.is_empty()
            || fragment.images.iter().any(|image| {
                image.bytes.is_empty()
                    || !image.media_type.starts_with("image/")
                    || !embeds.contains(&image.note)
                    || !seen.insert(image.note)
            })
        {
            return Err("Invalid clipboard images".into());
        }
        Ok(fragment)
    }
}

/// An identifier appears at most once in the fragment's attachments, in identifier order.
pub fn image_targets(markdown: &str) -> BTreeSet<Id> {
    body::editor_links(markdown)
        .into_iter()
        .filter(|link| link.embed)
        .map(|link| link.target)
        .collect()
}

/// Changes the identifier in each imported image's embed, retaining its caption and fragment.
pub fn replace_image_targets(markdown: &mut String, replacements: &HashMap<Id, Id>) {
    for link in body::editor_links(markdown)
        .into_iter()
        .rev()
        .filter(|link| link.embed)
    {
        let Some(replacement) = replacements
            .get(&link.target)
            .filter(|&&id| id != link.target)
        else {
            continue;
        };
        if markdown[link.range.clone()].starts_with("![")
            && !markdown[link.range.clone()].starts_with("![[")
        {
            // The caption can itself contain this ID. Change only the URI destination.
            let syntax = &markdown[link.range.clone()];
            let reference = format!("commonplace:note/{}", link.target);
            if let Some(pos) = syntax.rfind(&reference) {
                let at = link.range.start + pos + "commonplace:note/".len();
                markdown.replace_range(at..at + 26, &replacement.to_string());
            }
            continue;
        }
        let start = link.range.start + 3;
        let inner = &markdown[start..link.range.end - 2];
        let target = inner
            .split(['#', '|'])
            .next()
            .expect("the embed has a target")
            .trim();
        let offset = inner.len() - inner.trim_start().len();
        markdown.replace_range(
            start + offset..start + offset + target.len(),
            &replacement.to_string(),
        );
    }
}

fn check_size(size: usize) -> Result<()> {
    if size > MAX_BYTES {
        Err("Clipboard fragment exceeds 128 MiB".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_truncated_duplicate_or_unrelated_clipboard_data() {
        let mut f =
            Fragment::image(b"\x89PNG\r\n\x1a\npixels".to_vec(), "image/png".into()).unwrap();
        let mut raw = f.encode().unwrap();
        assert!(Fragment::decode(&raw[..raw.len() - 1]).is_err());
        raw.push(1);
        assert!(Fragment::decode(&raw).is_err());
        f.images.push(f.images[0].clone());
        assert!(Fragment::decode(&f.encode().unwrap()).is_err());
        f.images.pop();
        f.markdown = format!("`{}`", f.markdown);
        assert!(Fragment::decode(&f.encode().unwrap()).is_err());
    }

    #[test]
    fn html_escapes_markup_and_never_publishes_local_file_paths() {
        let source = "> **first** & `<quote>`\n\n[local](file:///private/note) [other](https://example.org/?a=1&b=2)";
        let copied = html(source, &HtmlRefs::default());
        assert!(copied.contains("<blockquote>"));
        assert!(copied.contains("<strong>first</strong> &amp; <code>&lt;quote&gt;</code>"));
        assert!(!copied.contains("file:///"));
        assert!(copied.contains("href=\"https://example.org/?a=1&amp;b=2\""));
    }

    #[test]
    fn preserves_formatting_when_copy_starts_and_ends_inside_spans() {
        let markdown = "An **important** detail with ==a highlight here==.";
        let start = markdown.find("portant").unwrap();
        let end = markdown.find(" here").unwrap();
        let selection = formatted_selection(markdown, start..end);
        assert_eq!(selection, "**portant** detail with ==a highlight==");
        let html = html(&selection, &HtmlRefs::default());
        assert!(html.contains("<strong>portant</strong>"));
        assert!(html.contains("background-color:#fff2cc\">a highlight</span>"));
    }

    #[test]
    fn rewrites_only_complete_image_embeds_and_preserves_their_labels() {
        let source = "01k97krzh1fcx9rk9fhsgt1de7".parse::<Id>().unwrap();
        let new = "01k97krzh1fcx9rk9fhsgt1de8".parse::<Id>().unwrap();
        let embed = format!("![[ {source}#detail|a \\| b ]]");
        let link = format!("[[{source}]]");
        let original = format!("{embed} {link} `{embed}` {embed}");
        let fragment = Fragment {
            markdown: original.clone(),
            images: vec![Picture {
                note: source,
                title: "A picture".into(),
                media_type: "image/png".into(),
                bytes: vec![0, 255, 2],
            }],
        };
        let fragment = Fragment::decode(&fragment.encode().unwrap()).unwrap();
        let mut markdown = fragment.markdown;
        replace_image_targets(&mut markdown, &HashMap::from([(source, new)]));
        let new_embed = format!("![[ {new}#detail|a \\| b ]]");
        assert_eq!(
            markdown,
            format!("{new_embed} {link} `{embed}` {new_embed}")
        );
        assert_eq!(fragment.images[0].bytes, vec![0, 255, 2]);
    }
}
