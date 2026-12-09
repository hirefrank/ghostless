//! Writer-confirmed yes/no checks saved from a real edit.
//! Mirrors `lib/ghostless/checks.py`.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::difflib::{Opcode, SequenceMatcher};
use crate::error::CoreError;
use crate::io::{atomic_write_json, py_repr_str, sha256_text, utc_now_iso};
use crate::project::sorted_gold_metas;
use crate::schema::ChecksSummary;
use crate::tells::AI_TELLS;
use crate::text::{STOPWORDS, casefold, normalize, raw_words, strip_non_prose, word_tokens};

pub const MAX_CHECK_CHARS: usize = 400;
pub const MAX_SPAN_CHARS: usize = 120;
pub const MAX_SPAN_TOKENS: usize = 12;

pub const MECHANICAL_PHRASES: &[&str] = &[
    "sentence length",
    "median sentence",
    "contraction",
    "em dash",
    "em-dash",
    "per 1k",
    "per 1,000",
    "opener share",
    "paragraph length",
    "ban list",
    "first-person",
    "questions per",
    "sentence share",
    "and/but/so",
];

const TRAILING_PUNCT: &[char] = &['.', ',', ';', ':', '!', '?'];

fn quote_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"["\u{201c}]([^"\u{201c}\u{201d}\n]{2,})["\u{201d}]"#).unwrap())
}

fn heading_mark_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^[ \t]{0,3}#{1,6}[ \t]+").unwrap())
}

fn slug_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^a-z0-9]+").unwrap())
}

fn tells_set() -> &'static HashSet<String> {
    static SET: OnceLock<HashSet<String>> = OnceLock::new();
    SET.get_or_init(|| AI_TELLS.iter().map(|t| casefold(t)).collect())
}

#[derive(Debug, Clone)]
pub struct ChecksState {
    pub confirmed: IndexMap<String, Map<String, Value>>,
    pub rejected: IndexMap<String, Map<String, Value>>,
}

impl Default for ChecksState {
    fn default() -> Self {
        Self::new()
    }
}

impl ChecksState {
    pub fn new() -> Self {
        Self {
            confirmed: IndexMap::new(),
            rejected: IndexMap::new(),
        }
    }
}

/// Stable id for one check sentence.
pub fn check_id(text: &str) -> String {
    let normalized = casefold(
        &normalize(text)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    );
    let slug_raw = slug_re().replace_all(&normalized, "-");
    let mut slug = slug_raw.trim_matches('-').to_string();
    let digest = &sha256_text(&normalized)[..6];
    if slug.chars().count() > 40 {
        let prefix: String = slug.chars().take(40).collect();
        slug = prefix.trim_end_matches('-').to_string();
    }
    if slug.is_empty() {
        slug = "text".to_string();
    }
    format!("check:{slug}-{digest}")
}

/// The metric phrase this check restates, if it restates one.
pub fn mechanical_overlap(text: &str) -> Option<&'static str> {
    let folded = casefold(&normalize(text));
    MECHANICAL_PHRASES
        .iter()
        .copied()
        .find(|&phrase| folded.contains(phrase))
}

/// Read `checks.json`. A missing file means no decisions yet.
pub fn load_checks(root: &Path) -> Result<ChecksState, CoreError> {
    let path = root.join("checks.json");
    let mut state = ChecksState::new();
    if !path.is_file() {
        return Ok(state);
    }
    let raw = fs::read_to_string(&path)?;
    let data: Value = serde_json::from_str(&raw)
        .map_err(|exc| CoreError::project(format!("{}: {exc}", path.display())))?;
    let Some(obj) = data.as_object() else {
        return Err(CoreError::project(format!(
            "{} must be an object.",
            path.display()
        )));
    };
    if let Some(val) = obj.get("confirmed")
        && !val.is_null()
    {
        let Some(map) = val.as_object() else {
            return Err(CoreError::project(format!(
                "{}: confirmed must be an object.",
                path.display()
            )));
        };
        for (k, v) in map {
            state
                .confirmed
                .insert(k.clone(), v.as_object().cloned().unwrap_or_default());
        }
    }
    if let Some(val) = obj.get("rejected")
        && !val.is_null()
    {
        let Some(map) = val.as_object() else {
            return Err(CoreError::project(format!(
                "{}: rejected must be an object.",
                path.display()
            )));
        };
        for (k, v) in map {
            state
                .rejected
                .insert(k.clone(), v.as_object().cloned().unwrap_or_default());
        }
    }
    Ok(state)
}

