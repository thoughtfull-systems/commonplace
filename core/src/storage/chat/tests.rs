use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

fn request(socket: &mut std::net::TcpStream) -> Result<String> {
    socket.set_read_timeout(Some(Duration::from_secs(4)))?;
    let mut reader = BufReader::new(socket);
    let mut len = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err("Missing headers".into());
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            len = n.trim().parse::<usize>()?;
        }
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes)?;
    let body = String::from_utf8(bytes)?;
    Ok(body)
}

fn idle(chat: &Chat, db: &Shared) -> Result<Value> {
    for _ in 0..500 {
        let state = chat.call(db, "chat_state", &Value::Null)?;
        if state["busy"] == false {
            return Ok(state);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err("Chat timed out".into())
}

#[test]
fn permissions_are_enforced_by_both_tools() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut library = Store::open(dir.path())?;
    let note = library.write("capture", &json!({"body":"Amber in the personal library"}))?;
    let work = library.create_space("Work")?;
    library.set_default(field(&work, "id")?)?;
    let other = library.write("capture", &json!({"body":"Amber in the hidden library"}))?;
    let db = Arc::new(Mutex::new(library));
    let chat = Chat::load(dir.path())?;
    let mut turn = Turn {
        question: "Test".into(),
        model: "test".into(),
        current: None,
        answer: String::new(),
        error: None,
        extended_output: false,
        sources: vec![],
    };
    let allowed = json!({"model":"test","spaces":[note["space"]]});
    let settings: Settings = serde_json::from_value(allowed.clone())?;
    {
        let store = db.lock().unwrap();
        let query = r#"{"query":"amb"}"#;
        assert_eq!(
            turn.tool(&store, &Settings::default(), "search_notes", query)?,
            json!([])
        );
        assert!(
            turn.tool(&store, &Settings::default(), "read_note", &note.to_string())
                .is_err()
        );
        assert!(
            turn.tool(&store, &settings, "read_note", &other.to_string())
                .is_err()
        );
        assert!(
            turn.tool(&store, &settings, "chat_save", &note.to_string())
                .is_err()
        );
        assert!(
            turn.tool(&store, &settings, "edit", &note.to_string())
                .is_err()
        );
        let result = turn.tool(&store, &settings, "search_notes", query)?;
        assert_eq!(result.as_array().unwrap().len(), 1);
        assert_eq!(result[0]["passage"]["id"], note["id"]);
        assert!(!result.to_string().contains("hidden"));
    }
    assert!(
        chat.call(
            &db,
            "chat_configure",
            &json!({"spaces":[work["id"]],"model":"test","instructions":note["id"]})
        )
        .is_err()
    );
    chat.call(&db, "chat_configure", &allowed)?;
    assert!(
        chat.call(&db, "chat_send", &json!({"question":"Hello"}))
            .is_err()
    );
    let mut setup = allowed.clone();
    setup["key"] = json!("fake-credential");
    chat.call(&db, "chat_configure", &setup)?;
    chat.state.lock().unwrap().session.turns.push(turn.clone());
    assert!(
        chat.call(&db, "chat_configure", &json!({"spaces":[],"model":"test"}))
            .is_err()
    );
    db.lock()
        .unwrap()
        .write("move", &json!({"id":note["id"],"space":work["id"]}))?;
    assert!(
        turn.tool(
            &db.lock().unwrap(),
            &settings,
            "read_note",
            &note.to_string()
        )
        .is_err()
    );
    let err = chat
        .call(&db, "chat_send", &json!({"question":"Hello"}))
        .unwrap_err();
    assert!(err.to_string().contains("previous source"));
    chat.call(&db, "chat_new", &Value::Null)?;
    chat.call(
        &db,
        "chat_configure",
        &json!({"spaces":[],"model":"test","key":""}),
    )?;
    assert_eq!(
        Chat::load(dir.path())?.call(&db, "chat_state", &Value::Null)?["configured"],
        false
    );
    Ok(())
}

// Stand in for the Responses API on loopback. Check the actual HTTP requests,
// including the tool result sent back to the model, without using a real key.
#[test]
fn streamed_search_citations_and_manual_export() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let mut library = Store::open(dir.path())?;
    let note = library.write(
        "capture",
        &json!({"body":"Observations\nThe glacier is blue."}),
    )?;
    let prompt = library.write(
        "capture",
        &json!({"body":"Instructions\nPrefer brief replies."}),
    )?;
    let work = library.create_space("Private")?;
    library.set_default(field(&work, "id")?)?;
    let hidden = library.write(
        "capture",
        &json!({"body":"A glacier in a confidential location"}),
    )?;
    let db = Arc::new(Mutex::new(library));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut chat = Chat::load(dir.path())?;
    chat.endpoint = Some(format!("http://{}/responses", listener.local_addr()?));
    let visible_id = field(&note, "id")?.to_owned();
    let private_id = field(&hidden, "id")?.to_owned();
    let server = std::thread::spawn(move || -> Result<()> {
        for i in 0..3 {
            let (mut socket, _) = listener.accept()?;
            let body = request(&mut socket)?;
            assert!(!body.contains("confidential") && !body.contains("fake-credential"));
            let req: Value = serde_json::from_str(&body)?;
            assert!(!body.contains(&private_id));
            assert_eq!(req["store"], false);
            assert_eq!(req["stream"], true);
            assert!(field(&req, "instructions")?.contains("Prefer brief replies."));
            assert_eq!(field(&req, "instructions")?.contains("Chat-Title:"), i != 2);
            assert_eq!(req["tools"].as_array().unwrap().len(), 3);
            if i == 2 {
                assert!(!body.contains("Current note ID:"));
                assert!(!body.contains("Chat-Title:"));
                assert!(!body.contains("The Color of Glaciers"));
                assert!(body.contains("Previous [1] note ID:"));
                assert!(body.contains("What color?"));
                assert!(body.contains("Tell me more"));
                assert!(!body.contains("glacier is blue"));
                // Even a provider error that echoes private data must not
                // reach the UI or the saved conversation.
                write!(
                    socket,
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 15\r\nConnection: close\r\n\r\nfake-credential"
                )?;
                break;
            }
            let item = if i == 0 {
                assert!(!body.contains("Observations") && !body.contains("glacier is blue"));
                let input = req["input"].as_array().unwrap();
                assert_eq!(
                    input[0]["content"],
                    format!("Current note ID: {visible_id}")
                );
                assert_eq!(input[1]["content"], "What color?");
                let args = json!({"id":visible_id, "query":"", "offset":0});
                json!({"type":"function_call","name":"read_note","call_id":"call-1","arguments":args.to_string()})
            } else {
                let result = req["input"].as_array().unwrap().last().unwrap();
                assert_eq!(result["call_id"], "call-1");
                assert!(field(result, "output")?.contains("glacier is blue"));
                json!({"type":"message","content":[{"type":"output_text","text":"Chat-Title: The Color of Glaciers\n\nBlue ☃ [1]."}]})
            };
            let event =
                json!({"type":"response.completed","response":{"model":"test","output":[item]}});
            let mut delta = String::new();
            if i == 1 {
                for piece in ["Chat-Ti", "tle: The Color of Glaciers", "\n", "\nBlue ☃"] {
                    let event = json!({"type":"response.output_text.delta","delta":piece});
                    delta.push_str(&format!("data: {event}\r\n\r\n"));
                }
            }
            let body = format!("{delta}data: {event}\n\n");
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    chat.call(&db,"chat_configure",&json!({"model":"test","key":"fake-credential","spaces":[note["space"]],"instructions":prompt["id"]}))?;
    let before = db.lock().unwrap().generation;
    chat.call(
        &db,
        "chat_send",
        &json!({"question":"What color?","current":note["id"]}),
    )?;
    let state = idle(&chat, &db)?;
    assert!(state["turns"][0]["error"].is_null(), "{state}");

    assert!(
        !state.to_string().contains("fake-credential")
            && !state.to_string().contains("Prefer brief replies.")
    );
    assert_eq!(state["title"], "The Color of Glaciers");
    assert_eq!(state["turns"][0]["answer"], "Blue ☃ [1].");
    let source = &state["turns"][0]["sources"][0];
    assert_eq!(source["number"], 1);
    assert_eq!(source["id"], note["id"]);
    assert_eq!(db.lock().unwrap().generation, before);
    for path in ["chat.json", "openai.key"] {
        assert_eq!(
            fs::metadata(dir.path().join(path))?.permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!fs::read_to_string(dir.path().join("chat.json"))?.contains("fake-credential"));
    chat.call(
        &db,
        "chat_send",
        &json!({"question":"Tell me more","current":hidden["id"]}),
    )?;
    let state = idle(&chat, &db)?;
    server.join().unwrap()?;
    assert_eq!(state["title"], "The Color of Glaciers");
    assert_eq!(state["turns"][0]["current"], note["id"]);
    assert!(state["turns"][1]["current"].is_null());
    assert!(field(&state["turns"][1], "error")?.contains("401"));
    assert!(!state.to_string().contains("fake-credential"));
    let restored = Chat::load(dir.path())?;
    assert_eq!(restored.call(&db, "chat_state", &Value::Null)?, state);
    let result = restored.call(&db, "chat_save", &json!({"space":work["id"]}))?;
    let memo = db.lock().unwrap().note(field(&result, "id")?)?;
    assert_eq!(memo["title"], state["title"]);
    assert!(field(&memo, "body")?.starts_with("# The Color of Glaciers\n\n## You"));
    assert!(!field(&memo, "body")?.contains("Chat-Title:"));
    restored.call(&db, "chat_new", &Value::Null)?;
    assert_eq!(restored.call(&db, "chat_state", &Value::Null)?["title"], "");
    assert_eq!(memo["space"], work["id"]);
    assert_eq!(memo["kind"], "memo");
    assert_eq!(memo["links"], json!([note["id"]]));
    assert_ne!(memo["inbox"], true);
    assert!(!memo.to_string().contains("Prefer brief replies"));
    Ok(())
}

#[test]
fn source_numbers_and_transcript_passages_are_local() -> Result<()> {
    let mut turn = Turn {
        question: "Test".into(),
        model: "test".into(),
        current: None,
        answer: "One [2], invalid [99]".into(),
        error: None,
        extended_output: false,
        sources: vec![],
    };
    let mut note = json!({"id":id(),"title":"Talk","kind":"article","body":"[01:01](https://www.youtube.com/watch?v=abc123&t=61) Café"});
    turn.cite(&note, "café", 0, 900)?;
    let Source::Note(first) = &turn.sources[0] else {
        panic!("Expected a local passage")
    };
    assert_eq!(
        first.jump.as_deref(),
        Some("https://www.youtube.com/watch?v=abc123&t=61")
    );
    note["body"] = json!("Different excerpt");
    turn.cite(&note, "", 0, 900)?;
    assert_eq!(turn.public()["sources"][0]["number"], 2);
    assert_eq!(turn.public()["sources"].as_array().unwrap().len(), 1);

    let result = json!([{"type":"message","content":[{"type":"output_text","text":"Report",
        "annotations":[{"type":"url_citation","url":"https://news.example/"}]}]}]);
    assert_eq!(
        web::summarize(&mut turn, &result)?["sources"][0]["citation"],
        3
    );
    assert_eq!(
        web::summarize(&mut turn, &result)?["sources"][0]["citation"],
        3
    );
    assert!(
        web::summarize(
            &mut turn,
            &json!([{"type":"message","content":[{"type":"output_text","text":"No evidence"}]}])
        )
        .is_err()
    );
    turn.answer = "Note [2] and report [3]雪.".into();
    assert_eq!(turn.public()["sources"].as_array().unwrap().len(), 2);
    assert!(field(&turn.public(), "answer")?.contains("Note [2]"));
    assert!(field(&turn.public(), "answer")?.contains("https://news.example/"));

    turn.answer = "I couldn't find any current offers.".into();
    assert_eq!(turn.public()["sources"], json!([]));
    let session = Session {
        turns: vec![turn],
        ..Session::default()
    };
    let memo = session.markdown()?;
    assert!(!memo.contains(note["id"].as_str().unwrap()));
    assert!(!memo.contains("youtube.com"));
    Ok(())
}

#[test]
fn first_reply_title_is_hidden_while_streaming_and_old_chats_have_a_fallback() -> Result<()> {
    for prefix in [
        "Ch",
        "Chat-Title:",
        "Chat-Title: Library design",
        "Chat-Title: Library design\n",
    ] {
        assert_eq!(openai::split_title(prefix).1, "");
    }
    assert_eq!(
        openai::split_title("Chat-Title: Library design\r\n\n## Ideas"),
        (Some("Library design"), "## Ideas")
    );
    assert_eq!(
        openai::split_title("**A normal first line**\nMore."),
        (None, "**A normal first line**\nMore.")
    );

    let session: Session = serde_json::from_value(json!({
        "settings":{"model":"test","spaces":[]},
        "turns":[{"question":"**Review** ice & snow\nDo not use this second line","model":"test",
                  "answer":"Yes","sources":[]}],
    }))?;
    assert_eq!(session.display_title(), "Review ice & snow");
    assert_eq!(title(&session.markdown()?), session.display_title());
    let mut restored = session;
    restored.turns[0].question =
        "Could you tell me about the history of hand planes and how to date them?".into();
    assert_eq!(restored.display_title(), "history of hand planes");
    restored.busy = true;
    assert!(restored.display_title().is_empty());
    restored.busy = false;
    restored.title = Some(restored.turns[0].question.clone());
    assert_eq!(restored.display_title(), "history of hand planes");
    restored.title = Some("Hand Plane Dating".into());
    assert_eq!(restored.display_title(), "Hand Plane Dating");
    assert_eq!(title(&restored.markdown()?), "Hand Plane Dating");
    restored.title = Some("Dating Stanley Bailey No. 4 Planes".into());
    assert_eq!(restored.display_title(), "Dating Stanley Bailey Planes");
    assert_eq!(title(&restored.markdown()?), restored.display_title());
    restored.title = Some("雪".repeat(90));
    assert_eq!(restored.display_title().chars().count(), 32);
    assert!(restored.display_title().ends_with('…'));
    Ok(())
}

#[test]
fn stop_during_stream_and_retry_does_not_duplicate_the_question() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(Mutex::new(Store::open(dir.path())?));
    let mut chat = Chat::load(dir.path())?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    chat.endpoint = Some(format!("http://{}/responses", listener.local_addr()?));
    chat.call(
        &db,
        "chat_configure",
        &json!({"model":"test","key":"local-test-key","spaces":[]}),
    )?;
    chat.call(&db, "chat_send", &json!({"question":"What now?"}))?;
    let (mut socket, _) = listener.accept()?;
    request(&mut socket)?;
    let partial = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Partial\"}\n\n";
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 1024\r\n\r\n{partial}"
    )?;
    for _ in 0..200 {
        let progress = chat.call(&db, "chat_state", &json!({"progress":true}))?;
        assert!(progress["turns"].is_null(), "{progress}");
        if progress["partial"] == "Partial" {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(chat.call(&db, "chat_save", &Value::Null).is_err());
    chat.call(&db, "chat_stop", &Value::Null)?;
    let stopped = idle(&chat, &db)?;
    assert_eq!(stopped["turns"][0]["answer"], "Partial");
    assert_eq!(stopped["turns"][0]["error"], "Stopped");
    drop(socket);
    drop(listener);
    chat.call(&db, "chat_retry", &Value::Null)?;
    let failed = idle(&chat, &db)?;
    assert_eq!(failed["turns"].as_array().unwrap().len(), 1);
    assert_eq!(failed["turns"][0]["question"], "What now?");
    assert!(failed["turns"][0]["error"].is_string());
    Ok(())
}

#[test]
fn key_check_lists_models_without_saving_or_sending_library_data() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(Mutex::new(Store::open(dir.path())?));
    let mut chat = Chat::load(dir.path())?;
    assert!(chat.call(&db, "chat_test_key", &Value::Null).is_err());
    assert!(
        chat.call(&db, "chat_test_key", &json!({"key":"bad\r\nheader"}))
            .is_err()
    );
    let listener = TcpListener::bind("127.0.0.1:0")?;
    chat.endpoint = Some(format!("http://{}/v1/responses", listener.local_addr()?));
    let server = std::thread::spawn(move || -> Result<()> {
        for expected in ["draft", "stored", "rejected"] {
            let (mut socket, _) = listener.accept()?;
            socket.set_read_timeout(Some(Duration::from_secs(4)))?;
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line)?;
            assert_eq!(line.trim(), "GET /v1/models HTTP/1.1");
            let mut authorised = false;
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 {
                    return Err("Missing headers".into());
                }
                if line.trim().is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("authorization:") {
                    authorised = lower.trim() == format!("authorization: bearer {expected}");
                }
                assert!(
                    !lower.starts_with("content-length:") || lower.trim() == "content-length: 0"
                );
            }
            assert!(authorised);
            let (status, body) = if expected == "rejected" {
                (
                    "401 Unauthorized",
                    json!({"error":{"code":"invalid_api_key","message":"secret from provider"}}),
                )
            } else {
                (
                    "200 OK",
                    json!({"data":[{"id":"gpt-4.1-mini"},{"id":"gpt-5-mini"},{"id":"gpt-image-1"},
                    {"id":"gpt-4o-audio-preview"},{"id":"gpt-5-mini"},{"id":"whisper-1"}]}),
                )
            };
            let body = body.to_string();
            write!(
                socket,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    let options = chat.call(&db, "chat_test_key", &json!({"key":" Bearer draft\n"}))?;
    assert_eq!(options["models"], json!(["gpt-5-mini", "gpt-4.1-mini"]));
    assert!(!dir.path().join("openai.key").exists());
    chat.call(
        &db,
        "chat_configure",
        &json!({"model":"gpt-4.1-mini","spaces":[],"key":"stored"}),
    )?;
    let before = chat.call(&db, "chat_state", &Value::Null)?;
    assert_eq!(chat.call(&db, "chat_test_key", &Value::Null)?, options);
    let err = chat
        .call(&db, "chat_test_key", &json!({"key":"rejected"}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("401") && err.contains("OpenAI"));
    assert!(!err.contains("secret from provider"));
    assert_eq!(chat.call(&db, "chat_state", &Value::Null)?, before);
    assert_eq!(fs::read_to_string(dir.path().join("openai.key"))?, "stored");
    server.join().unwrap()?;
    Ok(())
}

#[test]
fn streamed_failures_preserve_the_cause_and_only_extend_on_explicit_retry() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(Mutex::new(Store::open(dir.path())?));
    let mut chat = Chat::load(dir.path())?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    chat.endpoint = Some(format!("http://{}/responses", listener.local_addr()?));
    chat.call(
        &db,
        "chat_configure",
        &json!({"model":"test","key":"private-token","spaces":[]}),
    )?;

    // Responses can report quota, parameter and output-limit errors after the
    // HTTP request has already succeeded. Each call here requires a user action.
    for (op, limit, event, expected) in [
        (
            "chat_send",
            8192,
            json!({"type":"response.failed","response":{"error":{
                "code":"project_spend_limit_exceeded","type":"insufficient_quota","message":"Project limit reached"
            }}}),
            "project_spend_limit_exceeded",
        ),
        (
            "chat_retry",
            8192,
            json!({"type":"error","code":"unsupported_parameter","message":"Parameter tools unavailable. private-token sk-abcd***1234"}),
            "Parameter tools unavailable",
        ),
        (
            "chat_retry",
            8192,
            json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}),
            "32,768",
        ),
        (
            "chat_retry",
            32768,
            json!({"type":"response.completed","response":{"output":[{"type":"message","content":[{"text":"Success"}]}]}}),
            "",
        ),
    ] {
        chat.call(&db, op, &json!({"question":"Who wrote this?"}))?;
        let (mut socket, _) = listener.accept()?;
        let body: Value = serde_json::from_str(&request(&mut socket)?)?;
        assert_eq!(body["max_output_tokens"], limit);
        let body = format!("data: {event}\r\n\r\n");
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        let state = idle(&chat, &db)?;
        let turn = &state["turns"][0];
        assert_eq!(state["turns"].as_array().unwrap().len(), 1);
        assert!(
            !state.to_string().contains("private-token") && !state.to_string().contains("sk-abcd")
        );
        if expected.is_empty() {
            assert_eq!(turn["answer"], "Success");
            assert!(turn["error"].is_null());
        } else {
            assert!(field(turn, "error")?.contains(expected), "{turn}");
        }
    }
    Ok(())
}

#[test]
fn isolated_web_search_with_no_library_access() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let library = Store::open(dir.path())?;
    let db = Arc::new(Mutex::new(library));
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let mut chat = Chat::load(dir.path())?;
    chat.endpoint = Some(format!("http://{}/responses", listener.local_addr()?));
    let url = "https://bank.example/promo(a)?id=1&state=NY";
    let server = std::thread::spawn(move || -> Result<()> {
        for step in 0..4 {
            let (mut socket, _) = listener.accept()?;
            let payload = request(&mut socket)?;
            let req: Value = serde_json::from_str(&payload)?;
            assert_eq!(req["store"], false);
            assert_eq!(req["model"], "test");
            let query = "checking promotions in NY";
            if step == 1 {
                assert_eq!(req["input"], query);
                assert!(!payload.contains("PRIVATE"));
                assert!(req.get("include").is_none());
                assert_eq!(req["tools"], json!([{"type":"web_search"}]));
                assert_eq!(req["tool_choice"], json!({"type":"web_search"}));
                let source = json!({"type":"url_citation","url":url,"title":"Offers [NY]"});
                let reply = json!({"status":"completed","output":[
                    {"type":"web_search_call","status":"completed"},
                    {"type":"message","content":[{"type":"output_text","text":"The offer expires tomorrow.",
                        "annotations":[source,source,{"type":"url_citation","url":"file:///tmp/example"},
                        {"type":"url_citation","url":"https://owner@example.org"},
                        {"type":"url_citation","url":"https://unused.example"}]}]}
                ]}).to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                )?;
                continue;
            }
            assert_eq!(req["tools"].as_array().unwrap().len(), 1);
            assert_eq!(req["tools"][0]["name"], "search_web");
            let item = if step == 0 {
                assert!(payload.contains("PRIVATE"));
                json!({"type":"function_call","name":"search_web","call_id":"search","arguments":json!({"query":query}).to_string()})
            } else {
                if step == 2 {
                    let result = req["input"].as_array().unwrap().last().unwrap();
                    assert_eq!(result["call_id"], "search");
                    let data: Value = serde_json::from_str(field(result, "output")?)?;
                    assert_eq!(data["answer"], "The offer expires tomorrow.");
                    assert_eq!(data["sources"].as_array().unwrap().len(), 2);
                    assert_eq!(data["sources"][0]["citation"], 1);
                    assert_eq!(data["sources"][0]["source"]["url"], url);
                } else {
                    assert!(payload.contains(url));
                    assert!(!payload.contains("unused.example"));
                }
                json!({"type":"message","content":[{"type":"output_text","text":"It ends tomorrow [1]."}]})
            };
            let event = json!({"type":"response.completed","response":{"output":[item]}});
            let body = format!("data: {event}\n\n");
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    chat.call(
        &db,
        "chat_configure",
        &json!({"model":"test","key":"test-key","spaces":[]}),
    )?;
    chat.call(
        &db,
        "chat_send",
        &json!({"question":"PRIVATE: what are the current offers?"}),
    )?;
    let state = idle(&chat, &db)?;
    let first = &state["turns"][0];
    assert!(first["error"].is_null(), "{state}");
    assert_eq!(first["sources"].as_array().unwrap().len(), 1);
    let source = &first["sources"][0];
    assert_eq!(source["domain"], "bank.example");
    assert_eq!(source["title"], "Offers [NY]");
    assert_eq!(source["url"], url);
    let answer = field(first, "answer")?;
    assert!(crate::markdown::reply(answer).to_string().contains(url));
    let restored = Chat::load(dir.path())?;
    assert_eq!(restored.call(&db, "chat_state", &Value::Null)?, state);
    let memo = restored.state.lock().unwrap().session.markdown()?;
    assert!(memo.contains(answer));
    assert!(memo.contains(r"Offers \[NY\]"));
    assert!(!memo.contains("unused.example"));
    let mut restored = restored;
    restored.endpoint = chat.endpoint;
    restored.call(&db, "chat_send", &json!({"question":"Tell me more"}))?;
    let follow = idle(&restored, &db)?;
    server.join().unwrap()?;
    assert!(follow["turns"][1]["error"].is_null(), "{follow}");
    assert_eq!(follow["turns"][1]["sources"], json!([]));
    Ok(())
}
