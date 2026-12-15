//! A cycle number identifies the same successor even when two devices
//! independently finish an occurrence before syncing.
use super::*;
use chrono::{Datelike, Days, Months, NaiveDate};
use workflow::{date, today};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Keep,
    Jump,
    Interval,
}
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Rule {
    mode: Mode,
    every: u32,
    unit: Unit,
    start_on: String,
    scheduled_offset: Option<i32>,
    due_offset: Option<i32>,
}

fn offset(d: NaiveDate, days: i32) -> Result<NaiveDate> {
    d.checked_add_signed(chrono::TimeDelta::days(days.into()))
        .ok_or_else(|| "Date out of range".into())
}
impl Rule {
    fn parse(req: &Value, old: &Value) -> Result<Self> {
        let mut fields =
            json!({"mode":"keep","every":1,"unit":"day","start-on":today(req)?.to_string()});
        for name in [
            "mode",
            "unit",
            "every",
            "start-on",
            "scheduled-offset",
            "due-offset",
        ] {
            if let Some(v) = req.get(name).or_else(|| old.get(name)) {
                fields[name] = v.clone();
            }
        }
        let rule: Rule = serde_json::from_value(fields)?;
        let start = date(&rule.start_on)?;
        if rule.every == 0 || rule.every > 10000 {
            return Err("Every must be between 1 and 10000".into());
        }
        for n in [rule.scheduled_offset, rule.due_offset]
            .into_iter()
            .flatten()
        {
            if n.unsigned_abs() > 36500 {
                return Err("Offset exceeds 36500 days".into());
            }
            offset(start, n)?;
        }
        rule.nth(start, 1)?;
        Ok(rule)
    }
    fn nth(&self, anchor: NaiveDate, n: u32) -> Result<NaiveDate> {
        let steps = self
            .every
            .checked_mul(n)
            .ok_or("Recurrence exceeds date range")?;
        let d = match self.unit {
            Unit::Day => anchor.checked_add_days(Days::new(steps.into())),
            Unit::Week => anchor.checked_add_days(Days::new(7 * u64::from(steps))),
            Unit::Month => anchor.checked_add_months(Months::new(steps)),
            Unit::Year => anchor.checked_add_months(Months::new(
                steps
                    .checked_mul(12)
                    .ok_or("Recurrence exceeds date range")?,
            )),
        }
        .ok_or("Recurrence exceeds date range")?;
        date(&d.to_string())
    }
    // Always compute from the original anchor so Jan 31 -> Feb 28 -> Mar 31.
    fn next(&self, last: Option<NaiveDate>, done: Option<NaiveDate>) -> Result<NaiveDate> {
        let start = date(&self.start_on)?;
        let Some(last) = last else { return Ok(start) };
        if self.mode == Mode::Interval {
            return self.nth(done.unwrap_or(last), 1);
        }
        let after = if self.mode == Mode::Jump {
            done.unwrap_or(last).max(last)
        } else {
            last
        };
        if after < start {
            return Ok(start);
        }
        let months = (after.year() - start.year()) as u32 * 12 + after.month() - start.month();
        let steps = match self.unit {
            Unit::Day => (after - start).num_days() as u32,
            Unit::Week => (after - start).num_days() as u32 / 7,
            Unit::Month => months,
            Unit::Year => months / 12,
        };
        let mut n = steps / self.every;
        // The matching day may still be ahead this month.
        let mut candidate = self.nth(start, n)?;
        while candidate <= after {
            n += 1;
            candidate = self.nth(start, n)?;
        }
        Ok(candidate)
    }
}

fn reset_boxes(body: &str) -> String {
    let mut text = body.to_owned();
    for (event, span) in Parser::new_ext(body, Options::ENABLE_TASKLISTS).into_offset_iter() {
        if let Event::TaskListMarker(true) = event {
            text.replace_range(span, "[ ]");
        }
    }
    text
}

