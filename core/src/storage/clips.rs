//! Firefox sends a PDF or Markdown with inline images. The browser never
//! chooses local paths or note IDs. Publish every blob before the single note commit.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use imagesize::ImageType;

const MAX_BODY: usize = 1024 * 1024;
const MAX_IMAGE: usize = 8 * 1024 * 1024;
const MAX_TOTAL: usize = 32 * 1024 * 1024;
const MAX_IMAGES: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Clip {
    url: String,
    title: String,
    #[serde(default)]
    authors: Vec<String>,
    published_on: Option<String>,
    #[serde(default)]
    body: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Part {
    Markdown(String),
    Image {
        image: usize,
        #[serde(default)]
        alt: String,
    },
}

pub(crate) struct ClipPlan<'a> {
    space: String,
    directory: PathBuf,
    clip: Clip,
    images: &'a [Value],
    pdf: Option<&'a str>,
    key: String,
}

struct Asset {
    key: String,
    title: String,
    mime: &'static str,
    name: String,
    hash: String,
    size: usize,
}

pub(crate) struct ImportedClip {
    space: String,
    key: String,
    clip: Clip,
    body: String,
    assets: Vec<Asset>,
    pdf: Option<Asset>,
    fingerprint: String,
}

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn validate_authors(names: &[String]) -> Result<()> {
    if names.len() > 64 || names.iter().any(|s| s.trim().is_empty() || s.len() > 1024) {
        return Err("Invalid article authors".into());
    }
    Ok(())
}

fn image_format(data: &[u8]) -> Result<(&'static str, &'static str)> {
    let format = match imagesize::image_type(data) {
        Ok(ImageType::Png) => ("image/png", "png"),
        Ok(ImageType::Jpeg) => ("image/jpeg", "jpg"),
        Ok(ImageType::Webp) => ("image/webp", "webp"),
        Ok(ImageType::Gif) => ("image/gif", "gif"),
        _ => return Err("Choose a PNG, JPEG, WebP or GIF for the article".into()),
    };
    let size = imagesize::blob_size(data).map_err(|_| "Unreadable article image")?;
    if size.width == 0
        || size.height == 0
        || size.width > 32_768
        || size.height > 32_768
        || size.width.saturating_mul(size.height) > 64_000_000
    {
        return Err("Invalid or excessive article image dimensions".into());
    }
    Ok(format)
}

