//! Offline memo commands shared by GTK, the CLI and the Android bridge.
pub mod markdown;
mod net;
mod storage;

use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use storage::{Store, now};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Shared = Arc<Mutex<Store>>;

pub struct Core {
    db: Shared,
    network: net::Network,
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
        Ok(Self { db, network })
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
        if op == "markdown" {
            let source = field(req, "body")?;
            if source.len() > 4 * 1024 * 1024 {
                return Err("Markdown exceeds 4 MiB".into());
            }
            let titles = {
                let db = self.db.lock().map_err(|_| "Library unavailable")?;
                storage::links(source)
                    .into_iter()
                    .filter_map(|id| {
                        let note = db.note(&id).ok()?;
                        note["title"].as_str().map(|title| (id, title.to_owned()))
                    })
                    .collect()
            };
            return markdown::preview(source, titles);
        }
        let mut db = self.db.lock().map_err(|_| "Library unavailable")?;
        if matches!(op, "list" | "queue" | "status") && db.catch_up(req)? {
            self.network.wake();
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
            "list" => db.list(req),
            "get" => db.note(field(req, "id")?),
            "capture" | "edit" | "process" | "create" | "convert" | "update" | "move" | "copy"
            | "reorder" | "series" | "skip" | "journal" | "entry" | "rate" | "suspend"
            | "triage" => {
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
#[uniffi::export]
impl Mobile {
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
