//! Mechanical text measures. No model, no network.
//! Mirrors `lib/ghostless/text.py`.

use std::collections::HashSet;
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use icu_casemap::CaseMapper;
use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Serialize};

/// Sentence opener words tracked in voice rhythm metrics (exact order from Python).
pub const OPENERS: &[&str] = &["and", "but", "so"];

/// First-person singular tokens (lowercased/casefolded).
pub const I_TOKENS: &[&str] = &["i", "i'm", "i've", "i'd", "i'll"];

/// Function words dropped from signature phrases and edit-word lists.
/// Contractions and the pronoun "I" are intentionally absent: those are voice.
pub const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "but", "so", "or", "nor", "of", "to", "in", "on", "for", "with", "at",
    "by", "from", "as", "is", "are", "was", "were", "be", "been", "being", "it", "its", "this",
    "that", "these", "those", "you", "we", "they", "he", "she", "them", "his", "her", "my", "our",
    "your", "their", "me", "him", "us", "not", "no", "yes", "do", "did", "does", "have", "has",
    "had", "if", "then", "than", "too", "very", "just", "about", "into", "over", "after", "before",
    "out", "up", "down", "what", "when", "where", "who", "how", "why", "which", "while", "because",
    "can", "could", "would", "should", "will", "there", "here", "also", "only", "still", "such",
    "own", "same", "other",
];

const PLACEHOLDER: &str = "\u{0000}";

struct Patterns {
    word: Regex,
    first_word: Regex,
    alpha_only: Regex,
    sentence_end: FancyRegex,
    frontmatter: Regex,
    fence_open: Regex,
    html_comment: Regex,
    inline_code: FancyRegex,
    image_inline: Regex,
    image_ref: Regex,
    footnote_ref: Regex,
    ref_def_line: Regex,
    link_inline: Regex,
    link_ref: Regex,
    autolink: Regex,
    bare_url: Regex,
    html_tag: Regex,
    atx_heading: Regex,
    blockquote: Regex,
    list_marker: Regex,
    task_box: Regex,
    hr_star: Regex,
    hr_under: Regex,
    hr_dash: Regex,
    table_pipe: Regex,
    abbrev: Regex,
    decimal: FancyRegex,
    contraction: Regex,
    spaced_double: Regex,
    spaced_en: Regex,
    para_split: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        // Matches Python 3 `[^\W\d_]` (gc=L|Nl|No) and `\d` (gc=Nd) identically.
        word: Regex::new(
            r"[\p{L}\p{Nl}\p{No}]+(?:'[\p{L}\p{Nl}\p{No}]+)?|\p{Nd}+(?:\.\p{Nd}+)?",
        )
        .unwrap(),
        first_word: Regex::new(r"\A[\p{L}\p{Nl}\p{No}]+").unwrap(),
        alpha_only: Regex::new(r"\A\p{L}+\z").unwrap(),
        sentence_end: FancyRegex::new(r#"(?<=[.!?])["')\]\u201d\u2019]*\s+"#).unwrap(),
        frontmatter: Regex::new(r"(?s)\A---\n(.*?)\n---\n?").unwrap(),
        fence_open: Regex::new(r"^[ \t]*(`{3,}|~{3,})").unwrap(),
        html_comment: Regex::new(r"(?s)<!--.*?-->").unwrap(),
        inline_code: FancyRegex::new(r"(?<!`)(`+)(?!`)([^`\n]*?)\1(?!`)").unwrap(),
        image_inline: Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap(),
        image_ref: Regex::new(r"!\[[^\]]*\]\[[^\]]*\]").unwrap(),
        footnote_ref: Regex::new(r"\[\^[^\]]*\]").unwrap(),
        ref_def_line: Regex::new(r"(?m)^[ \t]{0,3}\[[^\]]+\]:[ \t]*\S.*$").unwrap(),
        link_inline: Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap(),
        link_ref: Regex::new(r"\[([^\]]+)\]\[[^\]]*\]").unwrap(),
        autolink: Regex::new(r"<[A-Za-z][A-Za-z0-9+.-]*:[^>]*>").unwrap(),
        bare_url: Regex::new(
            r"(?i)\b(?:https?://|mailto:|www\.)[^\s<>\[\]]*[^\s<>\[\].,;:!?]",
        )
        .unwrap(),
        html_tag: Regex::new(r"</?[A-Za-z][^<>]*>").unwrap(),
        atx_heading: Regex::new(r"(?m)^[ \t]{0,3}#{1,6}[ \t]+.*$").unwrap(),
        blockquote: Regex::new(r"(?m)^[ \t]{0,3}>[ \t]?").unwrap(),
        list_marker: Regex::new(r"(?m)^[ \t]{0,3}(?:[-*+]|\d{1,9}[.)])[ \t]+").unwrap(),
        task_box: Regex::new(r"(?m)^[ \t]{0,3}\[[ xX]\][ \t]+").unwrap(),
        hr_star: Regex::new(r"(?m)^[ \t]*(?:\*[ \t]*){3,}$").unwrap(),
        hr_under: Regex::new(r"(?m)^[ \t]*(?:_[ \t]*){3,}$").unwrap(),
        hr_dash: Regex::new(r"(?m)^[ \t]*(?:-[ \t]*){3,}$").unwrap(),
        table_pipe: Regex::new(r"[ \t]*\|[ \t]*").unwrap(),
        abbrev: Regex::new(
            r"(?i)\b(?:mr|mrs|ms|dr|prof|sr|jr|st|vs|etc|e\.g|i\.e|u\.s|u\.k)\.",
        )
        .unwrap(),
        decimal: FancyRegex::new(r"(?<=\p{Nd})\.(?=\p{Nd})").unwrap(),
        contraction: Regex::new(
            r"(?i)\A(?:[a-z]+n't|[a-z]+'(?:re|ve|ll|d|m)|(?:it|that|there|here|what|who|let|he|she|how|where|when|why)'s)\z",
        )
        .unwrap(),
        spaced_double: Regex::new(r"\s--\s").unwrap(),
        spaced_en: Regex::new(r"\s\u{2013}\s").unwrap(),
        para_split: Regex::new(r"\n\s*\n").unwrap(),
    })
}

