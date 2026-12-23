//! Pair a single space using a local, one-use invite. The GTK thread stays
//! responsive while the joining device waits for its peer.
use super::*;
use gtk::Orientation::Vertical;

pub(super) fn show(ui: &Rc<Workspace>) {
    let body = gtk::Box::new(Vertical, 20);
    layout::inset(&body, 20, 16);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&layout::scroll(&body)));
    let dialog = adw::Dialog::builder()
        .title("Spaces and devices")
        .child(&toolbar)
        .content_width(520)
        .content_height(560)
        .build();

    let summary = adw::ActionRow::new();
    summary.set_title("This device");
    summary.set_use_markup(false);
    let sync = compact_button("Sync now");
    sync.connect_clicked(glib::clone!(
        #[weak]
        ui,
        move |_| ui.sync()
    ));
    summary.add_suffix(&sync);
    let local = adw::PreferencesGroup::new();
    local.add(&summary);
    body.append(&local);
    let contents = gtk::Box::new(Vertical, 20);
    body.append(&contents);
    let add = adw::PreferencesGroup::new();
    add.set_title("Add a space");
    let join = adw::PasswordEntryRow::builder()
        .title("Private invite")
        .build();
    let submit = compact_button("Join");
    join.add_suffix(&submit);
    submit.connect_clicked(glib::clone!(
        #[weak]
        join,
        #[weak]
        dialog,
        #[weak]
        ui,
        move |submit| {
            let ticket = join.text();
            if ticket.trim().is_empty() {
                join.grab_focus();
                return;
            }
            join.set_editable(false);
            submit.set_sensitive(false);
            submit.set_label("Joining…");
            let core = ui.core.clone();
            let request = json!({"op":"join","ticket":ticket.trim()});
            let task = tokio::task::spawn_blocking(move || call(&core, request));
            let submit = submit.clone();
            glib::spawn_future_local(async move {
                let result = task.await.map_err(|e| e.to_string()).and_then(|r| r);
                join.set_editable(true);
                submit.set_sensitive(true);
                submit.set_label("Join");
                match result {
                    Ok(_) => {
                        join.set_text("");
                        ui.refresh(true);
                        dialog.close();
                        ui.toast("Space joined");
                    }
                    Err(error) => error_dialog(&ui, &error),
                }
            });
        }
    ));
    let name = adw::EntryRow::builder().title("New space name").build();
    let create = compact_button("Create");
    name.add_suffix(&create);
    create.connect_clicked(glib::clone!(
        #[weak]
        name,
        #[weak]
        ui,
        move |_| {
            let text = name.text();
            if text.trim().is_empty() {
                name.grab_focus();
                return;
            }
            match call(&ui.core, json!({"op":"create_space","name":text.trim()})) {
                Ok(_) => {
                    name.set_text("");
                    ui.refresh(true);
                }
                Err(error) => error_dialog(&ui, &error),
            }
        }
    ));
    add.add(&join);
    add.add(&name);
    body.append(&add);
    let previous = RefCell::new(Value::Null);
    let render = glib::clone!(
        #[weak]
        ui,
        #[weak]
        summary,
        #[weak]
        contents,
        move || {
            let status = ui.status.borrow();
            if status["spaces"] == previous.borrow()["spaces"]
                && status["network"] == previous.borrow()["network"]
                && status["default"] == previous.borrow()["default"]
            {
                return;
            }
            let device = short_id(&status["device"]);
            summary.set_subtitle(&format!(
                "{device} · {}",
                status["network"].as_str().unwrap_or("offline")
            ));
            while let Some(widget) = contents.first_child() {
                contents.remove(&widget);
            }
            for space in spaces(&status) {
                contents.append(&space_row(&ui, space, space["id"] == status["default"]));
            }
            *previous.borrow_mut() = status.clone();
        }
    );
    ui.refresh(false);
    render();
    let source = RefCell::new(Some(glib::timeout_add_local(
        Duration::from_secs(1),
        move || {
            render();
            glib::ControlFlow::Continue
        },
    )));
    dialog.connect_closed(move |_| {
        if let Some(source) = source.take() {
            source.remove();
        }
    });
    dialog.present(Some(&ui.window));
}

fn compact_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .build()
}

fn short_id(v: &Value) -> String {
    v.as_str().unwrap_or_default().chars().take(12).collect()
}

