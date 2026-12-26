mod weekly;

use super::{Result, request};
use serde_json::{Value, json};
use std::io::{self, Read};

const HELP: &str = r#"Commonplace   ·   Offline notes, tasks, projects and journals

  commonplace                         Open the main window
  commonplace capture                 Open Quick Capture
  commonplace capture TEXT|-          Save a memo and print its URI (- reads stdin)
  commonplace import PATH [--name NAME] [--mime TYPE] [--body TEXT] [--article ID]
                                      Import a file into the default space and print its note URI
  commonplace open-file ID            Download if needed and print a local file path
  commonplace update ID --authors JSON   Correct an article’s author list
  commonplace promote-image ID        Turn an article image into a standalone file
  commonplace firefox-host            Handle a Firefox native messaging request
  commonplace inbox [QUERY]           List unprocessed notes
  commonplace list [QUERY]            List all notes
  commonplace search QUERY            Find notes by word prefix
  commonplace show ID                 Print raw Markdown
  commonplace edit ID [--expected HASH] TEXT|-   Replace Markdown
  commonplace print ID                Print Markdown with a task's project brief
  commonplace process ID              Clear the Inbox flag
  commonplace requeue ID              Return a note to Inbox
  commonplace open [ID]               Open a note or the main window

  commonplace create KIND TEXT|-      Create a memo, task or project outside Inbox
  commonplace convert ID KIND         Memo to task or project, or task to project
  commonplace update ID OPTIONS       Change one or more fields
  commonplace wait ID REASON          Wait for something external
  commonplace wait ID --blocked-by ID Wait for a prerequisite task
  commonplace unwait ID               Clear either type of wait
  commonplace complete ID [--comment TEXT]      Mark complete
  commonplace reopen ID               Clear completion
  commonplace reorder ID up|down      Move a task within its project
  commonplace queue|unqueue ID        Add to or remove from the planning queue
  commonplace execute [QUERY]         Show actionable work
  commonplace plan [QUERY]            Show the queue and projects needing actions
  commonplace review [QUERY]          Show GTD review sections

  commonplace link FROM TO            Append a Markdown link to FROM
  commonplace links ID                List outgoing links as note URIs
  commonplace backlinks ID [QUERY]    List notes that link here
  commonplace move ID SPACE           Move to another space, retaining identity
  commonplace copy ID                 Make an independent template copy
  commonplace archive|unarchive ID    Put away or reactivate
  commonplace trash|restore ID        Move to Trash or restore

  Create, convert and update options
    --project ID    --status active|someday|maybe    --waiting-for TEXT
    --blocked-by ID    --scheduled-on YYYY-MM-DD    --due-on YYYY-MM-DD
    Use - to clear an optional field. Use -- before literal text starting with --.

  List filters
    --kind memo|article|task|project|series|journal|entry|file|highlight    --space ID
    --project ID    --series ID    --journal ID    --backlinks ID    --linked-from ID
    --today YYYY-MM-DD    --view all|inbox|execute|plan|review|trash    --include-owned

  commonplace series TEXT|- RULE      Create a recurring task series
  commonplace series --id ID RULE     Edit the rule for future tasks
  commonplace preview RULE|--id ID [--count N]   Calculate future dates
  commonplace skip ID [--comment TEXT]           Skip this occurrence
    RULE   --mode keep|jump|interval --every N --unit day|week|month|year
           --start-on YYYY-MM-DD [--scheduled-offset DAYS] [--due-offset DAYS]
           Add --project ID to create a series inside a project.

  commonplace journal TEXT|- [--questions JSON] [--prompts JSON]
  commonplace journal --id ID [--questions JSON] [--prompts JSON]
  commonplace draft JOURNAL [--entry-on DATE]    Print a new entry template
  commonplace entry JOURNAL [TEXT|-] [--answers JSON] [--entry-on DATE]
                     [--prompt PROMPT] [--id ENTRY [--expected HASH]]
  commonplace prompts [--space ID] [--now-time HH:MM]
  commonplace snooze JOURNAL PROMPT MINUTES
  commonplace skip-prompt JOURNAL PROMPT

  commonplace spaced [FILTER]         List a spaced review queue
  commonplace session [FILTER] [--mode writing|learning]  Start review
  commonplace rate ID fruitful|unfruitful|easy|hard
  commonplace suspend|resume ID       Pause or resume spaced review
  commonplace history ID              Show review ratings
  commonplace save-filter NAME [FILTER]
  commonplace filters                 List saved filters on this device
  commonplace delete-filter NAME
    FILTER  [QUERY] [--kind KIND] [--space ID] [--project ID] [--journal ID]
            [--series ID] [--linked-from ID] [--backlinks ID] [--include-dated]
            or --saved NAME
    Use --today YYYY-MM-DD for a specific date in these workflows.

  commonplace spaces                  List local spaces and mark the default
  commonplace create-space NAME       Create a space
  commonplace rename-space SPACE NAME Rename a space on all devices synced to it
  commonplace rename-device DEVICE NAME
                                      Set a local name for a paired device (empty NAME clears it)
  commonplace default SPACE           Set this device's capture destination
  commonplace attachment-mode SPACE full|on-demand
                                      Choose attachment replication on this device
  commonplace invite [SPACE] [--qr]   Issue a private, one-use, 10-minute invitation
  commonplace join TICKET|-           Pair using an invitation from another device
  commonplace unpair SPACE DEVICE     Revoke this peer's access on this device
  commonplace status                  Show device key, spaces and last syncs
  commonplace sync                    Ask all paired peers to sync now
  commonplace serve                   Run headless in the foreground
  commonplace stop                    End the local instance