fn stopword_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| STOPWORDS.iter().copied().collect())
}

fn i_token_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| I_TOKENS.iter().copied().collect())
}

/// Full Unicode case folding matching Python's `str.casefold()`.
pub fn casefold(text: &str) -> String {
    CaseMapper::new().fold_string(text).into_owned()
}

/// Mechanical measures computed from a single prose sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measured {
    pub words: usize,
    pub sentences: usize,
    pub sentence_lengths: Vec<usize>,
    pub sentence_tokens: Vec<Vec<String>>,
    pub contractions: usize,
    pub i_count: usize,
    pub em_dashes: usize,
    pub questions: usize,
    pub paragraph_lengths: Vec<usize>,
    pub openers: IndexMap<String, usize>,
}

/// Normalize line endings and curly quotes, and strip fenced code blocks.
pub fn normalize(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.replace(['\u{2019}', '\u{2018}'], "'");
    let text = text.replace(['\u{201c}', '\u{201d}'], "\"");
    strip_fences(&text)
}

/// Return simple `key: value` frontmatter and the body.
///
/// A missing or unclosed fence leaves the whole text as the body.
pub fn split_frontmatter(text: &str) -> (IndexMap<String, String>, String) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let pat = &patterns().frontmatter;
    let Some(caps) = pat.captures(&normalized) else {
        return (IndexMap::new(), normalized);
    };
    let full = caps.get(0).unwrap();
    let block = caps.get(1).unwrap().as_str();
    let mut meta = IndexMap::new();
    for line in block.split('\n') {
        if line.trim().is_empty() || !line.contains(':') {
            continue;
        }
        if let Some((raw_key, raw_val)) = line.split_once(':') {
            let key = raw_key.trim().to_lowercase();
            let value = raw_val
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string();
            if !key.is_empty() {
                meta.insert(key, value);
            }
        }
    }
    let body = normalized[full.end()..].to_string();
    (meta, body)
}

