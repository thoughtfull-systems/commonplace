//! Vocabulary and attachment operations for live Markdown editors.
use super::*;
use crate::markdown::spelling::{word_key, words_in_body};
use std::collections::HashSet;
use std::fs::OpenOptions;

const DICTIONARIES: &str = "spelling-dictionaries";
const IGNORE: &str = "spelling-ignore/";
const HEADING: &str = "# Spelling Dictionary";

// Commonplace normally stores a whole Markdown body in one register. Give each
// menu addition its own register so two offline additions to an existing book
// merge. Reading the note, indexing and revision checks use the same assembled
// body. An explicit body edit folds only the additions this peer has seen.
const ADDITIONS: &str = "dictionary-additions";
const ENTRY: &str = "dictionary-word/";

pub(super) fn append_words(map: &LoroMap, body: &mut String) {
    if map.get(ADDITIONS).is_none() {
        return;
    }
    let mut words: Vec<_> = map
        .keys()
        .filter(|key| key.starts_with(ENTRY))
        .filter_map(|key| string(map, key.as_str()))
        .collect();
    words.sort_by_key(|word| crate::markdown::spelling::key(word));
    for word in words {
        if !body.ends_with('\n') {
            body.push('\n')
        }
        body.push_str(&word);
    }
}

pub(super) fn save_body(map: &LoroMap, body: &str) -> Result<()> {
    if map.get(ADDITIONS).is_some() {
        for key in map.keys().filter(|key| key.starts_with(ENTRY)) {
            map.delete(key.as_str())?;
        }
    }
    map.insert("body", body)?;
    Ok(())
}

