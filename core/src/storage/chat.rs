//! One private conversation per device, following Zibaldone's agent design.
//! Only a user-requested export enters a synced note document.
mod openai;
mod sources;
mod web;
use sources::Source;
#[cfg(test)]
mod tests;

use super::*;
use crate::Shared;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    model: String,
    spaces: BTreeSet<String>,
    instructions: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: "gpt-5-mini".into(),
            spaces: BTreeSet::new(),
            instructions: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Turn {
    question: String,
    model: String,
    current: Option<String>,
    answer: String,
    sources: Vec<Source>,
    error: Option<String>,
    // Use the larger reasoning budget only after the owner explicitly retries
    // a turn that reached the initial limit.
    #[serde(default)]
    extended_output: bool,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Session {
    #[serde(default)]
    title: Option<String>,
    settings: Settings,
    prompt: Option<String>,
    turns: Vec<Turn>,
    #[serde(skip)]
    busy: bool,
}

#[derive(Default)]
struct State {
    session: Session,
    key: String,
    cancel: Option<oneshot::Sender<()>>,
    problem: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Chat {
    root: PathBuf,
    state: Arc<Mutex<State>>,
    #[cfg(test)]
    endpoint: Option<String>,
}

fn load(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

impl Chat {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let bytes = load(&root.join("chat.json"))?;
        let mut session: Session = if bytes.is_empty() {
            Session::default()
        } else {
            serde_json::from_slice(&bytes)?
        };
        if let Some(last) = session.turns.last_mut()
            && last.answer.is_empty()
            && last.error.is_none()
        {
            last.error = Some("Interrupted. Retry the question.".into());
        }
        let key = String::from_utf8(load(&root.join("openai.key"))?)?;
        let key = key.trim().to_owned();
        Ok(Self {
            root: root.into(),
            #[cfg(test)]
            endpoint: None,
            state: Arc::new(Mutex::new(State {
                session,
                key,
                ..State::default()
            })),
        })
    }

    fn persist(&self, session: &Session) -> Result<()> {
        save(&self.root.join("chat.json"), &serde_json::to_vec(session)?)
    }

    pub(crate) fn call(&self, db: &Shared, op: &str, req: &Value) -> Result<Value> {
        let mut state = self.state.lock().map_err(|_| "Chat unavailable")?;
        if op == "chat_test_key" {
            let key = openai::api_key(req["key"].as_str().unwrap_or(&state.key))?.to_owned();
            drop(state);
            if key.is_empty() {
                return Err("Enter an OpenAI API key to test".into());
            }
            return self.test_key(key);
        }
        if op == "chat_stop" {
            if let Some(signal) = state.cancel.take() {
                let _ = signal.send(());
            }
            return Ok(json!({"ok":true}));
        }
        // While streaming, avoid serializing the entire history and all
        // its excerpts across the Android bridge for each text update.
        if op == "chat_state" && req["progress"] == true && state.session.busy {
            let last = state.session.turns.last().ok_or("Missing question")?;
            return Ok(json!({"partial":last.answer}));
        }
        let mut db_guard = db.lock().map_err(|_| "Library unavailable")?;
        if op == "chat_state" {
            let session = &state.session;
            let instructions_title = session
                .settings
                .instructions
                .as_ref()
                .and_then(|id| db_guard.chat_note(&session.settings, id).ok())
                .map(|n| n["title"].clone());
            return Ok(json!({
                "title":session.display_title(),
                "settings":session.settings, "instructions-title":instructions_title,
                "models":openai::initial_models(&session.settings.model),
                "busy":session.busy, "configured":!state.key.is_empty(),
                "problem":state.problem,
                "turns": session.turns.iter().map(Turn::public).collect::<Vec<_>>()
            }));
        }
        if state.session.busy {
            return Err("Stop the current response first".into());
        }
        if op == "chat_save" {
            let body = state.session.markdown()?;
            let space = field(req, "space")?;
            let key = id();
            db_guard.resume_move()?;
            db_guard
                .spaces
                .get_mut(space)
                .ok_or("Select a destination space")?
                .change(std::slice::from_ref(&key), |doc| {
                    workflow::create_note(doc, &key, "memo", &body)?;
                    Ok(())
                })?;
            db_guard.generation += 1;
            return Ok(json!({"id":key}));
        }
        let mut next = state.session.clone();
        match op {
            "chat_new" => {
                next.title = None;
                next.turns.clear();
                next.prompt = None;
            }
            "chat_configure" => {
                let settings: Settings = serde_json::from_value(req.clone())?;
                if settings.model.is_empty()
                    || settings.model.len() > 128
                    || !settings
                        .model
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
                {
                    return Err("Enter an OpenAI model ID".into());
                }
                if settings
                    .spaces
                    .iter()
                    .any(|s| !db_guard.spaces.contains_key(s))
                {
                    return Err("Select available spaces".into());
                }
                if !next.turns.is_empty()
                    && (next.settings.spaces != settings.spaces
                        || next.settings.instructions != settings.instructions)
                {
                    return Err("Start a new chat before changing spaces or instructions. You can save this chat first.".into());
                }
                if let Some(key) = &settings.instructions {
                    db_guard
                        .chat_note(&settings, key)
                        .map_err(|_| "Choose an instruction note in an enabled space")?;
                }
                if let Some(key) = req["key"].as_str() {
                    let key = openai::api_key(key)?;
                    save(&self.root.join("openai.key"), key.as_bytes())?;
                    state.key = key.into();
                }
                next.settings = settings;
            }
            "chat_send" | "chat_retry" => {
                if state.key.is_empty() {
                    return Err("Enter an OpenAI API key in Chat settings first".into());
                }
                let (question, current, extended_output) = if op == "chat_retry" {
                    let last = next
                        .turns
                        .pop()
                        .filter(|t| t.error.is_some())
                        .ok_or("No failed message to retry")?;
                    (
                        last.question,
                        last.current,
                        last.extended_output && last.model == next.settings.model,
                    )
                } else {
                    (
                        field(req, "question")?.trim().to_owned(),
                        req["current"].as_str().map(str::to_owned),
                        false,
                    )
                };
                if question.is_empty() || question.len() > 16384 {
                    return Err("Write a message of up to 16 KiB".into());
                }
                if next.turns.len() >= 100 {
                    return Err("Save this conversation and start a new chat".into());
                }
                let settings = &next.settings;
                if settings
                    .spaces
                    .iter()
                    .any(|s| !db_guard.spaces.contains_key(s))
                {
                    return Err(
                        "A space is no longer available. Start a new chat and update access."
                            .into(),
                    );
                }
                // Never resend past replies that drew on a note that has since
                // moved outside the permitted library or entered Trash.
                let available = |id: &str| db_guard.chat_target(settings, id).is_ok();
                for turn in &mut next.turns {
                    if turn
                        .sources
                        .iter()
                        .filter_map(Source::note_id)
                        .any(|id| !available(id))
                    {
                        return Err(
                            "A previous source is no longer accessible. Start a new chat.".into(),
                        );
                    }
                    // A note left open on an unrelated question may never
                    // have been read. Drop a stale hint without blocking chat.
                    if turn.current.as_deref().is_some_and(|id| !available(id)) {
                        turn.current = None;
                    }
                }
                if let Some(id) = &settings.instructions {
                    let prompt = db_guard
                        .chat_note(settings, id)
                        .map_err(|_| "Instructions unavailable. Choose a different note.")?;
                    if next.prompt.is_none() {
                        let source = field(&prompt, "body")?;
                        if source.len() > 16384 {
                            return Err("Use an instruction note of up to 16 KiB".into());
                        }
                        next.prompt = Some(source.to_owned());
                    }
                }
                // Both clients send the visible note at send time. Missing,
                // private and trashed notes behave like an empty library view.
                let current = current.filter(|id| available(id));
                drop(db_guard);
                next.turns.push(Turn {
                    question,
                    current,
                    answer: String::new(),
                    sources: vec![],
                    model: settings.model.clone(),
                    error: None,
                    extended_output,
                });
                next.busy = true;
                self.persist(&next)?;
                let (stop, stopped) = oneshot::channel();
                state.cancel = Some(stop);
                state.problem = None;
                state.session = next.clone();
                let agent = self.clone();
                let db = db.clone();
                let key = state.key.clone();
                std::thread::spawn(move || {
                    let outcome = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(Into::into)
                        .and_then(|rt| {
                            rt.block_on(async {
                                tokio::select! {
                                    _ = stopped => Err("Stopped".into()),
                                    reply = agent.run(&db,next,key) => reply,
                                }
                            })
                        });
                    let mut state = agent.state.lock().unwrap();
                    state.session.busy = false;
                    state.cancel = None;
                    match outcome {
                        Ok(Some(title)) => state.session.title = Some(title),
                        Ok(None) => {}
                        Err(error) => {
                            state.session.turns.last_mut().unwrap().error = Some(error.to_string())
                        }
                    }
                    if let Err(error) = agent.persist(&state.session) {
                        state.problem = Some(error.to_string());
                    }
                });
                return Ok(json!({"ok":true}));
            }
            _ => return Err("Unknown chat operation".into()),
        }
        drop(db_guard);
        self.persist(&next)?;
        state.problem = None;
        state.session = next;
        Ok(json!({"ok":true}))
    }

    // The worker never locks the chat state while it is reading the library.
    fn update(&self, change: impl FnOnce(&mut Turn)) {
        let mut state = self.state.lock().unwrap();
        change(state.session.turns.last_mut().unwrap());
    }
}

impl Turn {
    // Citation numbers belong to this turn. Retrieval alone is not a citation.
    fn references(&self) -> impl Iterator<Item = (usize, &Source)> {
        self.sources
            .iter()
            .enumerate()
            .filter_map(move |(i, source)| {
                let number = i + 1;
                self.answer
                    .contains(&format!("[{number}]"))
                    .then_some((number, source))
            })
    }

    fn public(&self) -> Value {
        let sources = self
            .references()
            .map(|(number, source)| {
                let mut value = json!(source);
                value["number"] = number.into();
                value
            })
            .collect::<Vec<_>>();
        json!({"question":self.question, "model":self.model, "current":self.current,
               "answer":self.linked_answer(),"error":self.error,"sources":sources})
    }
}

impl Session {
    fn display_title(&self) -> String {
        let Some(first) = self.turns.first() else {
            return String::new();
        };
        // While waiting for the first answer, avoid flashing the owner's
        // entire question in the title bar.
        if self.title.is_none() && self.busy && self.turns.len() == 1 {
            return String::new();
        }
        let question = title(first.question.trim());
        let generated = self.title.as_deref().map(title).unwrap_or_default();
        let fallback = generated.is_empty() || generated.eq_ignore_ascii_case(&question);
        let text = if fallback { &question } else { &generated };
        // Older chats and replies without metadata only have a question.
        // Strip common lead-ins locally, without resending any conversation.
        let mut words = text.split_whitespace().skip_while(|word| {
            fallback
                && matches!(
                    word.to_ascii_lowercase().as_str(),
                    "please"
                        | "can"
                        | "could"
                        | "would"
                        | "you"
                        | "tell"
                        | "me"
                        | "about"
                        | "what"
                        | "where"
                        | "when"
                        | "which"
                        | "how"
                        | "do"
                        | "does"
                        | "i"
                        | "is"
                        | "are"
                        | "the"
                        | "a"
                        | "an"
                )
        });
        let mut topic = words.by_ref().take(4).collect::<Vec<_>>();
        // A trailing abbreviation such as “Vol.” belongs to the next
        // word. Keep the subject instead of ending on a dangling qualifier.
        if let Some(last) = topic.last_mut()
            && last.ends_with('.')
            && let Some(subject) = words.last()
        {
            *last = subject;
        }
        while topic.len() > 1 && topic.join(" ").chars().count() > 32 {
            topic.pop();
        }
        let label = topic.join(" ");
        let label = label.trim_end_matches(['?', '!', ',', ':']);
        if label.is_empty() {
            return "Chat".into();
        }
        if label.chars().count() > 32 {
            return label.chars().take(31).chain(['…']).collect();
        }
        label.to_owned()
    }

    fn markdown(&self) -> Result<String> {
        use std::fmt::Write as _;
        if self.turns.is_empty() {
            return Err("There are no messages to save".into());
        }
        let mut body = String::from("# ");
        // The title is plain text. It must not introduce Markdown links
        // or change which notes are referenced by the saved transcript.
        for ch in self.display_title().chars() {
            if r"\[]*_<>#&~`".contains(ch) {
                body.push('\\');
            }
            body.push(ch);
        }
        body.push('\n');
        for turn in &self.turns {
            write!(
                body,
                "\n## You\n\n{}\n\n## Commonplace · {}\n\n{}\n",
                turn.question,
                turn.model,
                turn.linked_answer()
            )?;
            if let Some(error) = &turn.error {
                writeln!(body, "\n*{error}*")?;
            }
            for (number, src) in turn.references() {
                match src {
                    Source::Note(note) => {
                        write!(body, "\n- [{number}] [[{}]]", note.id)?;
                        if let Some(url) = &note.jump {
                            write!(body, " · [Watch from here]({url})")?;
                        }
                    }
                    Source::Web { title, url, .. } => {
                        let mut label = String::new();
                        for ch in title.chars() {
                            if ch.is_ascii_punctuation() {
                                label.push('\\');
                            }
                            label.push(ch);
                        }
                        write!(
                            body,
                            "\n- [{number}] [{label}](<{}>)",
                            url.replace('&', "&amp;")
                        )?;
                    }
                }
            }
            body.push('\n');
        }
        workflow::validate_body(&json!({"body":body}), true)?;
        Ok(body)
    }
}
