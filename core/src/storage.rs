//! A private directory per device. Full Loro snapshots plus immutable update
//! segments are authoritative. The in-memory FTS index can always be discarded.
mod attachments;
pub(crate) mod chat;
mod clips;
mod editor;
mod groups;
mod journal;
mod pdf;
mod review;
mod series;
mod views;
mod workflow;
use super::{Result, field};
pub(crate) use attachments::AttachmentMode;
use iroh::SecretKey;
use loro::{Container, ExportMode, LoroDoc, LoroMap, LoroValue, ValueOrContainer, VersionVector};
use pulldown_cmark::{Event, Options, Parser};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
pub(crate) use views::links;

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
pub(crate) fn clipboard_id() -> crate::markdown::Id {
    id().parse().expect("fresh canonical ID")
}
fn id() -> String {
    encode_id(uuid::Uuid::now_v7().as_u128())
}
fn stable_id(input: &str) -> String {
    let hash = blake3::hash(input.as_bytes());
    encode_id(u128::from_be_bytes(
        hash.as_bytes()[..16].try_into().unwrap(),
    ))
}
fn encode_id(mut n: u128) -> String {
    let mut buf = [0; 26];
    for letter in buf.iter_mut().rev() {
        *letter = b"0123456789abcdefghjkmnpqrstvwxyz"[(n & 31) as usize];
        n >>= 5;
    }
    String::from_utf8(buf.to_vec()).unwrap()
}
pub(crate) fn valid_id(s: &str) -> bool {
    s.len() == 26
        && s.bytes()
            .all(|b| b"0123456789abcdefghjkmnpqrstvwxyz".contains(&b))
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .mode(0o600)
        .create(true)
        .write(true)
        .truncate(true)
        .open(&tmp)?;
    file.write_all(data)?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}

