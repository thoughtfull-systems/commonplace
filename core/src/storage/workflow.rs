//! Typed work fields are separate Loro registers. Scheduling and processing
//! leave the Markdown revision and Recently Edited timestamp untouched.
use super::*;
use chrono::{Local, NaiveDate};
use std::collections::HashSet;

pub(super) fn validate_body(req: &Value, new: bool) -> Result<&str> {
    let body = field(req, "body")?;
    if body.len() > 4 * 1024 * 1024 {
        return Err("Note exceeds 4 MiB".into());
    }
    if new && body.trim().is_empty() {
        return Err("Enter some text for the note".into());
    }
    Ok(body)
}

pub(super) fn create_note(doc: &LoroDoc, key: &str, kind: &str, body: &str) -> Result<LoroMap> {
    let map = doc.get_map("notes").insert_container(key, LoroMap::new())?;
    let time = now();
    map.insert("created", time)?;
    map.insert("modified", time)?;
    map.insert("body", body)?;
    map.insert("kind", kind)?;
    Ok(map)
}

pub(super) fn date(s: &str) -> Result<NaiveDate> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| "Use a valid YYYY-MM-DD date")?;
    if s.len() != 10 || d.to_string() != s {
        return Err("Use a YYYY-MM-DD date".into());
    }
    Ok(d)
}

pub(super) fn today(req: &Value) -> Result<NaiveDate> {
    match req.get("today") {
        Some(v) => date(v.as_str().ok_or("Invalid today")?),
        None => Ok(Local::now().date_naive()),
    }
}

// Optional text fields can be explicitly cleared without clearing absent fields.
fn optional<'a>(req: &'a Value, name: &str) -> Result<Option<&'a str>> {
    match &req[name] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.trim()).filter(|s| !s.is_empty())),
        _ => Err(format!("Invalid {name}").into()),
    }
}

const WORK_FIELDS: [&str; 7] = [
    "status",
    "project",
    "scheduled-on",
    "due-on",
    "blocked-by",
    "waiting-for",
    "completed",
];

impl Store {
    fn check_blocker(&self, key: &str, other: &str) -> Result<()> {
        let mut seen = HashSet::from([key.to_owned()]);
        let mut current = Some(other.to_owned());
        while let Some(id) = current {
            if !seen.insert(id.clone()) {
                return Err("A task cannot wait on itself or form a cycle".into());
            }
            let Ok((_, map)) = self.find(&id) else {
                if id == other {
                    return Err("Prerequisite task unavailable".into());
                }
                break;
            };
            if string(&map, "kind").as_deref() != Some("task") {
                return Err("Choose a task as the prerequisite".into());
            }
            current = string(&map, "blocked-by");
        }
        Ok(())
    }

