//! Classic tabs share a full-window library. An editor or an Inbox pass
//! takes over the window until the user returns to the library.

use super::*;
use gtk::{
    Align,
    Orientation::{Horizontal, Vertical},
};

pub(super) fn install_style() {
    let manager = adw::StyleManager::default();
    let provider = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &gtk::gdk::Display::default().unwrap(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let update = move |manager: &adw::StyleManager| {
        let colors = match (manager.is_high_contrast(), manager.is_dark()) {
            (true, _) => ":root { --cp-chrome: var(--window-bg-color); --cp-surface: var(--view-bg-color);
                --cp-field: var(--view-bg-color); --cp-line: var(--window-fg-color);
                --cp-muted: var(--window-fg-color); --cp-selected: var(--accent-bg-color);
                --cp-selected-fg: var(--accent-fg-color); --cp-warn: var(--error-color); --cp-warn-bg: var(--view-bg-color); }",
            (_, false) => ":root { --accent-bg-color: #2d3c58; --accent-fg-color: #ffffff;
                --accent-color: #2d3c58; --window-bg-color: #faf9f6; --window-fg-color: #222630;
                --cp-chrome: #f0eeea; --cp-surface: #fffefb; --cp-field: #f5f3ef; --cp-line: #dedbd4;
                --cp-muted: #5e6269; --cp-selected: #e9edf4; --cp-selected-fg: #222630;
                --cp-warn: #893420; --cp-warn-bg: #f4e8e2; }",
            (_, true) => ":root { --accent-bg-color: #edaf6d; --accent-fg-color: #2d2115;
                --accent-color: #edaf6d; --window-bg-color: #242321; --window-fg-color: #f6f0e9;
                --cp-chrome: #2c2a28; --cp-surface: #302e2b; --cp-field: #282725; --cp-line: #47433e;
                --cp-muted: #c2bbb2; --cp-selected: #3d3328; --cp-selected-fg: #f6f0e9;
                --cp-warn: #ffb59c; --cp-warn-bg: #44312b; }",
        };
        provider.load_from_string(&format!("{colors}\n{}", include_str!("desktop.css")));
    };
    update(&manager);
    manager.connect_dark_notify(update.clone());
    manager.connect_high_contrast_notify(update);
}

pub(super) fn label(s: &str, class: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(s)
        .xalign(0.)
        .css_classes([class])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build()
}

pub(super) fn inset(widget: &impl IsA<gtk::Widget>, x: i32, y: i32) {
    widget.set_margin_start(x);
    widget.set_margin_end(x);
    widget.set_margin_top(y);
    widget.set_margin_bottom(y);
}

pub(super) fn button(icon: &str, tooltip: &str, action: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat"])
        .action_name(action)
        .build()
}

pub(super) fn command(label: &str, icon: &str, action: &str, style: &str) -> gtk::Button {
    let content = gtk::Box::new(Horizontal, 6);
    content.set_halign(Align::Center);
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(&gtk::Label::new(Some(label)));
    let button = gtk::Button::builder()
        .child(&content)
        .valign(Align::Center)
        .css_classes(["classic-button", style])
        .build();
    if !action.is_empty() {
        button.set_action_name(Some(action));
    }
    button
}

fn workspace_icon(outline: &str) -> gtk::DrawingArea {
    let path = gtk::gsk::Path::parse(outline).expect("valid workspace icon path");
    let icon = gtk::DrawingArea::builder()
        .content_width(17)
        .content_height(17)
        .valign(Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    icon.set_draw_func(move |icon, cr, width, height| {
        let size = f64::from(width.min(height));
        cr.translate(
            (f64::from(width) - size) / 2.,
            (f64::from(height) - size) / 2.,
        );
        cr.scale(size / 24., size / 24.);
        path.to_cairo(cr);
        let color = icon.color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        cr.set_line_width(1.65);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let _ = cr.stroke();
    });
    icon
}

pub(super) fn editor(label: &str) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .pixels_above_lines(4)
        .pixels_inside_wrap(5)
        .pixels_below_lines(2)
        .top_margin(18)
        .bottom_margin(32)
        .left_margin(22)
        .right_margin(22)
        .css_classes(["memo-text"])
        .vexpand(true)
        .build();
    view.update_property(&[gtk::accessible::Property::Label(label)]);
    view.buffer().set_enable_undo(true);
    view.buffer().tag_table().add(
        &gtk::TextTag::builder()
            .name("memo-title")
            .scale(1.48)
            .weight(700)
            .pixels_below_lines(12)
            .build(),
    );
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        view,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, modifiers| {
            use commonplace_core::markdown::{ListKey, list_edit};
            use gtk::gdk::{Key, ModifierType};
            let mods = modifiers
                & (ModifierType::CONTROL_MASK
                    | ModifierType::SHIFT_MASK
                    | ModifierType::ALT_MASK
                    | ModifierType::SUPER_MASK);
            let edit_key = match (key, mods) {
                (Key::Return | Key::KP_Enter, m) if m.is_empty() => ListKey::Enter,
                (Key::Return | Key::KP_Enter, ModifierType::SHIFT_MASK) => ListKey::ShiftEnter,
                (Key::Tab, m) if m.is_empty() => ListKey::Tab,
                (Key::ISO_Left_Tab | Key::Tab, ModifierType::SHIFT_MASK) => ListKey::ShiftTab,
                (Key::Up, ModifierType::ALT_MASK) => ListKey::MoveUp,
                (Key::Down, ModifierType::ALT_MASK) => ListKey::MoveDown,
                _ => return glib::Propagation::Proceed,
            };
            let buffer = view.buffer();
            if !view.is_editable() || buffer.has_selection() {
                return glib::Propagation::Proceed;
            }
            let body = text(&view);
            if body.len() > 128 * 1024 {
                return glib::Propagation::Proceed;
            }
            let at = body
                .char_indices()
                .nth(buffer.cursor_position() as usize)
                .map_or(body.len(), |(i, _)| i);
            let Some(edit) = list_edit(&body, at, edit_key) else {
                return glib::Propagation::Proceed;
            };
            let mut updated = body.clone();
            buffer.begin_user_action();
            for (range, replacement) in edit.replacements() {
                let offset = |i| body[..i].chars().count() as i32;
                let mut start = buffer.iter_at_offset(offset(range.start));
                let mut end = buffer.iter_at_offset(offset(range.end));
                buffer.delete(&mut start, &mut end);
                buffer.insert(&mut start, replacement);
                updated.replace_range(range.clone(), replacement);
            }
            let position = updated[..edit.cursor()].chars().count() as i32;
            buffer.place_cursor(&buffer.iter_at_offset(position));
            buffer.end_user_action();
            glib::Propagation::Stop
        }
    ));
    view.add_controller(keys);
    view
}

