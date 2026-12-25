//! PDF highlights use the source note's immutable attachment and coordinates
//! relative to the displayed page, independent of viewer size and zoom.
use super::*;

const PAGE_UNITS: u64 = 1_000_000;
const LEGACY_POSITIONS: &str = "pdf-positions.json";
const POSITION_FIELD: &str = "pdf-reading-position";
const NOTES_FIELD: &str = "pdf-notes-visible";

fn page_number(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|page| u32::try_from(page).ok())
        .filter(|&page| page > 0)
}

fn rectangles(value: &Value) -> Option<Vec<[u64; 4]>> {
    let values = value.as_array()?;
    if values.is_empty() || values.len() > 16_384 {
        return None;
    }
    values
        .iter()
        .map(|value| {
            let values = value.as_array()?;
            if values.len() != 4 {
                return None;
            }
            let edges = [
                values[0].as_u64()?,
                values[1].as_u64()?,
                values[2].as_u64()?,
                values[3].as_u64()?,
            ];
            let [left, top, right, bottom] = edges;
            (left < right && right <= PAGE_UNITS && top < bottom && bottom <= PAGE_UNITS)
                .then_some(edges)
        })
        .collect()
}

fn highlight_body(source: &str, highlight: &str, page: u32, quote: &str) -> String {
    let mut body = String::new();
    if quote.is_empty() {
        body.push_str(&format!("Highlight · page {page}\n"));
    }
    for line in quote.lines() {
        body.push_str("> ");
        let text = line.split_whitespace().collect::<Vec<_>>().join(" ");
        for c in text.chars() {
            if c.is_ascii_punctuation() {
                body.push('\\');
            }
            body.push(c);
        }
        body.push('\n');
    }
    body.push_str(&format!(
        "\n[[{source}#highlight-{highlight}|Show in PDF · page {page}]]\n"
    ));
    body
}

