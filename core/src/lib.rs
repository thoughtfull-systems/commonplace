//! Offline memo commands shared by GTK, the CLI and the Android bridge.
pub mod markdown;
mod net;
mod storage;

use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use storage::{Store, now};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Shared = Arc<Mutex<Store>>;

pub struct Core {
    db: Shared,
    network: net::Network,
    chat: std::sync::OnceLock<storage::chat::Chat>,
}

fn field<'a>(req: &'a Value, name: &str) -> Result<&'a str> {
    req.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing or invalid {name}").into())
}

impl Core {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = Arc::new(Mutex::new(Store::open(path.as_ref())?));
        let network = net::Network::start(db.clone())?;
        Ok(Self {
            db,
            network,
            chat: Default::default(),
        })
    }

    pub fn call(&self, req: Value) -> Value {
        self.execute(&req)
            .unwrap_or_else(|e| json!({"error":e.to_string()}))
    }

    fn execute(&self, req: &Value) -> Result<Value> {
        let op = field(req, "op")?;
        // Pairing may wait for a remote peer. Never wait with the local library locked.
        if op == "join" {
            return self.network.join(field(req, "ticket")?);
        }
        if op.starts_with("chat_") {
            if self.chat.get().is_none() {
                let root = self
                    .db
                    .lock()
                    .map_err(|_| "Library unavailable")?
                    .root
                    .clone();
                let _ = self.chat.set(storage::chat::Chat::load(&root)?);
            }
            let result = self.chat.get().unwrap().call(&self.db, op, req)?;
            if op == "chat_save" {
                self.network.wake();
            }
            return Ok(result);
        }
        if op == "import_web_clip" {
            let plan = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .plan_clip(req)?;
            let imported = plan.transfer()?;
            let response = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .import_clip(imported)?;
            self.network.wake();
            return Ok(response);
        }
        if matches!(op, "import_file" | "import_local_pdf") {
            let plan = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .plan_import(req)?;
            let imported = plan.transfer()?;
            let note = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .import_file(imported)?;
            self.network.wake();
            if op == "import_local_pdf" {
                return Ok(json!({"note":note["id"],"space":note["space"],"images":[]}));
            }
            return Ok(note);
        }
        if op == "open_file" {
            let key = field(req, "id")?;
            let missing = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .missing_file(key)?;
            if let Some((space, hash)) = missing {
                if req["local-only"] == true {
                    return Err("Attachment is unavailable on this device".into());
                }
                self.network.fetch(&space, &hash)?;
            }
            let plan = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .plan_open_file(key)?;
            return plan.materialize();
        }
        if op == "move" {
            let missing = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .missing_move_attachments(field(req, "id")?, field(req, "space")?)?;
            for (space, hash) in missing {
                self.network.fetch(&space, &hash)?;
            }
        }
        if op == "markdown" {
            let source = field(req, "body")?;
            if source.len() > 4 * 1024 * 1024 {
                return Err("Markdown exceeds 4 MiB".into());
            }
            if req["chat"] == true {
                return Ok(markdown::reply(source));
            }
            let mut embeds = serde_json::Map::new();
            let titles = {
                let db = self.db.lock().map_err(|_| "Library unavailable")?;
                storage::links(source)
                    .into_iter()
                    .filter_map(|id| {
                        let note = db.note(&id).ok()?;
                        if note["kind"] == "file"
                            && note["trashed"] != true
                            && note["file-mime"]
                                .as_str()
                                .is_some_and(|mime| mime.starts_with("image/"))
                        {
                            embeds.insert(
                                id.clone(),
                                json!({"id":id,"blob":note["blob"],
                                "file-name":note["file-name"], "file-mime":note["file-mime"],
                                "file-available":note["file-available"]}),
                            );
                        }
                        note["title"].as_str().map(|title| (id, title.to_owned()))
                    })
                    .collect()
            };
            let mut preview = markdown::preview(source, titles)?;
            preview["embeds"] = embeds.into();
            return Ok(preview);
        }
        let mut db = self.db.lock().map_err(|_| "Library unavailable")?;
        if matches!(op, "list" | "queue" | "status") && db.catch_up(req)? {
            self.network.wake();
        }
        if matches!(
            op,
            "spelling" | "spelling_dictionary" | "spelling_add" | "spelling_ignore"
        ) {
            let generation = db.generation;
            let response = db.spelling(op, req)?;
            if generation != db.generation {
                self.network.wake();
            }
            return Ok(response);
        }
        match op {
            "preview" => db.preview(req),
            "prompts" => db.prompts(req),
            "draft" => db.draft(req),
            "queue" => db.queue(req),
            "history" => db.history(req),
            "filters" | "save_filter" | "delete_filter" => db.filters(op, req),
            "prompt" => {
                db.prompt(req)?;
                self.network.wake();
                Ok(json!({"ok":true}))
            }
            "status" => Ok(db.status()),
            "sync" => {
                self.network.wake();
                Ok(json!({"ok":true}))
            }
            "invite" => db.invite(field(req, "space")?),
            "unpair" => db.unpair(field(req, "space")?, field(req, "device")?),
            "create_space" => db.create_space(field(req, "name")?),
            "rename_space" => {
                let space = db.rename_space(field(req, "space")?, field(req, "name")?)?;
                self.network.wake();
                Ok(space)
            }
            "rename_device" => db.rename_device(field(req, "device")?, field(req, "name")?),
            "default" => db.set_default(field(req, "space")?),
            "attachment_mode" => {
                let result = db.set_attachment_mode(field(req, "space")?, field(req, "mode")?)?;
                self.network.wake();
                Ok(result)
            }
            "list" => db.list(req),
            "get" => db.note(field(req, "id")?),
            "pdf_highlights" => db.pdf_highlights(req),
            "pdf_position" => {
                let before = db.generation;
                let result = db.pdf_position(req)?;
                if db.generation != before {
                    self.network.wake();
                }
                Ok(result)
            }
            "capture" | "edit" | "process" | "create" | "convert" | "update" | "move" | "copy"
            | "reorder" | "series" | "skip" | "journal" | "entry" | "rate" | "suspend"
            | "triage" | "pdf_highlight" | "promote_image" => {
                let note = db.write(op, req)?;
                self.network.wake();
                Ok(note)
            }
            _ => Err(format!("Unknown operation: {op}").into()),
        }
    }
}