pub(super) fn style_title(buffer: &gtk::TextBuffer) {
    let start = buffer.start_iter();
    let mut end = start;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    buffer.remove_tag_by_name("memo-title", &start, &buffer.end_iter());
    buffer.apply_tag_by_name("memo-title", &start, &end);
}

pub(super) fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(child)
        .build()
}

pub(super) struct Layout {
    pub pages: gtk::Stack,
    pub chat: adw::OverlaySplitView,
    pub inbox: gtk::Box,
    pub scope: gtk::DropDown,
    pub routines: weekly::Routines,
    pub search: gtk::SearchEntry,
    pub modes: Vec<gtk::ToggleButton>,
    pub workspaces: Vec<gtk::ToggleButton>,
    pub journal_picker: gtk::DropDown,
    pub entry_from: gtk::Entry,
    pub entry_through: gtk::Entry,
    pub journal_choices: RefCell<Vec<(String, String)>>,
    journal_filters: gtk::Box,
    mode_actions: [gtk::Box; 3],
    view_tabs: gtk::Box,
    pub panel: details::Panel,
    pub list: gtk::ListBox,
    pub editor: gtk::TextView,
    pub save_status: gtk::Label,
    pub toasts: adw::ToastOverlay,
    pub empty_button: gtk::Button,
    pub recover: gtk::Button,
    pub rendered_view: Cell<&'static str>,
    stack: gtk::Stack,
    empty: adw::StatusPage,
    heading: gtk::Label,
    pub filters: gtk::Box,
    pub search_open: Cell<bool>,
    task_tools: gtk::Box,
    task_date: gtk::Label,
    extra_task_views: gtk::MenuButton,
    pub chart_host: gtk::Box,
    pub chart_toggle: gtk::Button,
    pub chart_open: Cell<bool>,
    pub note_view: gtk::Stack,
    pub note_preview: gtk::Box,
    pub note_preview_tab: gtk::ToggleButton,
    pub note_write_tab: gtk::ToggleButton,
    pub file_preview: files::ImagePreview,
    pub pdf_viewer: pdf::Viewer,
    pub file_notes_toggle: gtk::ToggleButton,
    pub note_pane: gtk::Box,
    file_pane: gtk::Box,
    file_placeholder: gtk::Label,
    file_download: gtk::Button,
    workspace_title: gtk::Label,
    sync_status: gtk::Button,
    metadata: gtk::Label,
}