#[derive(Default)]
struct Progress {
    cycle: i64,
    last: Option<NaiveDate>,
    done: Option<NaiveDate>,
    open: bool,
}
impl Progress {
    fn observe(&mut self, m: &LoroMap) -> Result<()> {
        let cycle = integer(m, "cycle");
        let done = string(m, "completed-on").as_deref().map(date).transpose()?;
        self.open |= done.is_none()
            && !matches!(
                m.get("trashed"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            );
        if cycle > self.cycle {
            self.cycle = cycle;
            self.last = Some(date(
                &string(m, "recurrence-on").ok_or("Missing recurrence date")?,
            )?);
            self.done = done;
        }
        Ok(())
    }
}
impl Store {
    pub(super) fn series(&mut self, req: &Value) -> Result<String> {
        let (key, space, old) = self.template(req, "series")?;
        let rule = Rule::parse(req, &old)?;
        if !old.is_null()
            && (old["start-on"] != rule.start_on
                || req.get("project").is_some_and(|p| p != &old["project"]))
        {
            return Err("Keep the original start date and project".into());
        }
        let project = req.get("project").filter(|p| !p.is_null());
        let mut space = space;
        if let Some(p) = project {
            let parent = self.note(p.as_str().ok_or("Invalid project")?)?;
            if parent["kind"] != "project"
                || parent["trashed"] == true
                || parent["archived"] == true
            {
                return Err("Choose an active project".into());
            }
            space = field(&parent, "space")?.to_owned();
        }
        let fields = serde_json::to_value(&rule)?;
        self.spaces
            .get_mut(&space)
            .unwrap()
            .change(std::slice::from_ref(&key), |doc| {
                let m = if old.is_null() {
                    workflow::create_note(doc, &key, "series", workflow::validate_body(req, true)?)?
                } else {
                    map_for(doc, &key).ok_or("Series unavailable")?
                };
                if let Some(p) = project {
                    m.insert("project", LoroValue::from(p.clone()))?;
                }
                for (k, v) in fields.as_object().unwrap() {
                    if v.is_null() {
                        m.delete(k)?
                    } else {
                        m.insert(k, LoroValue::from(v.clone()))?
                    }
                }
                Ok(())
            })?;
        Ok(key)
    }
    pub(crate) fn preview(&self, req: &Value) -> Result<Value> {
        let mut progress = Progress::default();
        let old = if let Some(id) = req["id"].as_str() {
            let series = self.note(id)?;
            if series["kind"] != "series" {
                return Err("Choose a series".into());
            }
            let (space, keys) = self.group(id)?;
            for k in &keys[1..] {
                progress
                    .observe(&map_for(&self.spaces[&space].doc, k).ok_or("Missing occurrence")?)?
            }
            series
        } else {
            Value::Null
        };
        let rule = Rule::parse(req, &old)?;
        let count = req
            .get("count")
            .map_or(Some(5), Value::as_u64)
            .filter(|v| (1..=1000).contains(v))
            .ok_or("Preview between 1 and 1000 dates")?;
        let mut dates = vec![];
        for _ in 0..count {
            let d = rule.next(progress.last, progress.done.take())?;
            dates.push(d.to_string());
            progress.last = Some(d);
        }
        Ok(json!({"dates":dates}))
    }

