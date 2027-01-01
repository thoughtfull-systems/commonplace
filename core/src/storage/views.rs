//! Resolve relationships across available spaces before applying view filters.
use super::*;
use pulldown_cmark::Tag;
use std::collections::{HashMap, HashSet};

pub(crate) fn links(body: &str) -> Vec<String> {
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut add = |s: &str| {
        let key = s.strip_prefix("commonplace:note/").unwrap_or(s);
        let key = key.split('#').next().unwrap_or_default();
        if valid_id(key) && seen.insert(key.to_owned()) {
            out.push(key.to_owned());
        }
    };
    let mut code = false;
    for event in Parser::new_ext(body, Options::ENABLE_WIKILINKS) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(pulldown_cmark::TagEnd::CodeBlock) => code = false,
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                add(&dest_url)
            }
            Event::Text(text) if !code => {
                for suffix in text.split("commonplace:note/").skip(1) {
                    add(suffix
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .next()
                        .unwrap_or_default());
                }
            }
            _ => {}
        }
    }
    out
}

fn available(n: &Value, today: &str) -> bool {
    n["inbox"] != true
        && n["archived"] != true
        && n["trashed"] != true
        && n["completed"] != true
        && n["status"] == "active"
        && n["scheduled-on"].as_str().is_none_or(|s| s <= today)
}

fn review(n: &Value, since: &str, today: &str, waiting: bool) -> Option<&'static str> {
    if n["archived"] == true
        || n["inbox"] == true
        || !matches!(n["kind"].as_str(), Some("task" | "project"))
    {
        return None;
    }
    if n["completed"] == true {
        return n["completed-on"]
            .as_str()
            .filter(|s| *s >= since && *s <= today)
            .map(|_| "Completed this week");
    }
    if waiting {
        return Some("Waiting");
    }
    match n["status"].as_str() {
        Some("someday") => Some("Someday"),
        Some("maybe") => Some("Maybe"),
        _ if n["due-on"].is_string() || n["scheduled-on"].is_string() => {
            Some("Dates and deadlines")
        }
        _ if n["kind"] == "project" => Some("Open projects"),
        _ => None,
    }
}

impl Store {
    fn waiting(&self, n: &Value) -> bool {
        n["waiting-for"].is_string()
            || n["blocked-by"].as_str().is_some_and(|key| {
                !self.find(key).is_ok_and(|(_, m)| {
                    matches!(
                        m.get("completed"),
                        Some(ValueOrContainer::Value(LoroValue::Bool(true)))
                    )
                })
            })
    }

    fn actionable_projects(&self, today: &str) -> HashSet<String> {
        let mut result = HashSet::new();
        for (space, s) in &self.spaces {
            for key in s.doc.get_map("notes").keys() {
                let Some(m) = map_for(&s.doc, key.as_str()) else {
                    continue;
                };
                let Some(p) = string(&m, "project") else {
                    continue;
                };
                if result.contains(&p) {
                    continue;
                }
                let n = read_note(&m, space, key.as_str());
                if n["kind"] == "task" && available(&n, today) && !self.waiting(&n) {
                    result.insert(p);
                }
            }
        }
        result
    }