#[cfg(feature = "mobile")]
uniffi::setup_scaffolding!();

#[cfg(feature = "mobile")]
#[derive(uniffi::Object)]
pub struct Mobile {
    core: std::result::Result<Core, String>,
}

#[cfg(feature = "mobile")]
#[derive(uniffi::Record)]
pub struct ClipboardBundle {
    pub html: String,
    pub fragment: Vec<u8>,
}

#[cfg(feature = "mobile")]
#[uniffi::export]
impl Mobile {
    pub fn copy_clipboard(&self, markdown: String) -> Option<ClipboardBundle> {
        let (fragment, refs) = self.core.as_ref().ok()?.clipboard_fragment(markdown).ok()?;
        Some(ClipboardBundle {
            html: fragment.html(refs),
            fragment: fragment.encode().ok()?,
        })
    }

    pub fn import_clipboard(
        &self,
        note: String,
        space: String,
        bytes: Vec<u8>,
        image: bool,
    ) -> Option<String> {
        use markdown::clipboard::{Fragment, picture_type};
        let fragment = if image {
            let mime = picture_type(&bytes)?;
            Fragment::image(bytes, mime.to_owned()).ok()?
        } else {
            Fragment::decode(&bytes).ok()?
        };
        self.core
            .as_ref()
            .ok()?
            .paste_fragment(&note, &space, fragment)
            .ok()
    }

    #[uniffi::constructor]
    pub fn new(path: String) -> Arc<Self> {
        Arc::new(Self {
            core: Core::open(path).map_err(|e| e.to_string()),
        })
    }

    pub fn request(&self, json: String) -> String {
        match &self.core {
            Ok(core) => match serde_json::from_str(&json) {
                Ok(value) => core.call(value),
                Err(e) => json!({"error":e.to_string()}),
            },
            Err(e) => json!({"error":e}),
        }
        .to_string()
    }
}
