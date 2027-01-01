use super::*;
use crate::desktop::tests::{find, wait_until};
pub(in crate::desktop) fn project_fields_notes_and_tasks_share_the_editor_scroll_area(
    ui: &Rc<Workspace>,
    id: &Value,
) {
    let editor = &ui.layout.editor;
    let fields = &ui.work.main.fields;
    let list = &ui.layout.panel.tasks;
    wait_until(|| fields.is_mapped() && fields.height() > 0);
    let column = editor.parent().unwrap();
    let editor_bounds = editor.compute_bounds(&column).unwrap();
    let header = fields.compute_bounds(&column).unwrap();
    let hierarchy = list.compute_bounds(&column).unwrap();
    assert!(fields.is_ancestor(editor));
    assert!(list.is_ancestor(&editor.scroll_parent().unwrap().0));
    assert!(header.y() > editor_bounds.y());
    assert!(header.bottom_right().y() <= editor_bounds.bottom_right().y());
    assert!(editor_bounds.bottom_right().y() <= hierarchy.y());
    let ribbon = &ui.work.main.ribbon;
    let done = ribbon
        .first_child()
        .and_downcast::<gtk::CheckButton>()
        .unwrap();
    assert!(done.label().is_none());
    let chip = find(ribbon, &|b: &gtk::MenuButton| {
        b.tooltip_text()
            .is_some_and(|s| s.starts_with("Scheduled date"))
    })
    .unwrap();
    assert!(find(&chip, &|label: &gtk::Label| label.text() == "—").is_some());
    chip.popup();
    let today = find(&chip.popover().unwrap(), &|b: &gtk::Button| {
        b.label().as_deref() == Some("Today")
    })
    .unwrap();
    today.emit_clicked();
    wait_until(|| ui.current.borrow()["scheduled-on"].is_string());
    let day = ui.current.borrow()["scheduled-on"].clone();
    let hint = &ui.work.main.hint;
    wait_until(|| hint.is_mapped());
    let hit = hint.compute_bounds(editor).unwrap().center();
    let target = editor
        .pick(
            f64::from(hit.x()),
            f64::from(hit.y()),
            gtk::PickFlags::DEFAULT,
        )
        .unwrap();
    assert!(target == *hint || target.is_ancestor(hint));
    hint.emit_clicked();
    assert_eq!(editor.source(), "Kitchen garden\n");
    editor.type_text("Check for shade.");
    assert_eq!(editor.source(), "Kitchen garden\nCheck for shade.");
    assert!(!hint.get_visible());
    let undo = || {
        let _ = editor.key(gtk::gdk::Key::z, gtk::gdk::ModifierType::CONTROL_MASK);
    };
    undo();
    undo();
    assert_eq!(editor.source(), "Kitchen garden");
    assert!(ui.save());
    let saved = call(&ui.core, json!({"op":"get","id":id})).unwrap();
    assert_eq!(saved["scheduled-on"], day);
}