fn rename(ui: &Rc<Workspace>, title: &str, initial: &str, request: Value) {
    let body = gtk::Box::new(Vertical, 0);
    let fields = forms::group(&body);
    if request["op"] == "rename_device" {
        fields.set_description(Some(
            "This name is only shown on this device. Leave it blank to show the device ID.",
        ));
    }
    let name = adw::EntryRow::builder()
        .title("Name")
        .use_markup(false)
        .activates_default(true)
        .text(initial)
        .build();
    fields.add(&name);
    forms::present(ui, title, "Save", &body, move |ui| {
        let mut request = request.clone();
        request["name"] = name.text().as_str().into();
        call(&ui.core, request)?;
        ui.refresh(true);
        Ok(())
    });
}

fn space_row(ui: &Rc<Workspace>, space: &Value, default: bool) -> adw::PreferencesGroup {
    let id = space["id"].as_str().unwrap_or_default().to_owned();
    let name = space["name"].as_str().unwrap_or_default().to_owned();
    let group = adw::PreferencesGroup::new();
    let row = adw::ActionRow::new();
    row.set_use_markup(false);
    row.set_title(&name);
    row.set_subtitle(if default {
        "Quick capture goes here"
    } else {
        "On this device"
    });
    let edit = compact_button("Rename");
    edit.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[strong]
        id,
        #[strong]
        name,
        move |_| rename(
            &ui,
            "Rename space",
            &name,
            json!({"op":"rename_space","space":id})
        )
    ));
    row.add_suffix(&edit);
    if !default {
        let make_default = compact_button("Set default");
        make_default.connect_clicked(glib::clone!(
            #[weak]
            ui,
            #[strong]
            id,
            move |_| {
                if let Err(err) = call(&ui.core, json!({"op":"default","space":id})) {
                    error_dialog(&ui, &err);
                }
                ui.refresh(true);
            }
        ));
        row.add_suffix(&make_default);
    }
    let pair = compact_button("Invite");
    pair.connect_clicked(glib::clone!(
        #[weak]
        ui,
        #[strong]
        id,
        move |_| {
            match call(&ui.core, json!({"op":"invite","space":id})) {
                Ok(invite) => {
                    show_invite(&ui, &name, invite["ticket"].as_str().unwrap_or_default())
                }
                Err(err) => error_dialog(&ui, &err),
            }
        }
    ));
    row.add_suffix(&pair);
    group.add(&row);
    let full = space["attachment-mode"] != "on-demand";
    let mode = forms::choices(
        &group,
        "Attachments on this device",
        &["Full copy", "On demand"],
        u32::from(!full),
    );
    let total = space["attachments"]["total"].as_u64().unwrap_or_default();
    let available = space["attachments"]["available"]
        .as_u64()
        .unwrap_or_default();
    let unconfirmed = space["attachments"]["unconfirmed"]
        .as_u64()
        .unwrap_or_default();
    mode.set_subtitle(&format!(
        "{available} of {total} files available · {unconfirmed} without a confirmed second copy"
    ));
    mode.connect_selected_notify(glib::clone!(
        #[weak]
        ui,
        #[strong]
        id,
        move |mode| {
            let selection = if mode.selected() == 0 {
                "full"
            } else {
                "on-demand"
            };
            let existing = spaces(&ui.status.borrow())
                .iter()
                .find(|space| space["id"] == id)
                .map(|space| space["attachment-mode"] != "on-demand")
                .unwrap_or(true);
            if (selection == "full") == existing {
                return;
            }
            match call(
                &ui.core,
                json!({"op":"attachment_mode","space":id,"mode":selection}),
            ) {
                Ok(_) => ui.refresh(true),
                Err(error) => {
                    error_dialog(&ui, &error);
                    mode.set_selected(u32::from(!existing));
                    ui.refresh(true);
                }
            }
        }
    ));
    if let Some(peers) = space["peers"].as_array() {
        for peer in peers {
            let info = adw::ActionRow::new();
            info.set_use_markup(false);
            let device = peer["device"].clone();
            let id_prefix = short_id(&device);
            let alias = peer["name"].as_str().unwrap_or_default().to_owned();
            if alias.is_empty() {
                info.set_title(&format!("Paired device · {id_prefix}"));
            } else {
                info.set_title(&alias);
            }
            let mut message = match peer["error"].as_str().filter(|s| !s.is_empty()) {
                Some(err) => format!("Last sync {} · {err}", timestamp(&peer["synced"])),
                None => format!("Last sync {}", timestamp(&peer["synced"])),
            };
            if peer["attachment-mode"] == "full" {
                message.push_str(if peer["attachments-complete"] == true {
                    " · All attachments confirmed"
                } else {
                    " · Attachments pending"
                });
            } else if peer["attachment-mode"] == "on-demand" {
                message.push_str(" · On-demand attachments");
            }
            info.set_subtitle(&if alias.is_empty() {
                message
            } else {
                format!("{id_prefix} · {message}")
            });
            let edit = compact_button("Rename");
            edit.connect_clicked(glib::clone!(
                #[weak]
                ui,
                #[strong]
                device,
                move |_| rename(
                    &ui,
                    "Rename paired device",
                    &alias,
                    json!({"op":"rename_device","device":device})
                )
            ));
            info.add_suffix(&edit);
            let remove = compact_button("Unpair");
            remove.connect_clicked(glib::clone!(
                #[weak]
                ui,
                #[strong]
                id,
                move |_| {
                    let dialog = adw::AlertDialog::new(
                        Some("Unpair this device?"),
                        Some("Both devices keep their copies of this space."),
                    );
                    dialog.add_response("cancel", "Cancel");
                    dialog.add_response("unpair", "Unpair");
                    dialog.set_response_appearance("unpair", adw::ResponseAppearance::Destructive);
                    dialog.set_close_response("cancel");
                    dialog.connect_response(
                        Some("unpair"),
                        glib::clone!(
                            #[weak]
                            ui,
                            #[strong]
                            device,
                            #[strong]
                            id,
                            move |_, _| {
                                if let Err(err) = call(
                                    &ui.core,
                                    json!({"op":"unpair","space":id,"device":device}),
                                ) {
                                    error_dialog(&ui, &err);
                                }
                                ui.refresh(true);
                            }
                        ),
                    );
                    dialog.present(Some(&ui.window));
                }
            ));
            info.add_suffix(&remove);
            group.add(&info);
        }
    }
    group
}

