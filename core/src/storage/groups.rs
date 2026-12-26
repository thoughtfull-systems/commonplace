//! Move a complete group in two durable per-space commits. The local marker
//! survives a restart between the copy and the removal. IDs never change.
use super::*;
const PENDING: &str = "pending-move.json";

#[derive(Serialize, Deserialize)]
struct Move {
    token: String,
    source: String,
    destination: String,
    keys: Vec<String>,
}

fn duplicate(doc: &LoroDoc, key: &str, original: &LoroMap) -> Result<LoroMap> {
    let new = doc.get_map("notes").insert_container(key, LoroMap::new())?;
    // Copy raw fields, including fields this client does not understand.
    for field in original.keys() {
        let Some(ValueOrContainer::Value(value)) = original.get(field.as_str()) else {
            return Err("Cannot copy this note's nested fields on this version".into());
        };
        new.insert(field.as_str(), value)?;
    }
    Ok(new)
}

impl Store {
    pub(super) fn group(&self, key: &str) -> Result<(String, Vec<String>)> {
        let (source, map) = self.find(key)?;
        let mut keys = vec![key.to_owned()];
        if let Some(kind @ ("project" | "journal" | "series" | "article")) =
            string(&map, "kind").as_deref()
        {
            let doc = &self.spaces[source].doc;
            // Preserve the original task order when assigning IDs to a copy.
            if kind == "project" {
                keys.extend(self.members(source, key));
            }
            for k in doc.get_map("notes").keys() {
                let Some(child) = map_for(doc, k.as_str()) else {
                    continue;
                };
                if kind == "project" && string(&child, "kind").as_deref() != Some("series") {
                    continue;
                }
                let relation = if kind == "article" { "owner" } else { kind };
                if string(&child, relation).as_deref() == Some(key) {
                    keys.push(k.to_string());
                }
            }
        }
        Ok((source.to_owned(), keys))
    }

    fn mark_move(&self, key: &str, destination: &str) -> Result<Move> {
        let (source, keys) = self.group(key)?;
        if !self.spaces.contains_key(destination) {
            return Err("Unknown destination space".into());
        }
        if source == destination {
            return Err("Already in that space".into());
        }
        let note = self.note(key)?;
        if note["owner"].is_string() {
            return Err("Promote this image or move the entire article".into());
        }
        if note["journal"].is_string() || note["series"].is_string() {
            return Err("Move the parent journal or series instead".into());
        }
        if note["project"].is_string() {
            return Err("Remove this task from its project or move the whole project".into());
        }
        if !self.missing_move_attachments(key, destination)?.is_empty() {
            return Err("Download the attachment before moving it to another space".into());
        }
        // Check before writing the marker. A destination still awaiting the
        // previous move's removal must not prevent ordinary library startup.
        for member in &keys {
            if map_for(&self.spaces[destination].doc, member).is_some() {
                return Err(
                    "This space still has a copy. Sync both spaces before moving it back.".into(),
                );
            }
            let original =
                map_for(&self.spaces[&source].doc, member).ok_or("Move source unavailable")?;
            if original
                .values()
                .any(|value| matches!(value, ValueOrContainer::Container(_)))
            {
                return Err("This version cannot move nested fields".into());
            }
        }
        let plan = Move {
            token: id(),
            source,
            destination: destination.into(),
            keys,
        };
        save(&self.root.join(PENDING), &serde_json::to_vec(&plan)?)?;
        Ok(plan)
    }

    fn save_destination(&mut self, plan: &Move) -> Result<()> {
        let from = &self
            .spaces
            .get(&plan.source)
            .ok_or("Move source unavailable")?
            .doc;
        let to = &self
            .spaces
            .get(&plan.destination)
            .ok_or("Move destination unavailable")?
            .doc;
        let mut copies = Vec::new();
        for key in &plan.keys {
            if let Some(map) = map_for(to, key) {
                if string(&map, "move-token").as_deref() == Some(&plan.token) {
                    continue;
                }
                return Err("Destination already contains a different copy of this note".into());
            }
            copies.push((
                key,
                map_for(from, key).ok_or("Move source note unavailable")?,
            ));
        }
        if copies.is_empty() {
            return Ok(());
        }
        for (_, original) in &copies {
            self.copy_move_attachment(&plan.source, &plan.destination, original)?;
        }
        self.spaces
            .get_mut(&plan.destination)
            .unwrap()
            .change(&plan.keys, |doc| {
                for (key, original) in copies {
                    let map = duplicate(doc, key, &original)?;
                    map.insert("move-depth", integer(&original, "move-depth") + 1)?;
                    map.insert("move-token", plan.token.as_str())?;
                }
                Ok(())
            })
    }

    fn finish_move(&mut self, plan: &Move) -> Result<()> {
        self.save_destination(plan)?;
        self.spaces
            .get_mut(&plan.source)
            .unwrap()
            .change(&plan.keys, |doc| {
                let notes = doc.get_map("notes");
                for key in &plan.keys {
                    if notes.get(key).is_some() {
                        notes.delete(key)?;
                    }
                }
                Ok(())
            })?;
        fs::remove_file(self.root.join(PENDING))?;
        File::open(&self.root)?.sync_all()?;
        Ok(())
    }