    pub(crate) fn list(&self, req: &Value) -> Result<Value> {
        let scope = req["space"].as_str();
        if scope.is_some_and(|s| !self.spaces.contains_key(s)) {
            return Err("Unknown space".into());
        }
        let view = req["view"].as_str().unwrap_or("all");
        if !matches!(
            view,
            "all" | "inbox" | "execute" | "plan" | "review" | "trash"
        ) {
            return Err("Unknown view".into());
        }
        let date = workflow::today(req)?;
        let since = (date - chrono::Days::new(6)).to_string();
        let today = date.to_string();
        let active = if matches!(view, "execute" | "plan") {
            self.actionable_projects(&today)
        } else {
            HashSet::new()
        };
        let project = req["project"].as_str();
        let kinds = req["kinds"].as_array();
        let entry_from = req["entry-from"].as_str().map(workflow::date).transpose()?;
        let entry_through = req["entry-through"]
            .as_str()
            .map(workflow::date)
            .transpose()?;
        if matches!((entry_from, entry_through), (Some(from), Some(through)) if through < from) {
            return Err("The end date must be on or after the start date".into());
        }
        let linked = req["linked-from"]
            .as_str()
            .map(|id| self.note(id))
            .transpose()?;
        let picker = req["link-picker"] == true;
        let query = req["query"].as_str().unwrap_or("").trim();
        let mut result = Vec::new();
        let mut scores = HashMap::new();
        for (space, s) in &self.spaces {
            if scope.is_some_and(|v| v != space) {
                continue;
            }
            for (key, rank) in s.search_hits(query, picker)? {
                let (current, map) = self.find(&key)?;
                if current != space {
                    continue;
                }
                let mut n = read_note(&map, space, &key);
                if (view == "trash") != (n["trashed"] == true)
                    || (n["owner"].is_string() && linked.is_none() && req["include-owned"] != true)
                    || req["kind"].as_str().is_some_and(|kind| n["kind"] != kind)
                    || kinds.is_some_and(|kinds| !kinds.contains(&n["kind"]))
                    || (req["inbox"].is_boolean() && n["inbox"] != req["inbox"])
                    || project.is_some_and(|p| n["project"] != p || n["kind"] != "task")
                    || req["series"].as_str().is_some_and(|s| n["series"] != s)
                    || req["journal"].as_str().is_some_and(|j| n["journal"] != j)
                    || linked.as_ref().is_some_and(|parent| {
                        !parent["links"].as_array().unwrap().contains(&n["id"])
                    })
                    || req["backlinks"].as_str().is_some_and(|target| {
                        !n["links"].as_array().unwrap().iter().any(|v| v == target)
                    })
                {
                    continue;
                }
                if (entry_from.is_some() || entry_through.is_some())
                    && !n["entry-on"]
                        .as_str()
                        .and_then(|day| workflow::date(day).ok())
                        .is_some_and(|day| {
                            entry_from.is_none_or(|from| day >= from)
                                && entry_through.is_none_or(|through| through >= day)
                        })
                {
                    continue;
                }
                match view {
                    "inbox" if n["inbox"] != true => continue,
                    "execute" => {
                        if !available(&n, &today) || self.waiting(&n) {
                            continue;
                        }
                        match n["kind"].as_str() {
                            Some("project") if active.contains(&key) => {}
                            Some("task")
                                if n["project"].is_null()
                                    || n["scheduled-on"].is_string()
                                    || n["due-on"]
                                        .as_str()
                                        .is_some_and(|d| d <= today.as_str()) => {}
                            _ => continue,
                        }
                    }
                    "plan" => {
                        if n["archived"] == true || n["completed"] == true || n["inbox"] == true {
                            continue;
                        }
                        if n["planning"] == true {
                            n["section"] = "Planning queue".into();
                        } else if n["kind"] == "project"
                            && available(&n, &today)
                            && !self.waiting(&n)
                            && !active.contains(&key)
                        {
                            n["section"] = "No next action".into();
                        } else {
                            continue;
                        }
                    }
                    "review" => {
                        let Some(section) = review(&n, &since, &today, self.waiting(&n)) else {
                            continue;
                        };
                        n["section"] = section.into();
                    }
                    _ => {}
                }
                if picker {
                    scores.insert(key, rank);
                }
                self.add_file_availability(&mut n);
                result.push(n);
            }
        }
        if let Some(p) = project {
            let ranks: HashMap<_, _> = self
                .find(p)
                .map(|(space, _)| self.members(space, p))
                .unwrap_or_default()
                .into_iter()
                .enumerate()
                .map(|(i, key)| (key, i))
                .collect();
            result.sort_by_key(|n| {
                ranks
                    .get(n["id"].as_str().unwrap())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        } else {
            result.sort_by(|a, b| {
                let group = |n: &Value| match n["section"].as_str() {
                    Some("Open projects") | Some("Planning queue") => 0,
                    Some("Waiting") | Some("No next action") => 1,
                    Some("Dates and deadlines") => 2,
                    Some("Someday") => 3,
                    Some("Maybe") => 4,
                    Some("Completed this week") => 5,
                    _ => 0,
                };
                fn when(n: &Value) -> &str {
                    n["due-on"]
                        .as_str()
                        .or_else(|| n["scheduled-on"].as_str())
                        .unwrap_or("9999-12-31")
                }
                if picker {
                    let exact = |n: &Value| {
                        n["title"]
                            .as_str()
                            .is_some_and(|title| title.eq_ignore_ascii_case(query))
                    };
                    return (a["archived"] == true)
                        .cmp(&(b["archived"] == true))
                        .then_with(|| exact(b).cmp(&exact(a)))
                        .then_with(|| {
                            let score = |n: &Value| {
                                scores
                                    .get(n["id"].as_str().unwrap_or_default())
                                    .copied()
                                    .unwrap_or_default()
                            };
                            score(a).total_cmp(&score(b))
                        })
                        .then_with(|| b["modified"].as_i64().cmp(&a["modified"].as_i64()))
                        .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()));
                }
                group(a)
                    .cmp(&group(b))
                    .then_with(|| {
                        if req["journal"].is_string() || req["kind"] == "entry" {
                            b["entry-on"].as_str().cmp(&a["entry-on"].as_str())
                        } else if req["series"].is_string() {
                            a["recurrence-on"]
                                .as_str()
                                .cmp(&b["recurrence-on"].as_str())
                        } else if matches!(view, "execute" | "review") {
                            when(a).cmp(when(b))
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    })
                    .then_with(|| b["modified"].as_i64().cmp(&a["modified"].as_i64()))
                    .then_with(|| b["id"].as_str().cmp(&a["id"].as_str()))
            });
        }
        Ok(json!({"notes":result}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_links_ignore_code_and_deduplicate_targets() {
        let first = id();
        let second = id();
        let third = id();
        let example = id();
        let body = format!(
            "Read [[{first}|the **original**]] and ![[{second}|caption]]. [Again](commonplace:note/{first})\n\ncommonplace:note/{third}. `[[{example}]]`\n\n```\ncommonplace:note/{example}\n```"
        );
        assert_eq!(links(&body), vec![first, second, third]);
    }

    #[test]
    fn picker_prefers_active_titles_then_body_matches_then_archived_notes() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let create =
            |db: &mut Store, text: &str| db.write("create", &json!({"kind":"memo","body":text}));
        let exact = create(&mut db, "# Garden")?;
        let title = create(&mut db, "Garden tools")?;
        let body = create(&mut db, "Tools\nIn the garden")?;
        let archived = create(&mut db, "Garden")?;
        db.write("update", &json!({"id":archived["id"],"archived":true}))?;
        let found = db.list(&json!({"link-picker":true,"query":" GARDEN "}))?;
        let ids = found["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| &n["id"])
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [&exact["id"], &title["id"], &body["id"], &archived["id"]]
        );
        let recent = db.list(&json!({"link-picker":true}))?;
        assert_eq!(recent["notes"][3]["id"], archived["id"]);
        Ok(())
    }

    #[test]
    fn views_resolve_dependencies_before_filtering() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let work = db.create_space("Work")?;
        let blocker = db.write("create", &json!({"kind":"task","body":"Get a permit"}))?;
        db.set_default(field(&work, "id")?)?;
        let p = db.write("create", &json!({"kind":"project","body":"Winter garden"}))?;
        let project = field(&p, "id")?;
        let t=db.write("create",&json!({"kind":"task","body":"Plant bulbs","project":project,"blocked-by":blocker["id"],"due-on":"2026-12-18"}))?;
        let execute =
            json!({"view":"execute","query":"garden","space":work["id"],"today":"2026-12-15"});
        assert_eq!(db.list(&execute)?["notes"], json!([]));
        let done = db.write(
            "update",
            &json!({"id":blocker["id"],"completed":true,"today":"2026-12-15"}),
        )?;
        assert_eq!(blocker["modified"], done["modified"]);
        assert_eq!(db.list(&execute)?["notes"], json!([p]));
        assert_eq!(
            db.list(&json!({"view":"execute","today":"2026-12-17"}))?["notes"],
            json!([p])
        );
        assert_eq!(
            db.list(&json!({"view":"execute","today":"2026-12-18"}))?["notes"],
            json!([t, p])
        );
        db.write("update", &json!({"id":project,"status":"someday"}))?;
        assert_eq!(
            db.list(&json!({"view":"execute","today":"2026-12-18"}))?["notes"],
            json!([t])
        );
        for (day, expected) in [("2026-12-21", 1), ("2026-12-22", 0)] {
            assert_eq!(
                db.list(&json!({"view":"review","query":"permit","today":day}))?["notes"]
                    .as_array()
                    .unwrap()
                    .len(),
                expected
            );
        }
        Ok(())
    }
}
