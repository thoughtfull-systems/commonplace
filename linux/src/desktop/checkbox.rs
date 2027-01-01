//! The shared indicator for Markdown task boxes and GTK check buttons.

use adw::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};

pub(crate) const CORNER_RADIUS: f32 = 0.2;
pub(crate) const OUTLINE_OPACITY: f32 = 0.55;

pub(crate) fn side(line_height: f32) -> f32 {
    (line_height * 0.8).round()
}

pub(crate) fn border(side: f32) -> f32 {
    (side * 0.1).max(1.5)
}

pub(crate) fn draw(
    snapshot: &gtk::Snapshot,
    rect: graphene::Rect,
    color: &gdk::RGBA,
    checked: bool,
) {
    let side = rect.width();
    let rounded = gsk::RoundedRect::from_rect(rect, side * CORNER_RADIUS);
    if !checked {
        let outline = color.with_alpha(OUTLINE_OPACITY);
        snapshot.append_border(&rounded, &[border(side); 4], &[outline; 4]);
        return;
    }
    let accent = adw::StyleManager::default().accent_color_rgba();
    snapshot.push_rounded_clip(&rounded);
    snapshot.append_color(&accent, &rect);
    snapshot.pop();
    draw_check(snapshot, &rect);
}

fn draw_check(snapshot: &gtk::Snapshot, rect: &graphene::Rect) {
    let side = rect.width();
    let (x, y) = (rect.x(), rect.y());
    let check = gsk::PathBuilder::new();
    check.move_to(x + side * 0.26, y + side * 0.52);
    check.line_to(x + side * 0.43, y + side * 0.69);
    check.line_to(x + side * 0.75, y + side * 0.33);
    let stroke = gsk::Stroke::new(side * 0.13);
    stroke.set_line_cap(gsk::LineCap::Round);
    stroke.set_line_join(gsk::LineJoin::Round);
    snapshot.append_stroke(&check.to_path(), &stroke, &gdk::RGBA::WHITE);
}

/// Render the editor's check mark at a resolution that works on high-density displays.
fn check_icon() -> glib::GString {
    let bounds = graphene::Rect::new(0.0, 0.0, 96.0, 96.0);
    let snapshot = gtk::Snapshot::new();
    draw_check(&snapshot, &bounds);
    let node = snapshot
        .to_node()
        .expect("the snapshot contains the check mark");
    let renderer = gsk::CairoRenderer::new();
    renderer
        .realize(None::<&gdk::Surface>)
        .expect("Cairo renders the icon without a surface");
    let image = renderer.render_texture(node, Some(&bounds));
    renderer.unrealize();
    glib::base64_encode(&image.save_to_png_bytes())
}

/// Use the Markdown task marker's font metrics and check path for the
/// adjacent task and project controls. Respect changes to desktop text size.
pub(super) fn install() {
    let display = gdk::Display::default().unwrap();
    let provider = gtk::CssProvider::new();
    let icon = check_icon();
    let provider_for_settings = provider.clone();
    let refresh = move |_: &gtk::Settings| {
        load(&provider_for_settings, &icon);
    };
    let settings = gtk::Settings::for_display(&display);
    refresh(&settings);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    settings.connect_gtk_font_name_notify(refresh.clone());
    settings.connect_gtk_xft_dpi_notify(refresh);
}

fn load(provider: &gtk::CssProvider, icon: &str) {
    // Markdown draws its box over a bold monospace list prefix. Measure that font cell.
    let layout = gtk::Label::new(None).create_pango_layout(Some("- "));
    let attributes = pango::AttrList::new();
    attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
    attributes.insert(pango::AttrString::new_family("monospace"));
    layout.set_attributes(Some(&attributes));
    let cell = layout.index_to_pos(0);
    #[allow(clippy::cast_precision_loss)]
    let (advance, height) = (
        cell.width() as f32 / pango::SCALE as f32,
        cell.height() as f32 / pango::SCALE as f32,
    );
    let side = side(height);
    // The text follows two cells, and the box is centered on the first one.
    let left = ((advance - side) / 2.0).round();
    let gap = (2.0 * advance - left - side).round().max(0.0);
    let border = border(side);
    let radius = side * CORNER_RADIUS;
    let hover_opacity = OUTLINE_OPACITY + 0.05;
    provider.load_from_string(&format!(
        r#"
checkbutton.cp-task-box {{border-spacing:{gap}px;}}
checkbutton.cp-task-box > check {{
    -gtk-icon-size: {side}px;
    border-radius: {radius}px;
    min-height: {side}px;
    min-width: {side}px;
    padding: 0;
}}
checkbutton.cp-task-box > check:not(:checked):not(:indeterminate):not(:active) {{
    box-shadow: inset 0 0 0 {border}px rgb(from currentColor r g b / {OUTLINE_OPACITY});
}}
checkbutton.cp-task-box > check:not(:checked):not(:indeterminate):not(:active):hover {{
    box-shadow: inset 0 0 0 {border}px rgb(from currentColor r g b / {hover_opacity});
}}
checkbutton.cp-task-box > check:checked:not(:indeterminate) {{
    -gtk-icon-source: url("data:image/png;base64,{icon}");
}}
"#
    ));
}