fn show_invite(ui: &Workspace, name: &str, ticket: &str) {
    let dialog = adw::AlertDialog::new(
        None,
        Some(
            "Scan on your other device or copy the private invite. Keep Commonplace running. The invite expires in 10 minutes or after one use.",
        ),
    );
    dialog.set_heading(Some(&format!("Pair {name}")));
    if let Ok(qr) = qrcode::QrCode::new(ticket.as_bytes()) {
        let image = gtk::DrawingArea::builder()
            .content_width(232)
            .content_height(232)
            .build();
        image.set_draw_func(move |_, cr, w, h| {
            let n = qr.width();
            let size = (w.min(h) / (n as i32 + 8)).max(1);
            let extent = (n as i32 + 8) * size;
            cr.translate(((w - extent) / 2) as f64, ((h - extent) / 2) as f64);
            cr.scale(size as f64, size as f64);
            cr.set_source_rgb(1., 1., 1.);
            cr.rectangle(0., 0., n as f64 + 8., n as f64 + 8.);
            let _ = cr.fill();
            cr.set_source_rgb(0., 0., 0.);
            for y in 0..n {
                for x in 0..n {
                    if qr[(x, y)] == qrcode::Color::Dark {
                        cr.rectangle((x + 4) as f64, (y + 4) as f64, 1., 1.);
                    }
                }
            }
            let _ = cr.fill();
        });
        dialog.set_extra_child(Some(&image));
    }
    dialog.add_response("close", "Close");
    dialog.add_response("copy", "Copy invite");
    dialog.set_close_response("close");
    let ticket = ticket.to_owned();
    let clipboard = ui.window.clipboard();
    dialog.connect_response(Some("copy"), move |_, _| clipboard.set_text(&ticket));
    dialog.present(Some(&ui.window));
}

fn error_dialog(ui: &Workspace, err: &str) {
    let dialog = adw::AlertDialog::new(Some("Couldn’t update this space"), Some(err));
    dialog.add_response("ok", "OK");
    dialog.present(Some(&ui.window));
}