Use --json before a command for scripting. Note changes print a note URI.
An ID can be a commonplace:note/ URI. Set COMMONPLACE_HOME to isolate an instance."#;

fn input(args: &[String]) -> Result<String> {
    if args == ["-"] {
        let mut data = String::new();
        io::stdin().read_to_string(&mut data)?;
        Ok(data)
    } else {
        Ok(args.join(" "))
    }
}

fn note(id: &str) -> &str {
    id.strip_prefix("commonplace:note/").unwrap_or(id)
}

// Interpret flags only on commands that take them. Markdown passed to capture
// or edit stays literal. With create and list, -- ends option processing.
fn options(req: &mut Value, args: &[String], allowed: &[&str]) -> Result<Vec<String>> {
    let mut text = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            text.extend(args.cloned());
            break;
        }
        let Some(key) = arg.strip_prefix("--") else {
            text.push(arg.clone());
            continue;
        };
        if !allowed.contains(&key) {
            return Err(format!("Unknown option: {arg}").into());
        }
        if req.get(key).is_some() {
            return Err(format!("Already specified: {arg}").into());
        }
        if matches!(key, "include-dated" | "include-owned") {
            req[key] = json!(true);
            continue;
        }
        let value = args
            .next()
            .filter(|v| !v.starts_with("--") && !v.is_empty())
            .ok_or_else(|| format!("{arg} requires a value"))?;
        req[key] = match (key, value.as_str()) {
            ("status", "active" | "someday" | "maybe") => json!(value),
            ("status", _) => return Err("Expected active, someday or maybe".into()),
            (
                "kind",
                "memo" | "article" | "task" | "project" | "entry" | "series" | "journal" | "file"
                | "highlight",
            ) => {
                json!(value)
            }
            ("kind", _) => return Err("Invalid note kind. See commonplace --help.".into()),
            ("view", "all" | "inbox" | "execute" | "plan" | "review" | "trash") => json!(value),
            ("view", _) => return Err("Unknown view. See commonplace --help.".into()),
            ("project", "-") if req["op"].is_null() || req["op"] == "list" => {
                return Err("Provide a project ID for this filter".into());
            }
            (
                "project" | "waiting-for" | "blocked-by" | "due-on" | "scheduled-on"
                | "scheduled-offset" | "due-offset",
                "-",
            ) => Value::Null,
            (
                "id" | "article" | "project" | "blocked-by" | "backlinks" | "linked-from"
                | "series" | "journal",
                _,
            ) => json!(note(value)),
            ("every" | "count", _) => json!(value.parse::<u32>()?),
            ("scheduled-offset" | "due-offset", _) => json!(value.parse::<i32>()?),
            ("questions" | "prompts" | "answers" | "authors", _) => serde_json::from_str(value)
                .map_err(|err| format!("{arg} needs valid JSON: {err}"))?,
            _ => json!(value),
        };
    }
    if !req["waiting-for"].is_null() && !req["blocked-by"].is_null() {
        return Err("Choose either --waiting-for or --blocked-by".into());
    }
    Ok(text)
}