impl Store {
    fn pdf_source(&self, req: &Value) -> Result<Value> {
        let note = self.note(field(req, "id")?)?;
        let hash = field(req, "blob")?;
        let pdf_mime = note["file-mime"].as_str().is_some_and(|mime| {
            mime.eq_ignore_ascii_case("application/pdf")
                || mime.eq_ignore_ascii_case("application/x-pdf")
        });
        let pdf_name = note["file-name"]
            .as_str()
            .and_then(|name| name.rsplit_once('.'))
            .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("pdf"));
        if note["kind"] != "file"
            || !(pdf_mime || pdf_name)
            || note["blob"] != hash
            || note["trashed"] == true
        {
            return Err("The source PDF is unavailable or has changed".into());
        }
        Ok(note)
    }

    pub(crate) fn pdf_highlights(&self, req: &Value) -> Result<Value> {
        let source = self.pdf_source(req)?;
        let mut notes = Vec::new();
        for (space, library) in &self.spaces {
            for key in library.doc.get_map("notes").keys() {
                let Some(map) = map_for(&library.doc, key.as_str()) else {
                    continue;
                };
                if string(&map, "kind").as_deref() != Some("highlight")
                    || string(&map, "pdf-source").as_deref() != source["id"].as_str()
                    || string(&map, "pdf-blob").as_deref() != source["blob"].as_str()
                    || self.find(key.as_str())?.0 != space
                {
                    continue;
                }
                let note = read_note(&map, space, key.as_str());
                if note["trashed"] != true
                    && page_number(&note["pdf-page"]).is_some()
                    && rectangles(&note["pdf-rectangles"]).is_some()
                    && note["pdf-quote"].is_string()
                {
                    notes.push(note);
                }
            }
        }
        notes.sort_by_key(|note| {
            (
                note["pdf-page"].as_u64().unwrap_or_default(),
                note["created"].as_i64().unwrap_or_default(),
            )
        });
        Ok(json!({"notes":notes}))
    }

    pub(super) fn add_pdf_highlight(&mut self, req: &Value) -> Result<String> {
        let source = self.pdf_source(req)?;
        let page = page_number(&req["page"]).ok_or("Choose a valid PDF page")?;
        let quote = field(req, "quote")?.trim();
        if quote.len() > 128 * 1024 {
            return Err("PDF highlight text exceeds 128 KiB".into());
        }
        let rects = rectangles(&req["rectangles"]).ok_or("Invalid PDF highlight rectangles")?;
        let rects = json!(rects);
        if let Some(old) = self.pdf_highlights(req)?["notes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|note| {
                note["pdf-page"] == page
                    && note["pdf-quote"] == quote
                    && note["pdf-rectangles"] == rects
            })
        {
            return Ok(field(old, "id")?.into());
        }
        let key = id();
        let source_id = field(&source, "id")?;
        let blob = field(&source, "blob")?;
        let body = highlight_body(source_id, &key, page, quote);
        self.spaces
            .get_mut(field(&source, "space")?)
            .unwrap()
            .change(std::slice::from_ref(&key), |doc| {
                let note = workflow::create_note(doc, &key, "highlight", &body)?;
                note.insert("pdf-source", source_id)?;
                note.insert("pdf-blob", blob)?;
                note.insert("pdf-page", i64::from(page))?;
                note.insert("pdf-quote", quote)?;
                note.insert("pdf-rectangles", LoroValue::from(rects))?;
                Ok(())
            })?;
        Ok(key)
    }

    /// Reader settings are independent of the editable body and its revision.
    pub(crate) fn pdf_position(&mut self, req: &Value) -> Result<Value> {
        let source = self.pdf_source(req)?;
        let key = field(&source, "id")?;
        let blob = field(&source, "blob")?;
        let (space, map) = self.find(key)?;
        let space = space.to_owned();
        let record = |field: &str| match map.get(field) {
            Some(ValueOrContainer::Value(value)) => Some(Value::from(value)),
            _ => None,
        };
        let position = record(POSITION_FIELD);
        let notes = record(NOTES_FIELD);
        let updated_position = if req.get("page").is_some() || req.get("top").is_some() {
            let page = page_number(&req["page"]).ok_or("Invalid PDF page")?;
            let top = req["top"]
                .as_u64()
                .filter(|&top| top <= PAGE_UNITS)
                .ok_or("Invalid PDF page offset")?;
            Some(json!({"blob":blob,"page":page,"top":top}))
        } else {
            None
        };
        let updated_notes = req
            .get("notes-visible")
            .map(|value| {
                let visible = value.as_bool().ok_or("Invalid PDF notes visibility")?;
                Ok::<_, &str>(json!({"blob":blob,"visible":visible}))
            })
            .transpose()?;
        let change_position = updated_position
            .as_ref()
            .is_some_and(|value| Some(value) != position.as_ref());
        let change_notes = updated_notes
            .as_ref()
            .is_some_and(|value| Some(value) != notes.as_ref());
        if change_position || change_notes {
            self.spaces.get_mut(&space).unwrap().change(&[], |_| {
                if change_position {
                    map.insert(
                        POSITION_FIELD,
                        LoroValue::from(updated_position.clone().unwrap()),
                    )?;
                }
                if change_notes {
                    map.insert(NOTES_FIELD, LoroValue::from(updated_notes.clone().unwrap()))?;
                }
                Ok(())
            })?;
            self.generation += 1;
        }
        let chosen_position = updated_position.or(position).or_else(|| {
            // Preserve the position saved by earlier builds until the next reader save.
            let data = fs::read(self.root.join(LEGACY_POSITIONS)).ok()?;
            let mut legacy: BTreeMap<String, Value> = serde_json::from_slice(&data).ok()?;
            legacy.remove(key)
        });
        let position = chosen_position
            .filter(|record| record["blob"] == blob)
            .and_then(|record| {
                let page = page_number(&record["page"])?;
                let top = record["top"].as_u64().filter(|&top| top <= PAGE_UNITS)?;
                Some((page, top))
            })
            .unwrap_or((1, 0));
        let visible = updated_notes
            .or(notes)
            .filter(|record| record["blob"] == blob)
            .and_then(|record| record["visible"].as_bool())
            .unwrap_or(false);
        Ok(json!({"page":position.0,"top":position.1,"notes-visible":visible}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_is_a_searchable_note_with_its_own_lifecycle() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("library");
        let path = tmp.path().join("article.pdf");
        fs::write(&path, b"example PDF bytes")?;
        let mut db = Store::open(&root)?;
        let plan = db.plan_import(&json!({"path":path}))?;
        let pdf = db.import_file(plan.transfer()?)?;
        let source = field(&pdf, "id")?;
        let blob = field(&pdf, "blob")?;
        let space = field(&pdf, "space")?;
        let req = json!({"id":source,"blob":blob,"page":2,"quote":" A selected *passage* ",
            "rectangles":[[100_000,200_000,500_000,250_000],[100_000,255_000,300_000,300_000]]});
        let note = db.write("pdf_highlight", &req)?;
        let highlight = field(&note, "id")?;
        assert_eq!(note["kind"], "highlight");
        assert_eq!(note["space"], space);
        assert_eq!(note["inbox"], false);
        assert_eq!(note["pdf-quote"], "A selected *passage*");
        assert_eq!(note["pdf-rectangles"], req["rectangles"]);
        assert_eq!(note["links"], json!([source]));
        assert!(field(&note, "body")?.contains(&format!(
            "[[{source}#highlight-{highlight}|Show in PDF · page 2]]"
        )));
        assert_eq!(db.write("pdf_highlight", &req)?["id"], highlight);
        assert_eq!(
            db.queue(&json!({"kind":"highlight"}))?["notes"][0]["id"],
            highlight
        );

        let mut invalid = req.clone();
        invalid["rectangles"] = json!([[500_000, 100, 100_000, 200]]);
        assert!(db.write("pdf_highlight", &invalid).is_err());
        invalid = req.clone();
        invalid["blob"] = json!("different source version");
        assert!(db.write("pdf_highlight", &invalid).is_err());

        let copied = db.write("copy", &json!({"id":highlight}))?;
        let copy = field(&copied, "id")?;
        assert_ne!(copy, highlight);
        assert!(field(&copied, "body")?.contains(&format!("#highlight-{copy}")));
        db.write("update", &json!({"id":copy,"trashed":true}))?;
        assert_eq!(db.pdf_highlights(&req)?["notes"], json!([note]));

        db.write(
            "edit",
            &json!({"id":highlight,"body":"Personal commentary"}),
        )?;
        assert_eq!(
            db.list(&json!({"query":"passage"}))?["notes"][0]["id"],
            highlight
        );
        assert_eq!(
            db.list(&json!({"backlinks":source}))?["notes"][0]["id"],
            highlight
        );

        assert_eq!(
            db.pdf_position(&req_with_source(source, blob))?,
            json!({"page":1,"top":0,"notes-visible":false})
        );
        assert_eq!(
            db.pdf_position(&json!({"id":source,"blob":blob,"page":2,"top":200_000}))?,
            json!({"page":2,"top":200_000,"notes-visible":false})
        );
        assert_eq!(
            db.pdf_position(&json!({"id":source,"blob":blob,"notes-visible":true}))?,
            json!({"page":2,"top":200_000,"notes-visible":true})
        );
        assert_eq!(db.note(source)?, pdf);
        let copy = db.write("copy", &json!({"id":source}))?;
        assert_eq!(
            db.pdf_position(&req_with_source(field(&copy, "id")?, blob))?,
            json!({"page":1,"top":0,"notes-visible":false})
        );
        let other = db.create_space("Other")?;
        let dest = field(&other, "id")?;
        db.write("move", &json!({"id":highlight,"space":dest}))?;
        assert_eq!(db.pdf_highlights(&req)?["notes"][0]["id"], highlight);
        db.write("move", &json!({"id":source,"space":dest}))?;
        assert_eq!(db.pdf_highlights(&req)?["notes"][0]["id"], highlight);

        // A peer receives anchors and quotations before downloading the PDF.
        let mut peer = Store::open(&tmp.path().join("peer"))?;
        peer.add_space(dest, "Other", None)?;
        let delta = db.spaces[dest].delta(&peer.spaces[dest].version())?;
        peer.spaces.get_mut(dest).unwrap().merge(&delta)?;
        assert_eq!(peer.note(source)?["file-available"], false);
        assert_eq!(peer.pdf_highlights(&req)?["notes"][0]["id"], highlight);
        assert_eq!(
            peer.pdf_position(&req_with_source(source, blob))?,
            json!({"page":2,"top":200_000,"notes-visible":true})
        );

        db.write("update", &json!({"id":source,"trashed":true}))?;
        assert!(db.pdf_highlights(&req).is_err());
        assert_eq!(db.note(highlight)?["body"], "Personal commentary");
        db.write("update", &json!({"id":source,"trashed":false}))?;
        db.write("update", &json!({"id":highlight,"trashed":true}))?;
        assert_eq!(db.pdf_highlights(&req)?["notes"], json!([]));
        db.write("update", &json!({"id":highlight,"trashed":false}))?;

        drop(db);
        let mut db = Store::open(&root)?;
        assert_eq!(
            db.pdf_highlights(&req)?["notes"][0]["pdf-quote"],
            "A selected *passage*"
        );
        assert_eq!(
            db.pdf_position(&req_with_source(source, blob))?,
            json!({"page":2,"top":200_000,"notes-visible":true})
        );
        Ok(())
    }

    fn req_with_source(source: &str, blob: &str) -> Value {
        json!({"id":source,"blob":blob})
    }

    #[test]
    fn earlier_local_position_is_preserved_until_the_reader_saves() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("reading.pdf");
        fs::write(&path, b"example PDF bytes")?;
        let mut store = Store::open(&tmp.path().join("library"))?;
        let plan = store.plan_import(&json!({"path":path}))?;
        let note = store.import_file(plan.transfer()?)?;
        let key = field(&note, "id")?;
        let blob = field(&note, "blob")?;
        let legacy = BTreeMap::from([(key, json!({"blob":blob,"page":3,"top":400_000}))]);
        save(
            &store.root.join(LEGACY_POSITIONS),
            &serde_json::to_vec(&legacy)?,
        )?;
        assert_eq!(
            store.pdf_position(&req_with_source(key, blob))?,
            json!({"page":3,"top":400_000,"notes-visible":false})
        );
        assert_eq!(
            store.pdf_position(&json!({"id":key,"blob":blob,"notes-visible":true}))?,
            json!({"page":3,"top":400_000,"notes-visible":true})
        );
        assert!(
            store
                .pdf_position(
                    &json!({"id":key,"blob":blob,"page":5,"top":0,"notes-visible":"invalid"})
                )
                .is_err()
        );
        assert_eq!(
            store.pdf_position(&req_with_source(key, blob))?,
            json!({"page":3,"top":400_000,"notes-visible":true})
        );
        assert_eq!(
            store.pdf_position(&json!({"id":key,"blob":blob,"page":4,"top":200_000}))?,
            json!({"page":4,"top":200_000,"notes-visible":true})
        );
        assert_eq!(store.note(key)?, note);
        Ok(())
    }
}
