//! AI-tell catalog and tidy-structure detectors.
//! Mirrors `lib/ghostless/tells.py`.

use std::collections::{BTreeSet, HashSet};
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::text::strip_non_prose;

/// High-precision AI tells catalog (exact 62 entries from `lib/ghostless/tells.py`).
pub const AI_TELLS: &[&str] = &[
    "a testament to",
    "additionally",
    "akin",
    "at the end of the day",
    "beacon",
    "bolster",
    "bustling",
    "cannot be overstated",
    "cutting-edge",
    "deep dive",
    "delve",
    "delved",
    "delves",
    "delving",
    "elevate",
    "embark",
    "ever-evolving",
    "facilitate",
    "foster",
    "furthermore",
    "game-changer",
    "groundbreaking",
    "harness",
    "holistic",
    "in conclusion",
    "in the realm of",
    "in today's world",
    "interplay",
    "intricate",
    "it's important to note",
    "it's worth noting",
    "leverage",
    "meticulous",
    "moreover",
    "multifaceted",
    "myriad",
    "nestled",
    "overarching",
    "paradigm",
    "paving the way",
    "pivotal",
    "plays a crucial role",
    "plethora",
    "rapidly evolving",
    "realm",
    "rich tapestry",
    "robust",
    "seamless",
    "shed light on",
    "showcase",
    "showcasing",
    "streamline",
    "synergy",
    "tapestry",
    "testament",
    "the landscape of",
    "transformative",
    "underscore",
    "unpack",
    "utilize",
    "vibrant",
    "when it comes to",
];

/// A structural tell match inside a sentence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureHit {
    pub kind: String,
    pub excerpt: String,
}

struct TellPatterns {
    not_x_its_y: [Regex; 3],
    triplet: Regex,
    ordinal: Regex,
    sentence_split: FancyRegex,
    ordered_catalog: Vec<(&'static str, FancyRegex)>,
}

fn tell_patterns() -> &'static TellPatterns {
    static PATTERNS: OnceLock<TellPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let mut ordered: Vec<&'static str> = AI_TELLS.to_vec();
        ordered.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then_with(|| b.cmp(a)));
        let ordered_catalog = ordered
            .into_iter()
            .map(|tell| (tell, tell_pattern(tell)))
            .collect();

        TellPatterns {
            not_x_its_y: [
                Regex::new(r"(?i)\bit(?:'s| is)\s+not\b[^.!?\n]{0,90}?\bit(?:'s| is)\b").unwrap(),
                Regex::new(r"(?i)\b(?:this|that|it)\s+isn't\b[^.!?\n]{0,90}?\bit(?:'s| is)\b")
                    .unwrap(),
                Regex::new(
                    r"(?i)\bnot\s+(?:[A-Za-z]+(?:'[A-Za-z]+)?\s+){1,8}[A-Za-z]+(?:'[A-Za-z]+)?,\s*it(?:'s| is)\b",
                )
                .unwrap(),
            ],
            triplet: Regex::new(
                r"\b([A-Za-z][A-Za-z'-]{3,}),\s+([A-Za-z][A-Za-z'-]{3,}),\s+and\s+([A-Za-z][A-Za-z'-]{3,})\b",
            )
            .unwrap(),
            ordinal: Regex::new(
                r"(?i)\bfirst(?:ly)?,\s+[^.!?\n]{0,80}?\bsecond(?:ly)?,\s+[^.!?\n]{0,80}?\bthird(?:ly)?\b",
            )
            .unwrap(),
            sentence_split: FancyRegex::new(r"(?<=[.!?])\s+|\n+").unwrap(),
            ordered_catalog,
        }
    })
}

/// Build the case-insensitive ASCII-alphanumeric-bounded regex for a tell phrase.
pub fn tell_pattern(tell: &str) -> FancyRegex {
    let body = tell
        .split_whitespace()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\s+");
    let src = format!(r"(?i)(?<![A-Za-z0-9]){body}(?![A-Za-z0-9])");
    FancyRegex::new(&src).unwrap()
}

/// Count occurrences of `tell` in prose (after stripping non-prose scaffolding).
pub fn count_tell(text: &str, tell: &str) -> usize {
    let cleaned = strip_non_prose(text);
    tell_pattern(tell).find_iter(&cleaned).count()
}

/// Return `(absent, present)` catalog tells.
///
/// Longer tells claim their span first, so a phrase tell prevents its
/// shorter sub-tell from double-counting on the same span.
pub fn split_catalog(text: &str) -> (Vec<String>, Vec<String>) {
    let cleaned = strip_non_prose(text);
    if cleaned.trim().is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut occupied = vec![false; cleaned.len()];
    let mut present: Vec<String> = Vec::new();
    let mut found: HashSet<&str> = HashSet::new();

    for &(tell, ref pattern) in &tell_patterns().ordered_catalog {
        let mut count = 0usize;
        for matched in pattern.find_iter(&cleaned) {
            let m = matched.unwrap();
            if occupied[m.start()..m.end()].iter().any(|&used| used) {
                continue;
            }
            for slot in &mut occupied[m.start()..m.end()] {
                *slot = true;
            }
            count += 1;
        }
        if count > 0 {
            found.insert(tell);
            present.push(tell.to_string());
        }
    }

    let mut absent: Vec<String> = AI_TELLS
        .iter()
        .copied()
        .filter(|tell| !found.contains(tell))
        .map(str::to_string)
        .collect();
    present.sort();
    absent.sort();
    (absent, present)
}

