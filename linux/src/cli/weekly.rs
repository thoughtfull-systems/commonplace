//! Weekly routines are separate from GTD's planning queue and Review view.
use super::{Result, input, note, options, request};
use crate::home;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::DirBuilderExt,
    process::Command,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn args_only(mut req: Value, args: &[String], flags: &[&str]) -> Result<Value> {
    let text = options(&mut req, args, flags)?;
    if !text.is_empty() {
        return Err(format!("Unexpected argument: {}", text[0]).into());
    }
    Ok(req)
}

fn body(mut req: Value, args: &[String], flags: &[&str]) -> Result<Value> {
    let text = options(&mut req, args, flags)?;
    if req["expected"].is_string() && req["id"].is_null() {
        return Err("Use --expected with an existing --id ENTRY".into());
    }
    if !text.is_empty() {
        if req["id"].is_string() && req["op"] != "entry" {
            return Err("Use edit ID TEXT to update the template Markdown".into());
        }
        req["body"] = json!(input(&text)?);
    } else if req["op"] != "entry" && req["id"].is_null() {
        return Err("Provide Markdown text or - to read stdin".into());
    }
    Ok(req)
}

fn filter(cmd: &str, args: &[String]) -> Result<Value> {
    let mut req = json!({});
    let mut allowed = vec![
        "kind",
        "space",
        "project",
        "linked-from",
        "backlinks",
        "journal",
        "series",
        "include-dated",
    ];
    if cmd != "save-filter" {
        allowed.extend(["saved", "today"]);
    }
    if cmd == "session" {
        allowed.push("mode");
    }
    let query = options(&mut req, args, &allowed)?;
    if !query.is_empty() {
        req["query"] = json!(query.join(" "));
    }
    if cmd != "save-filter" {
        if req["saved"].is_string()
            && req
                .as_object()
                .unwrap()
                .keys()
                .any(|key| !matches!(key.as_str(), "saved" | "today" | "mode"))
        {
            return Err("Use --saved NAME on its own or supply a new filter".into());
        }
        req["op"] = "queue".into();
    }
    Ok(req)
}

fn rating(id: &str, response: &str) -> Result<Value> {
    let mode = match response {
        "fruitful" | "unfruitful" => "writing",
        "easy" | "hard" => "learning",
        _ => return Err("Rate with fruitful, unfruitful, easy or hard".into()),
    };
    Ok(json!({"op":"rate","id":note(id),"mode":mode,"response":response}))
}

pub(super) fn command(cmd: &str, args: &[String]) -> Result<Value> {
    match (cmd, args) {
        ("series", _) => body(
            json!({"op":"series"}),
            args,
            &[
                "id",
                "mode",
                "every",
                "unit",
                "start-on",
                "scheduled-offset",
                "due-offset",
                "project",
                "today",
            ],
        ),
        ("preview", _) => {
            let req = args_only(
                json!({"op":"preview"}),
                args,
                &[
                    "id",
                    "mode",
                    "every",
                    "unit",
                    "start-on",
                    "scheduled-offset",
                    "due-offset",
                    "count",
                    "today",
                ],
            )?;
            if req["id"].is_string()
                && [
                    "mode",
                    "every",
                    "unit",
                    "start-on",
                    "scheduled-offset",
                    "due-offset",
                ]
                .iter()
                .any(|key| req.get(*key).is_some())
            {
                return Err("Preview a rule or use --id for an existing series".into());
            }
            Ok(req)
        }
        ("complete" | "skip", [id, rest @ ..]) => {
            let req = if cmd == "skip" {
                json!({"op":"skip","id":note(id)})
            } else {
                json!({"op":"update","id":note(id),"completed":true})
            };
            args_only(req, rest, &["comment", "today"])
        }
        ("journal", _) => body(
            json!({"op":"journal"}),
            args,
            &["id", "questions", "prompts", "today"],
        ),
        ("draft", [journal, rest @ ..]) => args_only(
            json!({"op":"draft","journal":note(journal)}),
            rest,
            &["entry-on", "today"],
        ),
        ("entry", [journal, rest @ ..]) => body(
            json!({"op":"entry","journal":note(journal)}),
            rest,
            &["id", "expected", "entry-on", "answers", "prompt", "today"],
        ),
        ("prompts", _) => args_only(
            json!({"op":"prompts"}),
            args,
            &["space", "today", "now-time"],
        ),
        ("snooze", [journal, prompt, minutes, rest @ ..]) => args_only(
            json!({"op":"prompt","journal":note(journal),"prompt":prompt,"action":"snooze","minutes":minutes.parse::<u32>()?}),
            rest,
            &["today", "now-time"],
        ),
        ("skip-prompt", [journal, prompt, rest @ ..]) => args_only(
            json!({"op":"prompt","journal":note(journal),"prompt":prompt,"action":"skip"}),
            rest,
            &["today", "now-time"],
        ),
        ("spaced" | "session", _) => filter(cmd, args),
        ("save-filter", [name, rest @ ..]) => Ok(json!({"op":"save_filter","name":name,
            "filter":filter(cmd,rest)?})),
        ("filters", []) => Ok(json!({"op":"filters"})),
        ("delete-filter", [name]) => Ok(json!({"op":"delete_filter","name":name})),
        ("rate", [id, response, rest @ ..]) => args_only(rating(id, response)?, rest, &["today"]),
        ("suspend" | "resume", [id, rest @ ..]) => args_only(
            json!({"op":"suspend","id":note(id),"suspended":cmd=="suspend"}),
            rest,
            &["today"],
        ),
        ("history", [id]) => Ok(json!({"op":"history","id":note(id)})),
        _ => Err("Unknown command or missing argument. See commonplace --help.".into()),
    }
}