/// Write `checks.json` atomically.
pub fn save_checks(root: &Path, state: &ChecksState) -> Result<(), CoreError> {
    let path = root.join("checks.json");
    let mut confirmed_map = Map::new();
    for (k, v) in &state.confirmed {
        confirmed_map.insert(k.clone(), Value::Object(v.clone()));
    }
    let mut rejected_map = Map::new();
    for (k, v) in &state.rejected {
        rejected_map.insert(k.clone(), Value::Object(v.clone()));
    }
    let payload = json!({
        "kind": "ghostless-checks",
        "version": 1,
        "confirmed": Value::Object(confirmed_map),
        "rejected": Value::Object(rejected_map),
    });
    atomic_write_json(&path, &payload, true, false)
}

/// Turn writer sentences into pending checks, or refuse them.
pub fn prepare_checks(
    root: &Path,
    before: &str,
    after: &str,
    texts: &[String],
) -> Result<Vec<Map<String, Value>>, CoreError> {
    let state = load_checks(root)?;
    let mut prepared = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for raw in texts {
        let cleaned = raw.trim();
        if cleaned.is_empty() {
            return Err(CoreError::project("A check cannot be empty."));
        }
        if cleaned.contains('\n') || cleaned.chars().count() > MAX_CHECK_CHARS {
            return Err(CoreError::project(
                "A check is one sentence from the edit, not a draft and not a list.",
            ));
        }
        if let Some(overlap) = mechanical_overlap(cleaned) {
            return Err(CoreError::project(format!(
                "This check restates {}, which judge already scores. Save a judgment those counts cannot see.",
                py_repr_str(overlap)
            )));
        }
        let identifier = check_id(cleaned);
        if !seen.insert(identifier.clone()) {
            return Err(CoreError::project(format!("Duplicate check: {cleaned}")));
        }
        if state.rejected.contains_key(&identifier) {
            return Err(CoreError::project(format!(
                "{identifier} was rejected and stays rejected. A later edit does not bring it back."
            )));
        }
        if let Some(confirmed) = state.confirmed.get(&identifier) {
            let mut item = confirmed.clone();
            item.insert("id".into(), Value::String(identifier));
            item.insert("status".into(), Value::String("confirmed".into()));
            item.insert("reused".into(), Value::Bool(true));
            prepared.push(item);
            continue;
        }
        if let Some(existing) = find_pending(root, &identifier) {
            let mut item = existing;
            item.insert("status".into(), Value::String("pending".into()));
            item.insert("reused".into(), Value::Bool(true));
            prepared.push(item);
            continue;
        }
        let (span, polarity) = witness_for(cleaned, before, after)?;
        let mut item = Map::new();
        item.insert("id".into(), Value::String(identifier));
        item.insert("text".into(), Value::String(cleaned.to_string()));
        item.insert("span".into(), Value::String(span));
        item.insert("polarity".into(), Value::String(polarity));
        item.insert("status".into(), Value::String("pending".into()));
        item.insert("reused".into(), Value::Bool(false));
        prepared.push(item);
    }
    Ok(prepared)
}

pub fn stored_check(item: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["id", "text", "span", "polarity"] {
        if let Some(val) = item.get(key) {
            out.insert(key.to_string(), val.clone());
        }
    }
    out
}

pub fn new_pair_checks(prepared: &[Map<String, Value>]) -> Vec<Map<String, Value>> {
    prepared
        .iter()
        .filter(|item| {
            item.get("status").and_then(Value::as_str) == Some("pending")
                && !item.get("reused").and_then(Value::as_bool).unwrap_or(false)
        })
        .map(stored_check)
        .collect()
}

