//! Immutable, content-addressed files live beside each space's note document.
//! Write bytes durably before publishing their note or a move destination.
use super::*;
use std::io::Read;
use std::os::unix::fs::FileExt;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum AttachmentMode {
    Full,
    OnDemand,
}

impl Default for AttachmentMode {
    fn default() -> Self {
        if cfg!(target_os = "android") {
            Self::OnDemand
        } else {
            Self::Full
        }
    }
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn reference(map: &LoroMap) -> Result<Option<(String, u64)>> {
    if string(map, "kind").as_deref() != Some("file") {
        return Ok(None);
    }
    let hash = string(map, "blob")
        .filter(|h| valid_hash(h))
        .ok_or("Invalid attachment hash")?;
    let size = match map.get("file-size") {
        Some(ValueOrContainer::Value(LoroValue::I64(size))) if size >= 0 => size as u64,
        _ => return Err("Invalid attachment size".into()),
    };
    Ok(Some((hash, size)))
}

pub(super) fn available(path: &Path, size: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size)
}

pub(super) fn safe_name(name: &str) -> String {
    let mut result = String::new();
    for character in name.chars() {
        let character = if character.is_control() || matches!(character, '/' | '\\') {
            '_'
        } else {
            character
        };
        if result.len() + character.len_utf8() > 255 {
            break;
        }
        result.push(character);
    }
    if matches!(result.as_str(), "" | "." | "..") {
        "attachment".into()
    } else {
        result
    }
}

fn infer_mime(name: &str) -> &'static str {
    match Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

fn mime_type(name: &str, mime: Option<&str>) -> String {
    mime.filter(|value| {
        value.len() <= 256
            && value.contains('/')
            && *value != "application/octet-stream"
            && !value.contains('*')
            && !value.chars().any(char::is_control)
    })
    .unwrap_or_else(|| infer_mime(name))
    .to_owned()
}

// Callers supply a unique temporary path in the final directory. Keep memory
// use independent of the file size, and never publish an unfinished copy.
fn copy_hashed(source: &Path, temp: &Path) -> Result<(String, u64)> {
    if !fs::metadata(source)?.is_file() {
        return Err("Choose a regular file".into());
    }
    let mut input = File::open(source)?;
    if !input.metadata()?.is_file() {
        return Err("Choose a regular file".into());
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(temp)?;
    let mut hash = blake3::Hasher::new();
    let mut size = 0u64;
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
        size = size
            .checked_add(n as u64)
            .ok_or("Attachment is too large")?;
    }
    output.sync_all()?;
    Ok((hash.finalize().to_hex().to_string(), size))
}

pub(super) fn publish(temp: &Path, destination: &Path) -> Result<()> {
    fs::rename(temp, destination)?;
    File::open(destination.parent().ok_or("Missing attachment directory")?)?.sync_all()?;
    Ok(())
}

pub(super) fn check_pdf(header: &[u8], tail: &[u8]) -> Result<()> {
    if !header.starts_with(b"%PDF-") || !tail.windows(5).any(|w| w == b"%%EOF") {
        return Err("Expected a complete PDF document".into());
    }
    Ok(())
}

pub(crate) struct ImportPlan {
    capture: Option<String>,
    article: Option<String>,
    space: String,
    directory: PathBuf,
    source: PathBuf,
    name: String,
    mime: String,
    body: String,
}

pub(crate) struct ImportedFile {
    plan: ImportPlan,
    hash: String,
    size: u64,
}

