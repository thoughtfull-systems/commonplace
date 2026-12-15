//! Entries carry a snapshot of their questions. A renamed or retired choice
//! remains readable and searchable, while the IDs still allow aggregation.
use super::*;
use chrono::{Local, NaiveTime, Timelike};
use std::collections::HashSet;
use workflow::{date, today};

fn minutes(s: &str) -> Result<u32> {
    let t = NaiveTime::parse_from_str(s, "%H:%M").map_err(|_| "Use a time in HH:MM format")?;
    if s.len() != 5 {
        return Err("Use HH:MM".into());
    }
    Ok(t.hour() * 60 + t.minute())
}
fn clock(req: &Value) -> Result<u32> {
    if let Some(v) = req.get("now-time") {
        return minutes(v.as_str().ok_or("Invalid time")?);
    }
    let now = Local::now();
    Ok(now.hour() * 60 + now.minute())
}
fn stamp(items: &mut Value, label: bool) -> Result<()> {
    let mut seen = HashSet::new();
    for item in items.as_array_mut().ok_or("Expected a list")? {
        if !item.is_object() {
            return Err("Expected an object".into());
        }
        if label && field(item, "label")?.trim().is_empty() {
            return Err("Provide a label".into());
        }
        if item["id"].is_null() {
            item["id"] = id().into();
        }
        let key = field(item, "id")?;
        if key.trim().is_empty() || !seen.insert(key.to_owned()) {
            return Err("Use distinct non-empty IDs".into());
        }
    }
    Ok(())
}
fn validate(questions: &mut Value, prompts: &mut Value) -> Result<()> {
    stamp(questions, true)?;
    for q in questions.as_array_mut().unwrap() {
        match field(q, "type")? {
            "choice" => {
                stamp(&mut q["choices"], true)?;
                if q["choices"].as_array().unwrap().is_empty() {
                    return Err("Add at least one choice".into());
                }
            }
            "scale" => {
                if !matches!((q["min"].as_f64(),q["max"].as_f64()),(Some(a),Some(b)) if a<b) {
                    return Err("Set scale minimum below maximum".into());
                }
            }
            "prose" | "text" | "duration" | "number" | "time" | "yes-no" => {}
            _ => return Err("Invalid question type".into()),
        }
    }
    stamp(prompts, false)?;
    for p in prompts.as_array().unwrap() {
        let start = minutes(field(p, "time")?)?;
        if !p["until"].is_null() && minutes(field(p, "until")?)? < start {
            return Err("Prompt window must end on the same day after its start".into());
        }
    }
    Ok(())
}

fn validate_answers(questions: &Value, answers: &Value) -> Result<()> {
    for (k, v) in answers
        .as_object()
        .ok_or("Expected answers keyed by question ID")?
    {
        let q = questions
            .as_array()
            .ok_or("Missing questions")?
            .iter()
            .find(|q| q["id"] == *k)
            .ok_or("Unknown question")?;
        let valid = match field(q, "type")? {
            "text" => v.is_string(),
            "number" => v.is_number(),
            "duration" => v.as_f64().is_some_and(|v| v >= 0.),
            "scale" => v.as_f64().is_some_and(|v| {
                q["min"].as_f64().is_some_and(|min| min <= v)
                    && q["max"].as_f64().is_some_and(|max| max >= v)
            }),
            "yes-no" => v.is_boolean(),
            "time" => v.as_str().is_some_and(|t| minutes(t).is_ok()),
            "choice" => q["choices"]
                .as_array()
                .is_some_and(|cs| cs.iter().any(|c| c["id"] == *v)),
            _ => false,
        };
        if !valid {
            return Err(format!("Invalid answer for {}", field(q, "label")?).into());
        }
    }
    Ok(())
}

pub(super) fn search_text(m: &LoroMap) -> String {
    let mut text = string(m, "body").unwrap_or_default();
    if let Some(ValueOrContainer::Value(qs)) = m.get("questions") {
        let answers = match m.get("answers") {
            Some(ValueOrContainer::Value(v)) => Value::from(v),
            _ => Value::Null,
        };
        for q in Value::from(qs).as_array().into_iter().flatten() {
            text.push('\n');
            text.push_str(q["label"].as_str().unwrap_or_default());
            let a = &answers[q["id"].as_str().unwrap_or_default()];
            if a.is_null() {
                continue;
            }
            text.push(' ');
            if let Some(c) = q["choices"]
                .as_array()
                .and_then(|cs| cs.iter().find(|c| c["id"] == *a))
            {
                text.push_str(c["label"].as_str().unwrap_or_default())
            } else if let Some(s) = a.as_str() {
                text.push_str(s)
            } else {
                text.push_str(&a.to_string())
            }
        }
    }
    text
}

