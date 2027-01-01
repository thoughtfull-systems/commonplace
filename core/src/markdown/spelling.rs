//! Zibaldone's offline spell checker. Ranges refer to bytes in the editable source.
use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use super::{
    body,
    editing::{Style, spans},
};
use pulldown_cmark::{Event, LinkType, Parser, Tag};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

pub fn base_dictionary() -> &'static Dictionary {
    static BASE: OnceLock<Dictionary> = OnceLock::new();
    BASE.get_or_init(|| {
        Dictionary::new(
            include_str!("../../assets/spelling/en_US.aff"),
            include_str!("../../assets/spelling/en_US.dic"),
        )
        .expect("packaged en_US dictionary")
    })
}

/// The base dictionary, shared by editors. Each check also takes the note's own accepted words.
pub struct Dictionary(spellbook::Dictionary);

impl Dictionary {
    pub fn new(
        affix: &str,
        words: &str,
    ) -> std::result::Result<Self, spellbook::ParseDictionaryError> {
        spellbook::Dictionary::new(affix, words).map(Self)
    }

    /// Misspellings in source order, excluding Markdown syntax and non-prose.
    pub fn misspellings(&self, text: &str, accepted: &HashSet<String>) -> Vec<Range<usize>> {
        word_ranges(text)
            .into_iter()
            .filter(|range| {
                let word = &text[range.clone()];
                !accepted.contains(&key(word)) && !self.0.check(&normalized(word))
            })
            .collect()
    }

    pub fn suggestions(&self, word: &str) -> Vec<String> {
        let mut suggestions = Vec::new();
        self.0.suggest(&normalized(word), &mut suggestions);
        suggestions
    }
}

/// Keeps checked words outside a text edit at their new byte offsets until the next check.
pub fn retain_misspellings(misspellings: &mut Vec<Range<usize>>, before: &str, after: &str) {
    if misspellings.is_empty() || before == after {
        return;
    }
    let start: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let suffix: usize = before[start..]
        .chars()
        .rev()
        .zip(after[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    let old_end = before.len() - suffix;
    let new_end = after.len() - suffix;

    // Word boundaries can change just outside the edit, such as when two words join.
    let around = |at: usize| {
        let left = after[..at]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default();
        let right = after[at..]
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default();
        at - left.len()..at + right.len()
    };
    let left = around(start);
    let right = around(new_end);
    misspellings.retain_mut(|word| {
        let segment = if word.end <= start {
            &left
        } else if word.start >= old_end {
            *word = new_end + (word.start - old_end)..new_end + (word.end - old_end);
            &right
        } else {
            return false;
        };
        word.end <= segment.start
            || word.start >= segment.end
            || after[segment.clone()]
                .unicode_word_indices()
                .any(|(at, text)| {
                    let start = segment.start + at;
                    *word == (start..start + text.len())
                })
    });
}

fn normalized(word: &str) -> String {
    word.replace('’', "'").nfc().collect()
}

pub(crate) fn key(word: &str) -> String {
    normalized(word).to_lowercase().nfc().collect()
}

pub(crate) fn words_in_body(body: &str) -> Vec<String> {
    body.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .skip(1)
        .filter_map(word_key)
        .collect()
}

pub(crate) fn word_key(word: &str) -> Option<String> {
    (is_word(word) && word.unicode_words().next() == Some(word)).then(|| key(word))
}

fn is_word(word: &str) -> bool {
    word.chars().any(char::is_alphabetic) && !word.chars().any(|c| c.is_numeric() || c == '_')
}

fn word_ranges(text: &str) -> Vec<Range<usize>> {
    let mut excluded = Vec::new();
    for span in spans(text) {
        if matches!(
            span.style,
            Style::Checkbox(_) | Style::Code | Style::CodeBlock | Style::Math
        ) || (span.style == Style::Link && span.syntax.is_empty())
        {
            excluded.push(span.range);
        } else {
            excluded.extend(span.syntax);
        }
    }
    let parser = Parser::new_ext(text, body::options());
    excluded.extend(
        parser
            .reference_definitions()
            .iter()
            .map(|(_, def)| def.span.clone()),
    );
    excluded.extend(
        parser
            .into_offset_iter()
            .filter_map(|(event, range)| match event {
                Event::Start(
                    Tag::HtmlBlock
                    | Tag::Image { .. }
                    | Tag::Link {
                        link_type: LinkType::Autolink | LinkType::Email,
                        ..
                    },
                )
                | Event::InlineHtml(_)
                | Event::TaskListMarker(_) => Some(range),
                _ => None,
            }),
    );
    excluded.extend(
        body::wikilinks(text)
            .into_iter()
            .filter(|link| link.embed)
            .map(|l| l.range),
    );

    excluded.sort_unstable_by_key(|range| range.start);
    let mut words = Vec::new();
    let mut start = 0;
    for range in excluded
        .into_iter()
        .chain(std::iter::once(text.len()..text.len()))
    {
        if range.start > start {
            let mut offset = start;
            for part in text[start..range.start].split_inclusive(char::is_whitespace) {
                // Bare addresses in prose don't always become Markdown links.
                if !is_address(part.trim()) {
                    words.extend(part.unicode_word_indices().filter_map(|(i, word)| {
                        is_word(word).then_some(offset + i..offset + i + word.len())
                    }));
                }
                offset += part.len();
            }
        }
        start = start.max(range.end);
    }
    words
}

fn is_address(part: &str) -> bool {
    let trimmed = part.trim_matches(['(', ')', '[', ']', '<', '>', '"', '\'']);
    trimmed.contains("://")
        || trimmed.starts_with("www.")
        || trimmed.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty() && domain.trim_end_matches('.').contains('.')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_editable_words_and_leaves_out_markdown_and_addresses() {
        let id = "01k97krzh1fcx9rk9fhsgt1de7";
        let text = format!(
            "# Héading\n- [x] **mistake** `snippet` $equation$\n\n\
            [label](https://address.test) [[{id}|words]] ![[{id}|embed]]\n\
            [reference][id] <me@example.com> https://example.com me@example.com\n\n\
            [id]: /location \"title\"\n\n\
            ```lang\nblock\n```\n\nrock’n’roll and don't"
        );
        let words: Vec<_> = word_ranges(&text)
            .into_iter()
            .map(|range| &text[range])
            .collect();
        assert_eq!(
            words,
            [
                "Héading",
                "mistake",
                "label",
                "words",
                "reference",
                "rock’n’roll",
                "and",
                "don't"
            ]
        );
    }

    #[test]
    fn keeps_marks_at_utf8_offsets_and_drops_words_joined_by_an_edit() {
        let before = "wróng’ érrör and mistke";
        let mut marks = vec![0..6, 10..17, 22..28];
        let after = "wróng’érrör and mistke";
        retain_misspellings(&mut marks, before, after);
        assert_eq!(marks, std::slice::from_ref(&(21..27)));

        let before = "wróng’érrör 🚀 mistke";
        let mut marks = vec![0..16, 22..28];
        let after = "wróng’érrör 🛰 mistke";
        retain_misspellings(&mut marks, before, after);
        assert_eq!(marks, [0..16, 22..28]);
    }
}