pub(super) fn build(app: &adw::Application) -> (adw::ApplicationWindow, Layout) {
    let header = adw::HeaderBar::new();
    header.add_css_class("classic-chrome");
    let menu_model = gio::Menu::new();
    menu_model.append(Some("Start Inbox review"), Some("win.inbox-review"));
    menu_model.append(Some("Quick capture"), Some("win.new"));
    menu_model.append(Some("New note…"), Some("win.create"));
    menu_model.append(Some("Import files…"), Some("win.import-file"));
    menu_model.append(Some("Chat"), Some("win.chat"));
    menu_model.append(Some("Spaced review"), Some("win.spaced"));
    menu_model.append(Some("GTD review"), Some("win.review"));
    menu_model.append(Some("Journal prompts"), Some("win.prompts"));
    menu_model.append(Some("Trash"), Some("win.trash"));
    menu_model.append(Some("Find a note"), Some("win.find"));
    menu_model.append(Some("Copy note link"), Some("win.link"));
    menu_model.append(Some("Spaces and devices"), Some("win.spaces"));
    menu_model.append(Some("Sync now"), Some("win.sync"));
    menu_model.append(Some("Quit"), Some("win.quit"));
    let menu = gtk::MenuButton::builder()
        .menu_model(&menu_model)
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main menu")
        .build();
    header.pack_start(&menu);
    let brand = gtk::Box::new(Horizontal, 8);
    let mark = label("C", "brand-mark");
    mark.set_xalign(0.5);
    mark.set_valign(Align::Center);
    brand.append(&mark);
    brand.append(&label(TITLE, "classic-brand"));
    header.pack_start(&brand);
    let capture = command("Capture", "list-add-symbolic", "win.new", "classic-outline");
    capture.set_tooltip_text(Some("Quick capture (Ctrl+N)"));
    header.pack_end(&capture);
    let find = command("Find", "system-search-symbolic", "win.find", "flat");
    find.set_tooltip_text(Some("Find a note (Ctrl+F)"));
    header.pack_end(&find);
    let narrow_find = button("system-search-symbolic", "Find a note (Ctrl+F)", "win.find");
    narrow_find.set_visible(false);
    header.pack_end(&narrow_find);

    let scope = gtk::DropDown::from_strings(&["All spaces"]);
    scope.set_tooltip_text(Some("Filter by space"));
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Find a note")
        .search_delay(120)
        .build();
    search.set_tooltip_text(Some("Find a note (Ctrl+F)"));
    search.add_css_class("memo-search");
    let workspace_tabs = gtk::Box::new(Horizontal, 0);
    workspace_tabs.add_css_class("workspace-tabs");
    workspace_tabs.set_halign(Align::Center);
    header.set_title_widget(Some(&workspace_tabs));
    let mut workspaces = Vec::new();
    for (title, outline) in [
        (
            "Memos",
            "M14 2H6a2 2 0 0 0 -2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2 -2V8z M14 2v6h6M8 13h8m-8 4h6",
        ),
        (
            "Tasks",
            "M7 4H17A3 3 0 0 1 20 7V17A3 3 0 0 1 17 20H7A3 3 0 0 1 4 17V7A3 3 0 0 1 7 4Z M8 12l3 3 5 -6",
        ),
        (
            "Journals",
            "M7 3H18A2 2 0 0 1 20 5V19A2 2 0 0 1 18 21H7A2 2 0 0 1 5 19V5A2 2 0 0 1 7 3Z M9 3v18M2 7h4M2 12h4m-4 5h4m6-9h5",
        ),
    ] {
        let tab = gtk::ToggleButton::new();
        let content = gtk::Box::new(Horizontal, 6);
        content.append(&workspace_icon(outline));
        content.append(&gtk::Label::new(Some(title)));
        tab.set_child(Some(&content));
        tab.set_group(workspaces.first());
        tab.add_css_class("flat");
        workspace_tabs.append(&tab);
        workspaces.push(tab);
    }
    workspaces[0].set_active(true);
    let view_tabs = gtk::Box::new(Horizontal, 0);
    view_tabs.add_css_class("memo-modes");
    view_tabs.set_halign(Align::Start);
    view_tabs.set_visible(false);
    let mut tabs = Vec::new();
    for (_, title) in VIEWS {
        let tab = gtk::ToggleButton::with_label(title);
        tab.set_group(tabs.first());
        tab.set_visible(false);
        view_tabs.append(&tab);
        tabs.push(tab);
    }
    tabs[0].set_active(true);
    let controls = gtk::Box::new(Vertical, 16);
    let filters = gtk::Box::new(Horizontal, 8);
    search.set_hexpand(true);
    filters.append(&search);
    filters.append(&scope);
    let titles = gtk::Box::new(Vertical, 3);
    titles.set_hexpand(true);
    let workspace_title = label("Memos", "classic-title");
    let task_date = label("", "classic-caption");
    titles.append(&workspace_title);
    titles.append(&task_date);
    let title_row = gtk::Box::new(Horizontal, 10);
    title_row.set_valign(Align::Center);
    title_row.append(&titles);
    controls.append(&title_row);
    let mode_actions: [gtk::Box; 3] = std::array::from_fn(|_| gtk::Box::new(Horizontal, 6));
    for (row, commands) in mode_actions.iter().zip([
        &[
            ("New memo", "win.create", "suggested-action"),
            ("Import", "win.import-file", "classic-outline"),
        ][..],
        &[("New task", "win.create", "classic-outline")],
        &[
            ("New journal", "win.journal", "classic-outline"),
            ("New entry", "win.choose-entry", "suggested-action"),
        ],
    ]) {
        row.set_valign(Align::Center);
        for (name, action, style) in commands {
            let button = if *name == "New journal" {
                gtk::Button::builder()
                    .label(*name)
                    .action_name(*action)
                    .css_classes(["classic-button", style])
                    .build()
            } else if *action == "win.import-file" {
                let button = command(name, "document-open-symbolic", action, style);
                button.set_tooltip_text(Some("Import files into the default space"));
                button
            } else {
                command(name, "list-add-symbolic", action, style)
            };
            row.append(&button);
        }
        title_row.append(row);
    }
    let task_tools = gtk::Box::new(Horizontal, 8);
    let extra_views = gio::Menu::new();
    for (title, action) in [
        ("All tasks", "win.work"),
        ("Series", "win.recurrences"),
        ("New series", "win.series"),
        ("GTD review", "win.review"),
    ] {
        extra_views.append(Some(title), Some(action));
    }
    let extra_task_views = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .menu_model(&extra_views)
        .tooltip_text("More task views")
        .css_classes(["flat"])
        .build();
    task_tools.append(&extra_task_views);
    let tail_space = gtk::Box::new(Horizontal, 0);
    tail_space.set_hexpand(true);
    task_tools.append(&tail_space);
    let task_inbox = gtk::Button::builder()
        .label("Start Inbox review")
        .action_name("win.inbox-review")
        .css_classes(["classic-button", "classic-outline"])
        .build();
    task_tools.append(&task_inbox);
    let subbar = gtk::Box::new(Horizontal, 8);
    subbar.append(&view_tabs);
    subbar.append(&task_tools);
    task_tools.set_hexpand(true);
    controls.append(&subbar);
    controls.append(&filters);
    let journal_filters = gtk::Box::new(Horizontal, 8);
    let journal_picker = gtk::DropDown::from_strings(&["All journals"]);
    journal_picker.set_tooltip_text(Some("Filter entries by journal"));
    let dates = gtk::Box::new(Horizontal, 6);
    let date = |placeholder: &str| {
        gtk::Entry::builder()
            .placeholder_text(placeholder)
            .width_chars(11)
            .max_width_chars(11)
            .max_length(10)
            .hexpand(true)
            .build()
    };
    let entry_from = date("From YYYY-MM-DD");
    let entry_through = date("To YYYY-MM-DD");
    dates.append(&entry_from);
    dates.append(&entry_through);
    let apply_dates = button(
        "view-refresh-symbolic",
        "Apply date range",
        "win.apply-entry-dates",
    );
    dates.append(&apply_dates);
    let date_panel = gtk::Box::new(Vertical, 8);
    inset(&date_panel, 6, 6);
    date_panel.append(&dates);
    let date_popup = gtk::Popover::new();
    date_popup.set_child(Some(&date_panel));
    let range = gtk::MenuButton::builder()
        .label("Date range")
        .popover(&date_popup)
        .css_classes(["classic-outline"])
        .build();
    let chart_toggle = gtk::Button::with_label("Daily chart");
    chart_toggle.add_css_class("flat");
    chart_toggle.set_action_name(Some("win.timeline-chart"));
    let subbar_space = gtk::Box::new(Horizontal, 0);
    subbar_space.set_hexpand(true);
    journal_picker.set_size_request(115, -1);
    journal_filters.append(&journal_picker);
    journal_filters.append(&range);
    journal_filters.append(&subbar_space);
    journal_filters.append(&chart_toggle);
    controls.append(&journal_filters);
    let chart_host = gtk::Box::new(Vertical, 0);
    chart_host.set_visible(false);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .activate_on_single_click(true)
        .css_classes(["memos"])
        .build();
    let empty_button = gtk::Button::builder()
        .halign(Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build();
    let empty = adw::StatusPage::builder().child(&empty_button).build();
    let results = gtk::Stack::new();
    results.add_named(&empty, Some("empty"));
    results.add_named(&scroll(&list), Some("results"));

    let collection = gtk::Box::new(Vertical, 16);
    inset(&collection, 22, 24);
    collection.append(&controls);
    collection.append(&chart_host);
    collection.append(&results);
    let library = adw::Clamp::builder()
        .maximum_size(818)
        .tightening_threshold(700)
        .child(&collection)
        .build();

    let panel = adw::ToolbarView::new();
    panel.add_top_bar(&header);
    panel.set_content(Some(&library));
    let sync_status = button(
        "network-workgroup-symbolic",
        "Spaces and devices (Ctrl+,)",
        "win.spaces",
    );
    let footer = gtk::Box::new(Horizontal, 6);
    footer.add_css_class("classic-status");
    footer.append(&sync_status);
    let push = gtk::Box::new(Horizontal, 0);
    push.set_hexpand(true);
    footer.append(&push);
    footer.append(&command(
        "Inbox",
        "mail-unread-symbolic",
        "win.inbox-review",
        "flat",
    ));
    footer.append(&command(
        "Spaced review",
        "view-calendar-symbolic",
        "win.spaced",
        "flat",
    ));
    let routines = weekly::Routines::new();
    panel.add_bottom_bar(&routines.actions);
    panel.add_bottom_bar(&footer);

    let toolbar = adw::HeaderBar::new();
    toolbar.add_css_class("classic-chrome");
    toolbar.set_title_widget(Some(&label(TITLE, "title")));
    let heading = label("", "classic-title");
    let panel_controls = details::Panel::new();
    toolbar.pack_start(&panel_controls.back);
    let file_notes_toggle = gtk::ToggleButton::builder()
        .label("Hide notes")
        .active(true)
        .visible(false)
        .build();
    toolbar.pack_end(&file_notes_toggle);
    toolbar.pack_end(
        &gtk::Button::builder()
            .label("Chat")
            .action_name("win.chat")
            .build(),
    );
    let editor = editor("Markdown body");
    let page = gtk::Box::new(Vertical, 0);
    let doc = gtk::Box::new(Vertical, 12);
    inset(&doc, 18, 20);
    doc.append(&heading);
    let metadata = label("", "secondary");
    doc.append(&metadata);
    let file_preview = files::ImagePreview::with_size(1920, 1920);
    file_preview.widget.set_hexpand(true);
    file_preview.widget.set_vexpand(true);
    let file_pane = gtk::Box::new(Vertical, 10);
    file_pane.add_css_class("file-viewer");
    file_pane.set_visible(false);
    file_pane.append(&file_preview.widget);
    let pdf_viewer = pdf::Viewer::new();
    file_pane.append(&pdf_viewer.widget);
    let file_empty = gtk::Box::new(Vertical, 12);
    file_empty.set_vexpand(true);
    file_empty.set_valign(Align::Center);
    file_empty.set_halign(Align::Center);
    let file_icon = gtk::Image::from_icon_name("text-x-generic-symbolic");
    file_icon.set_pixel_size(48);
    file_empty.append(&file_icon);
    let file_placeholder = gtk::Label::builder()
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    file_empty.append(&file_placeholder);
    let file_download = command(
        "Download",
        "folder-download-symbolic",
        "win.download-file",
        "classic-outline",
    );
    file_download.set_halign(Align::Center);
    file_empty.append(&file_download);
    file_pane.append(&file_empty);
    let update_placeholder = glib::clone!(
        #[weak(rename_to=image)]
        file_preview.widget,
        #[weak(rename_to=pdf)]
        pdf_viewer.widget,
        #[weak]
        file_empty,
        move |_| file_empty.set_visible(!image.is_visible() && !pdf.is_visible())
    );
    file_preview.widget.connect_visible_notify({
        let update = update_placeholder.clone();
        move |_| update(())
    });
    pdf_viewer
        .widget
        .connect_visible_notify(move |_| update_placeholder(()));
    let edit_tools = gtk::Box::new(Horizontal, 8);
    let preview_modes = gtk::Box::new(Horizontal, 0);
    preview_modes.add_css_class("memo-modes");
    let write_tab = gtk::ToggleButton::with_label("Markdown");
    let note_preview_tab = gtk::ToggleButton::with_label("Preview");
    note_preview_tab.set_group(Some(&write_tab));
    write_tab.set_active(true);
    preview_modes.append(&write_tab);
    preview_modes.append(&note_preview_tab);
    edit_tools.append(&preview_modes);
    let push = gtk::Box::new(Horizontal, 0);
    push.set_hexpand(true);
    edit_tools.append(&push);
    edit_tools.append(&command(
        "Insert link",
        "insert-link-symbolic",
        "win.insert-link",
        "classic-outline",
    ));
    doc.append(&edit_tools);
    let note_view = gtk::Stack::new();
    note_view.add_named(&scroll(&editor), Some("markdown"));
    let note_preview = gtk::Box::new(Vertical, 14);
    inset(&note_preview, 18, 18);
    // Let the article scroll at its natural height. A minimum-height viewport
    // otherwise collapses shrinkable pictures to make room for the text.
    let viewport = gtk::Viewport::builder()
        .vscroll_policy(gtk::ScrollablePolicy::Natural)
        .child(&note_preview)
        .build();
    note_view.add_named(&scroll(&viewport), Some("preview"));
    note_view.add_css_class("classic-panel");
    doc.append(&note_view);
    write_tab.connect_toggled(glib::clone!(
        #[weak]
        note_view,
        move |tab| {
            if tab.is_active() {
                note_view.set_visible_child_name("markdown");
            }
        }
    ));
    let clamp = adw::Clamp::builder()
        .maximum_size(818)
        .tightening_threshold(700)
        .child(&doc)
        .build();
    let note_pane = gtk::Box::new(Vertical, 0);
    note_pane.append(&clamp);
    note_pane.append(&panel_controls.related);
    let note_split = gtk::Paned::builder()
        .orientation(Horizontal)
        .start_child(&file_pane)
        .end_child(&note_pane)
        .resize_start_child(true)
        .resize_end_child(false)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .wide_handle(true)
        .vexpand(true)
        .position(600)
        .build();
    let notes_size = Rc::new(Cell::new(None::<(bool, i32)>));
    file_notes_toggle.connect_toggled(glib::clone!(
        #[weak]
        note_pane,
        #[weak]
        note_split,
        #[weak]
        file_pane,
        move |toggle| {
            let horizontal = note_split.orientation() == Horizontal;
            let size = if horizontal {
                note_split.width()
            } else {
                note_split.height()
            };
            if !toggle.is_active()
                && file_pane.is_visible()
                && note_pane.is_visible()
                && size > note_split.position()
            {
                notes_size.set(Some((horizontal, size - note_split.position())));
            }
            note_pane.set_visible(toggle.is_active());
            toggle.set_label(if toggle.is_active() {
                "Hide notes"
            } else {
                "Show notes"
            });
            if toggle.is_active() {
                let notes_size = notes_size.clone();
                note_split.add_tick_callback(glib::clone!(
                    #[weak]
                    note_pane,
                    #[weak]
                    file_pane,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move |split, _| {
                        if !file_pane.is_visible() || !note_pane.is_visible() {
                            return glib::ControlFlow::Break;
                        }
                        let horizontal = split.orientation() == Horizontal;
                        let size = if horizontal {
                            split.width()
                        } else {
                            split.height()
                        };
                        if size <= 0 {
                            return glib::ControlFlow::Continue;
                        }
                        let saved = notes_size
                            .get()
                            .filter(|(orientation, _)| *orientation == horizontal)
                            .map(|(_, size)| size);
                        let preferred = saved.unwrap_or((size / 3).clamp(200, 440));
                        split.set_position(size - preferred.min(size / 2));
                        glib::ControlFlow::Break
                    }
                ));
            }
        }
    ));
    page.append(&panel_controls.heading);
    page.append(&note_split);
    let save_status = label("", "secondary");
    let recover = gtk::Button::builder()
        .label("Resolve…")
        .css_classes(["flat"])
        .visible(false)
        .build();
    let info = gtk::Box::new(Horizontal, 10);
    info.set_halign(Align::End);
    info.append(&recover);
    info.append(&save_status);
    inset(&info, 20, 14);
    page.append(&info);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&toolbar);
    content.set_content(Some(&page));
    let inbox = gtk::Box::new(Vertical, 0);
    let pages = gtk::Stack::new();
    pages.add_named(&panel, Some("library"));
    pages.add_named(&content, Some("note"));
    pages.add_named(&inbox, Some("inbox"));
    pages.set_visible_child_name("library");
    let toasts = adw::ToastOverlay::new();
    let chat = adw::OverlaySplitView::builder()
        .content(&pages)
        .sidebar_position(gtk::PackType::End)
        .pin_sidebar(true)
        .show_sidebar(false)
        .min_sidebar_width(312.)
        .max_sidebar_width(480.)
        .sidebar_width_fraction(0.36)
        .build();
    toasts.set_child(Some(&chat));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(TITLE)
        .default_width(1080)
        .default_height(720)
        .width_request(390)
        .height_request(370)
        .content(&toasts)
        .hide_on_close(true)
        .build();
    let compact =
        adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 860sp").unwrap());
    compact.add_setter(&chat, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(compact);
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 640sp").unwrap());
    narrow.add_setter(&chat, "collapsed", Some(&true.to_value()));
    narrow.add_setter(&brand, "visible", Some(&false.to_value()));
    narrow.add_setter(&find, "visible", Some(&false.to_value()));
    narrow.add_setter(&narrow_find, "visible", Some(&true.to_value()));
    narrow.add_setter(&note_split, "orientation", Some(&Vertical.to_value()));
    narrow.connect_apply(glib::clone!(
        #[weak]
        header,
        #[weak]
        workspace_tabs,
        #[weak]
        panel,
        #[weak]
        note_split,
        move |_| {
            header.set_title_widget(gtk::Widget::NONE);
            panel.add_top_bar(&workspace_tabs);
            note_split.set_position(180);
        }
    ));
    narrow.connect_unapply(glib::clone!(
        #[weak]
        header,
        #[weak]
        workspace_tabs,
        #[weak]
        panel,
        #[weak]
        note_split,
        move |_| {
            panel.remove(&workspace_tabs);
            header.set_title_widget(Some(&workspace_tabs));
            note_split.set_position(600);
        }
    ));
    window.add_breakpoint(narrow);
    (
        window,
        Layout {
            pages,
            chat,
            inbox,
            scope,
            routines,
            search,
            modes: tabs,
            workspaces,
            journal_picker,
            entry_from,
            entry_through,
            journal_choices: RefCell::default(),
            journal_filters,
            mode_actions,
            view_tabs,
            panel: panel_controls,
            list,
            editor,
            save_status,
            toasts,
            empty_button,
            stack: results,
            empty,
            heading,
            filters,
            search_open: Cell::default(),
            task_tools,
            task_date,
            extra_task_views,
            chart_host,
            chart_toggle,
            chart_open: Cell::new(true),
            note_view,
            note_preview,
            note_preview_tab,
            note_write_tab: write_tab,
            file_preview,
            pdf_viewer,
            file_notes_toggle,
            note_pane,
            file_pane,
            file_placeholder,
            file_download,
            workspace_title,
            sync_status,
            metadata,
            recover,
            rendered_view: Cell::default(),
        },
    )
}

pub(super) const VIEWS: [(&str, &str); 9] = [
    ("memos", "Memos"),
    ("execute", "Do"),
    ("plan", "Plan"),
    ("review", "GTD review"),
    ("trash", "Trash"),
    ("work", "All tasks"),
    ("journals", "Journals"),
    ("timeline", "Entries"),
    ("recurrences", "Series"),
];

pub(super) fn workspace(view: &str) -> usize {
    match view {
        "execute" | "plan" | "review" | "work" | "recurrences" => 1,
        "journals" | "timeline" => 2,
        _ => 0,
    }
}

pub(super) fn do_group(note: &Value) -> usize {
    if note["kind"] == "project" {
        1
    } else if note["scheduled-on"].is_string() || note["due-on"].is_string() {
        0
    } else {
        2
    }
}

impl Layout {
    pub fn view(&self) -> &'static str {
        let index = self.modes.iter().position(|b| b.is_active()).unwrap_or(0);
        VIEWS[index].0
    }

    pub fn set_view(&self, view: &str) {
        if let Some(i) = VIEWS.iter().position(|(name, _)| *name == view) {
            self.modes[i].set_active(true);
        }
    }

    pub fn update_mode(&self) {
        let mode = workspace(self.view());
        self.workspaces[mode].set_active(true);
        self.workspace_title.set_label(match self.view() {
            "trash" => "Trash",
            "review" => "GTD review",
            _ => ["Memos", "Tasks", "Journals"][mode],
        });
        self.task_date.set_visible(mode == 1);
        self.task_date
            .set_label(&Local::now().format("%A, %B %-d").to_string());
        self.task_tools.set_visible(mode == 1);
        self.extra_task_views
            .set_tooltip_text(Some(match self.view() {
                "work" => "More task views · All tasks",
                "recurrences" => "More task views · Series",
                "review" => "More task views · GTD review",
                _ => "More task views",
            }));
        self.view_tabs.set_visible(mode != 0);
        self.filters.set_visible(
            mode == 0
                || self.search_open.get()
                || !self.search.text().is_empty()
                || self.scope.selected() != 0,
        );
        self.journal_filters.set_visible(self.view() == "timeline");
        for (i, row) in self.mode_actions.iter().enumerate() {
            row.set_visible(i == mode);
        }
        for ((view, _), button) in VIEWS.iter().zip(&self.modes) {
            button.set_visible(match mode {
                1 => matches!(*view, "execute" | "plan"),
                2 => matches!(*view, "journals" | "timeline"),
                _ => false,
            });
        }
    }

    pub fn update_spaces(&self, previous: &Value, status: &Value) {
        let all = spaces(status);
        let old = spaces(previous);
        let changed = old.len() != all.len()
            || all
                .iter()
                .zip(old)
                .any(|(a, b)| a["id"] != b["id"] || a["name"] != b["name"]);
        if changed {
            self.rendered_view.set("");
            let selected_id = self
                .scope
                .selected()
                .checked_sub(1)
                .and_then(|i| old.get(i as usize))
                .map(|s| &s["id"]);
            let selected = all.iter().position(|s| selected_id == Some(&s["id"]));
            let names = gtk::StringList::new(&["All spaces"]);
            for space in all {
                names.append(space["name"].as_str().unwrap_or_default());
            }
            self.scope.set_model(Some(&names));
            self.scope
                .set_selected(selected.map_or(0, |index| index as u32 + 1));
        }
        let peers = all.iter().filter_map(|s| s["peers"].as_array()).flatten();
        let mut has_peer = false;
        let mut latest = 0;
        let mut failed = false;
        for peer in peers {
            has_peer = true;
            latest = latest.max(peer["synced"].as_i64().unwrap_or_default());
            failed |= peer["error"].as_str().is_some_and(|s| !s.is_empty());
        }
        self.sync_status
            .set_tooltip_text(Some(&match status["network"].as_str() {
                Some("starting") => "Starting sync…".to_string(),
                Some("ready") if failed => "Sync needs attention".into(),
                Some("ready") if !has_peer => "Spaces and devices".into(),
                Some("ready") if latest == 0 => "Waiting for first sync".into(),
                Some("ready") => format!("Last sync {}", timestamp(&json!(latest))),
                _ => "Sync unavailable".into(),
            }));
    }

    pub fn render_rows(&self, ui: &Rc<Workspace>, status: &Value, notes: &[Value]) {
        self.rendered_view.set(self.view());
        self.list.remove_all();
        let view = self.view();
        let sections = notes
            .iter()
            .map(|note| {
                if view == "execute" {
                    Some(
                        ["Due & scheduled", "Actionable projects", "Standalone tasks"]
                            [do_group(note)]
                        .to_owned(),
                    )
                } else if view == "timeline" {
                    Some("Entries".to_owned())
                } else {
                    note["section"].as_str().map(str::to_owned)
                }
            })
            .collect::<Vec<_>>();
        let row_sections = sections.clone();
        self.list.set_header_func(move |row, previous| {
            let section = |r: &gtk::ListBoxRow| {
                row_sections
                    .get(r.index() as usize)
                    .and_then(Option::as_deref)
            };
            if let Some(name) = section(row)
                && previous.and_then(section) != Some(name)
            {
                row.set_header(Some(&label(name, "classic-section")));
            } else {
                row.set_header(gtk::Widget::NONE);
            }
        });
        for (index, note) in notes.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            let starts_group = index == 0 || sections[index - 1] != sections[index];
            let ends_group = index + 1 == notes.len() || sections[index + 1] != sections[index];
            if starts_group {
                row.add_css_class("group-start");
            }
            if ends_group {
                row.add_css_class("group-end");
            }
            let line = gtk::Box::new(Horizontal, 10);
            let col = gtk::Box::new(Vertical, 3);
            col.set_hexpand(true);
            line.append(&col);
            let subject = details::title(note);
            col.append(&label(subject, "classic-row-title"));
            let summary = details::summary(&ui.core, note);
            let space = space_name(status, &note["space"]);
            let dated_task = note["kind"] == "task" && view == "execute";
            let detail = if note["kind"] == "memo" {
                note["body"]
                    .as_str()
                    .unwrap_or_default()
                    .lines()
                    .skip(1)
                    .map(str::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or(space)
                    .to_owned()
            } else if dated_task || summary.is_empty() {
                space.to_owned()
            } else if note["kind"] == "file" {
                format!("{space} · {summary}")
            } else {
                summary
            };
            col.append(&label(&detail, "secondary"));
            if dated_task {
                let toggle = gtk::CheckButton::new();
                toggle.update_property(&[gtk::accessible::Property::Label("Complete task")]);
                toggle.set_tooltip_text(Some("Complete task"));
                let note = note.clone();
                toggle.connect_toggled(glib::clone!(
                    #[weak]
                    ui,
                    move |toggle| {
                        if !toggle.is_active() {
                            return;
                        }
                        let note = note.clone();
                        glib::idle_add_local_once(glib::clone!(
                            #[weak]
                            ui,
                            #[weak]
                            toggle,
                            move || {
                                if ui.layout.pages.visible_child_name().as_deref()
                                    != Some("library")
                                {
                                    toggle.set_active(false);
                                    return;
                                }
                                if note["series"].is_string() {
                                    toggle.set_active(false);
                                    weekly::finish(&ui, &note, false);
                                } else if ui
                                    .request(
                                        json!({"op":"update","id":note["id"],"completed":true}),
                                    )
                                    .is_some()
                                {
                                    ui.refresh(true);
                                } else {
                                    toggle.set_active(false);
                                }
                            }
                        ));
                    }
                ));
                line.prepend(&toggle);
            }
            if let Some(date) = note["due-on"].as_str().filter(|_| dated_task) {
                let today = Local::now().date_naive();
                let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok();
                let due = match day {
                    Some(d) if d == today => "Due today".to_owned(),
                    Some(d) => format!("Due {}", d.format("%b %-d")),
                    None => format!("Due {date}"),
                };
                let caption = label(&due, "secondary");
                caption.set_valign(Align::Center);
                if day.is_some_and(|d| d <= today) {
                    caption.add_css_class("classic-due");
                }
                line.append(&caption);
            } else if let Some(date) = note["scheduled-on"].as_str().filter(|_| dated_task) {
                let date = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
                    .map(|d| d.format("%b %-d").to_string())
                    .unwrap_or_else(|_| date.to_owned());
                line.append(&label(&date, "secondary"));
            } else {
                if let Some(date) = note["entry-on"].as_str() {
                    line.append(&label(date, "secondary"));
                } else if note["kind"] == "memo" {
                    line.append(&label(&timestamp(&note["modified"]), "secondary"));
                }
                line.append(&gtk::Image::from_icon_name("go-next-symbolic"));
            }
            row.set_child(Some(&line));
            self.list.append(&row);
        }
    }

    pub fn display(&self, status: &Value, note: &Value, index: Option<usize>, count: usize) {
        let view = self.view();
        let file = note["kind"] == "file" && note["trashed"] != true;
        self.file_pane.set_visible(file);
        self.file_notes_toggle.set_visible(file);
        self.note_pane
            .set_visible(!file || self.file_notes_toggle.is_active());
        let available = note["file-available"] == true;
        self.file_download.set_visible(file && !available);
        self.file_placeholder.set_label(if !available {
            "Download this attachment to view it."
        } else {
            "Use Open file to view this attachment."
        });
        self.list.select_row(
            index
                .and_then(|index| self.list.row_at_index(index as i32))
                .as_ref(),
        );
        if !note.is_null() {
            self.heading.set_label(details::title(note));
            self.save_status.set_label("Saved");
            let words = note["body"]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .count();
            self.metadata.set_label(&format!(
                "{}    ·    Edited {}    ·    {words} {}",
                space_name(status, &note["space"]),
                timestamp(&note["modified"]),
                if words == 1 { "word" } else { "words" }
            ));
        }
        if count == 0 {
            let (title, detail, button) = if !self.search.text().is_empty() {
                (
                    "No matching notes",
                    "Try different words or change the space.",
                    "Clear search",
                )
            } else if view == "execute" {
                (
                    "Nothing to do now",
                    "Check Plan for projects that need a next action.",
                    "Open Plan",
                )
            } else if matches!(view, "plan" | "review" | "trash") {
                let message = match view {
                    "review" => "Nothing to review",
                    "trash" => "Trash is empty",
                    _ => "Nothing to plan",
                };
                (
                    message,
                    "Browse your notes or capture a new idea.",
                    if view == "trash" {
                        "Memos"
                    } else {
                        "All tasks"
                    },
                )
            } else {
                let (title, button) = match view {
                    "memos" => ("No memos here", "New memo"),
                    "journals" => ("No journals here", "New journal"),
                    "timeline" => ("No matching entries", "New entry"),
                    "recurrences" => ("No recurring series", "New series"),
                    _ => ("No tasks here", "New work"),
                };
                (title, "", button)
            };
            self.empty.set_title(title);
            self.empty.set_description(Some(detail));
            self.empty_button.set_label(button);
            self.stack.set_visible_child_name("empty");
        } else {
            self.stack.set_visible_child_name("results");
        }
    }
}