    pub(super) fn resume_move(&mut self) -> Result<()> {
        let marker = self.root.join(PENDING);
        if marker.try_exists()? {
            let plan: Move = serde_json::from_slice(&fs::read(marker)?)?;
            if plan.source == plan.destination || plan.keys.is_empty() {
                return Err("Invalid pending move".into());
            }
            self.finish_move(&plan)?;
        }
        Ok(())
    }

    pub(super) fn move_group(&mut self, key: &str, destination: &str) -> Result<String> {
        let plan = self.mark_move(key, destination)?;
        self.finish_move(&plan)?;
        Ok(key.to_owned())
    }

    pub(super) fn copy_group(&mut self, key: &str) -> Result<String> {
        let (space, mut keys) = self.group(key)?;
        keys.retain(|k| {
            k == key
                || self
                    .note(k)
                    .is_ok_and(|n| n["series"].is_null() && n["journal"].is_null())
        });
        let ids: BTreeMap<_, _> = keys.iter().map(|k| (k.clone(), id())).collect();
        let new_keys: Vec<_> = ids.values().cloned().collect();
        self.spaces
            .get_mut(&space)
            .unwrap()
            .change(&new_keys, |doc| {
                for k in &keys {
                    let old = map_for(doc, k).ok_or("Copy source unavailable")?;
                    let new = duplicate(doc, &ids[k], &old)?;
                    for name in [
                        "review-on",
                        "memory",
                        "suspended",
                        "series",
                        "recurrence-on",
                        "cycle",
                        "skipped",
                        "comment",
                        "prompt",
                        "move-token",
                        "move-depth",
                        "completed-on",
                        "archived-with",
                        "trashed-with",
                        "completed",
                        "inbox",
                        "planning",
                        "archived",
                        "trashed",
                        "pdf-reading-position",
                        "pdf-notes-visible",
                        "capture-hash",
                        "owner",
                    ] {
                        new.delete(name)?;
                    }
                    for name in old.keys() {
                        if name.as_str().starts_with("review:")
                            || name.as_str().starts_with("prompt:")
                        {
                            new.delete(name.as_str())?;
                        }
                    }
                    for name in ["blocked-by", "project", "owner"] {
                        if let Some(link) = string(&old, name)
                            && let Some(new_link) = ids.get(&link)
                        {
                            new.insert(name, new_link.as_str())?;
                        }
                    }
                    if string(&old, "kind").as_deref() == Some("article")
                        && let Some(mut body) = string(&old, "body")
                    {
                        for link in crate::markdown::wikilinks(&body).into_iter().rev() {
                            let target = link.target.split('#').next().unwrap_or_default();
                            if let Some(new_key) = ids.get(target) {
                                let replacement =
                                    body[link.range.clone()].replacen(target, new_key, 1);
                                body.replace_range(link.range, &replacement);
                            }
                        }
                        new.insert("body", body.as_str())?;
                    }
                    if string(&old, "kind").as_deref() == Some("highlight")
                        && let Some(source) = string(&old, "pdf-source")
                        && let Some(body) = string(&old, "body")
                    {
                        new.insert(
                            "body",
                            body.replace(
                                &format!("{source}#highlight-{k}"),
                                &format!("{source}#highlight-{}", ids[k]),
                            ),
                        )?;
                    }
                    let time = now();
                    new.insert("created", time)?;
                    new.insert("modified", time)?;
                }
                Ok(())
            })?;
        Ok(ids[key].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_move_at_each_boundary() -> Result<()> {
        for stage in 0..=2 {
            let temp = tempfile::tempdir()?;
            let mut db = Store::open(temp.path())?;
            let source = db.config.default.clone();
            let dest = db.create_space("Work")?;
            let dest = field(&dest, "id")?;
            let p = db.write("create", &json!({"kind":"project","body":"Build"}))?;
            let key = field(&p, "id")?;
            let task = db.write(
                "create",
                &json!({"kind":"task","body":"Done","project":key,"completed":true}),
            )?;
            let task_id = field(&task, "id")?;
            let plan = db.mark_move(key, dest)?;
            if stage >= 1 {
                db.save_destination(&plan)?;
                db.spaces.get_mut(dest).unwrap().write(
                    "edit",
                    key,
                    &json!({"body":"Later edit"}),
                )?;
                assert_eq!(db.note(key)?["body"], "Later edit");
                assert_eq!(db.list(&json!({}))?["notes"].as_array().unwrap().len(), 2);
            }
            if stage == 2 {
                let bytes = fs::read(temp.path().join(PENDING))?;
                db.finish_move(&plan)?;
                save(&temp.path().join(PENDING), &bytes)?;
            }
            drop(db);
            let mut db = Store::open(temp.path())?;
            assert!(!temp.path().join(PENDING).exists());
            assert_eq!(
                db.note(key)?["body"],
                if stage == 0 { "Build" } else { "Later edit" }
            );
            assert_eq!(db.note(task_id)?["space"], dest);
            assert_eq!(db.note(task_id)?["completed"], true);
            assert_eq!(db.list(&json!({"space":source}))?["notes"], json!([]));
            db.move_group(key, &source)?;
            assert_eq!(db.note(task_id)?["space"], source);
        }
        Ok(())
    }
}