    pub(crate) fn catch_up(&mut self, req: &Value) -> Result<bool> {
        let day = today(req)?;
        if self.checked == Some((day, self.generation)) {
            return Ok(false);
        }
        let mut changed = false;
        for (space, s) in &mut self.spaces {
            let mut series = vec![];
            let mut tasks = BTreeMap::<String, Progress>::new();
            for key in s.doc.get_map("notes").keys() {
                let Some(m) = map_for(&s.doc, key.as_str()) else {
                    continue;
                };
                if let Some(parent) = string(&m, "series") {
                    tasks.entry(parent).or_default().observe(&m)?;
                } else if string(&m, "kind").as_deref() == Some("series") {
                    let n = read_note(&m, space, key.as_str());
                    if n["archived"] != true && n["trashed"] != true {
                        series.push(n);
                    }
                }
            }
            for template in series {
                let parent = field(&template, "id")?;
                let rule: Rule = serde_json::from_value(template.clone())?;
                let mut progress = tasks.remove(parent).unwrap_or_default();
                let mut batch = vec![];
                while !progress.open || rule.mode == Mode::Keep {
                    let d = rule.next(progress.last, progress.done.take())?;
                    if progress.open
                        && d > day
                        && offset(d, rule.scheduled_offset.unwrap_or(0))? > day
                    {
                        break;
                    }
                    progress.cycle += 1;
                    let key = stable_id(&format!("task/{parent}/{}", progress.cycle));
                    batch.push((key, d, progress.cycle));
                    progress.open = true;
                    progress.last = Some(d);
                }
                if batch.is_empty() {
                    continue;
                }
                let keys: Vec<_> = batch.iter().map(|(k, _, _)| k.clone()).collect();
                let body = reset_boxes(field(&template, "body")?);
                s.change(&keys, |doc| {
                    for (key, d, cycle) in batch {
                        let m = doc.get_map("notes").ensure_mergeable_map(&key)?;
                        let time = now();
                        m.insert("created", time)?;
                        m.insert("modified", time)?;
                        m.insert("body", body.as_str())?;
                        m.insert("kind", "task")?;
                        m.insert("series", parent)?;
                        m.insert("cycle", cycle)?;
                        m.insert("recurrence-on", d.to_string())?;
                        if let Some(p) = template["project"].as_str() {
                            m.insert("project", p)?;
                        }
                        for (name, delta) in [
                            ("scheduled-on", rule.scheduled_offset),
                            ("due-on", rule.due_offset),
                        ] {
                            if let Some(delta) = delta {
                                m.insert(name, offset(d, delta)?.to_string())?;
                            }
                        }
                    }
                    Ok(())
                })?;
                changed = true;
                self.generation += 1;
            }
        }
        self.checked = Some((day, self.generation));
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_anchor_and_markdown() -> Result<()> {
        let monthly = Rule::parse(
            &json!({"start-on":"2032-01-31","unit":"month"}),
            &Value::Null,
        )?;
        let feb = monthly.next(Some(date("2032-01-31")?), None)?;
        assert_eq!(feb, date("2032-02-29")?);
        assert_eq!(monthly.next(Some(feb), None)?, date("2032-03-31")?);
        let leap = Rule::parse(
            &json!({"start-on":"2032-02-29","unit":"year","mode":"jump"}),
            &Value::Null,
        )?;
        assert_eq!(
            leap.next(Some(date("2032-02-29")?), Some(date("2036-02-28")?))?,
            date("2036-02-29")?
        );
        let body = "Pay\n\n- [X] Pay\n  - [x] Print\n\n~~~\n- [x] keep\n~~~\n";
        assert_eq!(
            reset_boxes(body),
            "Pay\n\n- [ ] Pay\n  - [ ] Print\n\n~~~\n- [x] keep\n~~~\n"
        );
        Ok(())
    }

    #[test]
    fn offline_successors_converge_and_move_with_project() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut a = Store::open(&tmp.path().join("a"))?;
        let mut b = Store::open(&tmp.path().join("b"))?;
        let space = a.config.default.clone();
        b.add_space(&space, "Work", None)?;
        let project = a.write("create", &json!({"body":"Finances","kind":"project"}))?;
        let series = a.write(
            "series",
            &json!({"body":"Pay","project":project["id"],"start-on":"2042-02-28","unit":"month"}),
        )?;
        let query = json!({"series":series["id"]});
        let first = a.list(&query)?["notes"][0].clone();
        let other = a.create_space("Other")?;
        assert!(
            a.write("move", &json!({"id":first["id"],"space":other["id"]}))
                .is_err()
        );
        let sync = |src: &Store, dst: &mut Store| -> Result<()> {
            let bytes = src.spaces[&space].delta(&dst.spaces[&space].version())?;
            dst.spaces.get_mut(&space).unwrap().merge(&bytes)?;
            dst.generation += 1;
            Ok(())
        };
        sync(&a, &mut b)?;
        for db in [&mut a, &mut b] {
            db.write(
                "update",
                &json!({"id":first["id"],"completed":true,"today":"2042-02-28"}),
            )?;
        }
        let second = a.list(&query)?["notes"][1].clone();
        assert_eq!(second["id"], b.list(&query)?["notes"][1]["id"]);
        b.write("update", &json!({"id":second["id"],"due-on":"2042-03-25"}))?;
        sync(&b, &mut a)?;
        sync(&a, &mut b)?;
        assert_eq!(a.list(&query)?, b.list(&query)?);
        assert_eq!(a.list(&query)?["notes"][1]["due-on"], "2042-03-25");
        assert_eq!(a.list(&query)?["notes"].as_array().unwrap().len(), 2);
        a.write("move", &json!({"id":project["id"],"space":other["id"]}))?;
        for n in [&first, &second, &series] {
            assert_eq!(a.note(field(n, "id")?)?["space"], other["id"]);
        }
        a.write("skip", &json!({"id":second["id"],"today":"2042-03-25"}))?;
        assert_eq!(a.list(&query)?["notes"][2]["space"], other["id"]);
        Ok(())
    }

    #[test]
    fn keep_catches_up_after_pause_and_advances_only_when_clear() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let series=db.write("series",&json!({"body":"Rent","start-on":"2030-01-31","today":"2030-01-01","unit":"month","scheduled-offset":-2}))?;
        let query = json!({"series":series["id"]});
        db.write("update", &json!({"id":series["id"],"archived":true}))?;
        db.catch_up(&json!({"today":"2030-03-29"}))?;
        assert_eq!(db.list(&query)?["notes"].as_array().unwrap().len(), 1);
        db.write(
            "update",
            &json!({"id":series["id"],"archived":false,"today":"2030-03-29"}),
        )?;
        let notes = db.list(&query)?;
        for i in [2, 0, 1] {
            assert_eq!(db.list(&query)?["notes"].as_array().unwrap().len(), 3);
            db.write(
                "skip",
                &json!({"id":notes["notes"][i]["id"],"today":"2030-03-29"}),
            )?;
        }
        assert_eq!(db.list(&query)?["notes"][3]["recurrence-on"], "2030-04-30");
        Ok(())
    }
}