fn save_blob(directory: &Path, data: &[u8]) -> Result<String> {
    let hash = blake3::hash(data).to_hex().to_string();
    let destination = directory.join(&hash);
    if !attachments::available(&destination, data.len() as u64) {
        let temp = directory.join(format!(".import-{}.tmp", id()));
        let write = || -> Result<()> {
            let mut file = OpenOptions::new()
                .mode(0o600)
                .create_new(true)
                .write(true)
                .open(&temp)?;
            file.write_all(data)?;
            file.sync_all()?;
            attachments::publish(&temp, &destination)
        };
        if let Err(error) = write() {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
    }
    Ok(hash)
}

impl Asset {
    fn attach(&self, note: &LoroMap) -> Result<()> {
        note.insert("blob", self.hash.as_str())?;
        note.insert("file-mime", self.mime)?;
        note.insert("file-name", self.name.as_str())?;
        note.insert("file-size", self.size as i64)?;
        Ok(())
    }
}

impl ClipPlan<'_> {
    // Decode and write files without holding the library mutex. Only the note
    // transaction below makes these immutable objects visible to sync and search.
    pub fn transfer(mut self) -> Result<ImportedClip> {
        if let Some(encoded) = self.pdf {
            if encoded.len() > MAX_TOTAL.div_ceil(3) * 4 {
                return Err("Web PDF exceeds 32 MiB".into());
            }
            let data = STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid PDF encoding")?;
            if data.len() > MAX_TOTAL {
                return Err("Web PDF exceeds 32 MiB".into());
            }
            // Reject error pages (including sign-in forms) and partial downloads.
            attachments::check_pdf(&data, &data[data.len().saturating_sub(1024)..])?;
            let title = &self.clip.title;
            let stem = if title.to_ascii_lowercase().ends_with(".pdf") {
                &title[..title.len() - 4]
            } else {
                title
            };
            let mut name = attachments::safe_name(stem);
            while name.len() > 251 {
                name.pop();
            }
            name.push_str(".pdf");
            let pdf = Asset {
                key: self.key.clone(),
                title: title.clone(),
                mime: "application/pdf",
                name,
                hash: save_blob(&self.directory, &data)?,
                size: data.len(),
            };
            let body = title.clone();
            return self.finish(body, vec![], Some(pdf));
        }
        let mut keys = Vec::new();
        let mut labels = vec![None; self.images.len()];
        for index in 0..self.images.len() {
            keys.push(stable_id(&format!("article/{}/image/{index}", self.key)));
        }
        let mut body = format!("# {}\n\n", self.clip.title);
        let mut bytes = 0;
        for part in &self.clip.body {
            match part {
                Part::Markdown(text) => {
                    bytes += text.len();
                    body.push_str(text);
                }
                Part::Image { image, alt } => {
                    if *image >= keys.len() || alt.len() > 4096 {
                        return Err("Invalid article image reference".into());
                    }
                    bytes += 32 + alt.len();
                    let label = line(alt);
                    labels[*image].get_or_insert_with(|| label.clone());
                    body.push_str("![[");
                    body.push_str(&keys[*image]);
                    if !label.is_empty() {
                        body.push('|');
                        for c in label.chars() {
                            if matches!(c, '\\' | ']' | '|') {
                                body.push('\\');
                            }
                            body.push(c);
                        }
                    }
                    body.push_str("]]");
                }
            }
            if bytes > MAX_BODY {
                return Err("Article exceeds 1 MiB".into());
            }
        }
        if body.split_once("\n\n").unwrap().1.trim().is_empty() {
            return Err("The article is empty".into());
        }
        if labels.iter().any(Option::is_none) {
            return Err("Unused article image".into());
        }
        self.clip.body.clear();
        let mut assets = Vec::new();
        let mut total = 0;
        for (index, image) in self.images.iter().enumerate() {
            let encoded = field(image, "data")?;
            if encoded.len() > MAX_IMAGE.div_ceil(3) * 4 {
                return Err("Article image exceeds 8 MiB".into());
            }
            let data = STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid image encoding")?;
            total += data.len();
            if data.len() > MAX_IMAGE || total > MAX_TOTAL {
                return Err("Article images exceed the size limit".into());
            }
            let (mime, extension) = image_format(&data)?;
            let hash = save_blob(&self.directory, &data)?;
            let name = format!("Image {}.{extension}", index + 1);
            let title = labels[index]
                .take()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Image {}", index + 1));
            assets.push(Asset {
                title,
                key: keys[index].clone(),
                mime,
                name,
                hash,
                size: data.len(),
            });
        }
        self.finish(body, assets, None)
    }

    fn finish(self, body: String, assets: Vec<Asset>, pdf: Option<Asset>) -> Result<ImportedClip> {
        // Retry checks use the original captured content even after Markdown edits.
        let mut digest = blake3::Hasher::new();
        digest.update(&serde_json::to_vec(&json!([
            body,
            self.clip.url,
            self.clip.authors,
            self.clip.published_on
        ]))?);
        for asset in assets.iter().chain(&pdf) {
            digest.update(asset.hash.as_bytes());
        }
        Ok(ImportedClip {
            space: self.space,
            key: self.key,
            clip: self.clip,
            body,
            assets,
            pdf,
            fingerprint: digest.finalize().to_hex().to_string(),
        })
    }
}