/// Drop frontmatter, HTML comments, and fenced/inline code, keeping headings and prose.
pub fn strip_code_and_comments(text: &str) -> String {
    let pat = patterns();
    let normalized = normalize(text);
    let no_fm = pat.frontmatter.replacen(&normalized, 1, "");
    let no_comments = pat.html_comment.replace_all(&no_fm, "");
    pat.inline_code.replace_all(&no_comments, "").into_owned()
}

/// Drop Markdown and HTML scaffolding so measures count prose, not layout.
pub fn strip_non_prose(text: &str) -> String {
    let pat = patterns();
    let mut s = strip_code_and_comments(text);
    s = pat.image_inline.replace_all(&s, "").into_owned();
    s = pat.image_ref.replace_all(&s, "").into_owned();
    s = pat.footnote_ref.replace_all(&s, "").into_owned();
    s = pat.ref_def_line.replace_all(&s, "").into_owned();
    // Nested brackets need a second pass: [a [b] c](url).
    for _ in 0..2 {
        s = pat.link_inline.replace_all(&s, "$1").into_owned();
        s = pat.link_ref.replace_all(&s, "$1").into_owned();
    }
    s = pat.autolink.replace_all(&s, "").into_owned();
    s = pat.bare_url.replace_all(&s, "").into_owned();
    s = pat.html_tag.replace_all(&s, "").into_owned();
    s = pat.atx_heading.replace_all(&s, "").into_owned();
    s = pat.blockquote.replace_all(&s, "").into_owned();
    s = pat.list_marker.replace_all(&s, "").into_owned();
    s = pat.task_box.replace_all(&s, "").into_owned();
    s = pat.hr_star.replace_all(&s, "").into_owned();
    s = pat.hr_under.replace_all(&s, "").into_owned();
    s = pat.hr_dash.replace_all(&s, "").into_owned();
    strip_table_lines(&s)
}

fn strip_fences(text: &str) -> String {
    let pat = &patterns().fence_open;
    let mut kept: Vec<&str> = Vec::new();
    let mut fence = String::new();
    for line in text.split('\n') {
        if !fence.is_empty() {
            let stripped = line.trim();
            let fence_char = fence.chars().next().unwrap();
            if stripped.starts_with(&fence) && stripped.trim_matches(fence_char).is_empty() {
                fence.clear();
            }
            continue;
        }
        if let Some(caps) = pat.captures(line) {
            fence = caps.get(1).unwrap().as_str().to_string();
            continue;
        }
        kept.push(line);
    }
    kept.join("\n")
}

fn strip_table_lines(text: &str) -> String {
    let pipe = &patterns().table_pipe;
    let mut kept: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let stripped = line.trim();
        if !stripped.is_empty() && is_table_rule(stripped) {
            continue;
        }
        if stripped.starts_with('|') || stripped.ends_with('|') {
            let replaced = pipe.replace_all(stripped.trim_matches('|'), "  ");
            kept.push(replaced.into_owned());
        } else {
            kept.push(line.to_string());
        }
    }
    kept.join("\n")
}