fn change(cmd: &str, args: &[String]) -> Result<Value> {
    let mut req = json!({"op":cmd});
    let mut fields = args.iter();
    if cmd != "create" {
        req["id"] = json!(note(fields.next().ok_or("Provide a note ID")?));
    }
    if cmd != "update" {
        let kind = fields.next().ok_or("Provide a note kind")?.as_str();
        if !(matches!(kind, "task" | "project") || cmd == "create" && kind == "memo") {
            return Err("Invalid note kind. See commonplace --help.".into());
        }
        req["kind"] = json!(kind);
    } else if fields.as_slice().is_empty() || fields.as_slice() == ["--"] {
        return Err("Provide at least one field to update".into());
    }
    let text = options(
        &mut req,
        fields.as_slice(),
        &[
            "authors",
            "project",
            "scheduled-on",
            "due-on",
            "status",
            "waiting-for",
            "blocked-by",
            "today",
        ],
    )?;
    if cmd == "create" {
        if text.is_empty() {
            return Err("Provide Markdown text or - to read stdin".into());
        }
        req["body"] = json!(input(&text)?);
    } else if !text.is_empty() {
        return Err("Unexpected text. Use edit ID TEXT to change Markdown.".into());
    }
    Ok(req)
}

fn listing(cmd: &str, args: &[String]) -> Result<Value> {
    let mut req = json!({"op":"list"});
    let mut fields = args.iter();
    match cmd {
        "inbox" | "execute" | "plan" | "review" => req["view"] = json!(cmd),
        "backlinks" => {
            req["backlinks"] = json!(note(fields.next().ok_or("Provide a note ID")?));
        }
        _ => {}
    }
    let query = options(
        &mut req,
        fields.as_slice(),
        &[
            "view",
            "kind",
            "today",
            "space",
            "project",
            "backlinks",
            "linked-from",
            "include-owned",
            "series",
            "journal",
        ],
    )?;
    req["query"] = json!(query.join(" "));
    Ok(req)
}

fn append_link(from: &str, to: &str) -> Result<Value> {
    let source = request(json!({"op":"get","id":from}))?;
    if source["links"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id == to))
    {
        return Ok(source);
    }
    request(json!({"op":"get","id":to}))?;
    let body = source["body"].as_str().ok_or("Missing Markdown")?;
    let gap = if body.ends_with('\n') { "\n" } else { "\n\n" };
    request(json!({"op":"edit","id":from,"expected":source["version"],
        "body":format!("{body}{gap}[[{to}]]")}))
}

fn print_list(reply: &Value, detailed: bool) -> Result<()> {
    let mut section = None;
    for item in reply["notes"]
        .as_array()
        .ok_or("Expected a list of notes")?
    {
        if let Some(name) = item["section"].as_str()
            && section != Some(name)
        {
            if section.is_some() {
                println!();
            }
            println!("{name}");
            section = Some(name);
        }
        print!(
            "{}\t{}",
            item["id"].as_str().ok_or("Missing ID")?,
            item["title"].as_str().ok_or("Missing title")?
        );
        if detailed {
            if let Some(kind) = item["kind"].as_str() {
                print!("\t{kind}");
            }
            if item["skipped"] == true {
                print!("\tskipped");
            } else if item["completed"] == true {
                print!("\tcompleted");
            } else if let Some(status @ ("someday" | "maybe")) = item["status"].as_str() {
                print!("\t{status}");
            }
            for (key, label) in [
                ("recurrence-on", "cycle"),
                ("entry-on", "entry"),
                ("review-date", "review"),
                ("scheduled-on", "scheduled"),
                ("due-on", "due"),
                ("waiting-for", "waiting for"),
                ("blocked-by", "prerequisite"),
            ] {
                if let Some(value) = item[key].as_str() {
                    print!("\t{label} {value}");
                }
            }
        }
        println!();
    }
    Ok(())
}