    pub(super) fn mutate(&mut self, op: &str, req: &Value) -> Result<String> {
        let decision = if op == "triage" {
            Some(field(req, "decision")?)
        } else {
            None
        };
        let creating = op == "create";
        let key = if creating {
            id()
        } else {
            field(req, "id")?.to_owned()
        };
        let old = if creating {
            Value::Null
        } else {
            self.note(&key)?
        };
        if let Some(decision) = decision {
            if !matches!(decision, "keep" | "skip" | "trash" | "task" | "project") {
                return Err("Unknown Inbox decision".into());
            }
            if old["inbox"] != true || old["trashed"] == true {
                return Err("This note has already left Inbox".into());
            }
            if req["expected"] != old["version"] {
                return Err(
                    "This note changed on another device. Your draft is still here.".into(),
                );
            }
        }
        let mut space = if creating {
            optional(req, "space")?.map_or_else(|| self.config.default.clone(), str::to_owned)
        } else {
            field(&old, "space")?.to_owned()
        };
        let kind = match (op, decision) {
            (_, Some(kind @ ("task" | "project"))) => kind,
            ("triage", _) if req.get("kind").is_some() => field(req, "kind")?,
            ("update" | "skip" | "triage", _) => field(&old, "kind")?,
            _ => field(req, "kind")?,
        };
        let converting = op == "convert"
            || matches!(decision, Some("task" | "project"))
            || (decision.is_some() && old["kind"] != kind);
        let mut move_for_parent = false;
        if op == "skip" && (old["series"].is_null() || old["completed"] == true) {
            return Err("Choose an open recurring task to skip".into());
        }
        if old["series"].is_string()
            && (converting || (req.get("project").is_some() && req["project"] != old["project"]))
        {
            return Err("Keep the task with its series".into());
        }
        if creating && !matches!(kind, "memo" | "project" | "task") {
            return Err("Choose memo, task, or project".into());
        }
        let inbox_type_change = decision.is_some()
            && old["kind"] != kind
            && matches!(old["kind"].as_str(), Some("memo" | "task" | "project"))
            && matches!(kind, "memo" | "task" | "project");
        if converting
            && !inbox_type_change
            && !matches!(
                (old["kind"].as_str(), kind),
                (Some("memo"), "task" | "project") | (Some("task"), "project")
            )
        {
            return Err("A memo can become a task or project. A task can become a project.".into());
        }
        if inbox_type_change && old["kind"] == "project" && self.group(&key)?.1.len() > 1 {
            return Err("Move the project's tasks and series out before changing its type".into());
        }
        if converting
            && old["kind"] == "task"
            && self.spaces.values().any(|s| {
                s.doc.get_map("notes").keys().any(|k| {
                    map_for(&s.doc, k.as_str())
                        .and_then(|m| string(&m, "blocked-by"))
                        .as_deref()
                        == Some(&key)
                })
            })
        {
            return Err(
                "Clear the tasks waiting on this prerequisite before changing its type".into(),
            );
        }
        for name in req.as_object().ok_or("Expected note fields")?.keys() {
            if decision.is_some() {
                if !matches!(
                    name.as_str(),
                    "op" | "id"
                        | "decision"
                        | "body"
                        | "expected"
                        | "kind"
                        | "today"
                        | "archived"
                        | "planning"
                ) && !(matches!(kind, "task" | "project")
                    && WORK_FIELDS.contains(&name.as_str()))
                {
                    return Err(format!("Unexpected Inbox field: {name}").into());
                }
                continue;
            }
            let allowed =
                matches!(
                    name.as_str(),
                    "op" | "id" | "today" | "planning" | "archived" | "trashed"
                ) || (name == "comment" && old["series"].is_string() && req["completed"] == true)
                    || (kind == "article" && name == "authors" && op == "update")
                    || (creating && (name == "body" || (name == "space" && kind == "memo")))
                    || (op != "update" && name == "kind")
                    || (matches!(kind, "task" | "project") && WORK_FIELDS.contains(&name.as_str()));
            if !allowed {
                return Err(format!("Unexpected {kind} field: {name}").into());
            }
        }
        let body = if creating {
            validate_body(req, true)?
        } else {
            ""
        };
        let mut changes = BTreeMap::<&str, Value>::new();
        if let Some(authors) = req.get("authors") {
            let names = Vec::<String>::deserialize(authors)?;
            clips::validate_authors(&names)?;
            if old["authors"] != *authors {
                changes.insert("authors", authors.clone());
            }
        }
        if let Some(decision) = decision {
            if matches!(decision, "keep" | "task" | "project") {
                changes.insert("inbox", false.into());
            }
            if decision == "trash" {
                changes.insert("trashed", true.into());
            }
            if req.get("body").is_some() {
                let body = validate_body(req, false)?;
                if old["body"] != body {
                    changes.insert("body", body.into());
                    changes.insert("modified", now().into());
                }
            }
        }
        if converting {
            changes.insert("kind", kind.into());
            if decision != Some("skip") {
                changes.insert("inbox", false.into());
            }
            changes.insert("modified", now().into());
            if kind == "project" {
                changes.insert("project", Value::Null);
                changes.insert("position", Value::Null);
            }
            if kind == "memo" {
                for name in WORK_FIELDS.into_iter().chain(["position", "completed-on"]) {
                    changes.insert(name, Value::Null);
                }
            }
        }
        if let Some(status) = req.get("status") {
            if !matches!(status.as_str(), Some("active" | "someday" | "maybe")) {
                return Err("Status must be active, someday, or maybe".into());
            }
            changes.insert("status", status.clone());
        }
        for name in ["scheduled-on", "due-on"] {
            if req.get(name).is_some() {
                let value = optional(req, name)?;
                if let Some(s) = value {
                    date(s)?;
                }
                changes.insert(name, json!(value));
            }
        }
        if req.get("project").is_some() {
            let project = optional(req, "project")?;
            if let Some(parent) = project {
                if kind != "task" {
                    return Err("Only tasks may belong to a project".into());
                }
                if parent == key {
                    return Err("A task cannot be its own project".into());
                }
                let p = self.note(parent)?;
                if p["kind"] != "project" || p["trashed"] == true || p["archived"] == true {
                    return Err("Choose an unarchived project outside Trash".into());
                }
                if creating {
                    space = field(&p, "space")?.to_owned();
                }
                if p["space"] != space {
                    if decision.is_some() && old["project"].is_null() && old["series"].is_null() {
                        space = field(&p, "space")?.to_owned();
                        move_for_parent = true;
                    } else {
                        return Err("Move the task to the project's space first".into());
                    }
                }
            }
            if old["project"].as_str() != project {
                changes.insert("project", json!(project));
                changes.insert("position", Value::Null);
            }
        }
        // A detached task keeps its archive and Trash flags, but no longer
        // needs the former parent to restore it.
        if changes.contains_key("project") && old["project"].is_string() {
            changes.insert("archived-with", Value::Null);
            changes.insert("trashed-with", Value::Null);
        }
        let waiting = optional(req, "waiting-for")?;
        let blocker = optional(req, "blocked-by")?;
        if waiting.is_some() && blocker.is_some() {
            return Err("Choose a waiting reason or one prerequisite".into());
        }
        if let Some(other) = blocker {
            self.check_blocker(&key, other)?;
        }
        for (name, value, other) in [
            ("waiting-for", waiting, blocker),
            ("blocked-by", blocker, waiting),
        ] {
            if req.get(name).is_some() || other.is_some() {
                changes.insert(name, json!(value));
            }
        }
        for name in ["planning", "completed", "archived", "trashed"] {
            if let Some(value) = req.get(name) {
                let enabled = value
                    .as_bool()
                    .ok_or_else(|| format!("{name} must be a boolean"))?;
                if old[name] == enabled {
                    continue;
                }
                changes.insert(name, value.clone());
                if name == "completed" {
                    if old["series"].is_string() {
                        changes.insert("skipped", (op == "skip").into());
                        changes.insert("comment", json!(optional(req, "comment")?));
                    }
                    changes.insert(
                        "completed-on",
                        if enabled {
                            today(req)?.to_string().into()
                        } else {
                            Value::Null
                        },
                    );
                }
            }
        }
        if old["owner"].is_string()
            && (changes.contains_key("trashed")
                || changes.contains_key("archived")
                || changes.contains_key("planning"))
        {
            return Err("Promote this image or manage it with its article".into());
        }
        let members = if matches!(kind, "project" | "journal" | "series" | "article")
            && !creating
            && (changes.contains_key("archived") || changes.contains_key("trashed"))
        {
            self.group(&key)?.1.into_iter().skip(1).collect()
        } else {
            vec![]
        };
        if move_for_parent {
            self.move_group(&key, &space)?;
        }
        let db = self.spaces.get_mut(&space).ok_or("Unknown space")?;
        let reindex = if creating || changes.contains_key("body") || changes.contains_key("authors")
        {
            std::slice::from_ref(&key)
        } else {
            &[]
        };
        db.change(reindex, |doc| {
            let map = if creating {
                create_note(doc, &key, kind, body)?
            } else {
                map_for(doc, &key).ok_or("Note not found")?
            };
            for (name, value) in changes {
                match name {
                    "archived" | "trashed" => {
                        set_group_flag(doc, &map, &key, &members, name, value == true)?;
                    }
                    "body" => editor::save_body(&map, value.as_str().ok_or("Expected Markdown")?)?,
                    _ if value.is_null() => map.delete(name)?,
                    _ => map.insert(name, LoroValue::from(value))?,
                }
            }
            Ok(())
        })?;
        Ok(key)
    }