pub(super) fn print(op: &str, reply: &Value) -> Result<()> {
    if op == "draft" {
        print!(
            "{}",
            reply["body"].as_str().ok_or("Missing draft Markdown")?
        );
        return Ok(());
    }
    let field = if op == "preview" { "dates" } else { op };
    for row in reply[field].as_array().ok_or("Expected rows")? {
        match op {
            "preview" => println!("{}", row.as_str().ok_or("Missing date")?),
            "prompts" => println!(
                "{}\t{}\t{}\t{}\t{}",
                row["journal"].as_str().ok_or("Missing journal")?,
                row["id"].as_str().ok_or("Missing prompt")?,
                row["entry-on"].as_str().ok_or("Missing date")?,
                row["time"].as_str().ok_or("Missing prompt time")?,
                row["title"].as_str().ok_or("Missing title")?
            ),
            "filters" => println!(
                "{}\t{}",
                row["name"].as_str().ok_or("Missing name")?,
                row["filter"]
            ),
            "history" => println!(
                "{}\t{}\t{}\tnext {}",
                row["reviewed-on"].as_str().ok_or("Missing review date")?,
                row["mode"].as_str().ok_or("Missing mode")?,
                row["response"].as_str().ok_or("Missing response")?,
                row["review-on"].as_str().ok_or("Missing next date")?
            ),
            _ => return Err("Unknown output format".into()),
        }
    }
    Ok(())
}

// Keep drafts private. Preserve the file on a failed save so an intervening
// edit can be reconciled with the draft instead of overwriting either.
fn edit(current: &Value) -> Result<Value> {
    let editor = env::var_os("VISUAL")
        .filter(|v| !v.is_empty())
        .or_else(|| env::var_os("EDITOR").filter(|v| !v.is_empty()))
        .ok_or("Set VISUAL or EDITOR to an editor executable")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let dir = home()?.join(format!("review-{}-{now}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let path = dir.join("draft.md");
    let original = current["body"].as_str().ok_or("Missing note body")?;
    fs::write(&path, original)?;
    let status = Command::new(&editor).arg(&path).status().map_err(|err| {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
        format!("Cannot start {editor:?} as the editor: {err}")
    })?;
    if !status.success() {
        return Err(format!("Editor exited with {status}. Draft at {}", path.display()).into());
    }
    let body = fs::read_to_string(&path)?;
    let updated = if body == original {
        current.clone()
    } else {
        request(json!({"op":"edit","id":current["id"],"expected":current["version"],"body":body}))
            .map_err(|err| format!("{err}. Draft at {}", path.display()))?
    };
    fs::remove_file(path)?;
    // Some editors leave backups in this directory. Keep those intact.
    if let Err(err) = fs::remove_dir(&dir) {
        eprintln!("Editor files left in {} ({err})", dir.display());
    }
    Ok(updated)
}

pub(super) fn session(mut req: Value) -> Result<()> {
    let mut writing = match req["mode"].as_str() {
        Some("writing") | None => true,
        Some("learning") => false,
        _ => return Err("Use --mode writing or --mode learning".into()),
    };
    req.as_object_mut().unwrap().remove("mode");
    let today = req.get("today").cloned();
    let queue = request(req)?;
    let notes = queue["notes"].as_array().ok_or("Expected review queue")?;
    if notes.is_empty() {
        println!("No notes due.");
        return Ok(());
    }
    let start = Instant::now();
    for (index, note) in notes.iter().enumerate() {
        let id = note["id"].as_str().ok_or("Missing note ID")?;
        let date = note["review-date"].as_str().ok_or("Missing review date")?;
        let mut current = note.clone();
        loop {
            let (mode, first, last) = if writing {
                ("Writing", "fruitful", "unfruitful")
            } else {
                ("Learning", "easy", "hard")
            };
            let elapsed = start.elapsed().as_secs();
            println!(
                "\n{} of {}   {date}   {}:{:02}   {mode}   commonplace:note/{id}\n\n{}\n",
                index + 1,
                notes.len(),
                elapsed / 60,
                elapsed % 60,
                current["body"].as_str().ok_or("Missing note body")?
            );
            print!("1 {first}   2 skip   3 {last}   m mode   e edit   r reload   q quit > ");
            io::stdout().flush()?;
            let mut line = String::new();
            if io::stdin().read_line(&mut line)? == 0 {
                return Ok(());
            }
            let answer = line.trim().to_lowercase();
            let response = match answer.as_str() {
                "q" | "quit" => return Ok(()),
                "m" | "mode" => {
                    writing = !writing;
                    continue;
                }
                "e" | "edit" => {
                    current = edit(&current)?;
                    continue;
                }
                "r" | "reload" => {
                    current = request(json!({"op":"get","id":id}))?;
                    continue;
                }
                "2" | "skip" => break,
                "1" => first,
                "3" => last,
                s if s == first || s == last => s,
                _ => continue,
            };
            let mut rate = rating(id, response)?;
            if let Some(day) = &today {
                rate["today"] = day.clone();
            }
            let updated = request(rate)?;
            println!(
                "Next review {}",
                updated["review-on"].as_str().ok_or("Missing next date")?
            );
            break;
        }
    }
    println!("End of review.");
    Ok(())
}