fn is_table_rule(stripped: &str) -> bool {
    if !stripped.contains('|') || !stripped.contains('-') {
        return false;
    }
    stripped
        .chars()
        .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn words_clean(cleaned: &str) -> Vec<String> {
    patterns()
        .word
        .find_iter(cleaned)
        .map(|m| m.as_str().to_string())
        .collect()
}

/// Extract words directly from already-cleaned text using `WORD_RE`.
pub fn raw_words(cleaned: &str) -> Vec<String> {
    words_clean(cleaned)
}

/// Extract prose words from raw text.
pub fn words(text: &str) -> Vec<String> {
    words_clean(&strip_non_prose(text))
}

/// Extract casefolded prose word tokens from raw text.
pub fn word_tokens(text: &str) -> Vec<String> {
    words(text).into_iter().map(|t| casefold(&t)).collect()
}

/// Return true if `token` is a recognized English contraction.
pub fn is_contraction(token: &str) -> bool {
    let folded = casefold(token);
    patterns().contraction.is_match(&folded)
}

fn count_em_dashes_clean(cleaned: &str) -> usize {
    let pat = patterns();
    let spaced_double = pat.spaced_double.find_iter(cleaned).count();
    let spaced_en = pat.spaced_en.find_iter(cleaned).count();
    cleaned.matches('\u{2014}').count() + spaced_double + spaced_en
}

/// Count em dashes (`—`, spaced `--`, and spaced `–`) in prose.
pub fn count_em_dashes(text: &str) -> usize {
    count_em_dashes_clean(&strip_non_prose(text))
}

fn paragraphs_clean(cleaned: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    for block in patterns().para_split.split(cleaned) {
        let stripped = block.trim();
        if stripped.is_empty() {
            continue;
        }
        let lines: Vec<&str> = stripped
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if !lines.is_empty() && lines.iter().all(|l| l.starts_with('#')) {
            continue;
        }
        blocks.push(stripped.to_string());
    }
    blocks
}

/// Split prose into non-empty paragraph blocks.
pub fn paragraphs(text: &str) -> Vec<String> {
    paragraphs_clean(&strip_non_prose(text))
}

fn split_sentences_clean(cleaned: &str) -> Vec<String> {
    let pat = patterns();
    let protected = pat
        .abbrev
        .replace_all(cleaned, |caps: &regex::Captures<'_>| {
            caps.get(0).unwrap().as_str().replace('.', PLACEHOLDER)
        });
    let protected = pat.decimal.replace_all(&protected, PLACEHOLDER);
    let stripped = protected.trim();

    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0usize;
    for matched in pat.sentence_end.find_iter(stripped) {
        let m = matched.unwrap();
        // Keep any closing quote or bracket attached to the sentence that just ended.
        let split_at = m.start() + m.as_str().trim_end().len();
        parts.push(&stripped[start..split_at]);
        start = m.end();
    }
    parts.push(&stripped[start..]);

    let mut sentences = Vec::new();
    for part in parts {
        let sentence = part.replace(PLACEHOLDER, ".");
        let trimmed = sentence.trim();
        if !trimmed.is_empty() {
            sentences.push(trimmed.to_string());
        }
    }
    sentences
}

/// Split prose into sentences while keeping abbreviations, decimals, and closing quotes intact.
pub fn split_sentences(text: &str) -> Vec<String> {
    split_sentences_clean(&strip_non_prose(text))
}

/// Return the casefolded first word of a sentence, skipping leading punctuation/quotes.
pub fn first_word(sentence: &str) -> String {
    let stripped = sentence.trim_start_matches(|c| {
        matches!(
            c,
            ' ' | '\t'
                | '"'
                | '\''
                | '`'
                | '\u{201c}'
                | '\u{201d}'
                | '\u{2018}'
                | '\u{2019}'
                | '('
                | '['
                | '{'
                | '<'
                | '-'
                | '\u{2013}'
                | '\u{2014}'
                | '*'
                | '\u{2022}'
        )
    });
    match patterns().first_word.find(stripped) {
        Some(m) => casefold(m.as_str()),
        None => String::new(),
    }
}

/// Words worth remembering when a writer adds or cuts them.
pub fn track_token(token: &str) -> bool {
    let folded = casefold(token);
    if folded == "i" || is_contraction(&folded) {
        return true;
    }
    if stopword_set().contains(folded.as_str()) || folded.chars().count() < 3 {
        return false;
    }
    patterns().alpha_only.is_match(&folded)
}

fn empty_openers() -> IndexMap<String, usize> {
    let mut map = IndexMap::with_capacity(OPENERS.len());
    for &name in OPENERS {
        map.insert(name.to_string(), 0);
    }
    map
}