impl ImportPlan {
    pub fn transfer(self) -> Result<ImportedFile> {
        let temp = self.directory.join(format!(".import-{}.tmp", id()));
        let result = (|| {
            let (hash, size) = copy_hashed(&self.source, &temp)?;
            if size > i64::MAX as u64 {
                return Err("Attachment is too large".into());
            }
            if self.capture.is_some() {
                // Check the private copy, even if the original changed during import.
                let file = File::open(&temp)?;
                let mut header = [0; 5];
                let mut tail = [0; 1024];
                let n = size.min(1024) as usize;
                if n < 5 {
                    return Err("Expected a PDF document".into());
                }
                file.read_exact_at(&mut header, 0)?;
                file.read_exact_at(&mut tail[..n], size - n as u64)?;
                check_pdf(&header, &tail[..n])?;
            }
            publish(&temp, &self.directory.join(&hash))?;
            Ok(ImportedFile {
                plan: self,
                hash,
                size,
            })
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

pub(crate) struct OpenFile {
    source: PathBuf,
    directory: PathBuf,
    name: String,
    mime: String,
    hash: String,
    size: u64,
}

impl OpenFile {
    pub fn materialize(self) -> Result<Value> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.directory)?;
        let destination = self.directory.join(&self.name);
        // The directory is named for the immutable hash. Reuse a read-only
        // copy when the same attachment is opened again.
        if available(&destination, self.size)
            && destination.metadata()?.permissions().mode() & 0o222 == 0
        {
            return Ok(
                json!({"path":destination.canonicalize()?,"file-name":self.name,"file-mime":self.mime,"file-size":self.size}),
            );
        }
        let temp = self.directory.join(format!(".open-{}.tmp", id()));
        let result = (|| {
            let (hash, size) = copy_hashed(&self.source, &temp)?;
            if hash != self.hash || size != self.size {
                return Err("Stored attachment failed its integrity check".into());
            }
            // External viewers get a copy, never a path into the immutable store.
            fs::set_permissions(&temp, fs::Permissions::from_mode(0o400))?;
            publish(&temp, &destination)?;
            Ok(
                json!({"path":destination.canonicalize()?,"file-name":self.name,"file-mime":self.mime,"file-size":self.size}),
            )
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

impl Store {
    pub(super) fn clean_partial_attachments(&self) -> Result<()> {
        for space in self.spaces.values() {
            for entry in fs::read_dir(space.path.join("blobs"))? {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.ends_with(".tmp")
                    && [".import-", ".download-", ".move-"]
                        .iter()
                        .any(|prefix| name.starts_with(prefix))
                {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }

    pub fn attachment_mode(&self, space: &str) -> Result<AttachmentMode> {
        Ok(self
            .config
            .spaces
            .get(space)
            .ok_or("Unknown space")?
            .attachment_mode)
    }

    pub fn set_attachment_mode(&mut self, space: &str, mode: &str) -> Result<Value> {
        let mode = match mode {
            "full" => AttachmentMode::Full,
            "on-demand" => AttachmentMode::OnDemand,
            _ => return Err("Choose full or on-demand attachment replication".into()),
        };
        if self.attachment_mode(space)? != mode {
            let mut config = self.config.clone();
            config.spaces.get_mut(space).unwrap().attachment_mode = mode;
            self.configure(config)?;
        }
        Ok(json!({"ok":true}))
    }

    pub fn attachment_refs(&self, space: &str) -> Result<BTreeMap<String, u64>> {
        let s = self.spaces.get(space).ok_or("Unknown space")?;
        let mut refs = BTreeMap::new();
        for key in s.doc.get_map("notes").keys() {
            let Some(map) = map_for(&s.doc, key.as_str()) else {
                continue;
            };
            if let Some((hash, size)) = reference(&map)?
                && refs
                    .insert(hash, size)
                    .is_some_and(|previous| previous != size)
            {
                return Err("Conflicting attachment sizes".into());
            }
        }
        Ok(refs)
    }

    pub fn attachment_path(&self, space: &str, hash: &str) -> Result<PathBuf> {
        if !valid_hash(hash) {
            return Err("Invalid attachment hash".into());
        }
        Ok(self
            .spaces
            .get(space)
            .ok_or("Unknown space")?
            .path
            .join("blobs")
            .join(hash))
    }

    pub fn attachment_inventory(&self, space: &str) -> Result<BTreeSet<String>> {
        self.inventory_for(space, &self.attachment_refs(space)?)
    }

    fn inventory_for(&self, space: &str, refs: &BTreeMap<String, u64>) -> Result<BTreeSet<String>> {
        let mut inventory = BTreeSet::new();
        for (hash, size) in refs {
            if available(&self.attachment_path(space, hash)?, *size) {
                inventory.insert(hash.clone());
            }
        }
        Ok(inventory)
    }

    pub fn commit_attachment(
        &mut self,
        space: &str,
        hash: &str,
        size: u64,
        temp: &Path,
    ) -> Result<()> {
        if self.attachment_refs(space)?.get(hash) != Some(&size) || !available(temp, size) {
            return Err("Attachment changed while downloading".into());
        }
        let destination = self.attachment_path(space, hash)?;
        let already_available = available(&destination, size);
        publish(temp, &destination)?;
        if !already_available {
            self.generation += 1;
        }
        Ok(())
    }

    pub fn record_attachments(
        &mut self,
        space: &str,
        peer: &str,
        mode: AttachmentMode,
        hashes: BTreeSet<String>,
    ) -> Result<()> {
        let mut config = self.config.clone();
        let entry = config
            .spaces
            .get_mut(space)
            .and_then(|s| s.peers.get_mut(peer))
            .ok_or("No longer paired")?;
        let save = entry.attachment_mode != Some(mode)
            || entry.attachment_hashes != hashes
            || now() / 60_000 != entry.attachments_synced / 60_000;
        entry.attachment_mode = Some(mode);
        entry.attachment_hashes = hashes;
        entry.attachments_synced = now();
        if save {
            self.configure(config)?;
        } else {
            self.config = config;
        }
        Ok(())
    }

    pub(super) fn attachment_status(
        &self,
        space: &str,
        config: &SpaceConfig,
    ) -> (Value, Vec<Value>) {
        let refs = self.attachment_refs(space);
        let error = refs.as_ref().err().map(ToString::to_string);
        let refs = refs.unwrap_or_default();
        let inventory = self.inventory_for(space, &refs).unwrap_or_default();
        let unconfirmed = inventory
            .iter()
            .filter(|hash| {
                !config.peers.values().any(|peer| {
                    peer.attachment_mode == Some(AttachmentMode::Full)
                        && peer.attachment_hashes.contains(*hash)
                })
            })
            .count();
        let peers = config.peers.iter().map(|(device, peer)| json!({
            "device":device,"name":self.config.device_names.get(device),"synced":peer.synced,"error":peer.error,
            "attachment-mode":peer.attachment_mode,"attachments-synced":peer.attachments_synced,
            "attachments-complete":error.is_none() && peer.attachments_synced > 0 && refs.keys().all(|hash| peer.attachment_hashes.contains(hash)),
        })).collect();
        (
            json!({"total":refs.len(),"available":inventory.len(),"unconfirmed":unconfirmed,"error":error}),
            peers,
        )
    }

    pub fn plan_import(&self, req: &Value) -> Result<ImportPlan> {
        if req["op"] == "import_local_pdf" {
            // The only input from Firefox is the active tab's file URL and a
            // retry UUID. Never copy a browser-supplied path into the note.
            let url = url::Url::parse(field(req, "url")?)?;
            if url.scheme() != "file" || url.host().is_some() {
                return Err("Open a local PDF in Firefox".into());
            }
            let path = url
                .to_file_path()
                .map_err(|_| "Invalid local PDF address")?;
            if path.file_name().and_then(|name| name.to_str()).is_none() {
                return Err("Choose a PDF with a UTF-8 filename".into());
            }
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                || path.as_os_str().as_encoded_bytes().contains(&0)
            {
                return Err("Choose a local .pdf file".into());
            }
            let capture = uuid::Uuid::parse_str(field(req, "capture-id")?)?;
            let mut plan = self.file_plan(path, &json!({"mime":"application/pdf"}))?;
            plan.capture = Some(stable_id(&format!("firefox/local-pdf/{capture}")));
            return Ok(plan);
        }
        self.file_plan(PathBuf::from(field(req, "path")?), req)
    }

    fn file_plan(&self, source: PathBuf, req: &Value) -> Result<ImportPlan> {
        if !source.is_absolute() {
            return Err("Use an absolute file path".into());
        }
        let name = safe_name(match req.get("name") {
            Some(_) => field(req, "name")?,
            None => source
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("attachment"),
        });
        let mime = mime_type(&name, req["mime"].as_str());
        let body = if req.get("body").is_some() {
            workflow::validate_body(req, true)?.to_owned()
        } else {
            name.clone()
        };
        let article = req
            .get("article")
            .map(|_| field(req, "article"))
            .transpose()?;
        let space = if let Some(parent) = article {
            if !mime.starts_with("image/") {
                return Err("Choose an image to embed in this article".into());
            }
            let note = self.note(parent)?;
            if note["kind"] != "article" || note["trashed"] == true {
                return Err("Choose an article outside Trash".into());
            }
            field(&note, "space")?.to_owned()
        } else {
            self.config.default.clone()
        };
        let directory = self
            .spaces
            .get(&space)
            .ok_or("Unknown space")?
            .path
            .join("blobs");
        Ok(ImportPlan {
            capture: None,
            article: article.map(str::to_owned),
            space,
            directory,
            source,
            name,
            mime,
            body,
        })
    }

    pub fn import_file(&mut self, imported: ImportedFile) -> Result<Value> {
        let ImportedFile { plan, hash, size } = imported;
        if !available(&self.attachment_path(&plan.space, &hash)?, size) {
            return Err("Imported attachment unavailable".into());
        }
        if let Some(key) = &plan.capture
            && let Ok(existing) = self.note(key)
        {
            if existing["blob"] == hash && existing["trashed"] != true {
                return Ok(existing);
            }
            return Err("This capture ID is already in use or in Trash".into());
        }
        let key = plan.capture.unwrap_or_else(id);
        let mut keys = vec![key.clone()];
        let mut article_body = None;
        if let Some(owner) = &plan.article {
            let article = self.note(owner)?;
            if article["space"] != plan.space
                || article["trashed"] == true
                || article["kind"] != "article"
            {
                return Err("The article moved or was trashed during import".into());
            }
            // Insert after the title using the latest body, preserving any edits
            // made while the file was copying. Publish both updates together.
            let body = field(&article, "body")?;
            let (title, rest) = body.split_once('\n').unwrap_or((body, ""));
            let updated = format!("{title}\n\n![[{key}]]\n{rest}");
            workflow::validate_body(&json!({"body":updated}), false)?;
            article_body = Some((owner, updated));
            keys.push(owner.clone());
        }
        self.spaces
            .get_mut(&plan.space)
            .ok_or("Unknown space")?
            .change(&keys, |doc| {
                let note = workflow::create_note(doc, &key, "file", &plan.body)?;
                if let Some((parent, body)) = article_body {
                    let article = map_for(doc, parent).ok_or("Missing article")?;
                    article.insert("body", body.as_str())?;
                    article.insert("modified", now())?;
                    note.insert("owner", parent.as_str())?;
                }
                note.insert("blob", hash.as_str())?;
                note.insert("file-name", plan.name.as_str())?;
                note.insert("file-mime", plan.mime.as_str())?;
                note.insert("file-size", size as i64)?;
                Ok(())
            })?;
        self.generation += 1;
        self.note(&key)
    }

    pub(super) fn add_file_availability(&self, note: &mut Value) {
        if note["kind"] == "file" {
            let local = note["space"]
                .as_str()
                .zip(note["blob"].as_str())
                .zip(note["file-size"].as_u64())
                .is_some_and(|((space, hash), size)| {
                    self.attachment_path(space, hash)
                        .is_ok_and(|path| available(&path, size))
                });
            note["file-available"] = local.into();
        }
    }

    pub fn missing_file(&self, key: &str) -> Result<Option<(String, String)>> {
        let (space, map) = self.find(key)?;
        let (hash, size) = reference(&map)?.ok_or("Choose a file note")?;
        Ok((!available(&self.attachment_path(space, &hash)?, size))
            .then(|| (space.to_owned(), hash)))
    }

    pub fn plan_open_file(&self, key: &str) -> Result<OpenFile> {
        if !valid_id(key) {
            return Err("Invalid note ID".into());
        }
        let (space, map) = self.find(key)?;
        let (hash, size) = reference(&map)?.ok_or("Choose a file note")?;
        let source = self.attachment_path(space, &hash)?;
        if !available(&source, size) {
            return Err("Attachment is unavailable on this device".into());
        }
        let name = safe_name(string(&map, "file-name").as_deref().unwrap_or("attachment"));
        let mime = mime_type(&name, string(&map, "file-mime").as_deref());
        let directory = self.root.join("opened").join(&hash);
        Ok(OpenFile {
            source,
            directory,
            name,
            mime,
            hash,
            size,
        })
    }

    pub fn missing_move_attachments(
        &self,
        key: &str,
        destination: &str,
    ) -> Result<Vec<(String, String)>> {
        let (source, keys) = self.group(key)?;
        if !self.spaces.contains_key(destination) {
            return Err("Unknown destination space".into());
        }
        if source == destination {
            return Ok(vec![]);
        }
        let mut missing = BTreeSet::new();
        for key in keys {
            let map = map_for(&self.spaces[&source].doc, &key).ok_or("Move source unavailable")?;
            if let Some((hash, size)) = reference(&map)?
                && !available(&self.attachment_path(&source, &hash)?, size)
                && !available(&self.attachment_path(destination, &hash)?, size)
            {
                missing.insert((source.clone(), hash));
            }
        }
        Ok(missing.into_iter().collect())
    }

    pub(super) fn copy_move_attachment(
        &self,
        source: &str,
        destination: &str,
        map: &LoroMap,
    ) -> Result<()> {
        let Some((hash, size)) = reference(map)? else {
            return Ok(());
        };
        let target = self.attachment_path(destination, &hash)?;
        if available(&target, size) {
            return Ok(());
        }
        let from = self.attachment_path(source, &hash)?;
        if !available(&from, size) {
            return Err("Download the attachment before moving it to another space".into());
        }
        let temp = target.with_file_name(format!(".move-{}.tmp", id()));
        let result = (|| {
            if copy_hashed(&from, &temp)? != (hash, size) {
                return Err("Stored attachment failed its integrity check".into());
            }
            publish(&temp, &target)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(db: &mut Store, source: &Path, name: &str) -> Result<Value> {
        let plan = db.plan_import(&json!({"path":source,"name":name}))?;
        db.import_file(plan.transfer()?)
    }

    #[test]
    fn firefox_imports_local_pdf_once_without_syncing_its_path() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(&tmp.path().join("library"))?;
        let source = tmp.path().join("Local #1 – 25%.PDF");
        let pdf = b"%PDF-1.4\nexample\n%%EOF\n";
        fs::write(&source, pdf)?;
        let mut url = url::Url::from_file_path(&source).unwrap();
        url.set_fragment(Some("page=2"));
        let req = json!({"op":"import_local_pdf", "url":url.as_str(),
            "capture-id":"97aa13a6-a4b9-48f5-9b94-371b8d1f3e0f",
            "path":"/ignored","name":"ignored","mime":"text/plain","article":"ignored","body":"ignored"});
        let note = db.import_file(db.plan_import(&req)?.transfer()?)?;
        assert_eq!(note["file-name"], "Local #1 – 25%.PDF");
        assert_eq!(note["file-mime"], "application/pdf");
        assert_eq!(note["body"], note["file-name"]);
        assert_eq!(note["space"], db.config.default);
        assert_eq!(note["inbox"], false);
        assert!(note["source-url"].is_null());
        assert!(!note.to_string().contains(tmp.path().to_str().unwrap()));
        let key = field(&note, "id")?;
        db.write("edit", &json!({"id":key, "body":"My annotations"}))?;
        let retry = db.import_file(db.plan_import(&req)?.transfer()?)?;
        assert_eq!(retry["body"], "My annotations");
        assert_eq!(retry["id"], key);
        assert_eq!(db.list(&json!({}))?["notes"].as_array().unwrap().len(), 1);
        fs::write(&source, b"%PDF-1.7\nchanged\n%%EOF\n")?;
        assert!(db.import_file(db.plan_import(&req)?.transfer()?).is_err());
        fs::remove_file(source)?;
        assert_eq!(
            fs::read(db.attachment_path(field(&note, "space")?, field(&note, "blob")?)?)?,
            pdf
        );
        Ok(())
    }

    #[test]
    fn firefox_rejects_nonlocal_or_incomplete_documents() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Store::open(&tmp.path().join("library"))?;
        let mut req =
            json!({"op":"import_local_pdf","capture-id":"4b0177eb-04fb-4783-a038-9d51ce007347"});
        for url in [
            "file:///tmp/a.txt",
            "file://elsewhere/shared/draft.pdf",
            "https://example.org/doc.pdf",
            "file:///tmp/%00.pdf",
            "file:///tmp/%FF.pdf",
        ] {
            req["url"] = url.into();
            assert!(db.plan_import(&req).is_err(), "{url}");
        }
        let file = tmp.path().join("test.pdf");
        req["url"] = url::Url::from_file_path(&file).unwrap().to_string().into();
        assert!(db.plan_import(&req)?.transfer().is_err());
        for bytes in [b"sign in".as_slice(), b"%PDF-1.4\n", b""] {
            fs::write(&file, bytes)?;
            assert!(db.plan_import(&req)?.transfer().is_err());
        }
        assert_eq!(db.list(&json!({}))?["notes"], json!([]));
        Ok(())
    }

    #[test]
    fn file_notes_keep_their_bytes_through_copy_move_and_reopen() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("library");
        let source = tmp.path().join("input");
        fs::write(&source, b"sample file contents")?;
        let mut db = Store::open(&root)?;
        let note = import(&mut db, &source, "Sample.pdf")?;
        let id = field(&note, "id")?;
        let hash = field(&note, "blob")?;
        let space = field(&note, "space")?;
        assert_eq!(note["kind"], "file");
        assert_eq!(note["body"], "Sample.pdf");
        assert_eq!(note["file-name"], "Sample.pdf");
        assert_eq!(note["file-mime"], "application/pdf");
        assert_eq!(note["file-size"], 20);
        assert_eq!(note["file-available"], true);
        assert_eq!(note["inbox"], false);
        assert_eq!(db.list(&json!({"view":"inbox"}))?["notes"], json!([]));

        db.write("edit", &json!({"id":id,"body":"Renamed reading note"}))?;
        assert_eq!(
            db.list(&json!({"query":"Sample","kind":"file"}))?["notes"][0]["id"],
            id
        );
        let copied = db.write("copy", &json!({"id":id}))?;
        assert_ne!(copied["id"], id);
        assert_eq!(copied["blob"], hash);
        assert_eq!(db.attachment_inventory(space)?.len(), 1);

        let destination = db.create_space("Work")?;
        let destination = field(&destination, "id")?;
        let moved = db.write("move", &json!({"id":id,"space":destination}))?;
        assert_eq!(moved["id"], id);
        assert_eq!(moved["blob"], hash);
        assert_eq!(moved["space"], destination);
        assert!(db.attachment_path(space, hash)?.is_file());
        assert!(db.attachment_path(destination, hash)?.is_file());
        db.write("update", &json!({"id":id,"trashed":true}))?;
        assert_eq!(
            db.list(&json!({"view":"trash","kind":"file"}))?["notes"][0]["id"],
            id
        );
        db.write("update", &json!({"id":id,"trashed":false}))?;
        drop(db);

        let db = Store::open(&root)?;
        let restored = db.note(id)?;
        assert_eq!(restored["file-available"], true);
        assert_eq!(restored["body"], "Renamed reading note");
        let opened = db.plan_open_file(id)?.materialize()?;
        let path = Path::new(field(&opened, "path")?);
        assert_eq!(path.file_name().unwrap(), "Sample.pdf");
        assert_eq!(fs::read(path)?, b"sample file contents");
        assert_ne!(path, db.attachment_path(destination, hash)?);
        assert_eq!(path.metadata()?.permissions().mode() & 0o222, 0);
        assert_eq!(
            db.list(&json!({"query":"Sample","kind":"file"}))?["notes"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        Ok(())
    }

    #[test]
    fn attachment_metadata_and_replication_are_independent() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let source = tmp.path().join("source");
        fs::write(&source, b"offline file")?;
        let mut a = Store::open(&tmp.path().join("a"))?;
        let mut b = Store::open(&tmp.path().join("b"))?;
        let note = import(&mut a, &source, "file.txt")?;
        let space = field(&note, "space")?;
        let id = field(&note, "id")?;
        let hash = field(&note, "blob")?;
        let size = note["file-size"].as_u64().unwrap();
        let device_b = b.key.public().to_string();
        a.add_space(space, "Personal", Some((device_b.clone(), Peer::default())))?;
        b.add_space(
            space,
            "Personal",
            Some((a.key.public().to_string(), Peer::default())),
        )?;
        b.set_attachment_mode(space, "on-demand")?;
        let delta = a.spaces[space].delta(&b.spaces[space].version())?;
        b.spaces.get_mut(space).unwrap().merge(&delta)?;

        assert_eq!(b.note(id)?["file-available"], false);
        assert_eq!(b.missing_file(id)?, Some((space.into(), hash.into())));
        b.write("edit", &json!({"id":id,"body":"Edited offline"}))?;
        let other = b.create_space("Other")?;
        assert!(
            b.write("move", &json!({"id":id,"space":other["id"]}))
                .is_err()
        );
        assert!(!b.root.join("pending-move.json").exists());
        assert_eq!(b.note(id)?["space"], space);

        let temp = b
            .attachment_path(space, hash)?
            .with_file_name("test-download.tmp");
        fs::copy(a.attachment_path(space, hash)?, &temp)?;
        File::open(&temp)?.sync_all()?;
        b.commit_attachment(space, hash, size, &temp)?;
        assert_eq!(b.note(id)?["file-available"], true);
        assert_eq!(b.note(id)?["body"], "Edited offline");
        assert!(!temp.exists());

        a.record_attachments(
            space,
            &device_b,
            AttachmentMode::OnDemand,
            b.attachment_inventory(space)?,
        )?;
        let status = a.status();
        assert_eq!(status["spaces"][0]["attachments"]["unconfirmed"], 1);
        a.record_attachments(
            space,
            &device_b,
            AttachmentMode::Full,
            b.attachment_inventory(space)?,
        )?;
        let status = a.status();
        assert_eq!(status["spaces"][0]["attachments"]["unconfirmed"], 0);
        assert_eq!(
            status["spaces"][0]["peers"][0]["attachments-complete"],
            true
        );

        drop(b);
        let b = Store::open(&tmp.path().join("b"))?;
        assert_eq!(b.attachment_mode(space)?, AttachmentMode::OnDemand);
        assert_eq!(b.note(id)?["file-available"], true);
        Ok(())
    }

    #[test]
    fn failed_import_does_not_publish_a_note() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(&tmp.path().join("library"))?;
        let plan = db.plan_import(&json!({"path":tmp.path().join("missing")}))?;
        assert!(plan.transfer().is_err());
        assert_eq!(db.list(&json!({"kind":"file"}))?["notes"], json!([]));
        let empty = tmp.path().join("empty.txt");
        File::create(&empty)?;
        let note = import(&mut db, &empty, "empty.txt")?;
        assert_eq!(note["file-size"], 0);
        assert_eq!(note["file-available"], true);
        Ok(())
    }
}