fn occurrences(j: &Value, day: &str) -> Result<Vec<(u32, String)>> {
    let mut list = vec![];
    for p in j["prompts"].as_array().ok_or("Missing prompt list")? {
        let seed = format!("prompt/{}/{}/{day}", field(j, "id")?, field(p, "id")?);
        let start = minutes(field(p, "time")?)?;
        let end = p["until"]
            .as_str()
            .map(minutes)
            .transpose()?
            .unwrap_or(start);
        let bits = u32::from_be_bytes(
            blake3::hash(seed.as_bytes()).as_bytes()[..4]
                .try_into()
                .unwrap(),
        );
        list.push((start + bits % (end - start + 1), stable_id(&seed)));
    }
    Ok(list)
}
fn prompt_key(j: &Value, day: &str, p: &str) -> Result<String> {
    if !occurrences(j, day)?.iter().any(|(_, id)| id == p) {
        return Err("Prompt does not match this journal and date".into());
    }
    Ok(format!("prompt:{p}"))
}
fn entry_day(req: &Value, old: &Value) -> Result<String> {
    match req.get("entry-on").or_else(|| old.get("entry-on")) {
        Some(v) => Ok(date(v.as_str().ok_or("Invalid entry date")?)?.to_string()),
        None => Ok(today(req)?.to_string()),
    }
}
fn draft_body(j: &Value, day: &str) -> String {
    let mut body = day.to_string();
    for q in j["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|q| q["type"] == "prose")
    {
        body.push_str("\n\n## ");
        body.push_str(q["label"].as_str().unwrap_or_default());
    }
    body
}
impl Store {
    pub(super) fn journal(&mut self, req: &Value) -> Result<String> {
        let (key, space, old) = self.template(req, "journal")?;
        let array = |name: &str| {
            req.get(name)
                .or_else(|| old.get(name))
                .cloned()
                .unwrap_or_else(|| json!([]))
        };
        let (mut questions, mut prompts) = (array("questions"), array("prompts"));
        validate(&mut questions, &mut prompts)?;
        self.spaces
            .get_mut(&space)
            .unwrap()
            .change(std::slice::from_ref(&key), |doc| {
                let m = if old.is_null() {
                    workflow::create_note(
                        doc,
                        &key,
                        "journal",
                        workflow::validate_body(req, true)?,
                    )?
                } else {
                    map_for(doc, &key).ok_or("Journal unavailable")?
                };
                m.insert("questions", LoroValue::from(questions))?;
                m.insert("prompts", LoroValue::from(prompts))?;
                Ok(())
            })?;
        Ok(key)
    }
    fn parent_journal(&self, req: &Value) -> Result<Value> {
        let j = self.note(field(req, "journal")?)?;
        if j["kind"] != "journal" || j["trashed"] == true || j["archived"] == true {
            return Err("Choose an active journal".into());
        }
        Ok(j)
    }
    pub(crate) fn draft(&self, req: &Value) -> Result<Value> {
        let j = self.parent_journal(req)?;
        let day = entry_day(req, &Value::Null)?;
        Ok(json!({"body":draft_body(&j,&day),"entry-on":day,"questions":j["questions"]}))
    }
    pub(super) fn entry(&mut self, req: &Value) -> Result<String> {
        let j = self.parent_journal(req)?;
        let journal = field(&j, "id")?;
        let space = field(&j, "space")?;
        let (key, old) = if req.get("id").is_some() {
            let k = field(req, "id")?;
            let n = self.note(k)?;
            if n["journal"] != journal {
                return Err("Entry belongs to another journal".into());
            }
            if req.get("expected").is_some_and(|v| v != &n["version"]) {
                return Err("Entry changed since opening".into());
            }
            (k.to_owned(), n)
        } else {
            (id(), Value::Null)
        };
        let day = entry_day(req, &old)?;
        let questions = old.get("questions").unwrap_or(&j["questions"]);
        let answers = req
            .get("answers")
            .or_else(|| old.get("answers"))
            .cloned()
            .unwrap_or_else(|| json!({}));
        validate_answers(questions, &answers)?;
        let body = if req.get("body").is_some() {
            workflow::validate_body(req, false)?.to_owned()
        } else {
            old["body"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| draft_body(&j, &day))
        };
        let prompt = if req.get("prompt").is_some() {
            let p = field(req, "prompt")?;
            let name = prompt_key(&j, &day, p)?;
            let (_, parent) = self.find(journal)?;
            if string(&parent, &name).is_some_and(|existing| existing != key) {
                return Err(
                    "Prompt already handled. Save a separate entry without the prompt.".into(),
                );
            }
            Some((p, name))
        } else {
            None
        };
        self.spaces
            .get_mut(space)
            .unwrap()
            .change(std::slice::from_ref(&key), |doc| {
                let m = if old.is_null() {
                    workflow::create_note(doc, &key, "entry", &body)?
                } else {
                    let m = map_for(doc, &key).ok_or("Entry unavailable")?;
                    m.insert("body", body.as_str())?;
                    m.insert("modified", now())?;
                    m
                };
                m.insert("journal", journal)?;
                m.insert("entry-on", day.as_str())?;
                m.insert("questions", LoroValue::from(questions.clone()))?;
                m.insert("answers", LoroValue::from(answers))?;
                if let Some((p, name)) = prompt {
                    map_for(doc, journal)
                        .ok_or("Journal unavailable")?
                        .insert(&name, key.as_str())?;
                    m.insert("prompt", p)?;
                }
                Ok(())
            })?;
        Ok(key)
    }

    pub(crate) fn prompts(&self, req: &Value) -> Result<Value> {
        let day = today(req)?.to_string();
        let now = clock(req)?;
        let mut out = vec![];
        let journals = self.list(&json!({"kind":"journal","space":req["space"]}))?;
        for j in journals["notes"].as_array().unwrap() {
            if j["archived"] == true {
                continue;
            }
            // Choose the newest time first, then check its state. Answering
            // the afternoon prompt must not resurrect a missed morning one.
            let Some((time, p)) = occurrences(j, &day)?
                .into_iter()
                .filter(|(t, _)| *t <= now)
                .max()
            else {
                continue;
            };
            let (_, map) = self.find(field(j, "id")?)?;
            let name = format!("prompt:{p}");
            if string(&map, &name).is_some() || integer(&map, &name) > i64::from(now) {
                continue;
            }
            out.push(json!({"id":p,"journal":j["id"],"title":j["title"],"entry-on":day,"time":format!("{:02}:{:02}",time/60,time%60)}));
        }
        Ok(json!({"prompts":out}))
    }
    pub(crate) fn prompt(&mut self, req: &Value) -> Result<()> {
        self.resume_move()?;
        let j = self.parent_journal(req)?;
        let key = prompt_key(&j, &today(req)?.to_string(), field(req, "prompt")?)?;
        let (_, m) = self.find(field(&j, "id")?)?;
        if string(&m, &key).is_some() {
            return Err("Prompt already handled".into());
        }
        let value = match field(req, "action")? {
            "skip" => json!("skip"),
            "snooze" => json!(
                i64::from(clock(req)?)
                    + req["minutes"]
                        .as_i64()
                        .filter(|n| (1..=1440).contains(n))
                        .ok_or("Choose 1 to 1440 minutes")?
            ),
            _ => return Err("Choose skip or snooze".into()),
        };
        self.spaces
            .get_mut(field(&j, "space")?)
            .unwrap()
            .change(&[], |_| Ok(m.insert(&key, LoroValue::from(value))?))?;
        self.generation += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompts_are_deterministic_and_answers_follow_the_journal() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let j=db.write("journal",&json!({"body":"Walks","prompts":[{"time":"07:30"},{"time":"14:00","until":"15:00"}],"questions":[
            {"type":"prose","label":"Thoughts"},{"type":"choice","label":"Sky","choices":[{"label":"Sunny"}]}]}))?;
        let work = db.create_space("Work")?;
        db.set_default(field(&work, "id")?)?;
        let args = json!({"today":"2028-02-09","now-time":"15:05"});
        let prompts = db.prompts(&args)?;
        let p = &prompts["prompts"][0];
        assert!(field(p, "time")? >= "14:00" && field(p, "time")? <= "15:00");
        drop(db);
        let mut db = Store::open(tmp.path())?;
        assert_eq!(prompts, db.prompts(&args)?);
        let q = &j["questions"][1];
        let mut req = json!({"journal":j["id"],"prompt":p["id"],"entry-on":p["entry-on"],"answers":{(field(q,"id")?):"unknown"}});
        assert!(db.write("entry", &req).is_err());
        assert_eq!(prompts, db.prompts(&args)?);
        req["answers"][field(q, "id")?] = q["choices"][0]["id"].clone();
        let entry = db.write("entry", &req)?;
        assert!(db.write("entry", &req).is_err());
        assert_eq!(entry["space"], j["space"]);
        assert_eq!(entry["body"], "2028-02-09\n\n## Thoughts");
        assert_eq!(db.prompts(&args)?["prompts"], json!([]));
        assert!(
            db.write("move", &json!({"id":entry["id"],"space":work["id"]}))
                .is_err()
        );
        db.write("move", &json!({"id":j["id"],"space":work["id"]}))?;
        let search = db.list(&json!({"query":"Sunny","space":work["id"]}))?;
        assert_eq!(search["notes"][0]["id"], entry["id"]);
        assert_eq!(db.prompts(&args)?["prompts"], json!([]));
        Ok(())
    }
}
