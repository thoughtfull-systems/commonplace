//! The collection stays visible beside the editor on desktop, and slides
//! over it in narrow tiles. Query, Inbox state and space are independent.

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
            (true, _) => "",
            (_, false) => ":root { --accent-bg-color: #2d3c58; --accent-fg-color: white;
                --accent-color: #2d3c58; --window-bg-color: #fdfcf9; --sidebar-bg-color: #f3f2ee;
                --sidebar-fg-color: #292d33; --window-fg-color: #242933; }",
            (_, true) => ":root { --accent-bg-color: #edaf6d; --accent-color: #edaf6d;
                --accent-fg-color: #35230f; --window-bg-color: #242424; --sidebar-bg-color: #202020; }",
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

fn button(icon: &str, tooltip: &str, action: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .css_classes(["flat"])
        .action_name(action)
        .build()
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
    pub split: adw::OverlaySplitView,
    pub scope: gtk::DropDown,
    pub search: gtk::SearchEntry,
    pub inbox: gtk::ToggleButton,
    pub all: gtk::ToggleButton,
    pub list: gtk::ListBox,
    pub editor: gtk::TextView,
    pub save_status: gtk::Label,
    pub toasts: adw::ToastOverlay,
    pub skip: gtk::Button,
    pub empty_button: gtk::Button,
    pub recover: gtk::Button,
    pub rendered_inbox: Cell<bool>,
    stack: gtk::Stack,
    empty: adw::StatusPage,
    selection: gtk::Box,
    process: gtk::Button,
    heading: gtk::Label,
    summary: gtk::Label,
    sync_status: gtk::Label,
    metadata: gtk::Label,
}