fn title(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default();
    let mut text = String::new();
    for part in Parser::new_ext(
        line,
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_WIKILINKS,
    ) {
        match part {
            Event::Text(t) | Event::Code(t) | Event::InlineHtml(t) | Event::Html(t) => {
                text.push_str(&t)
            }
            _ => {}
        }
    }
    text.trim().to_string()
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub(crate) struct Peer {
    pub addresses: Vec<SocketAddr>,
    #[serde(default)]
    pub synced: i64,
    #[serde(skip)]
    pub error: String,
    #[serde(default)]
    pub attachment_mode: Option<AttachmentMode>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub attachment_hashes: BTreeSet<String>,
    #[serde(default)]
    pub attachments_synced: i64,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SpaceConfig {
    pub name: String,
    pub peers: BTreeMap<String, Peer>,
    #[serde(default)]
    pub attachment_mode: AttachmentMode,
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Config {
    pub default: String,
    pub spaces: BTreeMap<String, SpaceConfig>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    device_names: BTreeMap<String, String>,
}

pub(crate) struct Store {
    pub root: PathBuf,
    pub key: SecretKey,
    pub config: Config,
    pub spaces: BTreeMap<String, Space>,
    pub generation: u64,
    checked: Option<(chrono::NaiveDate, u64)>,
    pub network: String,
    pub addresses: Vec<SocketAddr>,
    pub invites: BTreeMap<String, (String, i64)>,
    _lock: File,
}

pub(crate) struct Space {
    doc: LoroDoc,
    path: PathBuf,
    index: Connection,
    sequence: u64,
}

fn string(map: &LoroMap, key: &str) -> Option<String> {
    if let Some(ValueOrContainer::Value(LoroValue::String(v))) = map.get(key) {
        let mut text = v.to_string();
        if key == "body" {
            editor::append_words(map, &mut text);
        }
        Some(text)
    } else {
        None
    }
}
fn integer(map: &LoroMap, key: &str) -> i64 {
    if let Some(ValueOrContainer::Value(LoroValue::I64(v))) = map.get(key) {
        v
    } else {
        0
    }
}
fn map_for(doc: &LoroDoc, id: &str) -> Option<LoroMap> {
    if let Some(ValueOrContainer::Container(Container::Map(map))) = doc.get_map("notes").get(id) {
        Some(map)
    } else {
        None
    }
}
fn version(body: &str) -> String {
    blake3::hash(body.as_bytes()).to_hex().to_string()
}
fn read_note(map: &LoroMap, space: &str, id: &str) -> Value {
    let body = string(map, "body").unwrap_or_default();
    let mut note = json!({"id":id,"space":space,"body":body,"title":title(&body),
        "links":views::links(&body),
        "kind":string(map,"kind").unwrap_or_else(||"memo".into()),
        "status":string(map,"status").unwrap_or_else(||"active".into()),
        "version":version(&body),"created":integer(map,"created"),"modified":integer(map,"modified")});
    for key in [
        "inbox",
        "completed",
        "planning",
        "archived",
        "trashed",
        "skipped",
        "suspended",
    ] {
        note[key] = matches!(
            map.get(key),
            Some(ValueOrContainer::Value(LoroValue::Bool(true)))
        )
        .into();
    }
    for key in [
        "project",
        "scheduled-on",
        "due-on",
        "blocked-by",
        "waiting-for",
        "completed-on",
        "position",
        "series",
        "recurrence-on",
        "mode",
        "every",
        "unit",
        "start-on",
        "scheduled-offset",
        "due-offset",
        "comment",
        "journal",
        "entry-on",
        "questions",
        "answers",
        "prompts",
        "prompt",
        "review-on",
        "blob",
        "file-name",
        "file-mime",
        "file-size",
        "owner",
        "source-url",
        "published-on",
        "authors",
        "captured-at",
        "pdf-source",
        "pdf-blob",
        "pdf-page",
        "pdf-quote",
        "pdf-rectangles",
    ] {
        if let Some(ValueOrContainer::Value(value)) = map.get(key) {
            note[key] = value.into();
        }
    }
    if let Some(source) = note["pdf-source"]
        .as_str()
        .filter(|source| valid_id(source))
    {
        let source = json!(source);
        let links = note["links"].as_array_mut().unwrap();
        if !links.contains(&source) {
            links.push(source);
        }
    }
    note
}

impl Space {
    fn open(path: PathBuf) -> Result<Self> {
        fs::create_dir_all(&path)?;
        let blobs = path.join("blobs");
        if !blobs.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&blobs)?;
            File::open(&path)?.sync_all()?;
        }
        let doc = LoroDoc::new();
        doc.set_record_timestamp(true);
        doc.set_change_merge_interval(0);
        let snapshot = path.join("full.loro");
        if snapshot.try_exists()? {
            doc.import(&fs::read(snapshot)?)?;
        }
        let mut segments = Vec::new();
        for entry in fs::read_dir(&path)? {
            let file = entry?.path();
            if file.extension().is_some_and(|e| e == "delta") {
                segments.push(file);
            }
        }
        segments.sort();
        let mut sequence = 0;
        for file in segments {
            sequence = file
                .file_stem()
                .unwrap()
                .to_str()
                .ok_or("invalid segment")?
                .parse()?;
            doc.import(&fs::read(file)?)?;
        }
        let index = Connection::open_in_memory()?;
        index.execute_batch("CREATE VIRTUAL TABLE search USING fts5(id UNINDEXED, title, body, tokenize='unicode61 remove_diacritics 2')")?;
        let space = Self {
            doc,
            path,
            index,
            sequence,
        };
        space.rebuild()?;
        Ok(space)
    }

    fn rebuild(&self) -> Result<()> {
        let tx = self.index.unchecked_transaction()?;
        tx.execute("DELETE FROM search", [])?;
        for key in self.doc.get_map("notes").keys() {
            self.index_note(key.as_str())?;
        }
        tx.commit()?;
        Ok(())
    }
    fn index_note(&self, id: &str) -> Result<()> {
        if let Some(map) = map_for(&self.doc, id) {
            let mut text = journal::search_text(&map);
            if let Some(name) = string(&map, "file-name") {
                text.push('\n');
                text.push_str(&name);
            }
            if let Some(quote) = string(&map, "pdf-quote") {
                text.push('\n');
                text.push_str(&quote);
            }
            if let Some(url) = string(&map, "source-url") {
                text.push('\n');
                text.push_str(&url);
            }
            if let Some(ValueOrContainer::Value(authors)) = map.get("authors") {
                for author in Value::from(authors).as_array().into_iter().flatten() {
                    text.push('\n');
                    text.push_str(author.as_str().unwrap_or_default());
                }
            }
            self.index.execute(
                "INSERT INTO search(id,title,body) VALUES(?1,?2,?3)",
                params![id, title(&text), text],
            )?;
        }
        Ok(())
    }
    pub fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }
    pub fn delta(&self, peer: &[u8]) -> Result<Vec<u8>> {
        let vv = VersionVector::decode(peer)?;
        if vv.includes_vv(&self.doc.oplog_vv()) {
            return Ok(vec![]);
        }
        Ok(self.doc.export(ExportMode::updates(&vv))?)
    }
    fn compact(&mut self) -> Result<()> {
        // Save before removing segments. Replaying duplicates after a crash is safe.
        save(
            &self.path.join("full.loro"),
            &self.doc.export(ExportMode::Snapshot)?,
        )?;
        for entry in fs::read_dir(&self.path)? {
            let file = entry?.path();
            if file.extension().is_some_and(|e| e == "delta") {
                fs::remove_file(file)?;
            }
        }
        self.sequence = 0;
        Ok(())
    }
    fn persist(&mut self, bytes: &[u8]) -> Result<()> {
        let seq = self.sequence + 1;
        save(&self.path.join(format!("{seq:016}.delta")), bytes)?;
        self.sequence = seq;
        Ok(())
    }
    fn maybe_compact(&mut self) {
        if self.sequence >= 64
            && let Err(e) = self.compact()
        {
            eprintln!("Snapshot deferred: {e}");
        }
    }

    pub fn merge(&mut self, bytes: &[u8]) -> Result<bool> {
        if bytes.is_empty() {
            return Ok(false);
        }
        let trial = self.doc.fork();
        let result = trial.import(bytes)?;
        if result.pending.is_some() {
            return Err("Missing changes, retry sync".into());
        }
        if trial.oplog_vv() == self.doc.oplog_vv() {
            return Ok(false);
        }
        self.persist(bytes)?;
        self.doc.import(bytes)?;
        self.maybe_compact();
        self.rebuild()?;
        Ok(true)
    }

    // A related group is committed as one durable segment. If a mutation fails,
    // restore the last persisted state before any sync or another caller sees it.
    fn change(
        &mut self,
        reindex: &[String],
        apply: impl FnOnce(&LoroDoc) -> Result<()>,
    ) -> Result<()> {
        let before = self.doc.oplog_vv();
        let result = (|| -> Result<()> {
            apply(&self.doc)?;
            self.doc.commit();
            if self.doc.oplog_vv() != before {
                let bytes = self.doc.export(ExportMode::updates(&before))?;
                self.persist(&bytes)?;
                self.maybe_compact();
            }
            for key in reindex {
                self.index
                    .execute("DELETE FROM search WHERE id=?1", [key])?;
                self.index_note(key)?;
            }
            Ok(())
        })();
        if result.is_err() {
            *self = Self::open(self.path.clone())?;
        }
        result
    }

    fn write(&mut self, op: &str, id: &str, req: &Value) -> Result<()> {
        let map = map_for(&self.doc, id);
        if op == "process" {
            let map = map.ok_or("Note not found")?;
            if string(&map, "owner").is_some() {
                return Err("Promote this image before sending it to Inbox".into());
            }
            let inbox = req["inbox"].as_bool().ok_or("Expected inbox boolean")?;
            return self.change(&[], |_| Ok(map.insert("inbox", inbox)?));
        }
        let body = workflow::validate_body(req, op == "capture")?;
        if let Some(map) = map {
            let old = string(&map, "body").unwrap_or_default();
            if let Some(expected) = req.get("expected")
                && expected != &version(&old)
            {
                return Err("This note changed. Reload before saving.".into());
            }
            if body == old {
                return Ok(());
            }
        } else if op != "capture" {
            return Err("Note not found".into());
        }
        self.change(&[id.to_owned()], |doc| {
            let map = if op == "capture" {
                let map = workflow::create_note(doc, id, "memo", body)?;
                map.insert("inbox", true)?;
                return Ok(());
            } else {
                map_for(doc, id).ok_or("Note not found")?
            };
            editor::save_body(&map, body)?;
            map.insert("modified", now())?;
            Ok(())
        })
    }
    fn matching_ids(&self, query: &str) -> Result<Vec<String>> {
        self.search_hits(query, false)
            .map(|hits| hits.into_iter().map(|(id, _)| id).collect())
    }

    fn search_hits(&self, query: &str, links: bool) -> Result<Vec<(String, f64)>> {
        if query.trim().is_empty() {
            return Ok(self
                .doc
                .get_map("notes")
                .keys()
                .map(|k| (k.to_string(), 0.0))
                .collect());
        }
        // Treat user terms literally and support prefix search while typing.
        let expr = query
            .split_whitespace()
            .map(|s| format!("\"{}\"*", s.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ");
        // Match the title ten times as strongly as the body in the link picker.
        let sql = if links {
            "SELECT id, bm25(search, 0.0, 10.0, 1.0) FROM search WHERE search MATCH ?1"
        } else {
            "SELECT id, 0.0 FROM search WHERE search MATCH ?1"
        };
        let mut stmt = self.index.prepare(sql)?;
        Ok(stmt
            .query_map([expr], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

impl Store {
    fn open_space(root: &Path, space: &str) -> Result<Space> {
        if !valid_id(space) {
            return Err("Invalid space identifier".into());
        }
        Space::open(root.join(space))
    }
    pub fn open(root: &Path) -> Result<Self> {
        // Never chmod an existing directory supplied through COMMONPLACE_HOME.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        if root.metadata()?.permissions().mode() & 0o022 != 0 {
            return Err("Use a library directory writable only by its owner".into());
        }
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(root.join("library.lock"))?;
        lock.try_lock().map_err(|_| "Library already open")?;
        let key_file = root.join("device.key");
        let key = if key_file.try_exists()? {
            let data = fs::read(key_file)?;
            SecretKey::from_bytes(data.as_slice().try_into()?)
        } else {
            let mut data = [0; 32];
            getrandom::fill(&mut data).map_err(|e| e.to_string())?;
            save(&key_file, &data)?;
            SecretKey::from_bytes(&data)
        };
        let file = root.join("device.json");
        let config: Config = if file.try_exists()? {
            serde_json::from_slice(&fs::read(file)?)?
        } else {
            let default = id();
            let config = Config {
                default: default.clone(),
                device_names: BTreeMap::new(),
                spaces: BTreeMap::from([(
                    default,
                    SpaceConfig {
                        name: "Personal".into(),
                        peers: BTreeMap::new(),
                        attachment_mode: AttachmentMode::default(),
                    },
                )]),
            };
            save(&file, &serde_json::to_vec(&config)?)?;
            config
        };
        if !config.spaces.contains_key(&config.default) {
            return Err("Invalid default space".into());
        }
        let mut spaces = BTreeMap::new();
        for space in config.spaces.keys() {
            spaces.insert(space.clone(), Self::open_space(root, space)?);
        }
        let mut store = Self {
            root: root.to_owned(),
            key,
            config,
            spaces,
            network: "starting".into(),
            generation: 0,
            checked: None,
            addresses: Vec::new(),
            invites: BTreeMap::new(),
            _lock: lock,
        };
        store.clean_partial_attachments()?;
        store.resume_move()?;
        Ok(store)
    }
    pub fn configure(&mut self, config: Config) -> Result<()> {
        save(
            &self.root.join("device.json"),
            &serde_json::to_vec_pretty(&config)?,
        )?;
        self.config = config;
        self.generation += 1;
        Ok(())
    }
    fn checked_space_name(name: &str) -> Result<&str> {
        let name = name.trim();
        if name.is_empty() || name.len() > 120 {
            return Err("Enter a space name (up to 120 bytes)".into());
        }
        Ok(name)
    }

    pub fn create_space(&mut self, name: &str) -> Result<Value> {
        let name = Self::checked_space_name(name)?;
        let space = id();
        self.add_space(&space, name, None)?;
        Ok(json!({"id":space,"name":name}))
    }

    pub fn space_name(&self, id: &str) -> Option<String> {
        let fallback = &self.config.spaces.get(id)?.name;
        Some(
            self.spaces
                .get(id)
                .and_then(|space| string(&space.doc.get_map("metadata"), "name"))
                .unwrap_or_else(|| fallback.clone()),
        )
    }

    pub fn rename_space(&mut self, id: &str, name: &str) -> Result<Value> {
        let name = Self::checked_space_name(name)?;
        if self.space_name(id).ok_or("Unknown space")? != name {
            self.spaces
                .get_mut(id)
                .ok_or("Unknown space")?
                .change(&[], |doc| {
                    doc.get_map("metadata").insert("name", name)?;
                    Ok(())
                })?;
            self.generation += 1;
        }
        Ok(json!({"id":id,"name":name}))
    }

    pub fn rename_device(&mut self, device: &str, name: &str) -> Result<Value> {
        if !self
            .config
            .spaces
            .values()
            .any(|space| space.peers.contains_key(device))
        {
            return Err("Unknown paired device".into());
        }
        let name = name.trim();
        if name.len() > 120 {
            return Err("Enter a device name up to 120 bytes".into());
        }
        let name = (!name.is_empty()).then_some(name);
        if self.config.device_names.get(device).map(String::as_str) != name {
            let mut config = self.config.clone();
            if let Some(name) = name {
                config.device_names.insert(device.into(), name.into());
            } else {
                config.device_names.remove(device);
            }
            self.configure(config)?;
        }
        Ok(json!({"device":device,"name":name}))
    }

    pub fn add_space(&mut self, id: &str, name: &str, peer: Option<(String, Peer)>) -> Result<()> {
        let mut config = self.config.clone();
        let mut opened = None;
        if !config.spaces.contains_key(id) {
            opened = Some(Self::open_space(&self.root, id)?);
            // Replace the empty starter space on first pairing, never an edited space.
            let initial = &config.spaces[&config.default];
            if peer.is_some()
                && config.spaces.len() == 1
                && initial.name == "Personal"
                && initial.peers.is_empty()
                && self.spaces[&config.default].doc.get_map("notes").is_empty()
                && self.spaces[&config.default]
                    .doc
                    .get_map("metadata")
                    .get("name")
                    .is_none()
                && self.invites.is_empty()
            {
                config.spaces.clear();
                config.default = id.to_owned();
            }
            config.spaces.insert(
                id.into(),
                SpaceConfig {
                    name: name.into(),
                    peers: BTreeMap::new(),
                    attachment_mode: AttachmentMode::default(),
                },
            );
        }
        if let Some((key, peer)) = peer {
            config.spaces.get_mut(id).unwrap().peers.insert(key, peer);
        }
        self.configure(config)?;
        self.spaces
            .retain(|key, _| self.config.spaces.contains_key(key));
        if let Some(space) = opened {
            self.spaces.insert(id.into(), space);
        }
        Ok(())
    }
    pub fn set_default(&mut self, id: &str) -> Result<Value> {
        if !self.spaces.contains_key(id) {
            return Err("Unknown space".into());
        }
        let mut config = self.config.clone();
        config.default = id.into();
        self.configure(config)?;
        Ok(json!({"ok":true}))
    }
    pub fn unpair(&mut self, space: &str, device: &str) -> Result<Value> {
        let mut config = self.config.clone();
        let entry = config.spaces.get_mut(space).ok_or("Unknown space")?;
        entry.peers.remove(device).ok_or("Unknown peer")?;
        self.configure(config)?;
        Ok(json!({"ok":true}))
    }
    pub fn status(&self) -> Value {
        let spaces: Vec<_> = self
            .config
            .spaces
            .iter()
            .map(|(id, s)| {
                let (attachments, peers) = self.attachment_status(id, s);
                json!({"id":id,"name":self.space_name(id),"peers":peers,
                    "attachment-mode":s.attachment_mode,"attachments":attachments})
            })
            .collect();
        json!({"default":self.config.default,"device":self.key.public().to_string(),"spaces":spaces,"network":self.network,"generation":self.generation})
    }
    fn find(&self, id: &str) -> Result<(&str, LoroMap)> {
        // A peer can receive the destination before source cleanup.
        self.spaces
            .iter()
            .filter_map(|(key, s)| map_for(&s.doc, id).map(|m| (key.as_str(), m)))
            .max_by_key(|(_, m)| integer(m, "move-depth"))
            .ok_or_else(|| "Note not found".into())
    }
    pub fn note(&self, id: &str) -> Result<Value> {
        let (space, map) = self.find(id)?;
        let mut note = read_note(&map, space, id);
        self.add_file_availability(&mut note);
        Ok(note)
    }
    fn template(&self, req: &Value, kind: &str) -> Result<(String, String, Value)> {
        if let Some(v) = req.get("id") {
            let key = v.as_str().ok_or("Invalid ID")?;
            let old = self.note(key)?;
            if old["kind"] != kind {
                return Err(format!("Choose a {kind}").into());
            }
            if req.get("body").is_some_and(|b| b != &old["body"]) {
                return Err("Use edit for Markdown changes".into());
            }
            Ok((key.into(), field(&old, "space")?.into(), old))
        } else {
            Ok((id(), self.config.default.clone(), Value::Null))
        }
    }
    pub fn write(&mut self, op: &str, req: &Value) -> Result<Value> {
        self.resume_move()?;
        // Validate the calendar override before committing any changes that
        // could trigger generation, even when the update itself is undated.
        if req.get("today").is_some() {
            workflow::today(req)?;
        }
        let id = match op {
            "capture" => {
                if req.get("expected").is_some() {
                    return Err("Capture cannot have an expected revision".into());
                }
                let key = id();
                self.spaces
                    .get_mut(&self.config.default)
                    .ok_or("Unknown space")?
                    .write(op, &key, req)?;
                key
            }
            "edit" | "process" => {
                let key = field(req, "id")?;
                let space = self.find(key)?.0.to_owned();
                self.spaces.get_mut(&space).unwrap().write(op, key, req)?;
                key.to_owned()
            }
            "series" => self.series(req)?,
            "journal" => self.journal(req)?,
            "entry" => self.entry(req)?,
            "pdf_highlight" => self.add_pdf_highlight(req)?,
            "promote_image" => self.promote_image(field(req, "id")?)?,
            "rate" | "suspend" => self.rate(op, req)?,
            "skip" => {
                let mut change = req.clone();
                change["completed"] = true.into();
                self.mutate("skip", &change)?
            }
            "move" => self.move_group(field(req, "id")?, field(req, "space")?)?,
            "copy" => self.copy_group(field(req, "id")?)?,
            "reorder" => self.reorder(field(req, "id")?, field(req, "direction")?)?,
            "create" | "convert" | "update" | "triage" => self.mutate(op, req)?,
            _ => return Err("Unknown write operation".into()),
        };
        self.generation += 1;
        if matches!(op, "series" | "update" | "skip" | "copy")
            || (op == "triage" && req["completed"] == true)
        {
            self.catch_up(req)?;
        }
        self.note(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_rename_replicates_without_changing_identity() -> Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        let mut first = Store::open(first.path())?;
        let mut second = Store::open(second.path())?;
        let id = first.config.default.clone();
        let note = first.write(
            "capture",
            &json!({"body":"Keep this note in the same space"}),
        )?;
        second.add_space(&id, "Personal", None)?;

        first.rename_space(&id, "  Home  ")?;
        assert!(first.rename_space(&id, "  ").is_err());
        assert_eq!(first.config.default, id);
        assert_eq!(first.note(note["id"].as_str().unwrap())?, note);
        assert_eq!(second.space_name(&id).as_deref(), Some("Personal"));

        let delta = first.spaces[&id].delta(&second.spaces[&id].version())?;
        assert!(second.spaces.get_mut(&id).unwrap().merge(&delta)?);
        assert_eq!(second.space_name(&id).as_deref(), Some("Home"));
        assert_eq!(second.note(note["id"].as_str().unwrap())?, note);
        let root = second.root.clone();
        drop(second);
        assert_eq!(Store::open(&root)?.space_name(&id).as_deref(), Some("Home"));
        Ok(())
    }

    #[test]
    fn device_names_are_local_and_apply_to_every_pairing() -> Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        let mut store = Store::open(first.path())?;
        let mut other = Store::open(second.path())?;
        let device = other.key.public().to_string();
        let space = store.config.default.clone();
        let work = store.create_space("Work")?;
        let work = work["id"].as_str().unwrap();
        for (space, name) in [(&*space, "Personal"), (work, "Work")] {
            store.add_space(space, name, Some((device.clone(), Peer::default())))?;
        }
        other.add_space(
            &space,
            "Personal",
            Some((store.key.public().to_string(), Peer::default())),
        )?;
        assert!(store.rename_device("unpaired", "Tablet").is_err());
        store.rename_device(&device, "  Tablet  ")?;
        let root = store.root.clone();
        drop(store);
        let mut store = Store::open(&root)?;
        for space in store.status()["spaces"].as_array().unwrap() {
            assert_eq!(space["peers"][0]["device"], device);
            assert_eq!(space["peers"][0]["name"], "Tablet");
        }
        assert!(other.config.device_names.is_empty());
        store.rename_device(&device, "")?;
        assert!(store.status()["spaces"][0]["peers"][0]["name"].is_null());
        Ok(())
    }

    #[test]
    fn existing_directory_keeps_its_permissions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o770))?;
        assert!(Store::open(tmp.path()).is_err());
        assert_eq!(tmp.path().metadata()?.permissions().mode() & 0o777, 0o770);
        assert!(!tmp.path().join("device.key").exists());
        Ok(())
    }

    #[test]
    fn capture_search_edit_and_rebuild() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut store = Store::open(tmp.path())?;
        assert!(Store::open(tmp.path()).is_err());
        let personal = store.config.default.clone();
        let space = store.create_space("Work")?;
        store.set_default(space["id"].as_str().unwrap())?;
        let note = store.write(
            "capture",
            &json!({"body":"# A **useful** [link](https://example.com)\nCafé ZEBRA"}),
        )?;
        assert_eq!(note["title"], "A useful link");
        assert_eq!(note["space"], space["id"]);
        assert_eq!(note["inbox"], true);
        let id = note["id"].as_str().unwrap();
        assert_eq!(store.list(&json!({"query":"caf zeb"}))?["notes"][0], note);
        assert_eq!(store.list(&json!({"space":personal}))?["notes"], json!([]));
        let processed = store.write("process", &json!({"id":id,"inbox":false}))?;
        assert_eq!(processed["modified"], note["modified"]);
        assert_eq!(store.list(&json!({"inbox":true}))?["notes"], json!([]));
        let edit = json!({"id":id,"body":"updated 📝","expected":note["version"]});
        let latest = store.write("edit", &edit)?;
        assert_eq!(latest["inbox"], false);
        assert!(store.write("edit", &edit).is_err());
        drop(store);
        let restored = Store::open(tmp.path())?;
        assert_eq!(restored.status()["default"], space["id"]);
        assert_eq!(
            restored.list(&json!({"query":"updated"}))?["notes"][0],
            latest
        );
        assert_eq!(
            restored.list(&json!({"query":"zebra"}))?["notes"],
            json!([])
        );
        Ok(())
    }

    #[test]
    fn revisions_survive_compaction_and_transfer() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut a = Space::open(tmp.path().join("a"))?;
        let mut b = Space::open(tmp.path().join("b"))?;
        let id = id();
        a.write("capture", &id, &json!({"body":"original"}))?;
        let initial = a.doc.state_frontiers();
        for i in 0..67 {
            a.write("edit", &id, &json!({"body":format!("draft {i}")}))?;
        }
        a.write("process", &id, &json!({"inbox":false}))?;
        assert!(a.path.join("full.loro").exists());
        drop(a);
        let a = Space::open(tmp.path().join("a"))?;
        let delta = a.delta(&b.version())?;
        assert!(b.merge(&delta)?);
        assert!(!b.merge(&delta)?);
        b.compact()?;
        drop(b);
        let b = Space::open(tmp.path().join("b"))?;
        let old = b.doc.fork_at(&initial)?;
        let old = read_note(&map_for(&old, &id).unwrap(), "b", &id);
        assert_eq!(old["body"], "original");
        assert_eq!(old["inbox"], true);
        let new = read_note(&map_for(&b.doc, &id).unwrap(), "b", &id);
        assert_eq!(new["body"], "draft 66");
        assert_eq!(new["inbox"], false);
        Ok(())
    }

    #[test]
    fn independent_offline_changes_merge() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut a = Space::open(tmp.path().join("a"))?;
        let mut b = Space::open(tmp.path().join("b"))?;
        let id = id();
        a.write("capture", &id, &json!({"body":"original"}))?;
        b.merge(&a.delta(&b.version())?)?;
        a.write("edit", &id, &json!({"body":"written offline"}))?;
        b.write("process", &id, &json!({"inbox":false}))?;
        a.merge(&b.delta(&a.version())?)?;
        b.merge(&a.delta(&b.version())?)?;
        assert_eq!(a.doc.get_deep_value(), b.doc.get_deep_value());
        let new = read_note(&map_for(&b.doc, &id).unwrap(), "b", &id);
        assert_eq!(new["body"], "written offline");
        assert_eq!(new["inbox"], false);
        Ok(())
    }
}
