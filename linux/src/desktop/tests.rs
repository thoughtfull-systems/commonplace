use super::*;

#[test]
#[ignore = "requires a test display"]
fn capture_edit_process() {
    gtk::test_synced(capture_flow);
}

fn capture_flow() {
    adw::init().unwrap();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    layout::install_style();
    date_picker_accepts_selected_day();
    let library = tempfile::tempdir().unwrap();
    let core = Arc::new(Core::open(library.path()).unwrap());
    let ui = Workspace::new(&app, core.clone());
    ui.open(None);
    wait_for_layout(ui.layout.pages.upcast_ref());
    assert!(ui.current.borrow().is_null());
    assert_eq!(ui.chat_note_id(), None);
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.chat", None).unwrap();
    assert!(ui.layout.chat.shows_sidebar());
    let sidebar = ui.layout.chat.sidebar().unwrap();
    wait_for_layout(&sidebar);
    let transcript = find(&sidebar, &|view: &gtk::ScrolledWindow| !view.has_frame()).unwrap();
    assert!(
        !transcript.is_overlay_scrolling(),
        "The chat scrollbar needs its own gutter"
    );
    let draft = find(&sidebar, &|view: &gtk::ScrolledWindow| view.has_frame()).unwrap();
    assert!(!draft.is_overlay_scrolling());
    let answer = gtk::Box::new(gtk::Orientation::Vertical, 8);
    markdown::reply(&answer, "- **Coordination");
    markdown::reply(
        &answer,
        "- **Coordination.** Help *others* & listen. [1][3]\n- `**literal**`",
    );
    let passage = find(&answer, &|label: &gtk::Label| {
        label.text().contains("Coordination")
    })
    .unwrap();
    assert_eq!(
        passage.text().as_str(),
        "Coordination. Help others & listen. [1][3]"
    );
    assert!(passage.label().contains("<b>Coordination.</b>"));
    assert!(passage.label().contains("<i>others</i>"));
    assert!(passage.is_selectable());
    assert!(find(&answer, &|label: &gtk::Label| label.text() == "•").is_some());
    assert!(find(&answer, &|label: &gtk::Label| label.text() == "**literal**").is_some());
    let url = "https://bank.example/offer";
    markdown::reply(&answer, r"Terms [\[2\]](<https://bank.example/offer>).");
    let inline = find(&answer, &|label: &gtk::Label| label.text() == "Terms [2].").unwrap();
    assert!(inline.label().contains(url));
    let row = chat::citation(
        &ui,
        &json!({
            "number":2, "title":"Checking offer", "url":url, "domain":"bank.example"
        }),
    );
    assert!(find(&row, &|link: &gtk::LinkButton| link.uri() == url).is_some());
    assert!(find(&row, &|label: &gtk::Label| label.text() == "bank.example").is_some());
    find(&sidebar, &|b: &gtk::Button| {
        b.label().as_deref() == Some("Set up chat…")
    })
    .unwrap()
    .emit_clicked();
    let settings = ui.window.visible_dialog().unwrap();
    let key = find(&settings, &|_: &adw::PasswordEntryRow| true).unwrap();
    let test = find(&settings, &|b: &gtk::Button| {
        b.label().as_deref() == Some("Test API key")
    })
    .unwrap();
    assert!(!test.is_sensitive());
    key.set_text("invalid entry");
    assert!(test.is_sensitive());
    test.emit_clicked();
    let until = Instant::now() + Duration::from_secs(3);
    while !test.is_sensitive() && Instant::now() < until {
        while glib::MainContext::default().iteration(false) {}
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        find(&settings, &|label: &gtk::Label| {
            label.text().contains("without quotes or spaces")
        })
        .is_some()
    );
    key.set_text("");
    let model = find(&settings, &|row: &adw::ComboRow| row.title() == "Model").unwrap();
    assert!(model.model().unwrap().n_items() > 1);
    model.set_selected(1);
    let chosen = model
        .selected_item()
        .and_downcast::<gtk::StringObject>()
        .unwrap()
        .string();
    settings
        .default_widget()
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    let state = call(&core, json!({"op":"chat_state"})).unwrap();
    assert_eq!(state["settings"]["model"], chosen.as_str());
    assert_eq!(state["configured"], false);
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.chat", None).unwrap();
    assert!(!ui.layout.chat.shows_sidebar());

    let work = call(&core, json!({"op":"create_space","name":"Work"})).unwrap();
    ui.refresh(true);
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.spaces", None).unwrap();
    let spaces_dialog = ui.window.visible_dialog().unwrap();
    let work_row = find(&spaces_dialog, &|row: &adw::ActionRow| {
        row.title() == "Work"
    })
    .unwrap();
    find(&work_row, &|button: &gtk::Button| {
        button.label().as_deref() == Some("Rename")
    })
    .unwrap()
    .emit_clicked();
    let rename = ui.window.visible_dialog().unwrap();
    find_entry(&rename).unwrap().set_text("Studio");
    rename
        .default_widget()
        .unwrap()
        .downcast::<gtk::Button>()
        .unwrap()
        .emit_clicked();
    assert!(
        spaces(&ui.status.borrow())
            .iter()
            .any(|space| space["id"] == work["id"] && space["name"] == "Studio")
    );
    spaces_dialog.close();
    ui.layout.scope.set_selected(2);
    ui.capture();
    ui.capture
        .editor
        .buffer()
        .set_text("# Example\nA thought to revisit");
    gtk::prelude::WidgetExt::activate_action(&ui.capture.window, "win.capture", None).unwrap();
    assert!(!ui.capture.has_draft());
    assert!(!ui.capture.window.is_visible());
    assert!(ui.current.borrow().is_null());
    ui.layout.scope.set_selected(0);
    let captured = call(&core, json!({"op":"list","view":"inbox"})).unwrap()["notes"][0].clone();
    assert_ne!(captured["space"], work["id"]);
    assert!(ui.current.borrow().is_null());
    let skipped = call(&core, json!({"op":"capture","body":"Leave in Inbox"})).unwrap();
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.inbox-review", None).unwrap();
    assert_eq!(
        ui.layout.pages.visible_child_name().as_deref(),
        Some("inbox")
    );
    assert!(ui.window.visible_dialog().is_none());
    assert!(!ui.window.lookup_action("show-tasks").unwrap().is_enabled());
    let review = &ui.layout.inbox;
    let click = |label| {
        find(review, &|b: &gtk::Button| {
            b.label().as_deref() == Some(label)
        })
        .expect(label)
        .emit_clicked()
    };
    let editor = find(review, &|_: &gtk::TextView| true).unwrap();
    assert_eq!(text(&editor), "# Example\nA thought to revisit");
    let kind = find(review, &|widget: &gtk::DropDown| {
        widget.widget_name() == "inbox-type"
    })
    .unwrap();
    assert_eq!(kind.selected(), 0);
    editor
        .buffer()
        .set_text("# Example\nProcessed from Inbox review");
    click("Process");
    assert_eq!(text(&editor), "Leave in Inbox");
    let incoming = call(
        &core,
        json!({"op":"capture","body":"Arrived during review"}),
    )
    .unwrap();
    click("Skip");
    click("Close review");
    ui.refresh(true);
    assert_eq!(
        ui.layout.pages.visible_child_name().as_deref(),
        Some("library")
    );
    assert!(ui.window.lookup_action("show-tasks").unwrap().is_enabled());
    assert!(ui.current.borrow().is_null());
    ui.select(0);
    assert_eq!(
        ui.layout.pages.visible_child_name().as_deref(),
        Some("note")
    );
    assert_eq!(ui.current.borrow()["id"], captured["id"]);
    assert_eq!(ui.chat_note_id().as_deref(), captured["id"].as_str());
    assert_eq!(ui.current.borrow()["inbox"], false);
    assert_eq!(ui.current.borrow()["kind"], "memo");

    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.inbox-review", None).unwrap();
    assert_eq!(ui.chat_note_id(), None);
    let editor = find(review, &|_: &gtk::TextView| true).unwrap();
    assert_eq!(text(&editor), "Leave in Inbox");
    editor.buffer().set_text("Save before leaving");
    let kind = find(review, &|widget: &gtk::DropDown| {
        widget.widget_name() == "inbox-type"
    })
    .unwrap();
    kind.set_selected(1);
    find(review, &|button: &gtk::Button| {
        button.widget_name() == "inbox-exit"
    })
    .unwrap()
    .emit_clicked();
    assert_eq!(
        ui.layout.pages.visible_child_name().as_deref(),
        Some("note")
    );
    assert_eq!(ui.current.borrow()["id"], captured["id"]);
    let result = call(&core, json!({"op":"get","id":skipped["id"]})).unwrap();
    assert_eq!(result["inbox"], true);
    assert_eq!(result["body"], "Save before leaving");
    assert_eq!(result["kind"], "task");

    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.inbox-review", None).unwrap();
    let kind = find(review, &|widget: &gtk::DropDown| {
        widget.widget_name() == "inbox-type"
    })
    .unwrap();
    assert_eq!(kind.selected(), 1);
    kind.set_selected(0);
    click("Process");
    let memo = call(&core, json!({"op":"get","id":skipped["id"]})).unwrap();
    assert_eq!(memo["kind"], "memo");
    assert_eq!(memo["inbox"], false);
    assert_eq!(memo["body"], "Save before leaving");
    find(review, &|button: &gtk::Button| {
        button.widget_name() == "inbox-exit"
    })
    .unwrap()
    .emit_clicked();
    for note in [skipped, incoming] {
        call(&core, json!({"op":"update","id":note["id"],"trashed":true})).unwrap();
    }

    let active = ui.current.borrow()["id"].clone();
    let editor = &ui.layout.editor;
    editor.end();
    let before = editor.source();
    editor.type_text("[");
    editor.type_text("[");
    let menu = editor.link_popup().expect("typed picker");
    let entry = find(&menu, &|_: &gtk::SearchEntry| true).unwrap();
    wait_for_layout(menu.upcast_ref());
    assert!(ui.window.visible_dialog().is_none());
    assert_eq!(menu.parent().as_ref(), Some(editor.upcast_ref()));
    // Use the keyboard before the async search returns, just as a fast typist does.
    entry.set_text("  New linked title 17034  ");
    entry.emit_by_name::<()>("activate", &[]);
    wait_until(|| editor.source().ends_with("]]"));
    let saved = call(&core, json!({"op":"get","id":active})).unwrap();
    let linked = saved["links"][0].as_str().expect("newly created target");
    assert_eq!(saved["body"], format!("{before}[[{linked}]]"));
    assert_eq!(
        call(&core, json!({"op":"get","id":linked})).unwrap()["body"],
        "# New linked title 17034"
    );
    // A second search with a nonempty query keeps Create on top, but Enter
    // selects the existing result. Escape leaves the exact selection alone.
    editor.end();
    editor.type_text("[");
    editor.type_text("[");
    let menu = editor.link_popup().unwrap();
    let entry = find(&menu, &|_: &gtk::SearchEntry| true).unwrap();
    let list = find(&menu, &|_: &gtk::ListBox| true).unwrap();
    picker_badges_and_archive_order(&ui, &entry, &list);
    entry.set_text("New linked title 17034");
    wait_until(|| list.selected_row().is_some_and(|row| row.index() == 1));
    assert!(list.row_at_index(0).is_some());
    entry.emit_by_name::<()>("stop-search", &[]);
    wait_until(|| editor.link_popup().is_none());
    assert_eq!(
        editor.source(),
        format!("{}[[", saved["body"].as_str().unwrap())
    );
    let undo = || {
        let _ = editor.key(gtk::gdk::Key::z, gtk::gdk::ModifierType::CONTROL_MASK);
    };
    undo();
    assert_eq!(editor.source(), saved["body"]);
    editor.end();
    editor.type_text("[");
    editor.type_text("[");
    let menu = editor.link_popup().unwrap();
    let entry = find(&menu, &|_: &gtk::SearchEntry| true).unwrap();
    entry.set_text("New linked title 17034");
    entry.emit_by_name::<()>("activate", &[]);
    wait_until(|| editor.link_popup().is_none());
    let original = saved["body"].as_str().unwrap();
    assert_eq!(editor.source(), format!("{original}[[{linked}]]"));
    undo();
    assert_eq!(editor.source(), format!("{original}[["));
    undo();
    assert_eq!(editor.source(), original);
    ui.save();
    let at = before.len() + 2;
    editor.select(commonplace_core::markdown::editor::Selection {
        anchor: at + 3,
        head: at,
    });
    assert!(editor.follow_link_at_caret());
    assert_eq!(ui.current.borrow()["id"], linked);
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.back", None).unwrap();
    assert_eq!(ui.current.borrow()["id"], active);
    assert_eq!(editor.selection().head, at);
    assert_eq!(editor.selection().anchor, at + 3);
    assert_eq!(editor.source(), saved["body"]);
    let related = &ui.layout.panel.related;
    wait_for_layout(related.upcast_ref());
    let scroller = editor.scroll_parent().unwrap().0;
    assert!(scroller.is_mapped());
    // Compare outer allocations, including the editor's one-pixel frame.
    let pane = &ui.layout.note_pane;
    let adaptive = pane
        .first_child()
        .unwrap()
        .downcast::<adw::BreakpointBin>()
        .unwrap();
    let column = adaptive.child().unwrap();
    let original = pane.width();
    for width in [560, 1920, original] {
        // Complete the allocation immediately instead of waiting for the breakpoint animation.
        adaptive.allocate(width, pane.height(), -1, None);
        column.allocate(width, pane.height(), -1, None);
        let frame = scroller.compute_bounds(pane).unwrap();
        let links = related.compute_bounds(pane).unwrap();
        assert_eq!(frame.x(), links.x());
        assert_eq!(frame.width(), links.width());
        let expected = if width <= 860 {
            width - 28
        } else {
            width * 2 / 3
        };
        assert!((f64::from(frame.width()) - f64::from(expected)).abs() <= 2.);
    }

    call(&core, json!({"op":"update","id":linked,"trashed":true})).unwrap();

    // Exercise the real note/session loading path, including the asynchronous grid request.
    let table_body = "A table\n\n| column | second |\n|---|---|\n| first | **last** |\n\nend";
    editor.replace_all(table_body);
    assert!(ui.save());
    let deadline = Instant::now() + Duration::from_secs(5);
    while find(editor, &|widget: &gtk::Grid| {
        widget.has_css_class("cp-table")
    })
    .is_none()
    {
        assert!(Instant::now() < deadline, "No live Markdown table");
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(editor.source(), table_body);
    assert!(!ui.dirty.get());

    ui.layout.editor.replace_all("A changed memo");
    assert!(ui.dirty.get());
    assert!(ui.save());
    let id = ui.current.borrow()["id"].clone();
    let get = || call(&core, json!({"op":"get","id":id})).unwrap();
    assert_eq!(get()["body"], "A changed memo");

    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.back", None).unwrap();
    assert_eq!(
        ui.layout.pages.visible_child_name().as_deref(),
        Some("library")
    );
    assert!(ui.current.borrow().is_null());
    ui.select(0);

    let _ = call(
        &core,
        json!({"op":"edit","id":id,"body":"Changed in the CLI"}),
    )
    .unwrap();
    ui.refresh(false);
    assert_eq!(ui.layout.editor.source(), "Changed in the CLI");

    ui.layout.search.set_text("Changed");
    ui.filter_changed();
    ui.layout.editor.replace_all("New title");
    assert!(ui.save());
    ui.refresh(false);
    assert_eq!(ui.current.borrow()["id"], id);
    assert_eq!(ui.layout.editor.source(), "New title");
    ui.filter_changed();
    assert!(ui.current.borrow().is_null());
    ui.layout.search.set_text("");
    ui.filter_changed();

    follow_through(&ui, &work, &id);
    weekly_routine(&ui);
    file_notes(&ui);
    web_clip(&ui);
    youtube_transcript(&ui);
    assert!(!ui.layout.chat.shows_sidebar());
    pdf::tests::viewer_highlight_roundtrip(&ui);
    ui.open(id.as_str());
    assert!(ui.layout.note_pane.is_visible());
    assert!(!ui.layout.file_notes_toggle.is_visible());
    ui.layout.editor.replace_all("Local draft");
    call(&core, json!({"op":"edit","id":id,"body":"Another update"})).unwrap();
    ui.refresh(false);
    assert_eq!(ui.layout.editor.source(), "Local draft");
    assert!(!ui.save());
    assert_eq!(get()["body"], "Another update");
    assert!(ui.layout.recover.is_visible());
    ui.window.destroy();
    ui.capture.window.destroy();
}

fn inline_picture(
    ui: &Workspace,
) -> (
    gtk::graphene::Rect,
    commonplace_core::markdown::editing::LinkTarget,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let context = glib::MainContext::default();
    loop {
        if let Some(image) = ui.layout.editor.first_image() {
            return image;
        }
        assert!(Instant::now() < deadline, "No live inline image");
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn youtube_transcript(ui: &Rc<Workspace>) {
    let jump = "https://www.youtube.com/watch?v=Fall_4-21Am&t=3723";
    let saved = call(
        &ui.core,
        json!({
            "op":"import_web_clip",
            "clip":{
                "title":"Winter planting", "url":"https://www.youtube.com/watch?v=Fall_4-21Am",
                "body":[format!("## Transcript\n\n[1:02:03]({jump}) · Photoperiod affects the harvest.")]
            },
            "images":[]
        }),
    ).unwrap();
    let result = call(&ui.core, json!({"op":"list", "query":"Photoperiod"})).unwrap();
    assert_eq!(result["notes"][0]["id"], saved["note"]);
    ui.open(saved["note"].as_str());
    let editor = &ui.layout.editor;
    let source = editor.source();
    let at = source.find("1:02:03").unwrap();
    assert!(source.contains("Photoperiod"));
    assert_eq!(
        editor.link_at_offset(at),
        Some(commonplace_core::markdown::editing::LinkTarget::Web(
            jump.to_owned()
        ))
    );
}

fn web_clip(ui: &Rc<Workspace>) {
    let image = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 1672, 941)
        .unwrap();
    image.fill(0x2d3c58ff);
    let png = image.save_to_bufferv("png", &[]).unwrap();
    let saved = call(
        &ui.core,
        json!({
            "op":"import_web_clip",
            "clip":{"title":"Reading", "url":"https://example.org/article",
                "body":["Before\n\n",{"image":0,"alt":"Cup"},"\n\nAfter\n\n".repeat(40)]},
            "images":[{"data":glib::base64_encode(&png).as_str()}]
        }),
    )
    .unwrap();
    ui.open(saved["note"].as_str());
    assert_eq!(ui.current.borrow()["kind"], "article");
    assert!(ui.layout.editor.source().contains("Cup"));
    let (picture, target) = inline_picture(ui);
    let width = ui.layout.editor.width();
    assert!(
        picture.width() >= (width.min(820) - 48) as f32
            && picture.height() >= picture.width() / 2.0,
        "Picture {}×{} in a {width}px editor",
        picture.width(),
        picture.height()
    );
    assert!(ui.layout.editor.follow_link(Some(target)));
    assert_eq!(ui.current.borrow()["id"], saved["images"][0]);
    assert_eq!(ui.current.borrow()["owner"], saved["note"]);
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.promote-image", None).unwrap();
    assert!(ui.current.borrow()["owner"].is_null());
}

fn file_notes(ui: &Rc<Workspace>) {
    let source = tempfile::tempdir().unwrap();
    let path = source.path().join("notes.txt");
    std::fs::write(&path, b"attachment contents").unwrap();
    let imported = call(
        &ui.core,
        json!({"op":"import_file", "path":path.to_str().unwrap(), "mime":"text/plain"}),
    )
    .unwrap();
    let key = imported["id"].as_str().unwrap();
    assert_eq!(imported["kind"], "file");
    assert_eq!(imported["file-available"], true);
    assert_eq!(imported["inbox"], false);
    ui.open(Some(key));
    assert_eq!(ui.current.borrow()["id"], key);
    assert!(ui.notes.borrow().iter().any(|note| note["id"] == key));
    assert!(
        find(&ui.layout.panel.heading, &|button: &gtk::Button| {
            button.label().as_deref() == Some("Open file") && button.is_visible()
        })
        .is_some()
    );
    let opened = call(&ui.core, json!({"op":"open_file","id":key})).unwrap();
    assert_eq!(
        std::fs::read(opened["path"].as_str().unwrap()).unwrap(),
        b"attachment contents"
    );

    call(&ui.core, json!({"op":"process","id":key,"inbox":true})).unwrap();
    gtk::prelude::WidgetExt::activate_action(&ui.window, "win.inbox-review", None).unwrap();
    assert!(
        find(&ui.layout.inbox, &|button: &gtk::Button| {
            button.label().as_deref() == Some("Open file") && button.is_visible()
        })
        .is_some()
    );
    find(&ui.layout.inbox, &|button: &gtk::Button| {
        button.label().as_deref() == Some("Process")
    })
    .unwrap()
    .emit_clicked();
    find(&ui.layout.inbox, &|button: &gtk::Button| {
        button.label().as_deref() == Some("Close review")
    })
    .unwrap()
    .emit_clicked();
    assert_eq!(
        call(&ui.core, json!({"op":"get","id":key})).unwrap()["inbox"],
        false
    );
    ui.open(Some(key));
    assert!(ui.notes.borrow().iter().any(|note| note["id"] == key));
    let png_path = source.path().join("photo.png");
    let pixels =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4).unwrap();
    pixels.fill(0x335588ff);
    pixels.savev(&png_path, "png", &[]).unwrap();
    let image = call(
        &ui.core,
        json!({"op":"import_file","path":png_path.to_str().unwrap(),"mime":"image/png"}),
    )
    .unwrap();
    assert_eq!(image["inbox"], false);
    ui.open(image["id"].as_str());
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ui.layout.file_preview.widget.is_visible() && Instant::now() < deadline {
        for _ in 0..100 {
            if !context.iteration(false) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ui.layout.file_preview.widget.paintable().is_some());
    assert!(ui.layout.file_preview.widget.is_visible());
    assert!(ui.layout.file_notes_toggle.is_visible());
    assert!(ui.layout.note_pane.is_visible());
    ui.layout
        .editor
        .replace_all("Photo\nMy notes about the photo");
    ui.layout.file_notes_toggle.set_active(false);
    assert!(!ui.layout.note_pane.is_visible());
    assert!(ui.layout.file_preview.widget.is_visible());
    ui.layout.file_notes_toggle.set_active(true);
    assert!(ui.layout.note_pane.is_visible());
    assert_eq!(ui.layout.editor.source(), "Photo\nMy notes about the photo");
    assert!(ui.save());
    ui.layout.file_notes_toggle.set_active(false);
    ui.open(Some(key));
    assert!(!ui.layout.file_preview.widget.is_visible());
    assert!(!ui.layout.note_pane.is_visible());
    ui.open(image["id"].as_str());
    assert!(!ui.layout.note_pane.is_visible());
    ui.layout.file_notes_toggle.set_active(true);
    assert_eq!(ui.layout.editor.source(), "Photo\nMy notes about the photo");
    let body = format!("A photo\n\n![[{}]]\n", image["id"].as_str().unwrap());
    let memo = call(&ui.core, json!({"op":"create","kind":"memo","body":body})).unwrap();
    ui.open(memo["id"].as_str());
    let (_, target) = inline_picture(ui);
    assert_eq!(
        target,
        commonplace_core::markdown::editing::LinkTarget::Note(
            image["id"].as_str().unwrap().parse().unwrap()
        )
    );
    assert_eq!(ui.layout.editor.source(), body);
    ui.open(Some(key));
    ui.layout.file_notes_toggle.set_active(false);
}

// GTK initialises once on a single thread. Exercise the second workflow in
// that same application and library, with a second space already available.
fn follow_through(ui: &Rc<Workspace>, work: &Value, original: &Value) {
    let run = |name| {
        gtk::prelude::WidgetExt::activate_action(&ui.window, name, None).unwrap();
    };
    let submit = || {
        let dialog = ui.window.visible_dialog().expect("open form");
        dialog
            .default_widget()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked();
    };
    let project = call(&ui.core, json!({"op":"capture","body":"Kitchen garden"})).unwrap();
    let id = &project["id"];
    run("win.inbox-review");
    let inbox = &ui.layout.inbox;
    let drop = |name: &str| {
        find(inbox, &|widget: &gtk::DropDown| {
            widget.widget_name() == name
        })
        .unwrap()
    };
    drop("inbox-type").set_selected(1);
    let due = find(inbox, &|widget: &gtk::MenuButton| {
        widget.widget_name() == "inbox-due-picker"
    })
    .unwrap();
    find(&due.popover().unwrap(), &|entry: &gtk::Entry| {
        entry.widget_name() == "inbox-due"
    })
    .unwrap()
    .set_text("2000-01-01");
    find(inbox, &|b: &gtk::Button| {
        b.label().as_deref() == Some("Process")
    })
    .unwrap()
    .emit_clicked();
    find(inbox, &|b: &gtk::Button| {
        b.label().as_deref() == Some("Close review")
    })
    .unwrap()
    .emit_clicked();
    run("win.execute");
    assert!(ui.current.borrow().is_null());
    ui.select(0);
    assert_eq!(ui.current.borrow()["id"], *id);
    assert_eq!(ui.current.borrow()["due-on"], "2000-01-01");
    call(&ui.core, json!({"op":"update","id":id,"due-on":null})).unwrap();
    ui.refresh(true);
    run("win.to-project");
    assert_eq!(ui.current.borrow()["kind"], "project");
    run("win.plan");
    ui.select(0);
    assert_eq!(ui.current.borrow()["section"], "No next action");

    work::tests::project_fields_notes_and_tasks_share_the_editor_scroll_area(ui, id);
    work::tests::inline_additions_keep_focus_drafts_and_project_context(ui, id);
    let children = || call(&ui.core, json!({"op":"list","project":id})).unwrap();
    let child = children()["notes"][0].clone();
    assert_eq!(child["title"], "Buy seeds");
    assert_eq!(child["inbox"], false);
    assert_eq!(
        call(&ui.core, json!({"op":"get","id":id})).unwrap()["body"],
        "Kitchen garden"
    );
    run("win.execute");
    assert_eq!(ui.notes.borrow().len(), 1);
    ui.select(0);
    assert_eq!(ui.current.borrow()["id"], *id);

    let body = format!(
        "Garden ideas\n[Plan](commonplace:note/{})",
        id.as_str().unwrap()
    );
    call(&ui.core, json!({"op":"edit","id":original,"body":body})).unwrap();
    ui.refresh(true);
    assert!(ui.layout.panel.related.is_visible());
    run("win.move");
    submit();
    assert_eq!(ui.current.borrow()["space"], work["id"]);
    assert_eq!(children()["notes"][0]["space"], work["id"]);
    assert_eq!(
        call(&ui.core, json!({"op":"list","backlinks":id})).unwrap()["notes"][0]["id"],
        *original
    );

    let capture = call(
        &ui.core,
        json!({"op":"capture","body":"Order garden supplies"}),
    )
    .unwrap();
    run("win.inbox-review");
    drop("inbox-type").set_selected(1);
    let search_for = |name: &str, query: &str, title: &str| {
        let button = find(inbox, &|widget: &gtk::MenuButton| {
            widget.widget_name() == name
        })
        .unwrap();
        let popup = button.popover().unwrap();
        let search = find(&popup, &|_: &gtk::SearchEntry| true).unwrap();
        search.set_text("unmatchablepickerquery");
        search.emit_by_name::<()>("search-changed", &[]);
        assert!(
            find(&popup, &|label: &gtk::Label| label.text()
                == "No matching notes")
            .is_some()
        );
        search.set_text(query);
        search.emit_by_name::<()>("search-changed", &[]);
        find(&popup, &|button: &gtk::Button| {
            button.label().is_some_and(|label| label.starts_with(title))
        })
        .unwrap()
        .emit_clicked();
    };
    search_for("inbox-parent-search", "Kitchen", "Kitchen garden");
    drop("inbox-status").set_selected(2);
    drop("inbox-waiting").set_selected(2);
    search_for("inbox-blocker-search", "seeds", "Buy seeds");
    let before = call(&ui.core, json!({"op":"get","id":capture["id"]})).unwrap();
    assert_eq!(before["kind"], "memo");
    assert_eq!(before["inbox"], true);
    find(inbox, &|button: &gtk::Button| {
        button.label().as_deref() == Some("Skip")
    })
    .unwrap()
    .emit_clicked();
    find(inbox, &|button: &gtk::Button| {
        button.label().as_deref() == Some("Close review")
    })
    .unwrap()
    .emit_clicked();
    let skipped = call(&ui.core, json!({"op":"get","id":capture["id"]})).unwrap();
    assert_eq!(skipped["kind"], "task");
    assert_eq!(skipped["project"], *id);
    assert_eq!(skipped["status"], "maybe");
    assert_eq!(skipped["blocked-by"], child["id"]);
    assert_eq!(skipped["inbox"], true);
    run("win.inbox-review");
    assert_eq!(drop("inbox-status").selected(), 2);
    assert_eq!(drop("inbox-waiting").selected(), 2);
    drop("inbox-waiting").set_selected(1);
    find(inbox, &|row: &gtk::Entry| {
        row.widget_name() == "inbox-reason"
    })
    .unwrap()
    .set_text("Supplier");
    for label in ["Process", "Close review"] {
        find(inbox, &|button: &gtk::Button| {
            button.label().as_deref() == Some(label)
        })
        .unwrap()
        .emit_clicked();
    }
    let sorted = call(&ui.core, json!({"op":"get","id":capture["id"]})).unwrap();
    assert_eq!(sorted["project"], *id);
    assert_eq!(sorted["space"], work["id"]);
    assert_eq!(sorted["waiting-for"], "Supplier");
    assert!(sorted["blocked-by"].is_null());
    assert_eq!(sorted["status"], "maybe");
    assert_eq!(sorted["inbox"], false);
    call(
        &ui.core,
        json!({"op":"update","id":sorted["id"],"trashed":true}),
    )
    .unwrap();

    ui.visit(child["id"].as_str().unwrap());
    run("win.details");
    let dialog = ui.window.visible_dialog().unwrap();
    let date = find_entry(&dialog).expect("scheduled date");
    date.set_text("2099-03-02");
    submit();
    assert_eq!(ui.current.borrow()["scheduled-on"], "2099-03-02");
    run("win.finish");
    assert_eq!(ui.current.borrow()["completed"], true);
    run("win.back");
    assert_eq!(ui.current.borrow()["id"], *id);
    run("win.review");
    assert_eq!(ui.notes.borrow().len(), 2);
    run("win.plan");
    ui.select(0);
    assert_eq!(ui.current.borrow()["id"], *id);
    run("win.archive");
    assert!(ui.current.borrow().is_null());
    assert_eq!(children()["notes"][0]["archived"], true);
    ui.open(original.as_str());
    assert_eq!(ui.current.borrow()["links"][0], *id);
}

#[track_caller]
pub(super) fn wait_until(mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(4);
    while !ready() {
        assert!(Instant::now() < until, "Widget did not settle");
        glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn wait_for_layout(widget: &gtk::Widget) {
    let context = glib::MainContext::default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !widget.is_mapped() || widget.width() == 0 {
        while context.pending() {
            context.iteration(false);
        }
        assert!(std::time::Instant::now() < deadline, "Widget has no layout");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn date_picker_accepts_selected_day() {
    let group = adw::PreferencesGroup::new();
    let row = forms::date(&group, "Due", &Value::Null);
    let window = gtk::Window::builder()
        .default_width(400)
        .child(&group)
        .build();
    window.present();
    let button = find(&row, &|button: &gtk::MenuButton| {
        button.tooltip_text().as_deref() == Some("Pick a date")
    })
    .unwrap();
    wait_for_layout(button.upcast_ref());
    let pencil = find(&row, &|image: &gtk::Image| image.has_css_class("edit-icon")).unwrap();
    assert!(pencil.measure(gtk::Orientation::Horizontal, -1).0 <= 1);
    button.popup();
    let calendar = find(&button.popover().unwrap(), &|_: &gtk::Calendar| true).unwrap();
    let day = find(&calendar, &|label: &gtk::Label| {
        label.has_css_class("day-number") && label.has_css_class("today")
    })
    .expect("today's calendar cell");
    wait_for_layout(day.upcast_ref());
    let today = glib::DateTime::now_local()
        .unwrap()
        .format("%Y-%m-%d")
        .unwrap();
    assert_eq!(calendar.date().format("%Y-%m-%d").unwrap(), today);
    assert!(row.text().is_empty());

    let bounds = day.compute_bounds(&calendar).unwrap();
    let x = f64::from(bounds.x() + bounds.width() / 2.0);
    let y = f64::from(bounds.y() + bounds.height() / 2.0);
    let controller = calendar
        .observe_controllers()
        .iter::<glib::Object>()
        .filter_map(Result::ok)
        .filter_map(|controller| controller.downcast::<gtk::EventController>().ok())
        .find(|controller| controller.name().as_deref() == Some("calendar-date-selection"))
        .unwrap();
    controller.emit_by_name::<()>("released", &[&1i32, &x, &y]);
    assert_eq!(row.text(), today);
    window.destroy();
}

fn find_entry(widget: &impl IsA<gtk::Widget>) -> Option<adw::EntryRow> {
    find(widget, &|_: &adw::EntryRow| true)
}

pub(super) fn find<T: IsA<gtk::Widget>>(
    widget: &impl IsA<gtk::Widget>,
    matches: &impl Fn(&T) -> bool,
) -> Option<T> {
    if let Some(item) = widget.dynamic_cast_ref::<T>()
        && matches(item)
    {
        return Some(item.clone());
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if let Some(item) = find(&widget, matches) {
            return Some(item);
        }
        child = widget.next_sibling();
    }
    None
}

fn weekly_routine(ui: &Rc<Workspace>) {
    let run = |name| gtk::prelude::WidgetExt::activate_action(&ui.window, name, None).unwrap();
    let dialog = || ui.window.visible_dialog().expect("open routine form");
    let submit = || {
        dialog()
            .default_widget()
            .unwrap()
            .downcast::<gtk::Button>()
            .unwrap()
            .emit_clicked()
    };
    let enter = |label: &str, value: &str| {
        find(&dialog(), &|entry: &adw::EntryRow| entry.title() == label)
            .expect(label)
            .set_text(value)
    };
    let click = |label: &str| {
        find(&dialog(), &|b: &gtk::Button| {
            b.label().as_deref() == Some(label)
        })
        .expect(label)
        .emit_clicked()
    };

    run("win.series");
    enter("Task title", "Every Tuesday");
    enter("First cycle", "2099-01-06");
    enter("Due offset", "2");
    click("Preview dates");
    submit();
    let template = ui.current.borrow().clone();
    assert_eq!(template["kind"], "series");
    let children = || call(&ui.core, json!({"op":"list","series":template["id"]})).unwrap();
    let first = children()["notes"][0].clone();
    assert_eq!(first["due-on"], "2099-01-08");
    ui.visit(first["id"].as_str().unwrap());
    run("win.skip-occurrence");
    enter("Comment (optional)", "Out of town");
    submit();
    assert_eq!(ui.current.borrow()["skipped"], true);
    assert_eq!(children()["notes"].as_array().unwrap().len(), 2);

    run("win.journal");
    enter("Journal title", "Garden log");
    click("Add question");
    enter("Label", "Rainfall");
    find(&dialog(), &|row: &adw::ComboRow| row.title() == "Answer")
        .unwrap()
        .set_selected(2);
    click("Add daily prompt");
    enter("Time (HH:MM)", "00:00");
    submit();
    let journal = ui.current.borrow().clone();
    assert_eq!(journal["kind"], "journal");
    assert!(journal["prompts"][0]["id"].is_string());
    let q = journal["questions"][0]["id"].as_str().unwrap();
    run("win.prompts");
    click("Skip");
    assert_eq!(
        call(&ui.core, json!({"op":"prompts"})).unwrap()["prompts"],
        json!([])
    );
    run("win.entry");
    enter("Entry date", "2026-03-21");
    enter("Rainfall", "2.5");
    submit();
    assert_eq!(ui.current.borrow()["answers"][q], 2.5);
    assert_eq!(ui.current.borrow()["entry-on"], "2026-03-21");
    ui.visit(journal["id"].as_str().unwrap());
    run("win.chart");
    assert!(find(&dialog(), &|label: &gtk::Label| label.text() == "2.5").is_some());
    dialog().close();
    ui.layout.set_view("timeline");
    assert_eq!(ui.notes.borrow().len(), 1);
    ui.layout.entry_from.set_text("2026-03-22");
    run("win.apply-entry-dates");
    assert!(ui.notes.borrow().is_empty());
    ui.layout.entry_from.set_text("2026-03-21");
    run("win.apply-entry-dates");
    assert_eq!(ui.notes.borrow().len(), 1);

    let exercise = call(&ui.core, json!({"op":"journal","body":"Exercise log"})).unwrap();
    call(
        &ui.core,
        json!({"op":"entry","journal":exercise["id"],"entry-on":"2026-03-21","body":"Walk"}),
    )
    .unwrap();
    ui.refresh(true);
    assert_eq!(ui.notes.borrow().len(), 2);

    let picker = &ui.layout.journal_picker;
    let model = picker.model();
    let select_journal = |id: &Value| {
        let index = ui
            .layout
            .journal_choices
            .borrow()
            .iter()
            .position(|(candidate, _)| id == candidate.as_str())
            .unwrap();
        picker.set_selected(index as u32 + 1);
        let context = glib::MainContext::default();
        for _ in 0..100 {
            if !context.iteration(false) {
                break;
            }
        }
        assert_eq!(picker.model(), model);
        assert_eq!(ui.notes.borrow().len(), 1);
        assert_eq!(ui.notes.borrow()[0]["journal"], *id);
    };
    select_journal(&exercise["id"]);
    select_journal(&journal["id"]);
    assert!(ui.layout.chart_host.is_visible());
    assert!(
        find(&ui.layout.chart_host, &|label: &gtk::Label| label.text()
            == "2.5")
        .is_some()
    );
    run("win.timeline-chart");
    assert!(!ui.layout.chart_host.is_visible());

    let create =
        |body: &str| call(&ui.core, json!({"op":"create","kind":"memo","body":body})).unwrap();
    let memo = create("Poem");
    let skipped = create("Skip me");
    let history = |n: &Value| call(&ui.core, json!({"op":"history","id":n["id"]})).unwrap();
    review::session(ui, vec![skipped.clone(), memo.clone()]);
    click("Skip");
    let toggle = find(&dialog(), &|b: &gtk::ToggleButton| {
        b.label().as_deref() == Some("Learning")
    })
    .unwrap();
    toggle.set_active(true);
    let editor = find(&dialog(), &|_: &gtk::TextView| true).unwrap();
    editor.buffer().set_text("Revised poem");
    editor.buffer().set_modified(true);
    click("Hard");
    assert_eq!(history(&skipped)["history"], json!([]));
    assert_eq!(history(&memo)["history"][0]["response"], "hard");
    assert_eq!(
        call(&ui.core, json!({"op":"get","id":memo["id"]})).unwrap()["body"],
        "Revised poem"
    );
}

// Zibaldone's picker exercises recurrence, archived styling and default
// selection through the live search entry, not by filling a mock list.
fn picker_badges_and_archive_order(ui: &Workspace, entry: &gtk::SearchEntry, list: &gtk::ListBox) {
    let request = |fields| call(&ui.core, fields).unwrap();
    let day = Local::now().date_naive().to_string();
    let series = request(
        json!({"op":"series","body":"Monthly followup 43219","unit":"month","start-on":day,"today":day}),
    );
    entry.set_text("Monthly followup 43219");
    wait_until(|| {
        (1..=2).filter_map(|i| list.row_at_index(i)).any(|row| {
            find(&row, &|badge: &gtk::Label| {
                badge.has_css_class("cp-type-pill") && badge.text() == "task"
            })
            .is_some()
                && find(&row, &|image: &gtk::Image| {
                    image.tooltip_text().as_deref() == Some("Recurring task")
                })
                .is_some()
        })
    });
    let label = "Picker comparison 75348";
    let create = || request(json!({"op":"create","kind":"memo","body":label}));
    let active = create();
    let archived = create();
    request(json!({"op":"update","id":archived["id"],"archived":true}));
    entry.set_text(label);
    wait_until(|| list.row_at_index(2).is_some());
    let first = list.row_at_index(1).unwrap();
    let last = list.row_at_index(2).unwrap();
    assert_eq!(list.selected_row(), Some(first.clone()));
    let style = |row: &gtk::ListBoxRow, class: &str| {
        let widget = find(row, &|l: &gtk::Label| l.has_css_class(class)).unwrap();
        widget.pango_context().font_description().unwrap().style()
    };
    wait_until(|| last.is_mapped());
    assert_eq!(style(&first, "title"), gtk::pango::Style::Normal);
    assert_eq!(style(&last, "title"), gtk::pango::Style::Italic);
    assert_eq!(style(&last, "subtitle"), gtk::pango::Style::Normal);
    for item in [active, archived, series] {
        request(json!({"op":"update","id":item["id"],"trashed":true}));
    }
}