pub(super) fn build(app: &adw::Application) -> (adw::ApplicationWindow, Layout) {
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&label(TITLE, "title")));
    let menu_model = gio::Menu::new();
    menu_model.append(Some("Quick capture"), Some("win.new"));
    menu_model.append(Some("Find a memo"), Some("win.find"));
    menu_model.append(Some("Copy memo link"), Some("win.link"));
    menu_model.append(Some("Spaces and devices"), Some("win.spaces"));
    menu_model.append(Some("Sync now"), Some("win.sync"));
    menu_model.append(Some("Quit"), Some("win.quit"));
    let menu = gtk::MenuButton::builder()
        .menu_model(&menu_model)
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main menu")
        .build();
    header.pack_start(&menu);
    let capture = button("list-add-symbolic", "Quick capture (Ctrl+N)", "win.new");
    capture.remove_css_class("flat");
    capture.add_css_class("suggested-action");
    capture.add_css_class("circular");
    header.pack_end(&capture);

    let scope = gtk::DropDown::from_strings(&["All spaces"]);
    scope.set_tooltip_text(Some("Filter by space"));
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Find a memo")
        .search_delay(120)
        .build();
    search.set_tooltip_text(Some("Find a memo (Ctrl+F)"));
    search.add_css_class("memo-search");
    let modes = gtk::Box::new(Horizontal, 0);
    modes.add_css_class("linked");
    modes.add_css_class("memo-modes");
    modes.set_homogeneous(true);
    let inbox = gtk::ToggleButton::with_label("Inbox");
    let all = gtk::ToggleButton::with_label("All memos");
    all.set_group(Some(&inbox));
    inbox.set_active(true);
    modes.append(&inbox);
    modes.append(&all);
    let controls = gtk::Box::new(Vertical, 10);
    inset(&controls, 14, 12);
    controls.append(&scope);
    controls.append(&search);
    controls.append(&modes);

    let summary = label("", "secondary");
    inset(&summary, 18, 3);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["memos"])
        .build();
    let collection = gtk::Box::new(Vertical, 0);
    collection.append(&controls);
    collection.append(&summary);
    collection.append(&scroll(&list));

    let panel = adw::ToolbarView::new();
    panel.add_top_bar(&header);
    panel.set_content(Some(&collection));
    let sync_status = label("Spaces and devices", "secondary");
    sync_status.set_hexpand(true);
    let devices = gtk::Box::new(Horizontal, 10);
    devices.append(&gtk::Image::from_icon_name("network-workgroup-symbolic"));
    devices.append(&sync_status);
    let manage = gtk::Button::builder()
        .action_name("win.spaces")
        .tooltip_text("Spaces and devices (Ctrl+,)")
        .child(&devices)
        .hexpand(true)
        .css_classes(["flat"])
        .build();
    let footer = gtk::Box::new(Horizontal, 4);
    inset(&footer, 10, 10);
    footer.append(&manage);
    footer.append(&button(
        "view-refresh-symbolic",
        "Sync now (F5)",
        "win.sync",
    ));
    panel.add_bottom_bar(&footer);

    let toolbar = adw::HeaderBar::new();
    let heading = label("", "heading");
    toolbar.set_title_widget(Some(&heading));
    toolbar.pack_start(&button(
        "sidebar-show-symbolic",
        "Toggle sidebar (Ctrl+B)",
        "win.sidebar",
    ));
    let selection = gtk::Box::new(Horizontal, 6);
    let copy = button(
        "edit-copy-symbolic",
        "Copy memo link (Ctrl+Shift+C)",
        "win.link",
    );
    selection.append(&copy);
    let skip = gtk::Button::builder()
        .label("Skip")
        .tooltip_text("Skip this memo for this pass")
        .build();
    let process = gtk::Button::builder()
        .action_name("win.process")
        .tooltip_text("Change Inbox status (Ctrl+Enter)")
        .build();
    selection.append(&skip);
    selection.append(&process);
    toolbar.pack_end(&selection);

    let editor = editor("Markdown body");
    let page = gtk::Box::new(Vertical, 0);
    let clamp = adw::Clamp::builder()
        .maximum_size(760)
        .tightening_threshold(490)
        .child(&editor)
        .build();
    page.append(&scroll(&clamp));
    let metadata = label("", "secondary");
    metadata.set_hexpand(true);
    let save_status = label("", "secondary");
    let recover = gtk::Button::builder()
        .label("Resolve…")
        .css_classes(["flat"])
        .visible(false)
        .build();
    let info = gtk::Box::new(Horizontal, 10);
    info.append(&metadata);
    info.append(&recover);
    info.append(&save_status);
    inset(&info, 20, 14);
    page.append(&info);
    let empty_button = gtk::Button::builder()
        .halign(Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build();
    let empty = adw::StatusPage::builder().child(&empty_button).build();
    let stack = gtk::Stack::new();
    stack.add_named(&empty, Some("empty"));
    stack.add_named(&page, Some("memo"));
    let content = adw::ToolbarView::new();
    content.add_top_bar(&toolbar);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&stack));
    content.set_content(Some(&toasts));
    let split = adw::OverlaySplitView::builder()
        .sidebar(&panel)
        .content(&content)
        .min_sidebar_width(272.)
        .max_sidebar_width(360.)
        .sidebar_width_fraction(0.3)
        .build();
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(TITLE)
        .default_width(1080)
        .default_height(720)
        .width_request(390)
        .height_request(370)
        .content(&split)
        .hide_on_close(true)
        .build();
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 760sp").unwrap());
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    narrow.add_setter(&copy, "visible", Some(&false.to_value()));
    narrow.add_setter(&toolbar, "show-title", Some(&false.to_value()));
    window.add_breakpoint(narrow);
    (
        window,
        Layout {
            split,
            scope,
            search,
            inbox,
            all,
            list,
            editor,
            save_status,
            toasts,
            skip,
            empty_button,
            stack,
            empty,
            selection,
            process,
            heading,
            summary,
            sync_status,
            metadata,
            recover,
            rendered_inbox: Cell::default(),
        },
    )
}

