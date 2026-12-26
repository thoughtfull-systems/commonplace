//! Query selection and session order are local. Each note has one synced
//! FSRS state and a separately keyed history of ratings across both modes.
use super::*;
use chrono::Days;
use workflow::{date, today};

fn scalar(m: &LoroMap, k: &str) -> Option<Value> {
    match m.get(k) {
        Some(ValueOrContainer::Value(v)) => Some(v.into()),
        _ => None,
    }
}

fn memory(value: &Value) -> Result<fsrs::MemoryState> {
    let number = |name: &str| {
        value[name]
            .as_f64()
            .map(|n| n as f32)
            .ok_or("Invalid FSRS memory")
    };
    Ok(fsrs::MemoryState {
        difficulty: number("difficulty")?,
        stability: number("stability")?,
        stability_fast: number("stability_fast")?,
    })
}

impl Store {
    fn saved_filters(&self) -> Result<BTreeMap<String, Value>> {
        let path = self.root.join("filters.json");
        if !path.try_exists()? {
            return Ok(BTreeMap::new());
        }
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }
    pub(crate) fn filters(&mut self, op: &str, req: &Value) -> Result<Value> {
        let mut filters = self.saved_filters()?;
        if op == "filters" {
            let items: Vec<_> = filters
                .into_iter()
                .map(|(name, filter)| json!({"name":name,"filter":filter}))
                .collect();
            return Ok(json!({"filters":items}));
        }
        let name = field(req, "name")?.trim();
        if name.is_empty() {
            return Err("Provide a filter name".into());
        }
        if op == "delete_filter" {
            filters.remove(name).ok_or("Unknown filter")?;
        } else {
            let filter = &req["filter"];
            for (k, v) in filter.as_object().ok_or("Expected a filter")? {
                match k.as_str() {
                    "kind" | "space" | "query" | "project" | "linked-from" | "backlinks"
                    | "journal" | "series"
                        if v.is_string() => {}
                    "include-dated" if v.is_boolean() => {}
                    _ => return Err(format!("Invalid filter field: {k}").into()),
                }
            }
            filters.insert(name.to_owned(), filter.clone());
        }
        save(
            &self.root.join("filters.json"),
            &serde_json::to_vec(&filters)?,
        )?;
        self.generation += 1;
        Ok(json!({"ok":true}))
    }
    pub(crate) fn queue(&self, req: &Value) -> Result<Value> {
        let mut filter = if let Some(name) = req["saved"].as_str() {
            self.saved_filters()?
                .remove(name)
                .ok_or("Unknown saved filter")?
        } else {
            json!({})
        };
        for (k, v) in req.as_object().ok_or("Missing filter")? {
            if !v.is_null() {
                filter[k] = v.clone();
            }
        }
        let day = today(req)?.to_string();
        let mut result = self.list(&filter)?;
        let notes = result["notes"].as_array_mut().unwrap();
        notes.retain_mut(|n| {
            if n["owner"].is_string() {
                return false;
            }
            if ["inbox", "completed", "archived", "trashed", "suspended"]
                .iter()
                .any(|k| n[*k] == true)
            {
                return false;
            }
            if n["kind"] == "task"
                && filter["include-dated"] != true
                && ["scheduled-on", "due-on", "series"]
                    .iter()
                    .any(|k| n[*k].is_string())
            {
                return false;
            }
            let due = n["review-on"].as_str().unwrap_or(&day);
            if due > day.as_str() {
                return false;
            }
            n["review-date"] = due.to_owned().into();
            true
        });
        let nonce = id();
        notes.sort_by_cached_key(|n| {
            let hash = blake3::hash(format!("{nonce}/{}", n["id"]).as_bytes());
            (
                n["review-date"].as_str().unwrap().to_owned(),
                *hash.as_bytes(),
            )
        });
        Ok(result)
    }
    pub(super) fn rate(&mut self, op: &str, req: &Value) -> Result<String> {
        let key = field(req, "id")?;
        let (space, m) = self.find(key)?;
        if string(&m, "owner").is_some() {
            return Err("Promote this image before reviewing it separately".into());
        }
        let space = space.to_owned();
        let db = self.spaces.get_mut(&space).unwrap();
        if op == "suspend" {
            let value = req["suspended"]
                .as_bool()
                .ok_or("Set suspended to true or false")?;
            db.change(&[], |_| Ok(m.insert("suspended", value)?))?;
            return Ok(key.into());
        }
        let mode = field(req, "mode")?;
        let response = field(req, "response")?;
        let sooner = match (mode, response) {
            ("learning", "hard") | ("writing", "fruitful") => true,
            ("learning", "easy") | ("writing", "unfruitful") => false,
            ("learning" | "writing", "skip") => return Ok(key.into()),
            _ => return Err("Choose a response for the current review mode".into()),
        };
        let day = today(req)?;
        let (previous, elapsed) = if let Some(last) = scalar(&m, "memory") {
            let previous = date(field(&last, "reviewed-on")?)?;
            (
                Some(memory(&last["state"])?),
                (day - previous).num_days().max(0) as u32,
            )
        } else {
            (None, 0)
        };
        let options = fsrs::FSRS::default().next_states(previous, 0.9, elapsed)?;
        let next = if sooner { options.again } else { options.good };
        let interval = next.interval.round().clamp(1., 36500.) as u64;
        let due = day
            .checked_add_days(Days::new(interval))
            .ok_or("Review date out of range")?
            .to_string();
        let record = json!({"mode":mode,"response":response,"reviewed-on":day.to_string(),"reviewed-at":now(),"review-on":due,"interval":interval});
        db.change(&[], |_| {
            m.insert(&format!("review:{}", id()), LoroValue::from(record))?;
            m.insert("review-on", due.as_str())?;
            m.insert(
                "memory",
                LoroValue::from(json!({"reviewed-on":day.to_string(),"state":next.memory})),
            )?;
            Ok(())
        })?;
        Ok(key.into())
    }
    pub(crate) fn history(&self, req: &Value) -> Result<Value> {
        let (_, m) = self.find(field(req, "id")?)?;
        let mut history: Vec<_> = m
            .keys()
            .filter(|k| k.as_str().starts_with("review:"))
            .filter_map(|k| scalar(&m, k.as_str()))
            .collect();
        history.sort_by_key(|r| std::cmp::Reverse(r["reviewed-at"].as_i64()));
        Ok(json!({"history":history}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_fsrs_state_survives_restart_and_movement_but_resets_on_copy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let memo = db.write("create", &json!({"body":"Draft","kind":"memo"}))?;
        let id = &memo["id"];
        let due = db.write(
            "rate",
            &json!({"id":id,"mode":"learning","response":"easy","today":"2028-01-01"}),
        )?;
        let date1 = date(field(&due, "review-on")?)?;
        let start = date("2028-01-01")?;
        let fsrs = fsrs::FSRS::default();
        let initial = fsrs.next_states(None, 0.9, 0)?;
        assert_eq!(
            (date1 - start).num_days(),
            initial.good.interval.round().max(1.) as i64
        );
        let work = db.create_space("Work")?;
        db.write("move", &json!({"id":id,"space":work["id"]}))?;
        drop(db);
        let mut db = Store::open(tmp.path())?;
        let next = db.write(
            "rate",
            &json!({"id":id,"mode":"writing","response":"fruitful","today":date1.to_string()}),
        )?;
        let again = fsrs
            .next_states(
                Some(initial.good.memory),
                0.9,
                (date1 - start).num_days() as u32,
            )?
            .again;
        assert_eq!(
            (date(field(&next, "review-on")?)? - date1).num_days(),
            again.interval.round().max(1.) as i64
        );
        let skip = db.write(
            "rate",
            &json!({"id":id,"mode":"learning","response":"skip"}),
        )?;
        assert_eq!(skip, next);
        assert_eq!(
            db.history(&json!({"id":id}))?["history"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        let copy = db.write("copy", &json!({"id":id}))?;
        assert!(copy["review-on"].is_null());
        assert_eq!(db.history(&copy)?["history"], json!([]));
        Ok(())
    }
    #[test]
    fn queue_groups_by_day_without_enrolling_or_postponing_notes() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        for day in ["2028-01-10", "2028-01-01", "2028-01-02"] {
            let n = db.write("create", &json!({"kind":"memo","body":"Draft"}))?;
            db.write(
                "rate",
                &json!({"id":n["id"],"mode":"learning","response":"hard","today":day}),
            )?;
        }
        let fresh = db.write("create", &json!({"kind":"memo","body":"Draft"}))?;
        let req = json!({"today":"2028-01-05"});
        let result = db.queue(&req)?;
        let notes = result["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["review-date"], "2028-01-02");
        assert_eq!(notes[1]["review-date"], "2028-01-03");
        assert_eq!(notes[2]["review-date"], "2028-01-05");
        assert_eq!(db.note(field(&fresh, "id")?)?, fresh);
        Ok(())
    }
}