impl Store {
    pub(crate) fn plan_clip<'a>(&self, req: &'a Value) -> Result<ClipPlan<'a>> {
        let mut clip = Clip::deserialize(&req["clip"])?;
        clip.title = line(&clip.title);
        if clip.title.is_empty()
            || clip.title.len() > 4096
            || clip.url.len() > 8192
            || clip.url.chars().any(char::is_control)
        {
            return Err("Invalid clip title or source URL".into());
        }
        let url = url::Url::parse(&clip.url).map_err(|_| "Invalid clip address")?;
        if !matches!(url.scheme(), "https" | "http")
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("Choose an HTTP or HTTPS source without credentials".into());
        }
        validate_authors(&clip.authors)?;
        if let Some(date) = &clip.published_on {
            workflow::date(date)?;
        }
        let pdf = req.get("pdf").map(|_| field(req, "pdf")).transpose()?;
        let images: &[Value] = if pdf.is_some() {
            if req.get("images").is_some() || req["clip"].get("body").is_some() {
                return Err("Send the PDF separately from article text and images".into());
            }
            &[]
        } else {
            req["images"].as_array().ok_or("Expected article images")?
        };
        if images.len() > MAX_IMAGES {
            return Err("Select at most 64 article images".into());
        }
        let key = match req.get("capture-id") {
            None => id(),
            Some(value) => {
                let capture = uuid::Uuid::parse_str(value.as_str().ok_or("Invalid capture ID")?)?;
                stable_id(&format!("firefox/article/{capture}"))
            }
        };
        let space = self.config.default.clone();
        let directory = self
            .spaces
            .get(&space)
            .ok_or("Unknown space")?
            .path
            .join("blobs");
        Ok(ClipPlan {
            space,
            directory,
            clip,
            images,
            pdf,
            key,
        })
    }

    pub(crate) fn import_clip(&mut self, imported: ImportedClip) -> Result<Value> {
        let ImportedClip {
            space,
            key,
            clip,
            body,
            assets,
            pdf,
            fingerprint,
        } = imported;
        let image_ids: Vec<_> = assets.iter().map(|asset| &asset.key).collect();
        if let Ok((current, existing)) = self.find(&key) {
            if string(&existing, "capture-hash").as_deref() == Some(&fingerprint)
                && self.note(&key)?["trashed"] != true
            {
                return Ok(json!({"note":key,"space":current,"images":image_ids}));
            }
            return Err("This capture ID is already in use or in Trash".into());
        }
        for asset in assets.iter().chain(&pdf) {
            if self.find(&asset.key).is_ok()
                || !attachments::available(
                    &self.attachment_path(&space, &asset.hash)?,
                    asset.size as u64,
                )
            {
                return Err("Clip attachment is unavailable or its note ID is in use".into());
            }
        }
        let mut keys = vec![key.clone()];
        keys.extend(image_ids.iter().cloned().cloned());
        self.spaces
            .get_mut(&space)
            .ok_or("Unknown space")?
            .change(&keys, |doc| {
                let kind = if pdf.is_some() { "file" } else { "article" };
                let parent = workflow::create_note(doc, &key, kind, &body)?;
                parent.insert("source-url", clip.url.as_str())?;
                if let Some(file) = &pdf {
                    file.attach(&parent)?;
                } else {
                    parent.insert("authors", LoroValue::from(json!(clip.authors)))?;
                }
                parent.insert("captured-at", now())?;
                parent.insert("capture-hash", fingerprint.as_str())?;
                if let Some(day) = &clip.published_on {
                    parent.insert("published-on", day.as_str())?;
                }
                for asset in &assets {
                    let image = workflow::create_note(doc, &asset.key, "file", &asset.title)?;
                    image.insert("owner", key.as_str())?;
                    asset.attach(&image)?;
                }
                Ok(())
            })?;
        self.generation += 1;
        Ok(json!({"note":key,"space":space,"images":image_ids}))
    }

    pub(super) fn promote_image(&mut self, key: &str) -> Result<String> {
        let (space, map) = self.find(key)?;
        if string(&map, "kind").as_deref() != Some("file") || string(&map, "owner").is_none() {
            return Err("Choose an image owned by an article".into());
        }
        let space = space.to_owned();
        self.spaces.get_mut(&space).unwrap().change(&[], |_| {
            map.delete("owner")?;
            for flag in ["trashed", "archived"] {
                let marker = format!("{flag}-with");
                if string(&map, &marker).is_some() {
                    map.delete(&marker)?;
                    map.insert(flag, false)?;
                }
            }
            Ok(())
        })?;
        Ok(key.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Value {
        json!({
            "capture-id": "6cc95812-e5ea-4611-a9bb-68d7cb0ba483",
            "clip":{
                "url":"https://example.org/read",
                "authors":["Pat Avery"],
                "title":"Winter reading",
                "published-on":"2026-11-13",
                "body":["Text with **markup**\n\n",{"image":0,"alt":"Coffee cup"},
                    "\n\n",{"image":0,"alt":"Another cup"}]
            },
            "images":[{"data":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}]
        })
    }

    #[test]
    fn web_pdf_is_a_standalone_file_and_retries_preserve_edits() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let bytes = b"%PDF-1.7\nexample\n%%EOF\n";
        let source = "https://example.org/reading.pdf?edition=1#page=3";
        let req = json!({
            "capture-id":"37bc220a-6c36-45ef-9dcd-b9cb05d61cb8",
            "clip":{"url":source, "title":"  Library / Notes.PDF "},
            "pdf":STANDARD.encode(bytes),
        });
        let reply = db.import_clip(db.plan_clip(&req)?.transfer()?)?;
        let key = field(&reply, "note")?;
        let note = db.note(key)?;
        assert_eq!(reply["images"], json!([]));
        assert_eq!(note["space"], db.config.default);
        assert_eq!(note["kind"], "file");
        assert_eq!(note["file-mime"], "application/pdf");
        assert_eq!(note["file-name"], "Library _ Notes.pdf");
        assert_eq!(note["file-size"], bytes.len());
        assert_eq!(note["file-available"], true);
        assert_eq!(note["inbox"], false);
        assert!(note["owner"].is_null());
        assert!(note["captured-at"].as_i64().unwrap() > 0);
        assert_eq!(note["source-url"], source);
        assert_eq!(db.list(&json!({"query":"edition"}))?["notes"][0]["id"], key);
        db.write("edit", &json!({"id":key,"body":"Reading\nMy notes"}))?;
        assert_eq!(db.import_clip(db.plan_clip(&req)?.transfer()?)?, reply);
        assert_eq!(db.note(key)?["body"], "Reading\nMy notes");
        let mut changed = req.clone();
        changed["pdf"] = STANDARD.encode(b"%PDF-1.7\nother\n%%EOF").into();
        assert!(db.import_clip(db.plan_clip(&changed)?.transfer()?).is_err());
        let highlight = db.write(
            "pdf_highlight",
            &json!({
                "id":key,"blob":note["blob"],"page":1,"quote":"One",
                "rectangles":[[100,100,500,200]]
            }),
        )?;
        assert_eq!(highlight["pdf-source"], key);
        Ok(())
    }

    #[test]
    fn invalid_web_pdfs_never_create_notes() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Store::open(tmp.path())?;
        let mut req = json!({"clip":{"url":"https://example.org","title":"Download"}});
        for invalid in [
            STANDARD.encode(b"<html>Login</html>"),
            STANDARD.encode(b"%PDF-1.4\n"),
            "malformed".into(),
            "A".repeat(MAX_TOTAL.div_ceil(3) * 4 + 1),
        ] {
            req["pdf"] = invalid.into();
            assert!(db.plan_clip(&req)?.transfer().is_err());
        }
        req["pdf"] = STANDARD.encode(b"%PDF-1.7\n%%EOF").into();
        req["images"] = json!([]);
        assert!(db.plan_clip(&req).is_err());
        req.as_object_mut().unwrap().remove("images");
        req["clip"]["url"] = "file:///tmp/test.pdf".into();
        assert!(db.plan_clip(&req).is_err());
        assert_eq!(db.list(&json!({}))?["notes"], json!([]));
        Ok(())
    }

    #[test]
    fn article_images_follow_the_article_until_promoted() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut db = Store::open(tmp.path())?;
        let req = request();
        let result = db.import_clip(db.plan_clip(&req)?.transfer()?)?;
        let parent = field(&result, "note")?;
        let image = result["images"][0].as_str().unwrap();
        let article = db.note(parent)?;
        assert_eq!(article["title"], "Winter reading");
        assert_eq!(article["links"], json!([image]));
        assert_eq!(article["authors"], req["clip"]["authors"]);
        assert_eq!(article["inbox"], false);
        assert_eq!(db.note(image)?["file-available"], true);
        assert_eq!(db.note(image)?["owner"], parent);
        assert!(
            db.write("process", &json!({"id":image,"inbox":true}))
                .is_err()
        );
        assert!(
            db.write("update", &json!({"id":image,"planning":true}))
                .is_err()
        );
        assert!(
            db.write("suspend", &json!({"id":image,"suspended":true}))
                .is_err()
        );
        assert_eq!(db.list(&json!({"kind":"file"}))?["notes"], json!([]));
        assert_eq!(
            db.list(&json!({"linked-from":parent}))?["notes"][0]["id"],
            image
        );
        assert_eq!(
            db.list(&json!({"query":"Avery"}))?["notes"][0]["id"],
            parent
        );
        assert_eq!(db.queue(&json!({"kind":"file"}))?["notes"], json!([]));
        assert_eq!(db.import_clip(db.plan_clip(&req)?.transfer()?)?, result);
        let mut other = req.clone();
        other["clip"]["title"] = "Different article".into();
        assert!(db.import_clip(db.plan_clip(&other)?.transfer()?).is_err());
        let corrected = db.write("update", &json!({"id":parent,"authors":["Taylor Turner"]}))?;
        assert_eq!(corrected["authors"], json!(["Taylor Turner"]));
        assert_eq!(corrected["body"], article["body"]);
        assert_eq!(
            db.list(&json!({"query":"Turner"}))?["notes"][0]["id"],
            parent
        );
        assert!(
            db.list(&json!({"query":"Avery"}))?["notes"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(
            db.write("update", &json!({"id":parent,"authors":[" "]}))
                .is_err()
        );
        assert!(
            db.write("update", &json!({"id":image,"authors":["Wrong type"]}))
                .is_err()
        );
        let copy = db.write("copy", &json!({"id":parent}))?;
        let child = copy["links"][0].as_str().unwrap();
        assert_ne!(child, image);
        assert_eq!(db.note(child)?["owner"], copy["id"]);
        assert_eq!(db.note(child)?["blob"], db.note(image)?["blob"]);
        let dest = db.create_space("Work")?;
        assert!(
            db.write("move", &json!({"id":image,"space":dest["id"]}))
                .is_err()
        );
        db.write("move", &json!({"id":parent,"space":dest["id"]}))?;
        assert_eq!(db.note(image)?["space"], dest["id"]);
        assert_eq!(db.note(image)?["file-available"], true);
        for flag in [true, false] {
            db.write("update", &json!({"id":parent,"trashed":flag}))?;
            assert_eq!(db.note(image)?["trashed"], flag);
            assert_eq!(db.note(child)?["trashed"], false);
        }
        db.write("promote_image", &json!({"id":image}))?;
        db.write("update", &json!({"id":parent,"trashed":true}))?;
        assert_eq!(db.note(image)?["trashed"], false);
        assert!(db.note(image)?["owner"].is_null());
        assert_eq!(db.list(&json!({"kind":"file"}))?["notes"][0]["id"], image);
        Ok(())
    }

    #[test]
    fn recover_missing_lead_image_preserves_edits_and_ownership() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut store = Store::open(&tmp.path().join("library"))?;
        let image = tmp.path().join("cover.png");
        let mut req = request();
        fs::write(&image, STANDARD.decode(field(&req["images"][0], "data")?)?)?;
        req["clip"]["body"] = json!(["Original article"]);
        req["images"] = json!([]);
        let clip = store.import_clip(store.plan_clip(&req)?.transfer()?)?;
        let parent = field(&clip, "note")?;
        let plan = store.plan_import(&json!({"path":image,"article":parent}))?;
        let latest = "# Reading\n\nOriginal article\n\nMy comment";
        store.write("edit", &json!({"id":parent,"body":latest}))?;
        let saved = store.import_file(plan.transfer()?)?;
        let file = field(&saved, "id")?;
        let updated = store.note(parent)?;
        assert_eq!(
            updated["body"],
            format!("# Reading\n\n![[{file}]]\n\nOriginal article\n\nMy comment")
        );
        assert_eq!(updated["links"], json!([file]));
        assert_eq!(saved["owner"], parent);
        assert_eq!(saved["space"], updated["space"]);
        assert_eq!(
            store.list(&json!({}))?["notes"].as_array().unwrap().len(),
            1
        );
        assert!(
            store
                .plan_import(&json!({"path":image,"article":file}))
                .is_err()
        );
        assert!(
            store
                .plan_import(&json!({"path":image,"article":parent,"mime":"application/pdf"}))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn malformed_captures_leave_no_partial_notes() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Store::open(tmp.path())?;
        for (path, value) in [
            ("/clip/url", json!("file:///etc/hosts")),
            ("/clip/published-on", json!("2026-02-31")),
            ("/clip/body/1/image", json!(10)),
            ("/images/0/data", json!("bm90IGFuIGltYWdl")),
            ("/clip/body", json!(["no image reference"])),
        ] {
            let mut req = request();
            *req.pointer_mut(path).unwrap() = value;
            assert!(
                db.plan_clip(&req).and_then(ClipPlan::transfer).is_err(),
                "{path}"
            );
        }
        assert_eq!(db.list(&json!({"include-owned":true}))?["notes"], json!([]));
        Ok(())
    }
}