/// Count banned tells in a draft. Longer matches consume their span first.
pub fn ban_hits<S: AsRef<str>>(text: &str, ban_list: &[S]) -> Vec<(String, usize)> {
    let cleaned = strip_non_prose(text);
    if cleaned.trim().is_empty() || ban_list.is_empty() {
        return Vec::new();
    }
    let mut occupied = vec![false; cleaned.len()];
    let mut hits: Vec<(String, usize)> = Vec::new();

    let unique: BTreeSet<&str> = ban_list.iter().map(AsRef::as_ref).collect();
    let mut ordered: Vec<&str> = unique.into_iter().collect();
    ordered.sort_by(|a, b| {
        b.chars()
            .count()
            .cmp(&a.chars().count())
            .then_with(|| b.cmp(a))
    });

    for tell in ordered {
        let mut count = 0usize;
        let pattern = tell_pattern(tell);
        for matched in pattern.find_iter(&cleaned) {
            let m = matched.unwrap();
            if occupied[m.start()..m.end()].iter().any(|&used| used) {
                continue;
            }
            for slot in &mut occupied[m.start()..m.end()] {
                *slot = true;
            }
            count += 1;
        }
        if count > 0 {
            hits.push((tell.to_string(), count));
        }
    }
    hits.sort();
    hits
}

/// Flag tidy frames (`not-x-its-y`, `triplet`, ordinal lists) in prose.
pub fn structural_tells(text: &str) -> Vec<StructureHit> {
    let pat = tell_patterns();
    let cleaned = strip_non_prose(text);
    let mut hits: Vec<StructureHit> = Vec::new();

    for sentence in split_fancy(&pat.sentence_split, &cleaned) {
        let region = sentence.trim();
        if region.is_empty() {
            continue;
        }
        for frame in &pat.not_x_its_y {
            if let Some(m) = frame.find(region) {
                hits.push(StructureHit {
                    kind: "not-x-its-y".to_string(),
                    excerpt: excerpt(region, m.start(), m.end()),
                });
                break;
            }
        }
        if let Some(m) = pat.triplet.find(region) {
            hits.push(StructureHit {
                kind: "triplet".to_string(),
                excerpt: m.as_str().to_string(),
            });
        }
        if let Some(m) = pat.ordinal.find(region) {
            hits.push(StructureHit {
                kind: "triplet".to_string(),
                excerpt: excerpt(region, m.start(), m.end()),
            });
        }
    }
    hits
}

fn split_fancy<'a>(pattern: &FancyRegex, text: &'a str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    for matched in pattern.find_iter(text) {
        let m = matched.unwrap();
        parts.push(&text[start..m.start()]);
        start = m.end();
    }
    parts.push(&text[start..]);
    parts
}

fn excerpt(text: &str, byte_start: usize, byte_end: usize) -> String {
    let char_start = text[..byte_start].chars().count();
    let char_end = text[..byte_end].chars().count();
    let chars: Vec<char> = text.chars().collect();
    let left = char_start.saturating_sub(12);
    let right = (char_end + 12).min(chars.len());
    let snippet = chars[left..right]
        .iter()
        .collect::<String>()
        .replace('\n', " ");
    let trimmed = snippet.trim();
    if trimmed.chars().count() > 160 {
        let prefix: String = trimmed.chars().take(157).collect();
        format!("{prefix}...")
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::measure;

    #[test]
    fn not_x_and_triplet_detectors() {
        let hits = structural_tells(
            "It's not a shortcut, it's a practice. The line was clear, concise, and compelling.",
        );
        let kinds: Vec<&str> = hits.iter().map(|h| h.kind.as_str()).collect();
        assert!(kinds.contains(&"not-x-its-y"));
        assert!(kinds.contains(&"triplet"));
        assert!(structural_tells("I bought milk, oats, and tea from the shop.").is_empty());
    }

    #[test]
    fn curly_apostrophes_match_tells_and_structural_frames() {
        let draft = "It\u{2019}s worth noting. It\u{2019}s not a note, it\u{2019}s a framework.";
        assert_eq!(
            ban_hits(draft, &["it's worth noting"]),
            vec![("it's worth noting".to_string(), 1)]
        );
        let hits = structural_tells(draft);
        assert!(hits.iter().any(|h| h.kind == "not-x-its-y"));
    }

    #[test]
    fn longer_phrase_consumes_span_first() {
        let (absent, present) = split_catalog("This rich tapestry works.");
        assert!(present.contains(&"rich tapestry".to_string()));
        assert!(!present.contains(&"tapestry".to_string()));
        assert!(absent.contains(&"tapestry".to_string()));

        assert_eq!(
            ban_hits("We delve into it.", &["delve", "delve into"]),
            vec![("delve into".to_string(), 1)]
        );
    }

    #[test]
    fn nlp_labels_fixture_matches_python_thresholds() {
        #[derive(Deserialize)]
        struct Case {
            id: String,
            text: String,
            sentences: Option<usize>,
            tells: Vec<String>,
        }

        let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/nlp-labels.json");
        let raw = std::fs::read_to_string(&fixture_path).unwrap();
        let cases: Vec<Case> = serde_json::from_str(&raw).unwrap();

        let mut expected: HashSet<(String, String)> = HashSet::new();
        let mut observed: HashSet<(String, String)> = HashSet::new();

        for case in cases {
            for kind in case.tells {
                expected.insert((case.id.clone(), kind));
            }
            for hit in structural_tells(&case.text) {
                observed.insert((case.id.clone(), hit.kind));
            }
            for (tell, _) in ban_hits(&case.text, &["delve", "delve into"]) {
                observed.insert((case.id.clone(), tell));
            }
            if let Some(expected_sentences) = case.sentences {
                assert_eq!(
                    measure(&case.text).sentences,
                    expected_sentences,
                    "case={}",
                    case.id
                );
            }
        }

        let correct = observed.intersection(&expected).count() as f64;
        assert!(correct / (observed.len().max(1) as f64) >= 0.80);
        assert!(correct / (expected.len() as f64) >= 0.90);
    }
}
