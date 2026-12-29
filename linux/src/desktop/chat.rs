//! A device-local conversation alongside the library and editor.
use super::*;
use gtk::Orientation::Vertical;

pub(super) fn toggle(ui: &Rc<Workspace>) {
    let split = &ui.layout.chat;
    if split.shows_sidebar() {
        split.set_show_sidebar(false);
        return;
    }
    if !ui.save() {
        return;
    }
    let panel = ui
        .conversation
        .borrow_mut()
        .get_or_insert_with(|| Panel::new(ui))
        .clone();
    split.set_sidebar(Some(&panel.view));
    split.set_show_sidebar(true);
    panel.refresh(ui);
    panel.editor.grab_focus();
}

pub(super) struct Panel {
    view: adw::ToolbarView,
    messages: gtk::Box,
    scroll: gtk::ScrolledWindow,
    editor: gtk::TextView,
    title: gtk::Label,
    scope: gtk::Label,
    send: gtk::Button,
    settings: gtk::Button,
    save: gtk::Button,
    new: gtk::Button,
    state: RefCell<Value>,
    polling: Cell<bool>,
    streaming: RefCell<Option<(gtk::Box, String)>>,
}

fn paragraph(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .width_chars(1)
        .build()
}

impl Panel {
    fn new(ui: &Rc<Workspace>) -> Rc<Self> {
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        header.set_show_start_title_buttons(false);
        header.set_show_end_title_buttons(false);
        header.set_title_widget(Some(&layout::label("Chat", "heading")));
        let new = gtk::Button::with_label("New");
        let save = gtk::Button::with_label("Save…");
        let settings = gtk::Button::builder()
            .icon_name("preferences-system-symbolic")
            .tooltip_text("Chat settings")
            .build();
        header.pack_start(&new);
        header.pack_start(&save);
        header.pack_end(&layout::button(
            "window-close-symbolic",
            "Close chat",
            "win.chat",
        ));
        header.pack_end(&settings);
        view.add_top_bar(&header);
        let body = gtk::Box::new(Vertical, 8);
        let title = layout::label("", "title-4");
        title.set_wrap(true);
        title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        title.set_lines(2);
        title.set_selectable(true);
        body.append(&title);
        let scope = layout::label("", "dim-label");
        body.append(&scope);
        let messages = gtk::Box::new(Vertical, 12);
        let scroll = layout::scroll(&messages);
        // Keep the scrollbar in its own gutter, including while a streamed
        // answer grows from a single line to several screens.
        scroll.set_overlay_scrolling(false);
        messages.set_margin_end(6);
        body.append(&scroll);
        let editor = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(8)
            .bottom_margin(8)
            .left_margin(8)
            .right_margin(8)
            .build();
        let input = gtk::ScrolledWindow::builder()
            .overlay_scrolling(false)
            .child(&editor)
            .height_request(80)
            .has_frame(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        body.append(&input);
        let send = gtk::Button::builder()
            .label("Send")
            .css_classes(["suggested-action"])
            .build();
        body.append(&send);
        layout::inset(&body, 14, 12);
        view.set_content(Some(&body));
        // An allocated hidden sidebar competes with the document toolbar
        // when opening a file and its notes together. Keep the draft in Panel.
        ui.layout.chat.connect_show_sidebar_notify(|split| {
            if !split.shows_sidebar() {
                split.set_sidebar(gtk::Widget::NONE);
            }
        });
        let panel = Rc::new(Self {
            view,
            messages,
            scroll,
            editor,
            title,
            scope,
            send,
            settings,
            save,
            new,
            state: RefCell::default(),
            polling: Cell::new(false),
            streaming: RefCell::default(),
        });
        panel.send.connect_clicked(glib::clone!(#[weak] ui, #[weak] panel,move |_| {
            if panel.state.borrow()["busy"] == true {
                ui.request(json!({"op":"chat_stop"}));
            } else if panel.state.borrow()["configured"] != true {
                configure(&ui,&panel);
            } else if ui.save() {
                let current = ui.chat_note_id();
                if ui.request(json!({"op":"chat_send","question":text(&panel.editor),"current":current})).is_some() {
                    panel.editor.buffer().set_text("");
                    panel.refresh(&ui);
                    panel.editor.grab_focus();
                }
            }
        }));
        panel.settings.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            panel,
            move |_| configure(&ui, &panel)
        ));
        panel.save.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[weak]
            panel,
            move |_| save_chat(&ui, &panel.title.text())
        ));
        panel.new.connect_clicked(glib::clone!(#[weak] ui, #[weak] panel,move |_| {
            let dialog = adw::AlertDialog::new(Some("Start a new chat?"), Some("This clears the conversation on this device. Saved memos stay in your library."));
            dialog.add_response("cancel","Cancel");
            dialog.add_response("new","New chat");
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("new"),glib::clone!(#[weak] ui,#[weak] panel,move |_,_|{
                if ui.request(json!({"op":"chat_new"})).is_some() {
                    panel.refresh(&ui);
                }
            }));
            dialog.present(Some(&ui.window));
        }));
        panel
    }

    fn refresh(self: &Rc<Self>, ui: &Rc<Workspace>) {
        let progress = self.streaming.borrow().is_some();
        let Some(state) = ui.request(json!({"op":"chat_state","progress":progress})) else {
            self.polling.set(false);
            return;
        };
        if let Some(partial) = state["partial"].as_str() {
            if let Some((panel, previous)) = self.streaming.borrow_mut().as_mut()
                && previous != partial
            {
                let adj = self.scroll.vadjustment();
                let follow = adj.upper() - adj.page_size() - adj.value() < 48.;
                markdown::reply(
                    ui,
                    panel,
                    if partial.is_empty() {
                        "Working…"
                    } else {
                        partial
                    },
                );
                partial.clone_into(previous);
                if follow {
                    self.follow();
                }
            }
            return;
        }
        let busy = state["busy"] == true;
        if *self.state.borrow() != state {
            self.render(ui, &state);
            self.state.replace(state);
        }
        if busy && !self.polling.replace(true) {
            glib::timeout_add_local(
                Duration::from_millis(180),
                glib::clone!(
                    #[weak]
                    ui,
                    #[weak(rename_to = panel)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        let visible = ui.layout.chat.shows_sidebar() && ui.window.is_visible();
                        if visible {
                            panel.refresh(&ui);
                        }
                        if visible && panel.state.borrow()["busy"] == true {
                            glib::ControlFlow::Continue
                        } else {
                            panel.polling.set(false);
                            glib::ControlFlow::Break
                        }
                    }
                ),
            );
        }
    }

    fn render(self: &Rc<Self>, ui: &Rc<Workspace>, state: &Value) {
        let busy = state["busy"] == true;
        let configured = state["configured"] == true;
        let turns = state["turns"].as_array().unwrap();
        let title = state["title"].as_str().unwrap_or_default();
        self.title.set_text(title);
        self.title.set_tooltip_text(Some(title));
        self.title.set_visible(!title.is_empty());
        self.new.set_sensitive(!busy && !turns.is_empty());
        self.save.set_sensitive(!busy && !turns.is_empty());
        self.settings.set_sensitive(!busy);
        self.send.set_label(if busy {
            "Stop"
        } else if !configured {
            "Set up chat…"
        } else {
            "Send"
        });
        let status = ui.status.borrow();
        let names = state["settings"]["spaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| space_name(&status, id))
            .collect::<Vec<_>>();
        let access = if names.is_empty() {
            "Web only".into()
        } else {
            format!("Web · {}", names.join(", "))
        };
        let scope = format!(
            "{}  ·  {access}",
            state["settings"]["model"].as_str().unwrap()
        );
        self.scope.set_text(&scope);
        self.scope.set_tooltip_text(Some(&scope));
        let adjust = self.scroll.vadjustment();
        let follow = adjust.upper() - adjust.page_size() - adjust.value() < 48.
            || self.state.borrow()["turns"].as_array().map(Vec::len) != Some(turns.len());
        self.streaming.take();
        while let Some(child) = self.messages.first_child() {
            self.messages.remove(&child);
        }
        if let Some(error) = state["problem"].as_str() {
            self.messages.append(&paragraph(error));
        }
        if turns.is_empty() {
            self.messages.append(&paragraph(if !configured {
                "Enter an OpenAI API key and choose which spaces Chat can search in Settings."
            } else if names.is_empty() {
                "Ask about current events or search the web. Enable spaces in Settings to include notes."
            } else {
                "Ask about your notes or search the web. Open a numbered source to check the answer."
            }));
        }
        for (index, turn) in turns.iter().enumerate() {
            self.messages.append(&layout::label("You", "heading"));
            self.messages
                .append(&paragraph(turn["question"].as_str().unwrap()));
            self.messages
                .append(&layout::label(turn["model"].as_str().unwrap(), "dim-label"));
            let answer = turn["answer"].as_str().unwrap();
            let streaming = busy && index + 1 == turns.len();
            let reply = gtk::Box::new(Vertical, 8);
            if !answer.is_empty() {
                markdown::reply(ui, &reply, answer);
            } else if streaming {
                reply.append(&paragraph("Working…"));
            }
            self.messages.append(&reply);
            if streaming {
                self.streaming.replace(Some((reply, answer.to_owned())));
            }
            if let Some(error) = turn["error"].as_str() {
                self.messages.append(&paragraph(error));
                if index + 1 == turns.len() && !busy {
                    let retry = gtk::Button::with_label("Retry");
                    retry.connect_clicked(glib::clone!(
                        #[weak]
                        ui,
                        #[weak(rename_to = panel)]
                        self,
                        move |_| {
                            if ui.request(json!({"op":"chat_retry"})).is_some() {
                                panel.refresh(&ui);
                            }
                        }
                    ));
                    self.messages.append(&retry);
                }
            }
            for source in turn["sources"].as_array().unwrap() {
                self.messages.append(&citation(ui, source));
            }
            self.messages
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        if follow {
            self.follow();
        }
    }

    fn follow(&self) {
        self.scroll.add_tick_callback(|scroll, _| {
            let adjust = scroll.vadjustment();
            adjust.set_value(adjust.upper() - adjust.page_size());
            glib::ControlFlow::Break
        });
    }
}

pub(super) fn citation(ui: &Rc<Workspace>, source: &Value) -> gtk::Box {
    let row = gtk::Box::new(Vertical, 4);
    let name = format!("[{}]  {}", source["number"], details::title(source));
    if let Some(url) = source["url"].as_str() {
        let link = gtk::LinkButton::new(url);
        link.set_tooltip_text(Some(url));
        let content = gtk::Box::new(Vertical, 2);
        content.append(&layout::label(&name, "heading"));
        content.append(&layout::label(
            source["domain"].as_str().unwrap(),
            "dim-label",
        ));
        link.set_child(Some(&content));
        row.append(&link);
        return row;
    }
    let name = match source["page"].as_u64() {
        Some(page) => format!("{name} · p. {page}"),
        None => name,
    };
    let open = gtk::Button::builder()
        .child(&layout::label(&name, "heading"))
        .tooltip_text(&name)
        .build();
    let id = source["id"].as_str().unwrap().to_owned();
    open.connect_clicked(glib::clone!(
        #[weak]
        ui,
        move |_| {
            if ui.layout.chat.is_collapsed() {
                ui.layout.chat.set_show_sidebar(false);
            }
            ui.visit(&id);
        }
    ));
    row.append(&open);
    let box_ = gtk::Box::new(Vertical, 4);
    box_.append(&paragraph(source["excerpt"].as_str().unwrap()));
    if let Some(url) = source["jump"].as_str() {
        box_.append(&gtk::LinkButton::with_label(url, "Watch from here"));
    }
    let excerpt = gtk::Expander::new(Some("Excerpt"));
    excerpt.set_child(Some(&box_));
    row.append(&excerpt);
    row
}

fn save_chat(ui: &Rc<Workspace>, title: &str) {
    let body = gtk::Box::new(Vertical, 12);
    let heading = paragraph(title);
    heading.add_css_class("heading");
    body.append(&heading);
    body.append(&paragraph(
        "Save a synced copy of the conversation and its source links.",
    ));
    let group = forms::group(&body);
    let status = ui.status.borrow();
    let target = forms::Picker::new(
        &group,
        "Space",
        spaces(&status)
            .iter()
            .map(|s| (s["id"].clone(), s["name"].as_str().unwrap().into())),
        &status["default"],
    );
    forms::present(ui, "Save chat as a memo", "Save", &body, move |ui| {
        let result = call(&ui.core, json!({"op":"chat_save","space":target.value()}))?;
        ui.refresh(true);
        ui.visit(result["id"].as_str().unwrap());
        Ok(())
    });
}

fn selected_model(row: &adw::ComboRow) -> glib::GString {
    row.selected_item()
        .and_downcast::<gtk::StringObject>()
        .unwrap()
        .string()
}

fn configure(ui: &Rc<Workspace>, panel: &Rc<Panel>) {
    let state = panel.state.borrow();
    let settings = &state["settings"];
    let body = gtk::Box::new(Vertical, 14);
    body.append(&paragraph("OpenAI receives your messages, instructions and passages from enabled spaces. Chat can also send standalone public queries to OpenAI web search. The key and chat history are stored on this device."));
    let group = forms::group(&body);
    let presets = state["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    let presets = gtk::StringList::new(&presets);
    let saved = state["configured"] == true;
    let key = adw::PasswordEntryRow::builder()
        .title(if saved {
            "Replace OpenAI API key"
        } else {
            "OpenAI API key"
        })
        .build();
    group.add(&key);
    let clear = adw::SwitchRow::builder()
        .title("Remove saved key")
        .visible(saved)
        .build();
    group.add(&clear);
    let check = gtk::Button::with_label("Test API key");
    check.set_halign(gtk::Align::Start);
    let feedback = paragraph("");
    feedback.set_visible(false);
    body.append(&check);
    body.append(&feedback);
    let models = forms::group(&body);
    let model = adw::ComboRow::builder()
        .title("Model")
        .model(&presets)
        .enable_search(true)
        .build();
    models.add(&model);
    let loaded = Rc::new(Cell::new(false));
    let reset = glib::clone!(
        #[strong]
        loaded,
        #[weak]
        key,
        #[weak]
        clear,
        #[weak]
        check,
        #[weak]
        feedback,
        #[weak]
        model,
        move || {
            let blank = key.text().trim().is_empty();
            key.set_sensitive(!clear.is_active());
            check.set_sensitive(!clear.is_active() && (saved || !blank));
            check.set_label(if saved && blank {
                "Test saved key"
            } else {
                "Test API key"
            });
            feedback.set_visible(false);
            if loaded.replace(false) {
                let current = selected_model(&model);
                let list = gtk::StringList::new(&[]);
                list.append(&current);
                for i in 0..presets.n_items() {
                    let id = presets.string(i).unwrap();
                    if id != current {
                        list.append(&id);
                    }
                }
                model.set_model(Some(&list));
                model.set_selected(0);
            }
        }
    );
    reset();
    let edited = reset.clone();
    key.connect_changed(move |_| edited());
    clear.connect_active_notify(move |_| reset());
    check.connect_clicked(glib::clone!(
        #[weak] ui,
        #[weak] key,
        #[weak] clear,
        #[weak] feedback,
        #[weak] model,
        #[strong] loaded,
        move |button| {
            let mut req = json!({"op":"chat_test_key"});
            if !key.text().trim().is_empty() {
                req["key"] = json!(key.text().as_str());
            }
            let core = ui.core.clone();
            key.set_sensitive(false);
            clear.set_sensitive(false);
            button.set_sensitive(false);
            feedback.set_visible(true);
            feedback.set_text("Checking key and loading models…");
            let button = button.clone();
            let loaded = loaded.clone();
            glib::spawn_future_local(async move {
                let result = gio::spawn_blocking(move || call(&core, req)).await
                    .unwrap_or_else(|_| Err("Could not test the API key.".into()));
                key.set_sensitive(true);
                clear.set_sensitive(true);
                button.set_sensitive(true);
                match result {
                    Ok(result) => {
                        let names = result["models"].as_array().unwrap().iter().filter_map(Value::as_str).collect::<Vec<_>>();
                        if names.is_empty() {
                            feedback.set_text("Key accepted. OpenAI listed no matching chat models. Showing preset choices.");
                            return;
                        }
                        loaded.set(true);
                        let current = selected_model(&model);
                        let index = names.iter().position(|n| *n == current).unwrap_or(0);
                        model.set_model(Some(&gtk::StringList::new(&names)));
                        model.set_selected(index as u32);
                        feedback.set_text("Key accepted. Choose a model and save.");
                    }
                    Err(message) => feedback.set_text(&message),
                }
            });
        }
    ));
    let access = forms::group(&body);
    access.set_title("Search and read notes");
    if !state["turns"].as_array().unwrap().is_empty() {
        access.set_description(Some(
            "Start a new chat before changing spaces or instructions.",
        ));
    }
    let mut switches = vec![];
    for space in spaces(&ui.status.borrow()) {
        let active = settings["spaces"]
            .as_array()
            .unwrap()
            .contains(&space["id"]);
        let row = adw::SwitchRow::builder()
            .title(space["name"].as_str().unwrap())
            .use_markup(false)
            .active(active)
            .build();
        access.add(&row);
        switches.push((space["id"].clone(), row));
    }
    let prompt = forms::group(&body);
    prompt.set_title("Instructions");
    let note = forms::NoteSearch::new(
        ui,
        &settings["instructions"],
        "No instructions",
        "Choose a note",
        json!({"op":"list","view":"all"}),
        |_| true,
    );
    body.append(&note.widget);
    let panel = panel.clone();
    forms::present(ui, "Chat settings", "Save", &body, move |ui| {
        let spaces = switches
            .iter()
            .filter(|(_, row)| row.is_active())
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        let mut req = json!({"op":"chat_configure","model":selected_model(&model).as_str(),"spaces":spaces,"instructions":note.value()});
        if clear.is_active() {
            req["key"] = json!("");
        } else if !key.text().trim().is_empty() {
            req["key"] = json!(key.text().as_str());
        }
        call(&ui.core, req)?;
        panel.refresh(ui);
        Ok(())
    });
}
