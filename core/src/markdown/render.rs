//! Zibaldone math and Mermaid renderers for local Markdown previews.

use crate::Result;
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

/// A drawn image, as PNG at twice its natural size, for sharp text on high-density screens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Image {
    pub png: Vec<u8>,
    /// The natural width and height in pixels, half the PNG's.
    pub width: u32,
    pub height: u32,
}

/// The font size of math SVGs, whose dimensions are in points.
const MATH_FONT_SIZE: f64 = 20.0;
/// The scale at which images are drawn.
const SCALE: f32 = 2.0;

/// Math in the LaTeX syntax that `KaTeX` accepts, as SVG with its glyphs drawn as paths.
pub fn math_svg(source: &str, display: bool) -> Result<String> {
    use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
    use ratex_types::math_style::MathStyle;
    let ast = ratex_parser::parser::parse(source)?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let laid_out = layout(&ast, &LayoutOptions::default().with_style(style));
    validate_layout(&laid_out)?;
    let list = to_display_list(&laid_out);
    let options = ratex_svg::SvgOptions {
        font_size: MATH_FONT_SIZE,
        padding: 2.0,
        embed_glyphs: true,
        ..ratex_svg::SvgOptions::default()
    };
    Ok(ratex_svg::render_to_svg(&list, &options))
}

/// A Mermaid diagram as SVG.
pub fn mermaid_svg(source: &str) -> Result<String> {
    use merman::{OperationControl, RenderOutput, RenderRequest, Renderer, SvgRequest};
    // Labels as SVG text, not HTML, which neither resvg nor Typst draws. Front matter has to come
    // first, so the settings follow it. HTML labels would reach the drawing as one line each, as
    // `foreign_labels` gives them, without the wrapping their boxes were sized for.
    let plain = "%%{init: {\"htmlLabels\": false, \"flowchart\": {\"htmlLabels\": false}}}%%\n";
    let after_front_matter = front_matter_end(source);
    let (front, rest) = source.split_at(after_front_matter);
    let source = format!("{front}{plain}{rest}");
    let output = Renderer::new().render(RenderRequest::svg(
        &source,
        OperationControl::new(),
        SvgRequest::default(),
    ))?;
    match output {
        RenderOutput::Svg(Some(svg)) => Ok(foreign_labels(svg.svg())),
        _ => Err("No Mermaid diagram found".into()),
    }
}

/// The byte offset just past a diagram's front matter, the lines between a first line of `---` and
/// the next such line, or 0 when it has none.
fn front_matter_end(source: &str) -> usize {
    let start = source.len() - source.trim_start().len();
    let mut lines = source[start..].split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return 0;
    }
    let mut at = start + 4;
    for line in lines {
        at += line.len();
        if line.trim_end() == "---" {
            return at;
        }
    }
    0
}

/// Replaces the HTML labels that some diagrams, such as mind maps, draw whatever the settings say,
/// with SVG text centered where they were. Labels inside a `<switch>` already have SVG text to fall
/// back to, and stay.
fn foreign_labels(svg: &str) -> String {
    const OPEN: &str = "<foreignObject";
    const CLOSE: &str = "</foreignObject>";
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(start) = rest.find(OPEN) {
        let Some(end) = rest[start..].find(CLOSE).map(|i| start + i + CLOSE.len()) else {
            break;
        };
        let before = &rest[..start];
        out.push_str(before);
        let element = &rest[start..end];
        if before.trim_end().ends_with("<switch>") {
            out.push_str(element);
        } else {
            out.push_str(&label_text(element));
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// SVG text for the content of a `<foreignObject>`, a line for each paragraph or line break.
fn label_text(element: &str) -> String {
    let tag_end = element.find('>').map_or(element.len(), |i| i + 1);
    let number = |name: &str| attribute(&element[..tag_end], name).unwrap_or(0.0);
    let (x, y) = (
        number("x") + number("width") / 2.0,
        number("y") + number("height") / 2.0,
    );
    let mut lines = vec![String::new()];
    let mut inside = &element[tag_end..];
    while !inside.is_empty() {
        if let Some(tag) = inside.strip_prefix('<') {
            let close = tag.find('>').map_or(tag.len(), |i| i + 1);
            let breaks = tag.starts_with("br") || tag.starts_with("/p>");
            if breaks && !lines.last().is_some_and(String::is_empty) {
                lines.push(String::new());
            }
            inside = &tag[close..];
        } else {
            let text_end = inside.find('<').unwrap_or(inside.len());
            if let Some(line) = lines.last_mut() {
                line.push_str(&inside[..text_end]);
            }
            inside = &inside[text_end..];
        }
    }
    let lines: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    // Lines sit 1.5em apart, as Mermaid's labels do, centered on the label's middle.
    #[allow(clippy::cast_precision_loss)]
    let first = -0.75 * (lines.len() - 1) as f64;
    let mut text =
        format!("<text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" dominant-baseline=\"central\">");
    for (i, line) in lines.iter().enumerate() {
        let dy = if i == 0 { first } else { 1.5 };
        let _ = write!(text, "<tspan x=\"{x}\" dy=\"{dy}em\">{line}</tspan>");
    }
    text.push_str("</text>");
    text
}

/// The number in an attribute of an element's start tag.
fn attribute(start_tag: &str, name: &str) -> Option<f64> {
    let at = start_tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let value = &start_tag[at..];
    value[..value.find('"')?].parse().ok()
}

/// The system's fonts, loaded once, for the text in diagrams.
fn fonts() -> Arc<resvg::usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            #[cfg(target_os = "android")]
            {
                db.load_fonts_dir("/system/fonts");
                db.set_sans_serif_family("Roboto");
                db.set_serif_family("Noto Serif");
                db.set_monospace_family("Droid Sans Mono");
            }
            Arc::new(db)
        })
        .clone()
}

/// Draws SVG as PNG at `SCALE` times its size.
pub fn rasterize(svg: &str) -> Result<Image> {
    let options = resvg::usvg::Options {
        fontdb: fonts(),
        ..resvg::usvg::Options::default()
    };
    let tree = resvg::usvg::Tree::from_str(svg, &options)?;
    let size = tree.size();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (width, height) = (
        (size.width() * SCALE).ceil() as u32,
        (size.height() * SCALE).ceil() as u32,
    );
    if width > 8192 || height > 8192 || u64::from(width) * u64::from(height) > 16_000_000 {
        return Err("Drawing is too large for preview".into());
    }
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1)).ok_or("Empty image")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(SCALE, SCALE),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png()?;
    Ok(Image {
        png,
        width: width.div_ceil(2),
        height: height.div_ceil(2),
    })
}