impl Layout {
    pub fn update_spaces(&self, previous: &Value, status: &Value) {
        let all = spaces(status);
        let old = spaces(previous);
        let changed = old.len() != all.len()
            || all
                .iter()
                .zip(old)
                .any(|(a, b)| a["id"] != b["id"] || a["name"] != b["name"]);
        if changed {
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
            .set_label(&match status["network"].as_str() {
                Some("starting") => "Starting sync…".to_string(),
                Some("ready") if failed => "Sync needs attention".into(),
                Some("ready") if !has_peer => "Spaces and devices".into(),
                Some("ready") if latest == 0 => "Waiting for first sync".into(),
                Some("ready") => format!("Last sync {}", timestamp(&json!(latest))),
                _ => "Sync unavailable".into(),
            });
    }

    pub fn render_rows(&self, status: &Value, notes: &[Value]) {
        self.rendered_inbox.set(self.inbox.is_active());
        self.list.remove_all();
        for note in notes {
            let col = gtk::Box::new(Vertical, 4);
            let subject = note["title"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or("Untitled");
            col.append(&label(subject, "heading"));
            let preview = note["body"]
                .as_str()
                .unwrap_or_default()
                .lines()
                .skip(1)
                .map(str::trim)
                .find(|s| !s.is_empty());
            if let Some(preview) = preview {
                col.append(&label(preview, "memo-preview"));
            }
            let row = gtk::Box::new(Horizontal, 6);
            if note["inbox"] == true && self.all.is_active() {
                let icon = gtk::Image::from_icon_name("mail-unread-symbolic");
                icon.add_css_class("accent");
                icon.set_tooltip_text(Some("In Inbox"));
                row.append(&icon);
            }
            let space = label(space_name(status, &note["space"]), "secondary");
            space.set_hexpand(true);
            row.append(&space);
            row.append(&label(&timestamp(&note["modified"]), "secondary"));
            col.append(&row);
            self.list.append(&col);
        }
    }

    pub fn display(&self, status: &Value, note: &Value, index: usize, skipped: bool) {
        let count = self.list.observe_children().n_items();
        let inbox = self.inbox.is_active();
        self.summary.set_label(&match (count, inbox) {
            (1, true) => "1 to process".into(),
            (_, true) => format!("{count} to process"),
            (1, false) => "1 memo".into(),
            _ => format!("{count} memos"),
        });
        self.selection.set_visible(!note.is_null());
        if note.is_null() {
            self.heading.set_label("");
            let (icon, title, detail, button) = if skipped {
                (
                    "emblem-ok-symbolic",
                    "End of this pass",
                    "Skipped memos are still in your Inbox.",
                    "Review skipped",
                )
            } else if !self.search.text().is_empty() {
                (
                    "edit-find-symbolic",
                    "No matching memos",
                    "Try different words or change the space.",
                    "Clear search",
                )
            } else if inbox {
                (
                    "mail-read-symbolic",
                    "Inbox is clear",
                    "Capture a thought now and sort it out later.",
                    "Quick capture",
                )
            } else {
                (
                    "folder-documents-symbolic",
                    "No memos here",
                    "Quick capture saves to your default space.",
                    "Quick capture",
                )
            };
            self.empty.set_icon_name(Some(icon));
            self.empty.set_title(title);
            self.empty.set_description(Some(detail));
            self.empty_button.set_label(button);
            self.stack.set_visible_child_name("empty");
        } else {
            self.list
                .select_row(self.list.row_at_index(index as i32).as_ref());
            self.heading.set_label(space_name(status, &note["space"]));
            self.process.set_label(if note["inbox"] == true {
                "Keep memo"
            } else {
                "To Inbox"
            });
            if note["inbox"] == true {
                self.process.add_css_class("suggested-action");
            } else {
                self.process.remove_css_class("suggested-action");
            }
            self.skip.set_visible(inbox);
            self.save_status.set_label("Saved");
            let words = note["body"]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .count();
            self.metadata.set_label(&format!(
                "Edited {}    ·    {words} {}",
                timestamp(&note["modified"]),
                if words == 1 { "word" } else { "words" }
            ));
            self.stack.set_visible_child_name("memo");
        }
    }
}