    pub(super) fn members(&self, space: &str, project: &str) -> Vec<String> {
        let doc = &self.spaces[space].doc;
        let mut keys: Vec<_> = doc
            .get_map("notes")
            .keys()
            .filter_map(|key| {
                let m = map_for(doc, key.as_str())?;
                if string(&m, "kind").as_deref() != Some("task")
                    || string(&m, "project").as_deref() != Some(project)
                {
                    return None;
                }
                Some((
                    integer(&m, "position"),
                    integer(&m, "created"),
                    key.to_string(),
                ))
            })
            .collect();
        keys.sort_by(|a, b| {
            let rank = |position| if position == 0 { i64::MAX } else { position };
            rank(a.0)
                .cmp(&rank(b.0))
                .then(a.1.cmp(&b.1))
                .then(a.2.cmp(&b.2))
        });
        keys.into_iter().map(|(_, _, key)| key).collect()
    }

    pub(super) fn reorder(&mut self, key: &str, direction: &str) -> Result<String> {
        let note = self.note(key)?;
        let space = field(&note, "space")?;
        let project = note["project"]
            .as_str()
            .ok_or("Only project tasks can be reordered")?;
        let mut keys = self.members(space, project);
        keys.retain(|k| self.note(k).is_ok_and(|n| n["trashed"] != true));
        let pos = keys
            .iter()
            .position(|k| k == key)
            .ok_or("Task unavailable")?;
        let new = match direction {
            "up" => pos.saturating_sub(1),
            "down" => (pos + 1).min(keys.len() - 1),
            _ => return Err("Choose up or down".into()),
        };
        keys.swap(pos, new);
        self.spaces.get_mut(space).unwrap().change(&[], |doc| {
            for (i, k) in keys.iter().enumerate() {
                map_for(doc, k)
                    .ok_or("Task unavailable")?
                    .insert("position", i as i64 + 1)?;
            }
            Ok(())
        })?;
        Ok(key.to_owned())
    }
}

