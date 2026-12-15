use super::*;

#[test]
#[ignore = "requires a test display"]
fn capture_edit_process() {
    adw::init().unwrap();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE).unwrap();
    layout::install_style();
    let library = tempfile::tempdir().unwrap();
    let core = Arc::new(Core::open(library.path()).unwrap());
    let ui = Workspace::new(&app, core.clone());
    ui.open(None);
    assert!(ui.current.borrow().is_null());

    let work = call(&core, json!({"op":"create_space","name":"Work"})).unwrap();
    ui.refresh(true);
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
    assert_eq!(ui.current.borrow()["title"], "Example");
    assert_ne!(ui.current.borrow()["space"], work["id"]);
    assert_eq!(ui.current.borrow()["inbox"], true);
    ui.layout.editor.buffer().set_text("A changed memo");
    assert!(ui.dirty.get());
    assert!(ui.save());
    let id = ui.current.borrow()["id"].clone();
    let get = || call(&core, json!({"op":"get","id":id})).unwrap();
    assert_eq!(get()["body"], "A changed memo");

    let _ = call(
        &core,
        json!({"op":"edit","id":id,"body":"Changed in the CLI"}),
    )
    .unwrap();
    ui.refresh(false);
    assert_eq!(text(&ui.layout.editor), "Changed in the CLI");

    ui.layout.search.set_text("Changed");
    ui.filter_changed();
    ui.layout.editor.buffer().set_text("New title");
    assert!(ui.save());
    ui.refresh(false);
    assert_eq!(ui.current.borrow()["id"], id);
    assert_eq!(text(&ui.layout.editor), "New title");
    ui.filter_changed();
    assert!(ui.current.borrow().is_null());
    ui.layout.search.set_text("");
    ui.filter_changed();

    ui.process();
    assert_eq!(get()["inbox"], false);
    assert!(ui.current.borrow().is_null());
    ui.layout.all.set_active(true);
    assert_eq!(ui.current.borrow()["id"], id);
    ui.process();
    assert_eq!(get()["inbox"], true);

    ui.layout.editor.buffer().set_text("Local draft");
    call(&core, json!({"op":"edit","id":id,"body":"Another update"})).unwrap();
    ui.refresh(false);
    assert_eq!(text(&ui.layout.editor), "Local draft");
    assert!(!ui.save());
    assert_eq!(get()["body"], "Another update");
    assert!(ui.layout.recover.is_visible());
    ui.window.destroy();
    ui.capture.window.destroy();
}