/// Concurrent first creation can leave more than one dictionary. Read them
/// all in deterministic order and keep editing the first live one.
fn dictionaries(doc: &LoroDoc) -> BTreeMap<String, String> {
    let registry = doc.get_map(DICTIONARIES);
    registry
        .keys()
        .filter_map(|key| {
            let map = map_for(doc, key.as_str())?;
            if !matches!(
                registry.get(key.as_str()),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ) || matches!(
                map.get("trashed"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            ) {
                return None;
            }
            Some((key.to_string(), string(&map, "body").unwrap_or_default()))
        })
        .collect()
}

impl Store {
    pub fn spelling(&mut self, op: &str, req: &Value) -> Result<Value> {
        let note = field(req, "id")?;
        let (space, map) = self.find(note)?;
        if matches!(
            map.get("trashed"),
            Some(ValueOrContainer::Value(LoroValue::Bool(true)))
        ) {
            return Err("Note is in Trash".into());
        }
        if req.get("space").is_some_and(|s| s != space) {
            return Err("Note changed spaces".into());
        }
        let space = space.to_owned();
        let area = self.spaces.get_mut(&space).ok_or("Unknown space")?;
        let books = dictionaries(&area.doc);
        let mut accepted: HashSet<_> = books
            .values()
            .flat_map(|body| words_in_body(body))
            .collect();
        if op == "spelling" {
            for attr in map.keys() {
                if let Some(key) = attr.strip_prefix(IGNORE)
                    && matches!(
                        map.get(attr.as_str()),
                        Some(ValueOrContainer::Value(LoroValue::Bool(true)))
                    )
                {
                    accepted.insert(key.to_owned());
                }
            }
            return Ok(
                json!({"words":accepted,"dictionary":books.contains_key(note),"space":space}),
            );
        }
        let word = req.get("word").map(|_| field(req, "word")).transpose()?;
        let key = word
            .map(|word| {
                word_key(word)
                    .filter(|key| key.len() <= 256)
                    .ok_or("Expected a single word")
            })
            .transpose()?;
        if op == "spelling_ignore" {
            // Independent registers on the note travel with a move. Neither the
            // body's optimistic revision nor the Recently Edited date changes.
            let field = format!("{IGNORE}{}", key.ok_or("Missing word")?);
            area.change(&[], |_| Ok(map.insert(&field, true)?))?;
            self.generation += 1;
            return Ok(json!({"ok":true}));
        }
        let add = if op == "spelling_add" {
            let key = key.ok_or("Missing word")?;
            word.filter(|_| !accepted.contains(&key))
        } else {
            None
        };
        let key = if let Some((key, body)) = books.first_key_value() {
            if let Some(add) = add {
                let updated = if body.trim().is_empty() {
                    format!("{HEADING}\n\n{add}")
                } else {
                    format!("{body}\n{add}")
                };
                workflow::validate_body(&json!({"body":updated}), false)?;
                area.change(std::slice::from_ref(key), |doc| {
                    let memo = map_for(doc, key).ok_or("Missing dictionary")?;
                    memo.insert(ADDITIONS, true)?;
                    memo.insert(
                        &format!("{ENTRY}{}", word_key(add).ok_or("Missing word")?),
                        add,
                    )?;
                    memo.insert("modified", now())?;
                    Ok(())
                })?;
                self.generation += 1;
            }
            key.clone()
        } else {
            let key = id();
            let body = format!("{HEADING}\n\n{}", add.unwrap_or_default());
            area.change(std::slice::from_ref(&key), |doc| {
                workflow::create_note(doc, &key, "memo", &body)?;
                doc.get_map(DICTIONARIES).insert(&key, true)?;
                Ok(())
            })?;
            self.generation += 1;
            key
        };
        self.note(&key)
    }
}

use crate::markdown::{
    Id,
    clipboard::{self, Fragment, HtmlRefs, Picture},
};
use std::collections::HashMap;

impl Store {
    /// Only copy bytes already present in this library. Merely copying text
    /// must not contact a remote machine or materialize an unavailable file.
    fn local_picture(&self, id: Id) -> Option<(PathBuf, u64, String, String)> {
        let note = self.note(&id.to_string()).ok()?;
        if note["trashed"] == true || note["file-available"] != true {
            return None;
        }
        let mime = note["file-mime"].as_str()?.strip_prefix("image/")?;
        let path = self
            .attachment_path(note["space"].as_str()?, note["blob"].as_str()?)
            .ok()?;
        Some((
            path,
            note["file-size"].as_u64()?,
            format!("image/{mime}"),
            note["title"].as_str()?.to_owned(),
        ))
    }

    fn paste_space(&self, destination: &str) -> Result<String> {
        let note = self.note(destination)?;
        if note["trashed"] == true {
            return Err("Paste destination in Trash".into());
        }
        Ok(field(&note, "space")?.to_owned())
    }

    /// Recheck deduplication under the library lock after the files are
    /// prepared. Publish new file notes in a single space change.
    fn finish_paste(&mut self, note: &str, space: &str, mut fragment: Fragment) -> Result<String> {
        if self.paste_space(note)? != space {
            return Err("Paste destination moved".into());
        }
        let area = self.spaces.get(space).ok_or("Space missing")?;
        let mut known = HashMap::new();
        if !fragment.images.is_empty() {
            for id in area.doc.get_map("notes").keys() {
                let Some(m) = map_for(&area.doc, id.as_str()) else {
                    continue;
                };
                if string(&m, "kind").as_deref() == Some("file")
                    && string(&m, "file-mime").is_some_and(|mime| mime.starts_with("image/"))
                    && !matches!(
                        m.get("trashed"),
                        Some(ValueOrContainer::Value(LoroValue::Bool(true)))
                    )
                    && let Some(blob) = string(&m, "blob")
                    && let Ok(id) = id.as_str().parse::<Id>()
                {
                    known.insert(blob, id);
                }
            }
        }
        let mut replacements = HashMap::new();
        let mut imports = Vec::new();
        for image in fragment.images {
            let hash = blake3::hash(&image.bytes).to_hex().to_string();
            let size = image.bytes.len() as u64;

            let original = image.note;
            let target = if let Some(id) = known.get(&hash) {
                *id
            } else {
                let key = id();
                let target = key.parse::<Id>().map_err(|()| "Invalid file identifier")?;
                known.insert(hash.clone(), target);
                imports.push((key, hash, size, image));
                target
            };
            replacements.insert(original, target);
        }
        clipboard::replace_image_targets(&mut fragment.markdown, &replacements);
        let keys: Vec<_> = imports.iter().map(|(key, ..)| key.clone()).collect();
        if !keys.is_empty() {
            self.spaces
                .get_mut(space)
                .ok_or("Space missing")?
                .change(&keys, |doc| {
                    for (key, hash, size, image) in imports {
                        let title = attachments::safe_name(&image.title);
                        let file = workflow::create_note(doc, &key, "file", &title)?;
                        file.insert("blob", hash.as_str())?;
                        file.insert("file-name", title.as_str())?;
                        file.insert("file-mime", image.media_type.as_str())?;
                        file.insert("file-size", size as i64)?;
                    }
                    Ok(())
                })?;
        }
        if !replacements.is_empty() {
            self.generation += 1;
        }
        Ok(fragment.markdown)
    }
}

impl crate::Core {
    pub fn clipboard_fragment(&self, markdown: String) -> Result<(Fragment, HtmlRefs)> {
        let embeds = clipboard::image_targets(&markdown);
        let mut refs = HtmlRefs::default();
        let mut images = Vec::new();
        let mut remaining = clipboard::MAX_BYTES.saturating_sub(markdown.len() + 4096);
        for link in crate::markdown::body::editor_links(&markdown)
            .into_iter()
            .map(|link| link.target)
            .collect::<BTreeSet<_>>()
        {
            let key = link.to_string();
            if let Ok(note) = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .note(&key)
                && note["trashed"] != true
            {
                refs.titles
                    .insert(link, note["title"].as_str().unwrap_or_default().to_owned());
            }
        }
        for note in embeds {
            let Some((path, size, media_type, title)) = self
                .db
                .lock()
                .map_err(|_| "Library unavailable")?
                .local_picture(note)
            else {
                continue;
            };
            let cost = size as usize + title.len() + media_type.len() + 160;
            if cost > remaining || size == 0 {
                continue;
            }
            let mut bytes = Vec::new();
            use std::io::Read;
            if let Ok(file) = File::open(path)
                && file.take(size + 1).read_to_end(&mut bytes).is_ok()
                && bytes.len() as u64 == size
            {
                images.push(Picture {
                    note,
                    title,
                    media_type,
                    bytes,
                });
                remaining -= cost;
            }
        }
        Ok((Fragment { markdown, images }, refs))
    }

    pub fn paste_fragment(
        &self,
        destination: &str,
        expected: &str,
        mut fragment: Fragment,
    ) -> Result<String> {
        use std::io::Write;
        if fragment.markdown.len() > 4 * 1024 * 1024 {
            return Err("Paste exceeds 4 MiB".into());
        }
        let (space, directory) = {
            let store = self.db.lock().map_err(|_| "Library unavailable")?;
            let space = store.paste_space(destination)?;
            if space != expected {
                return Err("Paste destination moved".into());
            }
            let directory = store.spaces[&space].path.join("blobs");
            (space, directory)
        };
        // Reuse reachable targets across spaces. A copied embed should not
        // deposit an unreferenced copy of the same blob in the other space.
        let mut needed = Vec::new();
        for image in fragment.images {
            let hash = blake3::hash(&image.bytes).to_hex().to_string();
            let store = self.db.lock().map_err(|_| "Library unavailable")?;
            if let Ok(source) = store.note(&image.note.to_string())
                && source["trashed"] != true
                && source["blob"] == hash
                && source["file-available"] == true
                && source["file-mime"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("image/"))
            {
                continue;
            }
            drop(store);
            if clipboard::picture_type(&image.bytes) != Some(image.media_type.as_str()) {
                return Err("Unsupported or mismatched clipboard image".into());
            }
            needed.push(image);
        }
        fragment.images = needed;
        for image in &fragment.images {
            let size = image.bytes.len() as u64;
            if size == 0
                || size > clipboard::MAX_BYTES as u64
                || !image.media_type.starts_with("image/")
            {
                return Err("Invalid clipboard image".into());
            }
            let hash = blake3::hash(&image.bytes).to_hex().to_string();
            let path = directory.join(&hash);
            if attachments::available(&path, size) {
                continue;
            }
            let temp = directory.join(format!(".import-{}.tmp", id()));
            let copied = (|| -> Result<()> {
                let mut output = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&temp)?;
                output.write_all(&image.bytes)?;
                output.sync_all()?;
                attachments::publish(&temp, &path)
            })();
            if let Err(error) = copied {
                let _ = fs::remove_file(temp);
                return Err(error);
            }
        }
        let result = self
            .db
            .lock()
            .map_err(|_| "Library unavailable")?
            .finish_paste(destination, &space, fragment)?;
        self.network.wake();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(db: &mut Store, note: &Value) -> Result<HashSet<String>> {
        let config = db.spelling("spelling", &json!({"id":note["id"]}))?;
        Ok(serde_json::from_value(config["words"].clone())?)
    }

    #[test]
    fn dictionary_note_survives_edits_and_ignored_words_move_with_the_note() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut db = Store::open(dir.path())?;
        let memo = db.write("capture", &json!({"body":"Zibaldone Café's Quxley"}))?;
        let other = db.write("capture", &json!({"body":"Quxley"}))?;
        let req = json!({"id":memo["id"]});
        assert!(words(&mut db, &memo)?.is_empty());
        let dictionary =
            db.spelling("spelling_add", &json!({"id":memo["id"],"word":"Zibaldone"}))?;
        assert_eq!(dictionary["body"], format!("{HEADING}\n\nZibaldone"));
        assert_eq!(
            db.spelling("spelling_dictionary", &req)?["id"],
            dictionary["id"]
        );
        assert!(
            db.spelling("spelling_add", &json!({"id":memo["id"],"word":"two words"}))
                .is_err()
        );
        db.spelling(
            "spelling_ignore",
            &json!({"id":memo["id"],"word":"CAFE\u{301}’S"}),
        )?;
        assert_eq!(db.note(field(&memo, "id")?)?, memo);
        assert_eq!(
            words(&mut db, &memo)?,
            HashSet::from(["zibaldone".into(), "café's".into()])
        );
        assert_eq!(words(&mut db, &other)?, HashSet::from(["zibaldone".into()]));
        db.write(
            "edit",
            &json!({"id":dictionary["id"],"body":"# Renamed vocabulary\n\nQuxley\n\nTwo words"}),
        )?;
        drop(db);
        let mut db = Store::open(dir.path())?;
        assert_eq!(
            words(&mut db, &memo)?,
            HashSet::from(["quxley".into(), "café's".into()])
        );
        let work = db.create_space("Work")?;
        db.write("move", &json!({"id":memo["id"],"space":work["id"]}))?;
        assert_eq!(words(&mut db, &memo)?, HashSet::from(["café's".into()]));
        assert_eq!(words(&mut db, &other)?, HashSet::from(["quxley".into()]));
        Ok(())
    }

    #[test]
    fn concurrent_dictionary_creation_and_per_note_ignores_sync_independently() -> Result<()> {
        let left = tempfile::tempdir()?;
        let right = tempfile::tempdir()?;
        let mut a = Store::open(left.path())?;
        let mut b = Store::open(right.path())?;
        let memo = a.write("capture", &json!({"body":"Check spelling"}))?;
        let space = field(&memo, "space")?;
        b.add_space(space, "Shared", None)?;
        let sync = |src: &Store, dst: &mut Store| -> Result<()> {
            let updates = src.spaces[space].delta(&dst.spaces[space].version())?;
            dst.spaces.get_mut(space).unwrap().merge(&updates)?;
            Ok(())
        };
        sync(&a, &mut b)?;
        for (client, add, ignore) in [
            (&mut a, "Quxley", "Zibaldone"),
            (&mut b, "Eudoxus", "Epictetus"),
        ] {
            client.spelling("spelling_add", &json!({"id":memo["id"],"word":add}))?;
            client.spelling("spelling_ignore", &json!({"id":memo["id"],"word":ignore}))?;
        }
        sync(&a, &mut b)?;
        sync(&b, &mut a)?;
        for client in [&mut a, &mut b] {
            assert_eq!(
                words(client, &memo)?,
                HashSet::from(["quxley", "eudoxus", "zibaldone", "epictetus"].map(String::from))
            );
        }
        // Both offline writers now append to the *same* dictionary.
        a.spelling("spelling_add", &json!({"id":memo["id"],"word":"Kestrel"}))?;
        b.spelling("spelling_add", &json!({"id":memo["id"],"word":"Madrigal"}))?;
        sync(&b, &mut a)?;
        let dictionary = a.spelling("spelling_dictionary", &json!({"id":memo["id"]}))?;
        let body = field(&dictionary, "body")?;
        assert!(body.contains("Kestrel") && body.contains("Madrigal"));
        a.write("edit",&json!({"id":dictionary["id"],"expected":dictionary["version"],"body":"# Edited\n\nXylophone"}))?;
        let accepted = words(&mut a, &memo)?;
        assert!(
            !accepted.contains("kestrel")
                && !accepted.contains("madrigal")
                && accepted.contains("xylophone")
        );
        Ok(())
    }

    #[test]
    fn image_paste_reuses_originals_then_deduplicates_missing_targets_and_rewrites_only_images()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let a = crate::Core::open(dir.path())?;
        let b = crate::Core::open(other.path())?;
        let note = a.call(json!({"op":"capture","body":"Source"}));
        let work = a.call(json!({"op":"create_space","name":"Work"}));
        let other_note = a.call(json!({"op":"capture","body":"Destination","space":work["id"]}));
        let destination = b.call(json!({"op":"capture","body":"Paste here"}));
        let paste = |core: &crate::Core, note: &Value, fragment| {
            core.paste_fragment(
                note["id"].as_str().unwrap(),
                note["space"].as_str().unwrap(),
                fragment,
            )
        };
        let bytes = b"\x89PNG\r\n\x1a\nTest".to_vec();
        let embed = paste(
            &a,
            &note,
            Fragment::image(bytes.clone(), "image/png".into())?,
        )?;
        let original = clipboard::image_targets(&embed).pop_first().unwrap();
        let source = format!(
            "**Picture** ![[{original}|Caption]] [[{original}]] ![again](commonplace:note/{original}) {embed}"
        );
        let (fragment, refs) = a.clipboard_fragment(source.clone())?;
        assert_eq!(fragment.images.len(), 1);
        assert_eq!(fragment.images[0].bytes, bytes);
        let html = fragment.html(refs);
        assert!(html.contains("<strong>Picture</strong>"));
        assert!(html.contains("data:image/png;base64,"));
        assert!(html.contains("alt=\"Caption\""));
        assert_eq!(paste(&a, &other_note, fragment.clone())?, source);
        let rich = Fragment::decode(&fragment.encode()?)?;
        let markdown = paste(&b, &destination, rich)?;
        let imported = clipboard::image_targets(&markdown).pop_first().unwrap();
        assert_ne!(original, imported);
        assert_eq!(
            markdown,
            format!(
                "**Picture** ![[{imported}|Caption]] [[{original}]] ![again](commonplace:note/{imported}) ![[{imported}]]"
            )
        );
        assert_eq!(paste(&b, &destination, fragment.clone())?, markdown);
        assert_eq!(b.clipboard_fragment(markdown)?.0.images[0].bytes, bytes);
        assert!(
            b.paste_fragment(field(&destination, "id")?, "different space", fragment)
                .is_err()
        );
        Ok(())
    }
}