/// Compute all mechanical text measures on `text`.
pub fn measure(text: &str) -> Measured {
    let body_owned = strip_non_prose(text);
    let body = body_owned.trim();
    if body.is_empty() {
        return Measured {
            words: 0,
            sentences: 0,
            sentence_lengths: Vec::new(),
            sentence_tokens: Vec::new(),
            contractions: 0,
            i_count: 0,
            em_dashes: 0,
            questions: 0,
            paragraph_lengths: Vec::new(),
            openers: empty_openers(),
        };
    }

    let mut sentence_lengths: Vec<usize> = Vec::new();
    let mut sentence_tokens: Vec<Vec<String>> = Vec::new();
    let mut contractions = 0usize;
    let mut i_count = 0usize;
    let mut questions = 0usize;
    let mut openers = empty_openers();
    let mut word_total = 0usize;
    let mut paragraph_lengths: Vec<usize> = Vec::new();
    let i_tokens = i_token_set();

    let mut blocks = paragraphs_clean(body);
    if blocks.is_empty() {
        blocks.push(body.to_string());
    }

    for block in &blocks {
        let block_words = words_clean(block);
        paragraph_lengths.push(block_words.len());
        for sentence in split_sentences_clean(block) {
            let tokens = words_clean(&sentence);
            if tokens.is_empty() {
                continue;
            }
            let folded: Vec<String> = tokens.iter().map(|t| casefold(t)).collect();
            sentence_lengths.push(tokens.len());
            word_total += tokens.len();
            contractions += folded.iter().filter(|t| is_contraction(t)).count();
            i_count += folded
                .iter()
                .filter(|t| i_tokens.contains(t.as_str()))
                .count();
            if sentence
                .trim_end_matches(|c| {
                    matches!(
                        c,
                        ' ' | '\t' | '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}'
                    )
                })
                .ends_with('?')
            {
                questions += 1;
            }
            let opener = first_word(&sentence);
            if let Some(slot) = openers.get_mut(&opener) {
                *slot += 1;
            }
            sentence_tokens.push(folded);
        }
    }

    Measured {
        words: word_total,
        sentences: sentence_lengths.len(),
        sentence_lengths,
        sentence_tokens,
        contractions,
        i_count,
        em_dashes: count_em_dashes_clean(body),
        questions,
        paragraph_lengths,
        openers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviation_and_decimal_stay_intact() {
        let sentences = split_sentences("Dr. Moss tried it. 3.14 is enough. Then she stopped.");
        assert_eq!(
            sentences,
            vec!["Dr. Moss tried it.", "3.14 is enough.", "Then she stopped."]
        );
    }

    #[test]
    fn measure_counts() {
        let text = "Dr. Moss tried it. I don't wait.\n\nAnd I'm done? So we stop.";
        let measured = measure(text);
        assert_eq!(measured.sentences, 4);
        assert_eq!(measured.sentence_lengths, vec![4, 3, 3, 3]);
        assert_eq!(measured.contractions, 2);
        assert_eq!(measured.i_count, 2);
        assert_eq!(measured.questions, 1);
        assert_eq!(measured.openers.get("and"), Some(&1));
        assert_eq!(measured.openers.get("but"), Some(&0));
        assert_eq!(measured.openers.get("so"), Some(&1));
        assert_eq!(measured.paragraph_lengths, vec![7, 6]);
        assert_eq!(measured.em_dashes, 0);
    }

    #[test]
    fn em_dash_forms() {
        assert_eq!(measure("Wait — now.").em_dashes, 1);
        assert_eq!(measure("Wait -- now.").em_dashes, 1);
        assert_eq!(measure("Wait – now.").em_dashes, 1);
        assert_eq!(measure("well-known").em_dashes, 0);
    }

    #[test]
    fn unicode_words_and_first_word_and_casefold() {
        assert_eq!(words("Café naïve résumé"), vec!["Café", "naïve", "résumé"]);
        assert_eq!(
            words("foo_bar Café—naïve"),
            vec!["foo", "bar", "Café", "naïve"]
        );
        assert_eq!(first_word("Café helps."), "café");
        assert_eq!(first_word("\"Éclair?\""), "éclair");
        assert_eq!(first_word("..."), "");
        assert_eq!(casefold("Straße"), "strasse");
        assert_eq!(words("a\u{0301}b"), vec!["a", "b"]);
    }

    #[test]
    fn quoted_sentences_and_questions_and_punctuation_only() {
        assert_eq!(
            split_sentences("\"First one.\" Second one."),
            vec!["\"First one.\"", "Second one."]
        );
        assert_eq!(
            split_sentences("(\"First one.\") [Second one!] Third."),
            vec!["(\"First one.\")", "[Second one!]", "Third."]
        );

        let measured = measure("\"Why now?\" (Really?)");
        assert_eq!(measured.sentences, 2);
        assert_eq!(measured.questions, 2);

        let mixed = measure("She asked, \"Why now?\" Then [Really?] And yes.");
        assert_eq!(mixed.sentences, 3);
        assert_eq!(mixed.questions, 2);

        for text in ["?", "...", "?!", "—"] {
            let m = measure(text);
            assert!(m.sentence_lengths.is_empty(), "{text}");
            assert!(m.sentence_tokens.is_empty(), "{text}");
            assert_eq!(m.sentences, 0, "{text}");
            assert_eq!(m.words, 0, "{text}");
            assert_eq!(m.questions, 0, "{text}");
        }
    }

    #[test]
    fn contractions_and_stopwords_and_track_token() {
        for tok in [
            "he's", "she's", "how's", "where's", "when's", "why's", "He's", "Why's",
        ] {
            assert!(is_contraction(tok), "{tok}");
        }
        for tok in ["Frank's", "desk's", "writer's", "café's"] {
            assert!(!is_contraction(tok), "{tok}");
        }
        assert_eq!(
            measure("He's late, and Frank's coffee is cold.").contractions,
            1
        );

        assert!(STOPWORDS.contains(&"of"));
        assert!(STOPWORDS.contains(&"that"));
        assert!(STOPWORDS.contains(&"this"));
        assert!(!STOPWORDS.contains(&"i"));
        assert!(!STOPWORDS.contains(&"don't"));

        assert!(track_token("I"));
        assert!(track_token("don't"));
        assert!(!track_token("the"));
        assert!(!track_token("go"));
        assert!(!track_token("1234"));
        assert!(track_token("café"));
    }

    #[test]
    fn corpus_cleanup_and_markdown_scaffolding() {
        let prose = "I don't wait. And I'm done.\n\nSo we stop.";
        assert_eq!(strip_non_prose(prose), normalize(prose));
        let measured = measure(prose);
        assert_eq!(measured.words, 9);
        assert_eq!(measured.sentence_lengths, vec![3, 3, 3]);
        assert_eq!(measured.paragraph_lengths, vec![6, 3]);

        let md = "\
---
section: notes
sample: invented
---

# Title

See [the notes](https://example.com/notes?x=1) and ![a photo](img.png).

```python
print(\"code here\")
```

Some `inline code` stays out.

- bullet one
- bullet two

> A quoted line.

| a | b |
| --- | --- |
| one | two |

---
";
        assert_eq!(
            words(md),
            vec![
                "See", "the", "notes", "and", "Some", "stays", "out", "bullet", "one", "bullet",
                "two", "A", "quoted", "line", "a", "b", "one", "two",
            ]
        );
        let m = measure(md);
        assert_eq!(m.words, 18);
        assert_eq!(m.paragraph_lengths, vec![4, 3, 4, 3, 4]);

        assert_eq!(words("Before.\n\n~~~\ncode words here"), vec!["Before"]);
        assert_eq!(words("Before.\n\n```\ncode words here"), vec!["Before"]);

        let linked = measure("Read [this essay](https://example.com/a/b) now.");
        assert_eq!(linked.words, 4);
        assert_eq!(linked.sentence_lengths, vec![4]);

        assert_eq!(
            words("---\nsection: notes\n---\nOnly these words."),
            vec!["Only", "these", "words"]
        );

        let nested_fence = "````markdown\n```python\ndelve()\n```\n````\nReal prose.";
        assert_eq!(strip_non_prose(nested_fence).trim(), "Real prose.");
        assert_eq!(words(nested_fence), vec!["Real", "prose"]);
    }

    #[test]
    fn split_frontmatter_handles_crlf_and_quotes() {
        let (meta, body) =
            split_frontmatter("---\r\nSection: \"notes\"\r\ntier: 'gold'\r\n---\r\nBody line.");
        assert_eq!(meta.get("section").map(String::as_str), Some("notes"));
        assert_eq!(meta.get("tier").map(String::as_str), Some("gold"));
        assert_eq!(body, "Body line.");

        let (empty, unclosed) = split_frontmatter("---\nsection: notes\nNo closing fence");
        assert!(empty.is_empty());
        assert_eq!(unclosed, "---\nsection: notes\nNo closing fence");
    }
}