/// Attach checks to an existing learned pair.
pub fn write_pair_checks(
    root: &Path,
    slug: &str,
    texts: &[String],
) -> Result<Vec<Map<String, Value>>, CoreError> {
    let folder = root.join("gold").join(slug);
    let meta_path = folder.join("meta.json");
    let before_path = folder.join("before.md");
    let after_path = folder.join("after.md");
    if !meta_path.is_file() || !before_path.is_file() || !after_path.is_file() {
        return Err(CoreError::project(format!(
            "No learned pair at gold/{slug}."
        )));
    }
    let meta_raw = fs::read_to_string(&meta_path)?;
    let mut meta_val: Value = serde_json::from_str(&meta_raw)
        .map_err(|exc| CoreError::project(format!("{}: {exc}", meta_path.display())))?;
    let Some(meta) = meta_val.as_object_mut() else {
        return Err(CoreError::project(format!(
            "{} must be an object.",
            meta_path.display()
        )));
    };
    let before = fs::read_to_string(&before_path)?;
    let after = fs::read_to_string(&after_path)?;
    let prepared = prepare_checks(root, &before, &after, texts)?;
    let fresh = new_pair_checks(&prepared);
    if !fresh.is_empty() {
        let mut merged: Vec<Map<String, Value>> = meta
            .get("checks")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_object).cloned().collect())
            .unwrap_or_default();
        let known: HashSet<String> = merged
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        for item in fresh {
            let id = item.get("id").and_then(Value::as_str).unwrap_or("");
            if !known.contains(id) {
                merged.push(item);
            }
        }
        meta.insert(
            "checks".into(),
            Value::Array(merged.into_iter().map(Value::Object).collect()),
        );
        atomic_write_json(&meta_path, &meta_val, false, false)?;
    }
    Ok(prepared)
}

/// Make a saved check active.
pub fn confirm_check(
    root: &Path,
    token: &str,
    section: Option<&str>,
    clear_section: bool,
) -> Result<Map<String, Value>, CoreError> {
    let mut state = load_checks(root)?;
    let identifier = resolve_check_id(root, token)?;
    let Some(proposal) = proposal_for(root, &state, &identifier) else {
        return Err(CoreError::project(format!(
            "No check {token}. Save one from an edit with \
             `ghostless learn --check` or `ghostless checks add <slug> --text`."
        )));
    };
    if clear_section && section.is_some() {
        return Err(CoreError::project(
            "--global cannot be combined with --section.",
        ));
    }
    let mut checked = if clear_section {
        None
    } else {
        checked_section(section)?
    };
    if checked.is_none() && !clear_section {
        checked = proposal
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }

    let mut record = Map::new();
    record.insert("at".into(), Value::String(utc_now_iso()));
    record.insert(
        "text".into(),
        proposal.get("text").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "span".into(),
        proposal.get("span").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "polarity".into(),
        proposal.get("polarity").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "pair".into(),
        proposal.get("pair").cloned().unwrap_or(Value::Null),
    );
    record.insert("section".into(), checked.map_or(Value::Null, Value::String));

    state.confirmed.insert(identifier.clone(), record.clone());
    state.rejected.shift_remove(&identifier);
    save_checks(root, &state)?;

    let mut result = Map::new();
    result.insert("id".into(), Value::String(identifier));
    result.insert("status".into(), Value::String("confirmed".into()));
    for (k, v) in record {
        result.insert(k, v);
    }
    Ok(result)
}

/// Suppress a check. Later edits that repeat the sentence do not revive it.
pub fn reject_check(root: &Path, token: &str) -> Result<Map<String, Value>, CoreError> {
    let mut state = load_checks(root)?;
    let identifier = resolve_check_id(root, token)?;
    let Some(proposal) = proposal_for(root, &state, &identifier) else {
        return Err(CoreError::project(format!(
            "No check {token}. Save one from an edit before rejecting it."
        )));
    };
    let at = utc_now_iso();
    let mut record = Map::new();
    record.insert("at".into(), Value::String(at.clone()));
    record.insert(
        "text".into(),
        proposal.get("text").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "span".into(),
        proposal.get("span").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "polarity".into(),
        proposal.get("polarity").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "pair".into(),
        proposal.get("pair").cloned().unwrap_or(Value::Null),
    );
    record.insert(
        "section".into(),
        proposal.get("section").cloned().unwrap_or(Value::Null),
    );

    state.rejected.insert(identifier.clone(), record);
    state.confirmed.shift_remove(&identifier);
    save_checks(root, &state)?;

    let mut result = Map::new();
    result.insert("id".into(), Value::String(identifier));
    result.insert("status".into(), Value::String("rejected".into()));
    result.insert("at".into(), Value::String(at));
    result.insert(
        "text".into(),
        proposal.get("text").cloned().unwrap_or(Value::Null),
    );
    Ok(result)
}

