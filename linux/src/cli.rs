use super::{Result, request};
use serde_json::json;
use std::io::{self, Read};

const HELP: &str = r#"Commonplace   ·   Offline memo capture

  commonplace                         Open Inbox
  commonplace capture                 Open Quick Capture
  commonplace capture TEXT|-          Save a memo and print its URI (- reads stdin)
  commonplace inbox [QUERY]           List unprocessed notes
  commonplace list [QUERY]            List all notes
  commonplace search QUERY            Find notes by word prefix
  commonplace show ID                 Print raw Markdown
  commonplace edit ID TEXT|-          Replace Markdown, optionally --expected HASH
  commonplace process ID              Keep the memo and clear its Inbox flag
  commonplace requeue ID              Return a memo to Inbox
  commonplace open [ID]               Open a memo or the main window

  commonplace spaces                  List local spaces and mark the default
  commonplace create-space NAME       Create a space
  commonplace default SPACE           Set this device's capture destination
  commonplace invite [SPACE] [--qr]   Issue a private, one-use, 10-minute invitation
  commonplace join TICKET|-           Pair using an invitation from another device
  commonplace unpair SPACE DEVICE     Revoke this peer's access on this device
  commonplace status                  Show device key, spaces and last syncs
  commonplace sync                    Ask all paired peers to sync now
  commonplace serve                   Run headless in the foreground
  commonplace stop                    End the local instance

Use --json before a command for scripting. List commands accept --space ID.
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
fn flag(args: &mut Vec<String>, name: &str) -> Result<Option<String>> {
    if let Some(i) = args.iter().position(|s| s == name) {
        if i + 1 >= args.len() {
            return Err(format!("{name} requires a value").into());
        }
        args.remove(i);
        Ok(Some(args.remove(i)))
    } else {
        Ok(None)
    }
}
fn note(id: &str) -> &str {
    id.strip_prefix("commonplace:note/").unwrap_or(id)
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
    if args.last().is_some_and(|s| s == "--json") && !matches!(cmd.as_str(), "capture" | "edit") {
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
        "list" | "inbox" | "search" => {
            let space = flag(&mut args, "--space")?;
            let mut req = json!({"op":"list","query":args.join(" "),"space":space});
            if cmd == "inbox" {
                req["inbox"] = true.into();
            }
            req
        }
        "get" | "show" | "print" if args.len() == 1 => json!({"op":"get","id":note(&first)}),
        "edit" if args.len() >= 2 => {
            args.remove(0);
            let expected = if args.first().is_some_and(|s| s == "--expected") {
                flag(&mut args, "--expected")?
            } else {
                None
            };
            if args.is_empty() {
                return Err("Provide text or - to read stdin".into());
            }
            let mut req = json!({"op":"edit","id":note(&first),"body":input(&args)?});
            if let Some(hash) = expected {
                req["expected"] = hash.into();
            }
            req
        }
        "process" | "requeue" if args.len() == 1 => {
            json!({"op":"process","id":note(&first),"inbox":cmd=="requeue"})
        }
        "spaces" | "status" if args.is_empty() => json!({"op":"status"}),
        "sync" | "stop" if args.is_empty() => json!({"op":cmd}),
        "create-space" if !args.is_empty() => json!({"op":"create_space","name":args.join(" ")}),
        "default" if args.len() == 1 => json!({"op":"default","space":first}),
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
        _ => return Err("Unknown command or missing argument. See commonplace --help.".into()),
    };
    let op = req["op"].as_str().unwrap().to_string();
    let reply = request(req)?;
    if machine {
        println!("{reply}");
        return Ok(());
    }
    match op.as_str() {
        "capture" | "edit" | "process" => {
            println!("commonplace:note/{}", reply["id"].as_str().unwrap())
        }
        "get" => print!("{}", reply["body"].as_str().unwrap()),
        "list" => {
            for item in reply["notes"].as_array().unwrap() {
                println!(
                    "{}\t{}",
                    item["id"].as_str().unwrap(),
                    item["title"].as_str().unwrap()
                );
            }
        }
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
