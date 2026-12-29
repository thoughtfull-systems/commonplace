//! Scope and bound the two read-only note tools. Neither accepts a space
//! override, a filesystem path, a request operation or an arbitrary URL.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Source {
    Note(Passage),
    Web {
        title: String,
        url: String,
        domain: String,
    },
}

impl Source {
    pub(super) fn note_id(&self) -> Option<&str> {
        match self {
            Self::Note(note) => Some(&note.id),
            Self::Web { .. } => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Passage {
    pub id: String,
    pub title: String,
    excerpt: String,
    pub jump: Option<String>,
    page: Option<u64>,
    start: usize,
}

impl Store {
    // Check access without loading the body just to identify the open note.
    pub(super) fn chat_target(&self, settings: &Settings, key: &str) -> Result<(&str, LoroMap)> {
        let (space, map) = self.find(key)?;
        if !settings.spaces.contains(space)
            || matches!(
                map.get("trashed"),
                Some(ValueOrContainer::Value(LoroValue::Bool(true)))
            )
            || string(&map, "owner").is_some()
        {
            return Err("Note unavailable".into());
        }
        Ok((space, map))
    }

    pub(super) fn chat_note(&self, settings: &Settings, key: &str) -> Result<Value> {
        let (space, map) = self.chat_target(settings, key)?;
        Ok(read_note(&map, space, key))
    }

    pub(super) fn chat_search(
        &self,
        settings: &Settings,
        text: &str,
        limit: usize,
    ) -> Result<Vec<Value>> {
        let mut notes = vec![];
        if text.len() > 512 {
            return Err("Use a shorter search phrase".into());
        }
        for space in &settings.spaces {
            let Some(library) = self.spaces.get(space) else {
                continue;
            };
            for key in library.matching_ids(text)? {
                if let Ok(note) = self.chat_note(settings, &key)
                    && note["space"] == *space
                {
                    notes.push(note);
                    if notes.len() >= limit {
                        return Ok(notes);
                    }
                }
            }
        }
        Ok(notes)
    }
}

fn playback(text: &str) -> Option<String> {
    let prefix = "https://www.youtube.com/watch?v=";
    let (_, link) = text.rsplit_once(prefix)?;
    let (video, rest) = link.split_once("&t=")?;
    let seconds = rest.split_once(')')?.0.parse::<u32>().ok()?;
    if video.is_empty()
        || video.len() > 64
        || !video
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return None;
    }
    Some(format!("{prefix}{video}&t={seconds}"))
}

fn passage(note: &Value, query: &str, offset: usize, length: usize) -> Result<Passage> {
    let text = field(note, "body")?;
    let mut start = text.floor_char_boundary(offset.min(text.len()));
    let mut jump = None;
    if !query.trim().is_empty() {
        // Keep byte positions in the original string even for case folding
        // that changes the number of bytes in a character.
        let term = query.split_whitespace().max_by_key(|s| s.len()).unwrap();
        let needle = term.to_lowercase();
        if let Some((at, _)) = text[start..]
            .split_inclusive('\n')
            .scan(start, |pos, line| {
                let at = *pos;
                *pos += line.len();
                Some((at, line))
            })
            .find(|(_, line)| line.to_lowercase().contains(&needle))
        {
            let line = &text[at..].split('\n').next().unwrap_or_default();
            let hit = at
                + line
                    .to_ascii_lowercase()
                    .find(&term.to_ascii_lowercase())
                    .unwrap_or(0);
            start = text.floor_char_boundary(hit.saturating_sub(length / 4).max(start));
            if note["kind"] == "article" {
                jump = playback(&text[..at + line.len()]);
            }
        }
    }
    let end = text.floor_char_boundary((start + length).min(text.len()));
    let mut excerpt = text[start..end].to_owned();
    if end < text.len() {
        excerpt.push_str(&format!("\n[More at byte {end}]"));
    }
    if let Some(quote) = note["pdf-quote"].as_str() {
        excerpt.push_str("\nHighlight: ");
        excerpt.extend(quote.chars().take(2048));
    }
    if let Some(url) = note["source-url"].as_str() {
        excerpt.push_str("\nOriginal: ");
        excerpt.extend(url.chars().take(512));
    }
    Ok(Passage {
        id: field(note, "id")?.into(),
        title: field(note, "title")?.chars().take(160).collect(),
        excerpt,
        start,
        page: note["pdf-page"].as_u64(),
        jump,
    })
}

impl Turn {
    pub(super) fn register(&mut self, source: Source) -> Result<usize> {
        let existing = self
            .sources
            .iter()
            .position(|other| match (&source, other) {
                (Source::Note(a), Source::Note(b)) => a.id == b.id && a.excerpt == b.excerpt,
                (Source::Web { url: a, .. }, Source::Web { url: b, .. }) => a == b,
                _ => false,
            });
        if let Some(index) = existing {
            return Ok(index + 1);
        }
        if self.sources.len() >= 24 {
            return Err("Source limit reached. Answer with existing evidence.".into());
        }
        self.sources.push(source);
        Ok(self.sources.len())
    }

    pub(super) fn cite(
        &mut self,
        note: &Value,
        query: &str,
        start: usize,
        length: usize,
    ) -> Result<Value> {
        let source = passage(note, query, start, length)?;
        let number = self.register(Source::Note(source))?;
        Ok(json!({"citation":number,"passage":self.sources[number-1]}))
    }

    pub(super) fn tool(
        &mut self,
        db: &Store,
        settings: &Settings,
        name: &str,
        args: &str,
    ) -> Result<Value> {
        if args.len() > 2048 {
            return Err("Tool arguments too long".into());
        }
        let req: Value = serde_json::from_str(args)?;
        match name {
            "search_notes" => {
                let query = field(&req, "query")?.trim();
                if query.is_empty() {
                    return Err("Provide a nonempty search term".into());
                }
                let notes = db.chat_search(settings, query, 5)?;
                Ok(Value::Array(
                    notes
                        .iter()
                        .map(|note| self.cite(note, query, 0, 900))
                        .collect::<Result<_>>()?,
                ))
            }
            "read_note" => {
                let note = db.chat_note(settings, field(&req, "id")?)?;
                let offset = req["offset"].as_u64().unwrap_or(0) as usize;
                self.cite(&note, req["query"].as_str().unwrap_or(""), offset, 6000)
            }
            _ => Err("Unknown note tool".into()),
        }
    }
}
