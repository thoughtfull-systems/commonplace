//! A separate window so capturing while typing never replaces editor state.
use super::*;

pub(super) struct Capture {
    pub window: adw::ApplicationWindow,
    target: adw::WindowTitle,
    pub editor: gtk::TextView,
    save: gtk::Button,
    toasts: adw::ToastOverlay,
}

impl Capture {
    pub fn new(app: &adw::Application) -> Self {
        let target = adw::WindowTitle::new("Quick capture", "Inbox");
        let close = gtk::Button::builder()
            .label("Discard")
            .action_name("win.discard")
            .tooltip_text("Discard (Escape)")
            .build();
        let save = gtk::Button::builder()
            .label("Capture")
            .action_name("win.capture")
            .tooltip_text("Save to Inbox (Ctrl+Enter)")
            .css_classes(["suggested-action"])
            .build();
        let header = adw::HeaderBar::builder()
            .show_end_title_buttons(false)
            .show_start_title_buttons(false)
            .title_widget(&target)
            .build();
        header.pack_start(&close);
        header.pack_end(&save);
        let editor = layout::editor("Capture a memo");
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&layout::scroll(&editor)));
        let footer = layout::label("Ctrl+Enter to capture", "secondary");
        footer.set_halign(gtk::Align::End);
        layout::inset(&footer, 20, 10);
        toolbar.add_bottom_bar(&footer);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&toolbar));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Quick capture")
            .content(&toasts)
            .default_width(520)
            .default_height(265)
            .hide_on_close(true)
            .build();
        Self {
            window,
            target,
            editor,
            save,
            toasts,
        }
    }

    pub fn connect(&self, ui: &Rc<Workspace>) {
        self.editor.buffer().connect_changed(glib::clone!(
            #[weak]
            ui,
            move |buffer| {
                layout::style_title(buffer);
                ui.capture.save.set_sensitive(ui.capture.has_draft());
            }
        ));
        action(
            &self.window,
            "capture",
            &["<Ctrl>Return", "<Ctrl>KP_Enter", "<Ctrl>s"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    if !ui.capture.has_draft() {
                        return;
                    }
                    let body = text(&ui.capture.editor);
                    match call(&ui.core, json!({"op":"capture","body":body})) {
                        Ok(_) => {
                            ui.capture.clear();
                            ui.capture.window.set_visible(false);
                            if ui.window.is_visible() {
                                ui.refresh(true);
                                ui.toast("Captured in Inbox");
                            }
                        }
                        Err(err) => ui.capture.notify(&err),
                    }
                }
            ),
        );
        action(
            &self.window,
            "discard",
            &["Escape"],
            glib::clone!(
                #[weak]
                ui,
                move || {
                    ui.capture.window.close();
                }
            ),
        );
        self.window.connect_close_request(glib::clone!(
            #[weak]
            ui,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |window| {
                if !ui.capture.has_draft() {
                    ui.capture.clear();
                    return glib::Propagation::Proceed;
                }
                let dialog = adw::AlertDialog::new(Some("Discard this capture?"), None);
                dialog.add_response("cancel", "Keep writing");
                dialog.add_response("discard", "Discard");
                dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                dialog.connect_response(
                    Some("discard"),
                    glib::clone!(
                        #[weak]
                        ui,
                        move |_, _| {
                            ui.capture.clear();
                            ui.capture.window.set_visible(false);
                        }
                    ),
                );
                dialog.present(Some(window));
                glib::Propagation::Stop
            }
        ));
    }

    pub fn notify(&self, message: &str) {
        let toast = adw::Toast::new(message);
        toast.set_use_markup(false);
        self.toasts.add_toast(toast);
    }

    pub fn has_draft(&self) -> bool {
        !text(&self.editor).trim().is_empty()
    }

    fn clear(&self) {
        let b = self.editor.buffer();
        b.begin_irreversible_action();
        b.set_text("");
        b.end_irreversible_action();
    }

    pub fn open(&self, space: &str) {
        self.target.set_subtitle(&format!("Inbox · {space}"));
        self.window.present();
        self.editor.grab_focus();
        self.save.set_sensitive(self.has_draft());
    }
}