pub fn run(mut args: Vec<String>) -> Result<()> {
    let mut machine = args.first().is_some_and(|s| s == "--json");
    if machine {
        args.remove(0);
    }
    let cmd = if args.is_empty() {
        "open".into()
    } else {
        args.remove(0)
    };
    if args.last().is_some_and(|s| s == "--json")
        && !matches!(cmd.as_str(), "capture" | "edit" | "create")
        && !args.iter().any(|arg| arg == "--")
    {
        machine = true;
        args.pop();
    }
    let first = args.first().cloned().unwrap_or_default();
    let mut qr = false;
    let req = match cmd.as_str() {
        "--help" | "-h" | "help" => {
            println!("{HELP}");
            return Ok(());
        }
        "--version" | "-V" => {
            println!("Commonplace {} ({})", env!("CARGO_PKG_VERSION"), super::APP);
            return Ok(());
        }
        "open" if args.is_empty() => json!({"op":"ui","action":"open"}),
        "open" if args.len() == 1 => {
            json!({"op":"ui","action":format!("commonplace:note/{}",note(&first))})
        }
        uri if uri.starts_with("commonplace:note/") => json!({"op":"ui","action":uri}),
        "capture" if args.is_empty() => json!({"op":"ui","action":"capture"}),
        "capture" => json!({"op":"capture","body":input(&args)?}),
        "import" => {
            let mut req = json!({"op":"import_file"});
            let paths = options(&mut req, &args, &["name", "mime", "body", "article"])?;
            if paths.len() != 1 {
                return Err(
                    "Use import PATH [--name NAME] [--mime TYPE] [--body TEXT] [--article ID]"
                        .into(),
                );
            }
            let path = std::path::absolute(&paths[0])?;
            req["path"] = json!(
                path.to_str()
                    .ok_or("This file path cannot be represented as text")?
            );
            req
        }
        "open-file" if args.len() == 1 => json!({"op":"open_file","id":note(&first)}),
        "promote-image" if args.len() == 1 => json!({"op":"promote_image","id":note(&first)}),
        "list" | "inbox" | "search" | "execute" | "plan" | "review" | "backlinks" => {
            listing(&cmd, &args)?
        }
        "create" | "convert" | "update" => change(&cmd, &args)?,
        "move" if args.len() == 2 => json!({"op":"move","id":note(&first),"space":args[1]}),
        "copy" if args.len() == 1 => json!({"op":"copy","id":note(&first)}),
        "reorder" if args.len() == 2 && matches!(args[1].as_str(), "up" | "down") => {
            json!({"op":"reorder","id":note(&first),"direction":args[1]})
        }
        "link" if args.len() == 2 => {
            let reply = append_link(note(&first), note(&args[1]))?;
            return print_change(&reply, machine);
        }
        "wait" if args.len() >= 2 => {
            let mut req = json!({"op":"update","id":note(&first)});
            if args[1] == "--blocked-by" {
                if args.len() != 3 {
                    return Err("Use wait ID --blocked-by TASK".into());
                }
                req["blocked-by"] = json!(note(&args[2]));
            } else {
                req["waiting-for"] = json!(args[1..].join(" "));
            }
            req
        }
        "unwait" if args.len() == 1 => {
            json!({"op":"update","id":note(&first),"waiting-for":null,"blocked-by":null})
        }
        "reopen" | "queue" | "unqueue" | "archive" | "unarchive" | "trash" | "restore"
            if args.len() == 1 =>
        {
            let (field, enabled) = match cmd.as_str() {
                "reopen" => ("completed", false),
                "queue" | "unqueue" => ("planning", cmd == "queue"),
                "archive" | "unarchive" => ("archived", cmd == "archive"),
                _ => ("trashed", cmd == "trash"),
            };
            json!({"op":"update","id":note(&first), (field):enabled})
        }
        "get" | "show" | "print" | "links" if args.len() == 1 => {
            json!({"op":"get","id":note(&first)})
        }
        "edit" if args.len() >= 2 => {
            if args[1] == "--expected" {
                if args.len() < 4 {
                    return Err("Use edit ID --expected HASH TEXT|-".into());
                }
                json!({"op":"edit","id":note(&first),"expected":args[2],"body":input(&args[3..])?})
            } else {
                json!({"op":"edit","id":note(&first),"body":input(&args[1..])?})
            }
        }
        "process" | "requeue" if args.len() == 1 => {
            json!({"op":"process","id":note(&first),"inbox":cmd=="requeue"})
        }
        "spaces" | "status" if args.is_empty() => json!({"op":"status"}),
        "sync" | "stop" if args.is_empty() => json!({"op":cmd}),
        "create-space" if !args.is_empty() => json!({"op":"create_space","name":args.join(" ")}),
        "rename-space" if args.len() >= 2 => {
            json!({"op":"rename_space","space":first,"name":args[1..].join(" ")})
        }
        "rename-device" if args.len() >= 2 => {
            json!({"op":"rename_device","device":first,"name":args[1..].join(" ")})
        }
        "default" if args.len() == 1 => json!({"op":"default","space":first}),
        "attachment-mode"
            if args.len() == 2 && matches!(args[1].as_str(), "full" | "on-demand") =>
        {
            json!({"op":"attachment_mode","space":first,"mode":args[1]})
        }
        "invite" => {
            qr = args.iter().any(|s| s == "--qr");
            args.retain(|s| s != "--qr");
            if args.len() > 1 {
                return Err("Expected one space".into());
            }
            // A cold CLI launch can reach the local socket before iroh has
            // bound its UDP endpoint. Only invitations need to wait for it.
            let started = std::time::Instant::now();
            let status = loop {
                let status = request(json!({"op":"status"}))?;
                if status["network"] != "starting"
                    || started.elapsed() >= std::time::Duration::from_secs(5)
                {
                    break status;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            let space = args
                .first()
                .map(|s| s.as_str())
                .unwrap_or(status["default"].as_str().unwrap());
            json!({"op":"invite","space":space})
        }
        "join" if args.len() == 1 => json!({"op":"join","ticket":input(&args)?}),
        "unpair" if args.len() == 2 => json!({"op":"unpair","space":first,"device":args[1]}),
        _ => weekly::command(&cmd, &args)?,
    };
    if cmd == "session" {
        if machine {
            return Err("Use --json spaced for a non-interactive queue".into());
        }
        return weekly::session(req);
    }
    let op = req["op"].as_str().unwrap().to_string();
    let detailed = req["project"].is_string()
        || req["series"].is_string()
        || req["journal"].is_string()
        || req["kind"] == "entry"
        || matches!(req["view"].as_str(), Some("execute" | "plan" | "review"));
    let mut reply = request(req)?;
    if cmd == "print"
        && let Some(project) = reply["project"].as_str()
    {
        reply["project-brief"] = request(json!({"op":"get","id":project}))?;
    }
    if cmd == "links" {
        reply = json!({"links":reply["links"]});
    }
    if machine {
        println!("{reply}");
        return Ok(());
    }
    match op.as_str() {
        "capture" | "import_file" | "edit" | "process" | "create" | "convert" | "update"
        | "move" | "copy" | "reorder" | "skip" | "series" | "journal" | "entry" | "rate"
        | "suspend" | "promote_image" => {
            print_change(&reply, false)?;
        }
        "get" if cmd == "links" => {
            for target in reply["links"].as_array().ok_or("Missing links")? {
                println!(
                    "commonplace:note/{}",
                    target.as_str().ok_or("Missing target")?
                );
            }
        }
        "get" => {
            if let Some(brief) = reply["project-brief"]["body"].as_str() {
                println!("## Project\n\n{brief}\n\n## Task\n");
            }
            print!("{}", reply["body"].as_str().ok_or("Missing Markdown")?);
        }
        "open_file" => println!(
            "{}",
            reply["path"].as_str().ok_or("Missing attachment path")?
        ),
        "list" => print_list(&reply, detailed)?,
        "queue" => print_list(&reply, true)?,
        "preview" | "draft" | "prompts" | "history" | "filters" => weekly::print(&op, &reply)?,
        "create_space" | "join" => println!("{}", reply["id"].as_str().unwrap()),
        "status" if cmd == "spaces" => {
            for sp in reply["spaces"].as_array().unwrap() {
                println!(
                    "{} {}\t{}",
                    if sp["id"] == reply["default"] {
                        "*"
                    } else {
                        " "
                    },
                    sp["id"].as_str().unwrap(),
                    sp["name"].as_str().unwrap()
                );
            }
        }
        "status" => println!("{}", serde_json::to_string_pretty(&reply)?),
        "invite" => {
            let ticket = reply["ticket"].as_str().unwrap();
            if qr {
                use qrcode::{QrCode, render::unicode::Dense1x2};
                let code = QrCode::new(ticket)?;
                println!(
                    "{}",
                    code.render::<Dense1x2>()
                        .dark_color(Dense1x2::Light)
                        .light_color(Dense1x2::Dark)
                        .build()
                );
            } else {
                println!("{ticket}")
            }
        }
        _ => {}
    }
    Ok(())
}

fn print_change(reply: &Value, machine: bool) -> Result<()> {
    if machine {
        println!("{reply}");
    } else {
        println!(
            "commonplace:note/{}",
            reply["id"].as_str().ok_or("Missing ID")?
        );
    }
    Ok(())
}