pub(in crate::desktop) fn inline_additions_keep_focus_drafts_and_project_context(
    ui: &Rc<Workspace>,
    id: &Value,
) {
    let work = &ui.work;
    let entry = &work.entry;
    assert!(!entry.get_visible());
    work.add.emit_clicked();
    entry.emit_activate();
    assert!(entry.get_visible());
    entry.set_text("Buy seeds");
    entry.emit_activate();
    assert_eq!(entry.text(), "");
    entry.set_text("Keep typing");
    let parent = ui.current.borrow().clone();
    let child = call(&ui.core, json!({"op":"list","project":id})).unwrap()["notes"][0].clone();
    ui.open(child["id"].as_str());
    assert!(!ui.layout.panel.tasks.is_visible());
    assert_eq!(ui.current.borrow()["kind"], "task");
    ui.open(parent["id"].as_str());
    assert_eq!(work.entry.text(), "Keep typing");
    work.reveal_entry();
    let list = &ui.layout.panel.tasks;
    let toggle = || {
        find(list, &|b: &gtk::Button| {
            b.tooltip_text().as_deref() == Some("Buy seeds")
        })
        .unwrap()
        .emit_clicked()
    };
    assert_eq!(ui.current.borrow()["id"], *id);
    wait_until(|| list.is_mapped() && entry.is_mapped() && entry.width() > 0);
    let column = ui.layout.editor.parent().unwrap();
    let bounds = entry.compute_bounds(&column).unwrap();
    let inset = editor_widget::MARGIN_SIDES_PX as f32;
    assert!(bounds.x() >= inset, "entry {bounds:?}");
    assert!(bounds.bottom_right().x() <= column.width() as f32 - inset);
    assert!(entry.focus_child().is_some());
    ui.reload(Some(id.as_str().unwrap()));
    assert_eq!(entry.text(), "Keep typing");
    toggle();
    let editor = &work.editor;
    wait_until(|| editor.is_mapped() && editor.width() > 0 && editor.is_focus());
    let inline = editor.compute_bounds(&column).unwrap();
    assert!(inline.x() >= inset, "inline editor {inline:?}");
    assert!(inline.bottom_right().x() <= column.width() as f32 - inset);
    assert_eq!(ui.current.borrow()["id"], *id);
    assert_eq!(editor.source(), "Buy seeds");
    let close = find(&work.actions, &|b: &gtk::Button| {
        b.tooltip_text().as_deref() == Some("Close task editor")
    })
    .unwrap();
    let title = editor.cursor_rectangle();
    let rect = close.compute_bounds(editor).unwrap();
    assert!((title.y() as f32) < rect.bottom_right().y());
    assert!((title.y() + title.height()) as f32 > rect.y());
    assert!((title.x() as f32) < rect.x());
    let chip = find(&work.inline.ribbon, &|b: &gtk::MenuButton| {
        b.tooltip_text()
            .is_some_and(|s| s.starts_with("Scheduled date"))
    })
    .unwrap();
    assert!(chip.tooltip_text().unwrap().contains("Inherited"));
    let hint = &work.inline.hint;
    wait_until(|| hint.is_mapped());
    hint.emit_clicked();
    assert_eq!(editor.source(), "Buy seeds\n");
    editor.type_text("Compare varieties.");
    assert_eq!(editor.source(), "Buy seeds\nCompare varieties.");
    let task = work.task.borrow()["id"].clone();
    close.emit_clicked();
    assert!(!editor.is_mapped());
    let saved = call(&ui.core, json!({"op":"get","id":task})).unwrap();
    assert_eq!(saved["body"], "Buy seeds\nCompare varieties.");
    assert_eq!(ui.layout.editor.source(), "Kitchen garden");
    assert_eq!(entry.text(), "Keep typing");

    rename_preserves_notes_and_rejects_a_stale_title(ui, &task);
    let completed = &ui.work.completed;
    ui.change(json!({"op":"update","id":task,"completed":true}));
    assert!(find(list, &|l: &gtk::Label| l.text() == "Remote change").is_none());
    completed.set_active(true);
    assert!(find(list, &|l: &gtk::Label| l.text() == "Remote change").is_some());
    ui.change(json!({"op":"update","id":task,"completed":false}));
    completed.set_active(false);
    work.toggle(ui, task.as_str().unwrap());
    let due = find(&work.inline.ribbon, &|b: &gtk::MenuButton| {
        b.tooltip_text().is_some_and(|s| s.starts_with("Due date"))
    })
    .unwrap();
    due.popup();
    let input = find(&due.popover().unwrap(), &|e: &gtk::Entry| {
        e.placeholder_text().as_deref() == Some("YYYY-MM-DD")
    })
    .unwrap();
    input.set_text("2031-02-30");
    input.emit_activate();
    assert!(input.has_css_class("error"));
    input.set_text("2031-04-01");
    input.emit_activate();
    assert_eq!(
        call(&ui.core, json!({"op":"get","id":task})).unwrap()["due-on"],
        "2031-04-01"
    );
    assert_eq!(work.task.borrow()["due-on"], "2031-04-01");
    work.toggle(ui, task.as_str().unwrap());
    assert_eq!(ui.current.borrow()["id"], *id);
    let task = call(&ui.core, json!({"op":"get","id":task})).unwrap();
    assert_eq!(task["due-on"], "2031-04-01");
    ui.change(json!({"op":"update","id":task["id"],"due-on":null}));
    // Restore the workflow fixture before completing it in the action list.
    call(
        &ui.core,
        json!({"op":"edit","id":task["id"],"expected":task["version"],"body":"Buy seeds"}),
    )
    .unwrap();

    entry.set_text("");
    ui.change(json!({"op":"update","scheduled-on":null}));
}

fn rename_preserves_notes_and_rejects_a_stale_title(ui: &Rc<Workspace>, id: &Value) {
    let list = &ui.layout.panel.tasks;
    let edit = |label: &str| {
        let open = find(list, &|b: &gtk::Button| {
            b.tooltip_text().as_deref() == Some(label)
        })
        .unwrap_or_else(|| panic!("Did not find task {label}"));
        let controllers = open.observe_controllers();
        let clicks = (0..controllers.n_items())
            .find_map(|i| {
                controllers
                    .item(i)
                    .and_downcast::<gtk::GestureClick>()
                    .filter(|c| c.name().as_deref() == Some("task-title-clicks"))
            })
            .unwrap();
        clicks.emit_by_name::<()>("pressed", &[&2i32, &3.0f64, &3.0f64]);
        open.emit_clicked();
        let entry = ui.work.rename.borrow().as_ref().unwrap().entry.clone();
        entry.set_text("New task name");
        entry
    };
    let entry = edit("Buy seeds");
    let latest = call(&ui.core, json!({"op":"get","id":id})).unwrap();
    let external=call(&ui.core,json!({"op":"edit","id":id,"expected":latest["version"],"body":"Buy seeds\nBring the seed list."})).unwrap();
    entry.emit_activate();
    let updated = call(&ui.core, json!({"op":"get","id":id})).unwrap();
    assert_eq!(updated["body"], "New task name\nBring the seed list.");
    assert_ne!(updated["version"], external["version"]);
    let input = edit("New task name");
    input.set_text("This draft must survive a conflict");
    let remote=call(&ui.core,json!({"op":"edit","id":id,"expected":updated["version"],"body":"Remote change\nKeep this body."})).unwrap();
    assert!(!ui.save());
    assert_eq!(input.text(), "This draft must survive a conflict");
    ui.work.finish_title(ui, true);
    assert!(ui.save());
    assert_eq!(
        call(&ui.core, json!({"op":"get","id":id})).unwrap()["body"],
        remote["body"]
    );

    assert_eq!(ui.work.entry.text(), "Keep typing");
}
