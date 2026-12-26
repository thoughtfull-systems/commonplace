//! Firefox sends Markdown interleaved with image references. The browser never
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
struct Article {
    url: String,
    title: String,
    #[serde(default)]
    authors: Vec<String>,
    published_on: Option<String>,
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
    article: Article,
    images: &'a [Value],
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
    article: Article,
    body: String,
    assets: Vec<Asset>,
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

impl ClipPlan<'_> {
    // Decode and write images without holding the library mutex. Only the note
    // transaction below makes these immutable objects visible to sync and search.
    pub fn transfer(mut self) -> Result<ImportedClip> {
        let mut keys = Vec::new();
        let mut labels = vec![None; self.images.len()];
        for index in 0..self.images.len() {
            keys.push(stable_id(&format!("article/{}/image/{index}", self.key)));
        }
        let mut body = format!("# {}\n\n", self.article.title);
        let mut bytes = 0;
        for part in &self.article.body {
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
        self.article.body.clear();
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
            let hash = blake3::hash(&data).to_hex().to_string();
            let destination = self.directory.join(&hash);
            if !attachments::available(&destination, data.len() as u64) {
                let temp = self.directory.join(format!(".import-{}.tmp", id()));
                let write = || -> Result<()> {
                    let mut file = OpenOptions::new()
                        .mode(0o600)
                        .create_new(true)
                        .write(true)
                        .open(&temp)?;
                    file.write_all(&data)?;
                    file.sync_all()?;
                    attachments::publish(&temp, &destination)
                };
                if let Err(error) = write() {
                    let _ = fs::remove_file(&temp);
                    return Err(error);
                }
            }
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
        // Retry checks use the original captured content even after Markdown edits.
        let mut digest = blake3::Hasher::new();
        digest.update(&serde_json::to_vec(&json!([
            body,
            self.article.url,
            self.article.authors,
            self.article.published_on
        ]))?);
        for asset in &assets {
            digest.update(asset.hash.as_bytes());
        }
        Ok(ImportedClip {
            space: self.space,
            key: self.key,
            article: self.article,
            body,
            assets,
            fingerprint: digest.finalize().to_hex().to_string(),
        })
    }
}

impl Store {
    pub(crate) fn plan_clip<'a>(&self, req: &'a Value) -> Result<ClipPlan<'a>> {
        let mut article = Article::deserialize(&req["clip"])?;
        article.title = line(&article.title);
        if article.title.is_empty()
            || article.title.len() > 4096
            || article.url.len() > 8192
            || article.url.chars().any(char::is_control)
        {
            return Err("Invalid article title or source URL".into());
        }
        let url = url::Url::parse(&article.url).map_err(|_| "Invalid article address")?;
        if !matches!(url.scheme(), "https" | "http")
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err("Choose an HTTP or HTTPS article without credentials".into());
        }
        validate_authors(&article.authors)?;
        if let Some(date) = &article.published_on {
            workflow::date(date)?;
        }
        let images = req["images"].as_array().ok_or("Expected article images")?;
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
            article,
            images,
            key,
        })
    }

    pub(crate) fn import_clip(&mut self, imported: ImportedClip) -> Result<Value> {
        let ImportedClip {
            space,
            key,
            article,
            body,
            assets,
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
        for asset in &assets {
            if self.find(&asset.key).is_ok()
                || !attachments::available(
                    &self.attachment_path(&space, &asset.hash)?,
                    asset.size as u64,
                )
            {
                return Err("Article image is unavailable or its note ID is in use".into());
            }
        }
        let mut keys = vec![key.clone()];
        keys.extend(image_ids.iter().cloned().cloned());
        self.spaces
            .get_mut(&space)
            .ok_or("Unknown space")?
            .change(&keys, |doc| {
                let parent = workflow::create_note(doc, &key, "article", &body)?;
                parent.insert("source-url", article.url.as_str())?;
                parent.insert("authors", LoroValue::from(json!(article.authors)))?;
                parent.insert("captured-at", now())?;
                parent.insert("capture-hash", fingerprint.as_str())?;
                if let Some(day) = &article.published_on {
                    parent.insert("published-on", day.as_str())?;
                }
                for asset in &assets {
                    let image = workflow::create_note(doc, &asset.key, "file", &asset.title)?;
                    image.insert("owner", key.as_str())?;
                    image.insert("blob", asset.hash.as_str())?;
                    image.insert("file-mime", asset.mime)?;
                    image.insert("file-name", asset.name.as_str())?;
                    image.insert("file-size", asset.size as i64)?;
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