pub fn resolve_check_id(root: &Path, token: &str) -> Result<String, CoreError> {
    let text = token.trim();
    if text.is_empty() {
        return Err(CoreError::project("A check id cannot be empty."));
    }
    let state = load_checks(root)?;
    if is_known(root, &state, text) {
        return Ok(text.to_string());
    }
    let derived = check_id(text);
    if is_known(root, &state, &derived) {
        return Ok(derived);
    }
    Err(CoreError::project(format!(
        "No check {token}. Save one from an edit with \
         `ghostless learn --check` or `ghostless checks add <slug> --text`."
    )))
}

/// Confirmed, still-pending, and rejected checks for the guide and the CLI.
pub fn checks_summary(root: &Path) -> Result<ChecksSummary, CoreError> {
    let state = load_checks(root)?;
    let rejected_ids: HashSet<&str> = state.rejected.keys().map(String::as_str).collect();
    let confirmed_ids: HashSet<&str> = state
        .confirmed
        .keys()
        .map(String::as_str)
        .filter(|id| !rejected_ids.contains(id))
        .collect();

    let mut pending: Vec<Map<String, Value>> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in pair_checks(root) {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        if confirmed_ids.contains(id) || rejected_ids.contains(id) || !seen.insert(id.to_string()) {
            continue;
        }
        pending.push(item);
    }

    let mut confirmed: Vec<Map<String, Value>> = Vec::new();
    for (id, record) in &state.confirmed {
        if !confirmed_ids.contains(id.as_str()) {
            continue;
        }
        let mut row = Map::new();
        row.insert("id".into(), Value::String(id.clone()));
        for (k, v) in record {
            row.insert(k.clone(), v.clone());
        }
        confirmed.push(row);
    }

    let mut rejected: Vec<Map<String, Value>> = Vec::new();
    for (id, record) in &state.rejected {
        let mut row = Map::new();
        row.insert("id".into(), Value::String(id.clone()));
        row.insert("status".into(), Value::String("rejected".into()));
        for (k, v) in record {
            row.insert(k.clone(), v.clone());
        }
        rejected.push(row);
    }

    let sort_key = |item: &Map<String, Value>| -> String {
        item.get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    confirmed.sort_by_key(sort_key);
    pending.sort_by_key(sort_key);
    rejected.sort_by_key(sort_key);

    Ok(ChecksSummary {
        confirmed,
        pending,
        rejected,
    })
}

/// Find the witness `(span, polarity)` that this edit added or cut.
pub fn witness_for(text: &str, before: &str, after: &str) -> Result<(String, String), CoreError> {
    let quotes = extract_quotes(text);
    if quotes.len() > 1 {
        return Err(CoreError::project(
            "One check quotes one span. Split the judgments.",
        ));
    }
    let (span, polarity) = if let Some(first) = quotes.first() {
        let span = first.split_whitespace().collect::<Vec<_>>().join(" ");
        let polarity = polarity_for_quote(&span, before, after)?;
        (span, polarity)
    } else {
        let spans = candidate_spans(before, after);
        if spans.len() == 1 {
            let (pol, sp) = spans.into_iter().next().unwrap();
            (sp, pol)
        } else if spans.is_empty() {
            return Err(CoreError::project(
                "This edit only changes counts judge already scores, or it has no \
                 short phrase to keep. Quote the span this check is about, in double quotes.",
            ));
        } else {
            let preview = spans
                .iter()
                .take(4)
                .map(|(kind, shown)| format!("{kind} {}", py_repr_str(shown)))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(CoreError::project(format!(
                "This edit changes more than one phrase. Quote the span this check \
                 is about, in double quotes. Candidates: {preview}."
            )));
        }
    };
    if !passes_check(after, &polarity, &span)? {
        return Err(CoreError::project(
            "The after file would fail this check, so it cannot be the case that already passes.",
        ));
    }
    Ok((span, polarity))
}

/// Yes/no grade on one draft for an exact span witness.
pub fn passes_check(text: &str, polarity: &str, span: &str) -> Result<bool, CoreError> {
    let present = contains_span(text, span);
    match polarity {
        "forbid" => Ok(!present),
        "require" => Ok(present),
        other => Err(CoreError::project(format!(
            "Unknown check polarity {}.",
            py_repr_str(other)
        ))),
    }
}

fn polarity_for_quote(span: &str, before: &str, after: &str) -> Result<String, CoreError> {
    if !usable_span(span, true) {
        if judge_already_sees(span) {
            return Err(CoreError::project(format!(
                "{} is a tell judge already scores. A check is for a judgment those counts cannot see.",
                py_repr_str(span)
            )));
        }
        return Err(CoreError::project(format!(
            "{} is not a span this check can grade. Quote a short phrase the edit added or cut.",
            py_repr_str(span)
        )));
    }
    let in_before = contains_span(before, span);
    let in_after = contains_span(after, span);
    if in_before && !in_after {
        return Ok("forbid".to_string());
    }
    if in_after && !in_before {
        return Ok("require".to_string());
    }
    if in_before && in_after {
        return Err(CoreError::project(format!(
            "{} is in both the before and the after, so the edit did not decide it.",
            py_repr_str(span)
        )));
    }
    Err(CoreError::project(format!(
        "{} is not in this edit. Quote a span from the before or the after.",
        py_repr_str(span)
    )))
}

fn candidate_spans(before: &str, after: &str) -> Vec<(String, String)> {
    let before_words = prose_words(before);
    let after_words = prose_words(after);
    let before_folded: Vec<String> = before_words.iter().map(|w| casefold(w)).collect();
    let after_folded: Vec<String> = after_words.iter().map(|w| casefold(w)).collect();
    let matcher = SequenceMatcher::new(&before_folded, &after_folded, false);

    let mut spans = Vec::new();
    for (tag, i1, i2, j1, j2) in matcher.get_opcodes() {
        if matches!(tag, Opcode::Delete | Opcode::Replace)
            && let Some(span) = surface(before, &before_words[i1..i2])
            && usable_span(&span, false)
            && contains_span(before, &span)
            && !contains_span(after, &span)
        {
            spans.push(("forbid".to_string(), span));
        }
        if matches!(tag, Opcode::Insert | Opcode::Replace)
            && let Some(span) = surface(after, &after_words[j1..j2])
            && usable_span(&span, false)
            && contains_span(after, &span)
            && !contains_span(before, &span)
        {
            spans.push(("require".to_string(), span));
        }
    }

    let mut unique = Vec::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for item in spans {
        if seen.insert(item.clone()) {
            unique.push(item);
        }
    }
    unique
}

fn surface(text: &str, tokens: &[String]) -> Option<String> {
    if tokens.is_empty() {
        return None;
    }
    let body = check_body(text);
    let inner = tokens
        .iter()
        .map(|t| regex::escape(t))
        .collect::<Vec<_>>()
        .join(r"\W+");
    let src = format!(r"(?i)(?<![\w']){inner}(?![\w'])");
    if let Ok(re) = FancyRegex::new(&src)
        && let Ok(Some(m)) = re.find(&body)
    {
        return Some(m.as_str().split_whitespace().collect::<Vec<_>>().join(" "));
    }
    Some(tokens.join(" "))
}

fn usable_span(span: &str, quoted: bool) -> bool {
    if judge_already_sees(span) {
        return false;
    }
    let tokens = word_tokens(span);
    if tokens.is_empty() || span.chars().count() > MAX_SPAN_CHARS || tokens.len() > MAX_SPAN_TOKENS
    {
        return false;
    }
    let has_content = tokens.iter().any(|token| {
        token.chars().any(char::is_numeric)
            || (!STOPWORDS.contains(&token.as_str()) && token.chars().count() >= 3)
    });
    if !has_content {
        return false;
    }
    if quoted {
        return true;
    }
    tokens.len() >= 2 || tokens.iter().any(|t| t.chars().any(char::is_numeric))
}

fn judge_already_sees(span: &str) -> bool {
    let folded_full = casefold(
        &normalize(span)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    );
    let folded = folded_full.trim_matches(TRAILING_PUNCT);
    if tells_set().contains(folded) {
        return true;
    }
    let tokens = word_tokens(folded);
    tokens.len() == 1 && tells_set().contains(tokens[0].as_str())
}

fn extract_quotes(text: &str) -> Vec<String> {
    quote_re()
        .captures_iter(text)
        .filter_map(|caps| {
            let span = caps.get(1)?.as_str();
            if span.is_empty() {
                None
            } else {
                Some(span.trim().to_string())
            }
        })
        .collect()
}

fn contains_span(text: &str, span: &str) -> bool {
    let normalized = normalize(span);
    let parts: Vec<String> = normalized.split_whitespace().map(regex::escape).collect();
    if parts.is_empty() {
        return false;
    }
    let src = format!(r"(?i)(?<![\w']){}(?![\w'])", parts.join(r"\s+"));
    let body = check_body(text);
    FancyRegex::new(&src)
        .ok()
        .and_then(|re| re.is_match(&body).ok())
        .unwrap_or(false)
}

fn check_body(text: &str) -> String {
    strip_non_prose(&heading_mark_re().replace_all(text, ""))
}

fn prose_words(text: &str) -> Vec<String> {
    raw_words(&check_body(text))
}

fn pair_checks(root: &Path) -> Vec<Map<String, Value>> {
    let mut found = Vec::new();
    for meta_path in sorted_gold_metas(root) {
        let Ok(raw) = fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(Value::Object(meta)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(arr) = meta.get("checks").and_then(Value::as_array) else {
            continue;
        };
        let section = meta
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let pair = meta_path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for item in arr {
            if let Some(parsed) = parse_pair_check(item, &pair, section.as_deref()) {
                found.push(parsed);
            }
        }
    }
    found
}

fn parse_pair_check(item: &Value, pair: &str, section: Option<&str>) -> Option<Map<String, Value>> {
    let obj = item.as_object()?;
    let id = obj.get("id")?.as_str().filter(|s| !s.is_empty())?;
    let text = obj.get("text")?.as_str().filter(|s| !s.is_empty())?;
    let span = obj.get("span")?.as_str().filter(|s| !s.is_empty())?;
    let polarity = obj.get("polarity")?.as_str()?;
    if polarity != "forbid" && polarity != "require" {
        return None;
    }
    let mut out = Map::new();
    out.insert("id".into(), Value::String(id.to_string()));
    out.insert("text".into(), Value::String(text.to_string()));
    out.insert("span".into(), Value::String(span.to_string()));
    out.insert("polarity".into(), Value::String(polarity.to_string()));
    out.insert("pair".into(), Value::String(pair.to_string()));
    out.insert(
        "section".into(),
        section.map_or(Value::Null, |s| Value::String(s.to_string())),
    );
    Some(out)
}

fn find_pending(root: &Path, identifier: &str) -> Option<Map<String, Value>> {
    pair_checks(root)
        .into_iter()
        .find(|item| item.get("id").and_then(Value::as_str) == Some(identifier))
}

fn proposal_for(root: &Path, state: &ChecksState, identifier: &str) -> Option<Map<String, Value>> {
    for (is_confirmed, bucket) in [(true, &state.confirmed), (false, &state.rejected)] {
        if let Some(record) = bucket.get(identifier)
            && let Some(text) = record.get("text").and_then(Value::as_str)
            && let Some(span) = record.get("span").and_then(Value::as_str)
        {
            let section = if is_confirmed {
                record
                    .get("section")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            } else {
                None
            };
            let pair = record
                .get("pair")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut out = Map::new();
            out.insert("text".into(), Value::String(text.to_string()));
            out.insert("span".into(), Value::String(span.to_string()));
            out.insert(
                "polarity".into(),
                record.get("polarity").cloned().unwrap_or(Value::Null),
            );
            out.insert("pair".into(), Value::String(pair));
            out.insert("section".into(), section.map_or(Value::Null, Value::String));
            return Some(out);
        }
    }
    find_pending(root, identifier)
}

fn is_known(root: &Path, state: &ChecksState, identifier: &str) -> bool {
    state.confirmed.contains_key(identifier)
        || state.rejected.contains_key(identifier)
        || find_pending(root, identifier).is_some()
}

fn checked_section(section: Option<&str>) -> Result<Option<String>, CoreError> {
    let Some(sec) = section else {
        return Ok(None);
    };
    let trimmed = sec.trim();
    if trimmed.is_empty() {
        return Err(CoreError::project("--section cannot be empty."));
    }
    Ok(Some(trimmed.to_string()))
}