fn set_group_flag(
    doc: &LoroDoc,
    map: &LoroMap,
    key: &str,
    members: &[String],
    name: &str,
    enabled: bool,
) -> Result<()> {
    let marker = format!("{name}-with");
    if !enabled && string(map, &marker).is_some() {
        return Err("Restore or unarchive the parent note first".into());
    }
    map.insert(name, enabled)?;
    for child in members {
        let task = map_for(doc, child).ok_or("Missing child note")?;
        if enabled {
            if matches!(
                task.get(name),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ) {
                continue;
            }
            task.insert(&marker, key)?;
            task.insert(name, true)?;
        } else if string(&task, &marker).as_deref() == Some(key) {
            task.delete(&marker)?;
            task.insert(name, false)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_target_can_be_created_in_the_current_notes_space() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut db = Store::open(dir.path())?;
        let other = db.create_space("Research")?;
        let target = db.write(
            "create",
            &json!({"kind":"memo","body":"# New topic","space":other["id"]}),
        )?;
        assert_eq!(target["space"], other["id"]);
        assert_eq!(target["title"], "New topic");
        assert!(
            db.write(
                "create",
                &json!({"kind":"memo","body":"Missing","space":"missing"})
            )
            .is_err()
        );
        assert_ne!(
            db.write("create", &json!({"kind":"memo","body":"Another note"}))?["space"],
            other["id"]
        );
        Ok(())
    }

    #[test]
    fn inbox_review_preserves_drafts_and_note_identity() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let captured = db.write("capture", &json!({"body":"Follow up"}))?;
        let request = json!({"id":captured["id"],"expected":captured["version"],"body":"Make the call","decision":"skip"});
        let skipped = db.write("triage", &request)?;
        assert_eq!(skipped["inbox"], true);
        assert!(db.write("triage", &request).is_err());
        let task=db.write("triage",&json!({"id":captured["id"],"expected":skipped["version"],"body":"Call Alex","decision":"task"}))?;
        assert_eq!(task["kind"], "task");
        assert_eq!(task["inbox"], false);
        assert_eq!(task["id"], captured["id"]);
        assert_eq!(task["space"], captured["space"]);
        assert_eq!(db.list(&json!({"query":"Alex"}))?["notes"], json!([task]));
        assert!(
            db.write(
                "triage",
                &json!({"id":task["id"],"expected":task["version"],"decision":"trash"})
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn inbox_sorting_can_apply_work_fields_and_move_to_a_project() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let home = db.config.default.clone();
        let work = db.create_space("Work")?;
        db.set_default(field(&work, "id")?)?;
        let project = db.write("create", &json!({"kind":"project","body":"Garden"}))?;
        db.set_default(&home)?;
        let capture = db.write("capture", &json!({"body":"Buy seeds"}))?;
        let req = json!({"id":capture["id"],"expected":capture["version"],"decision":"skip","kind":"task",
            "project":project["id"],"scheduled-on":"2027-01-03","due-on":"2027-01-05","waiting-for":"Supplier"});
        let draft = db.write("triage", &req)?;
        assert_eq!(draft["inbox"], true);
        assert_eq!(draft["id"], capture["id"]);
        assert_eq!(draft["space"], project["space"]);
        assert_eq!(draft["project"], project["id"]);
        assert_eq!(draft["scheduled-on"], "2027-01-03");
        assert_eq!(draft["due-on"], "2027-01-05");
        assert_eq!(draft["waiting-for"], "Supplier");
        let req = json!({"id":draft["id"],"expected":draft["version"],"decision":"keep","status":"someday","waiting-for":null});
        let sorted = db.write("triage", &req)?;
        assert_eq!(sorted["status"], "someday");
        assert!(sorted["waiting-for"].is_null());
        assert_eq!(sorted["inbox"], false);
        assert_eq!(sorted["project"], project["id"]);
        Ok(())
    }

    #[test]
    fn inbox_type_can_be_changed_back_after_reopening() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let project = db.write("create", &json!({"kind":"project","body":"Garden"}))?;
        let blocker = db.write("create", &json!({"kind":"task","body":"Buy soil"}))?;
        let body = format!("Seeds\n[[{}]]", field(&project, "id")?);
        let capture = db.write("capture", &json!({"body":body}))?;
        let draft = db.write("triage", &json!({"id":capture["id"],"expected":capture["version"],"decision":"skip","kind":"task",
            "project":project["id"],"blocked-by":blocker["id"],"status":"maybe","scheduled-on":"2027-01-03","due-on":"2027-01-05","completed":true,"today":"2027-01-01"}))?;
        assert_eq!(draft["kind"], "task");
        assert_eq!(draft["inbox"], true);
        drop(db);
        let mut db = Store::open(tmp.path())?;
        let restored = db.note(field(&capture, "id")?)?;
        let memo = db.write("triage", &json!({"id":restored["id"],"expected":restored["version"],"decision":"keep","kind":"memo"}))?;
        assert_eq!(memo["kind"], "memo");
        assert_eq!(memo["inbox"], false);
        assert_eq!(memo["id"], capture["id"]);
        assert_eq!(memo["body"], capture["body"]);
        assert_eq!(memo["links"], capture["links"]);
        assert_eq!(memo["space"], capture["space"]);
        for name in [
            "project",
            "blocked-by",
            "waiting-for",
            "scheduled-on",
            "due-on",
            "position",
            "completed-on",
        ] {
            assert!(memo[name].is_null(), "{name} survived conversion to a memo");
        }
        assert_eq!(memo["status"], "active");
        assert_eq!(memo["completed"], false);
        Ok(())
    }

    #[test]
    fn inbox_project_draft_can_change_type_but_keeps_existing_members_safe() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let capture = db.write("capture", &json!({"body":"An idea"}))?;
        let project = db.write("triage", &json!({"id":capture["id"],"expected":capture["version"],"decision":"skip","kind":"project"}))?;
        let task = db.write("triage", &json!({"id":project["id"],"expected":project["version"],"decision":"skip","kind":"task"}))?;
        assert_eq!(task["kind"], "task");
        assert!(
            db.write("convert", &json!({"id":task["id"],"kind":"memo"}))
                .is_err()
        );
        let project = db.write(
            "triage",
            &json!({"id":task["id"],"expected":task["version"],"decision":"skip","kind":"project"}),
        )?;
        let child = db.write(
            "create",
            &json!({"kind":"task","body":"Keep me linked","project":project["id"]}),
        )?;
        assert!(db.write("triage", &json!({"id":project["id"],"expected":project["version"],"decision":"keep","kind":"memo"})).is_err());
        assert_eq!(db.note(field(&child, "id")?)?["project"], project["id"]);
        assert_eq!(db.note(field(&project, "id")?)?["kind"], "project");
        Ok(())
    }

    #[test]
    fn completing_a_recurring_task_in_inbox_creates_its_successor() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let series = db.write("series", &json!({"body":"Water plants","start-on":"2030-01-01","unit":"month","today":"2030-01-01"}))?;
        let query = json!({"series":series["id"]});
        let first = db.list(&query)?["notes"][0].clone();
        db.write("process", &json!({"id":first["id"],"inbox":true}))?;
        let completed = db.write("triage", &json!({"id":first["id"],"expected":first["version"],"decision":"keep","completed":true,"today":"2030-01-01"}))?;
        assert_eq!(completed["completed"], true);
        assert_eq!(completed["inbox"], false);
        let notes = db.list(&query)?;
        assert_eq!(notes["notes"].as_array().unwrap().len(), 2);
        assert_eq!(notes["notes"][1]["recurrence-on"], "2030-02-01");
        assert_eq!(notes["notes"][1]["space"], first["space"]);
        Ok(())
    }

    #[test]
    fn project_copy_remaps_prerequisites_and_preserves_body_links() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let p = db.write("create", &json!({"kind":"project","body":"Run a class"}))?;
        let a = db.write(
            "create",
            &json!({"kind":"task","body":"Buy supplies","project":p["id"],"completed":true}),
        )?;
        let b=db.write("create",&json!({"kind":"task","body":format!("Teach [[{}]]",field(&a,"id")?),"project":p["id"],"blocked-by":a["id"]}))?;
        let copy = db.write("copy", &json!({"id":p["id"]}))?;
        let tasks = db.list(&json!({"project":copy["id"]}))?;
        let first = &tasks["notes"][0];
        let second = &tasks["notes"][1];
        assert_eq!(first["completed"], false);
        assert_eq!(second["blocked-by"], first["id"]);
        assert_eq!(second["body"], b["body"]);
        assert_eq!(second["links"], json!([a["id"]]));
        assert_eq!(db.note(field(&a, "id")?)?["completed"], true);
        Ok(())
    }

    #[test]
    fn detached_task_can_be_unarchived_after_parent_move() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let p = db.write("create", &json!({"kind":"project","body":"Workshop"}))?;
        let t = db.write(
            "create",
            &json!({"kind":"task","project":p["id"],"body":"Order supplies"}),
        )?;
        db.write("update", &json!({"id":p["id"],"archived":true}))?;
        db.write("update", &json!({"id":t["id"],"project":null}))?;
        let dest = db.create_space("Work")?;
        db.write("move", &json!({"id":p["id"],"space":dest["id"]}))?;
        let restored = db.write("update", &json!({"id":t["id"],"archived":false}))?;
        assert_eq!(restored["space"], t["space"]);
        assert_eq!(restored["archived"], false);
        Ok(())
    }

    #[test]
    fn invalid_changes_do_not_leak_partial_updates() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let old = db.write("capture", &json!({"body":"Dinner"}))?;
        let key = field(&old, "id")?;
        for bad in [
            json!({"id":key,"kind":"journal"}),
            json!({"id":key,"kind":"task","scheduled-on":"2026-02-30"}),
            json!({"id":key,"kind":"task","blocked-by":key}),
            json!({"id":key,"kind":"task","waiting-for":"Someone","blocked-by":key}),
            json!({"id":key,"kind":"task","project":key}),
        ] {
            assert!(db.write("convert", &bad).is_err());
            assert_eq!(db.note(key)?, old);
        }
        Ok(())
    }
}
