//! GitHub-compatible heading anchors.

use std::collections::{HashMap, HashSet};

/// Converts heading text to a GitHub-style anchor slug.
///
/// Mirrors the algorithm used by GitHub (`github-slugger`): lowercase, drop
/// everything except letters, numbers, marks, spaces, `-` and `_`, then turn
/// each space into `-`. Letters outside ASCII are kept.
#[must_use]
pub fn slugify(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() || is_combining_mark(c) => Some(c),
            _ => None,
        })
        .collect()
}

fn is_combining_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// Generates unique slugs for a sequence of headings, appending `-1`, `-2`,
/// ... to repeated slugs exactly like GitHub does.
#[derive(Debug, Default)]
pub struct Slugger {
    seen: HashSet<String>,
    counts: HashMap<String, usize>,
}

impl Slugger {
    /// Returns the unique slug for the next heading with `text`.
    pub fn slug(&mut self, text: &str) -> String {
        let base = slugify(text);
        let mut candidate = base.clone();
        if self.seen.contains(&candidate) {
            let count = self.counts.entry(base.clone()).or_insert(0);
            loop {
                *count += 1;
                candidate = format!("{base}-{count}");
                if !self.seen.contains(&candidate) {
                    break;
                }
            }
        }
        self.seen.insert(candidate.clone());
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_slugs() {
        assert_eq!(slugify("Considered Options"), "considered-options");
        assert_eq!(
            slugify("Pros and Cons of the Options"),
            "pros-and-cons-of-the-options"
        );
        assert_eq!(slugify("What's new? (v2.0)"), "whats-new-v20");
        assert_eq!(
            slugify("snake_case and kebab-case"),
            "snake_case-and-kebab-case"
        );
    }

    #[test]
    fn unicode_is_kept() {
        assert_eq!(slugify("Überblick über Größen"), "überblick-über-größen");
        assert_eq!(slugify("日本語 見出し"), "日本語-見出し");
        assert_eq!(slugify("Emoji 🚀 rocket"), "emoji--rocket");
    }

    #[test]
    fn duplicates_are_numbered() {
        let mut s = Slugger::default();
        assert_eq!(s.slug("Option"), "option");
        assert_eq!(s.slug("Option"), "option-1");
        assert_eq!(s.slug("Option"), "option-2");
    }

    #[test]
    fn duplicates_skip_existing_suffixes() {
        let mut s = Slugger::default();
        assert_eq!(s.slug("a-1"), "a-1");
        assert_eq!(s.slug("a"), "a");
        assert_eq!(s.slug("a"), "a-2");
    }
}
