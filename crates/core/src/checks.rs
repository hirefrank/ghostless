//! Writer-confirmed yes/no checks saved from a real edit.
//! Mirrors `lib/ghostless/checks.py`.

use std::collections::{BTreeSet, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use fancy_regex::Regex as FancyRegex;
use indexmap::IndexMap;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::difflib::{Opcode, SequenceMatcher};
use crate::error::CoreError;
use crate::io::{
    JsonStyle, atomic_write_json, py_repr_str, sha256_bytes, sha256_text, to_python_json,
    utc_now_iso,
};
use crate::paths::{expanduser, home_dir, resolve_path, suite_root};
use crate::project::sorted_gold_metas;
use crate::schema::{CheckGradeItem, ChecksSummary, GradeReport, HoldoutCase};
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

const COPY_MARKER: &str = ".ghostless-installed";

const AGENT_SKILL_SUBDIRS: &[&[&str]] = &[
    &[".claude", "skills"],
    &[".cursor", "skills"],
    &[".codex", "skills"],
    &[".config", "opencode", "skills"],
    &[".pi", "agent", "skills"],
    &[".gemini", "skills"],
    &[".hermes", "skills"],
    &[".agents", "skills"],
];

/// Empty `GradeReport` with an explanatory note.
pub fn empty_confirmed_checks(note: &str) -> GradeReport {
    GradeReport {
        passes: 0,
        total: 0,
        label: None,
        session: None,
        fresh: false,
        skill_sha256: None,
        skill_files: IndexMap::new(),
        guide_sha256: None,
        items: Vec::new(),
        note: Some(note.to_string()),
    }
}

/// Packaged `skills/ghostless-draft/SKILL.md` when running from a suite checkout.
pub fn draft_skill_path() -> Option<PathBuf> {
    let root = suite_root()?;
    let path = root.join("skills").join("ghostless-draft").join("SKILL.md");
    path.is_file().then_some(path)
}

/// Packaged drafting skill plus any installed copies owned by ghostless.
pub fn draft_skill_paths() -> Vec<PathBuf> {
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();
    if let Some(source) = draft_skill_path() {
        found.insert(resolve_path(&source));
    }
    let parents: Vec<PathBuf> = match env::var("GHOSTLESS_SKILLS_DIR") {
        Ok(custom) if !custom.is_empty() => vec![expanduser(Path::new(&custom))],
        _ => {
            let home = home_dir();
            AGENT_SKILL_SUBDIRS
                .iter()
                .map(|parts| {
                    let mut p = home.clone();
                    for part in *parts {
                        p.push(part);
                    }
                    p
                })
                .collect()
        }
    };
    for parent in parents {
        let folder = parent.join("ghostless-draft");
        let path = folder.join("SKILL.md");
        let marker = folder.join(COPY_MARKER);
        if !path.is_file() {
            continue;
        }
        let owned_copy = fs::read_to_string(&marker)
            .map(|text| text.trim() == "ghostless:ghostless-draft")
            .unwrap_or(false);
        let is_symlink = fs::symlink_metadata(&folder)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false);
        if is_symlink || owned_copy {
            found.insert(resolve_path(&path));
        }
    }
    found.into_iter().collect()
}

#[derive(Debug, Serialize)]
struct HoldoutCaseHash<'a> {
    slug: &'a str,
    section: Option<&'a str>,
    #[serde(rename = "beforeSha256")]
    before_sha256: String,
}

#[derive(Debug, Serialize)]
struct GradeSessionFile<'a> {
    kind: &'static str,
    version: i64,
    id: &'a str,
    #[serde(rename = "skillSha256")]
    skill_sha256: Option<&'a str>,
    #[serde(rename = "skillFiles")]
    skill_files: &'a IndexMap<String, Option<String>>,
    #[serde(rename = "guideSha256")]
    guide_sha256: Option<&'a str>,
    seed: i64,
    holdout: &'a [String],
    #[serde(rename = "holdoutCases")]
    holdout_cases: &'a [HoldoutCaseHash<'a>],
    #[serde(rename = "afterSha256")]
    after_sha256: &'a IndexMap<String, Option<String>>,
    passes: usize,
    total: usize,
    label: Option<&'a str>,
    items: &'a [CheckGradeItem],
    #[serde(rename = "gradedAt")]
    graded_at: &'a str,
}

/// Grade confirmed checks on held-out befores plus each check's after file.
///
/// Mirrors `lib/ghostless/checks.py::grade_confirmed`.
pub fn grade_confirmed(
    root: &Path,
    held: &[HoldoutCase],
    seed: i64,
    skill_path: Option<&Path>,
    guide_path: Option<&Path>,
) -> Result<GradeReport, CoreError> {
    let summary = checks_summary(root)?;
    let confirmed = summary.confirmed;
    let mut note = "Passes over confirmed checks. Each check runs on the held-out befores \
        in its section, and on its after file, the case that already passes. \
        This count is not the mechanical judge score."
        .to_string();
    if confirmed.is_empty() {
        return Ok(empty_confirmed_checks(
            "No confirmed checks yet. A saved check stays inactive until you confirm it.",
        ));
    }

    let skill_paths: Vec<PathBuf> = match skill_path {
        Some(path) => vec![path.to_path_buf()],
        None => draft_skill_paths(),
    };
    let mut skill_files: IndexMap<String, Option<String>> = IndexMap::new();
    for path in &skill_paths {
        let resolved_key = resolve_path(path).to_string_lossy().into_owned();
        skill_files.insert(resolved_key, file_sha256(Some(path))?);
    }
    let guide_buf = root.join("voice-guide.md");
    let guide = guide_path.unwrap_or(&guide_buf);
    let skill_sha = skill_sha256(&skill_files)?;
    let guide_sha = file_sha256(Some(guide))?;

    let held_slugs: Vec<String> = held
        .iter()
        .filter(|item| !item.slug.is_empty())
        .map(|item| item.slug.clone())
        .collect();
    let cases: Vec<HoldoutCaseHash<'_>> = held
        .iter()
        .map(|item| HoldoutCaseHash {
            slug: item.slug.as_str(),
            section: item.section.as_deref(),
            before_sha256: sha256_text(&item.before),
        })
        .collect();

    let mut after_hashes: IndexMap<String, Option<String>> = IndexMap::new();
    for item in &confirmed {
        if let Some(pair) = item.get("pair").and_then(Value::as_str)
            && !pair.is_empty()
        {
            let hash = read_after(root, pair).map(|text| sha256_text(&text));
            after_hashes.insert(pair.to_string(), hash);
        }
    }

    let fingerprint = grade_fingerprint(
        skill_sha.as_deref(),
        guide_sha.as_deref(),
        seed,
        &cases,
        &after_hashes,
        &confirmed,
    )?;
    let (items, skipped, missing_afters) = grade_items(root, &confirmed, held)?;
    let passes = items.iter().filter(|item| item.pass).count();
    let total = items.len();
    if skipped > 0 {
        note.push_str(&format!(
            " {skipped} confirmed check(s) had no span and were not graded."
        ));
    }
    if missing_afters > 0 {
        note.push_str(&format!(
            " {missing_afters} confirmed check(s) had no readable after file."
        ));
    }
    let label = if total > 0 {
        Some(format!("{passes}/{total}"))
    } else {
        None
    };

    let (fresh, graded_at) = prepare_grade_file(root, &fingerprint)?;
    let grade_file = GradeSessionFile {
        kind: "ghostless-check-grade",
        version: 1,
        id: &fingerprint,
        skill_sha256: skill_sha.as_deref(),
        skill_files: &skill_files,
        guide_sha256: guide_sha.as_deref(),
        seed,
        holdout: &held_slugs,
        holdout_cases: &cases,
        after_sha256: &after_hashes,
        passes,
        total,
        label: label.as_deref(),
        items: &items,
        graded_at: &graded_at,
    };
    let grade_path = root
        .join("stats")
        .join("check-grades")
        .join(format!("{fingerprint}.json"));
    atomic_write_json(&grade_path, &grade_file, false, false)?;

    Ok(GradeReport {
        passes,
        total,
        label,
        session: Some(fingerprint),
        fresh,
        skill_sha256: skill_sha,
        skill_files,
        guide_sha256: guide_sha,
        items,
        note: Some(note),
    })
}

fn skill_sha256(files: &IndexMap<String, Option<String>>) -> Result<Option<String>, CoreError> {
    if files.is_empty() {
        return Ok(None);
    }
    if files.len() == 1 {
        return Ok(files.values().next().cloned().flatten());
    }
    let encoded = to_python_json(files, JsonStyle::Default, true, true)?;
    Ok(Some(sha256_text(&encoded)))
}

fn grade_items(
    root: &Path,
    confirmed: &[Map<String, Value>],
    held: &[HoldoutCase],
) -> Result<(Vec<CheckGradeItem>, usize, usize), CoreError> {
    let mut items = Vec::new();
    let mut skipped = 0usize;
    let mut missing_afters = 0usize;

    for check in confirmed {
        let span = check.get("span").and_then(Value::as_str).unwrap_or("");
        let polarity = check.get("polarity").and_then(Value::as_str).unwrap_or("");
        if span.is_empty() || (polarity != "forbid" && polarity != "require") {
            skipped += 1;
            continue;
        }
        let pair = check.get("pair").and_then(Value::as_str);
        let text = value_as_python_str(check.get("text"));
        let identifier = value_as_python_str(check.get("id"));
        let section = check.get("section").and_then(Value::as_str);

        if let Some(pair_slug) = pair
            && !pair_slug.is_empty()
        {
            match read_after(root, pair_slug) {
                None => missing_afters += 1,
                Some(after) => {
                    items.push(CheckGradeItem {
                        check: identifier.clone(),
                        text: text.clone(),
                        slug: pair_slug.to_string(),
                        case: "after".to_string(),
                        pass: passes_check(&after, polarity, span)?,
                    });
                }
            }
        }
        for held_item in held {
            if !in_scope(section, held_item.section.as_deref()) {
                continue;
            }
            items.push(CheckGradeItem {
                check: identifier.clone(),
                text: text.clone(),
                slug: held_item.slug.clone(),
                case: "before".to_string(),
                pass: passes_check(&held_item.before, polarity, span)?,
            });
        }
    }

    items.sort_by(|a, b| {
        a.check
            .cmp(&b.check)
            .then_with(|| a.slug.cmp(&b.slug))
            .then_with(|| a.case.cmp(&b.case))
    });
    Ok((items, skipped, missing_afters))
}

fn value_as_python_str(val: Option<&Value>) -> String {
    match val {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(other) => other.to_string(),
    }
}

fn in_scope(check_section: Option<&str>, pair_section: Option<&str>) -> bool {
    match check_section {
        None | Some("") => true,
        Some(sec) => pair_section == Some(sec),
    }
}

fn read_after(root: &Path, slug: &str) -> Option<String> {
    let path = root.join("gold").join(slug).join("after.md");
    if !path.is_file() {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn grade_fingerprint(
    skill_sha: Option<&str>,
    guide_sha: Option<&str>,
    seed: i64,
    cases: &[HoldoutCaseHash<'_>],
    after_hashes: &IndexMap<String, Option<String>>,
    confirmed: &[Map<String, Value>],
) -> Result<String, CoreError> {
    let confirmed_rows: Vec<Value> = confirmed
        .iter()
        .map(|item| {
            json!({
                "id": item.get("id").cloned().unwrap_or(Value::Null),
                "span": item.get("span").cloned().unwrap_or(Value::Null),
                "polarity": item.get("polarity").cloned().unwrap_or(Value::Null),
                "section": item.get("section").cloned().unwrap_or(Value::Null),
                "pair": item.get("pair").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    let payload = json!({
        "skill": skill_sha,
        "guide": guide_sha,
        "seed": seed,
        "holdout": cases,
        "afters": after_hashes,
        "confirmed": confirmed_rows,
    });
    let raw = to_python_json(&payload, JsonStyle::Default, true, false)?;
    Ok(sha256_text(&raw)[..16].to_string())
}

fn prepare_grade_file(root: &Path, session_id: &str) -> Result<(bool, String), CoreError> {
    let folder = root.join("stats").join("check-grades");
    fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{session_id}.json"));
    let fresh = !path.is_file();
    let mut graded_at = utc_now_iso();
    if !fresh
        && let Ok(raw) = fs::read_to_string(&path)
        && let Ok(Value::Object(previous)) = serde_json::from_str::<Value>(&raw)
        && let Some(prev_at) = previous.get("gradedAt").and_then(Value::as_str)
    {
        graded_at = prev_at.to_string();
    }
    Ok((fresh, graded_at))
}

fn file_sha256(path: Option<&Path>) -> Result<Option<String>, CoreError> {
    let Some(p) = path else {
        return Ok(None);
    };
    if !p.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(p)?;
    Ok(Some(sha256_bytes(&bytes)))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::init_project;
    use tempfile::TempDir;

    fn setup_confirmed_pair(root: &Path) -> String {
        let slug = "2026-01-02-notes".to_string();
        let pair_dir = root.join("gold").join(&slug);
        fs::create_dir_all(&pair_dir).unwrap();
        fs::write(
            pair_dir.join("before.md"),
            "Level 9: starts the note. Then we stop.\n",
        )
        .unwrap();
        fs::write(
            pair_dir.join("after.md"),
            "The correction starts the note. Then we stop.\n",
        )
        .unwrap();
        fs::write(
            pair_dir.join("meta.json"),
            json!({
                "date": "2026-01-02",
                "section": "notes",
                "origin": "ai-first",
                "kind": "prose",
                "beforeFile": "before.md",
                "afterFile": "after.md"
            })
            .to_string(),
        )
        .unwrap();
        let label = "The opener does not copy a raw label like \"Level 9\".";
        write_pair_checks(root, &slug, &[label.to_string()]).unwrap();
        confirm_check(root, label, None, false).unwrap();
        slug
    }

    #[test]
    fn grade_confirmed_empty_returns_none_session() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        let report = grade_confirmed(&root, &[], 0, None, None).unwrap();
        assert_eq!(report.passes, 0);
        assert_eq!(report.total, 0);
        assert!(report.label.is_none());
        assert!(report.session.is_none());
        assert!(!report.fresh);
        assert!(report.items.is_empty());
    }

    #[test]
    fn grade_confirmed_guide_and_skill_changes_open_fresh_sessions() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        let slug = setup_confirmed_pair(&root);
        let held = vec![HoldoutCase {
            slug,
            section: Some("notes".to_string()),
            before: "Level 9: starts the note. Then we stop.\n".to_string(),
        }];
        let skill = tmp.path().join("SKILL.md");
        fs::write(&skill, "Draft from the guide.\n").unwrap();
        let guide = root.join("voice-guide.md");
        fs::write(&guide, "# Voice guide\n\nFirst.\n").unwrap();

        let first = grade_confirmed(&root, &held, 0, Some(&skill), Some(&guide)).unwrap();
        let second = grade_confirmed(&root, &held, 0, Some(&skill), Some(&guide)).unwrap();
        assert!(first.fresh);
        assert!(!second.fresh);
        assert_eq!(first.session, second.session);
        assert_eq!(first.label.as_deref(), Some("1/2"));

        fs::write(&guide, "# Voice guide\n\nChanged.\n").unwrap();
        let changed_guide = grade_confirmed(&root, &held, 0, Some(&skill), Some(&guide)).unwrap();
        assert!(changed_guide.fresh);
        assert_ne!(changed_guide.session, first.session);

        fs::write(&skill, "Draft from the guide.\nRead confirmed checks.\n").unwrap();
        let changed_skill = grade_confirmed(&root, &held, 0, Some(&skill), Some(&guide)).unwrap();
        assert!(changed_skill.fresh);
        assert_ne!(changed_skill.session, changed_guide.session);
        assert_eq!(changed_skill.label.as_deref(), Some("1/2"));

        let grade_files: Vec<_> = fs::read_dir(root.join("stats/check-grades"))
            .unwrap()
            .collect();
        assert_eq!(grade_files.len(), 3);
    }

    #[test]
    fn grade_confirmed_wrapped_holdout_and_unreadable_after() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        let slug = setup_confirmed_pair(&root);
        let skill = tmp.path().join("SKILL.md");
        fs::write(&skill, "Draft.\n").unwrap();
        let mut held = vec![HoldoutCase {
            slug: slug.clone(),
            section: Some("notes".to_string()),
            before: "Level\n9: starts the note.".to_string(),
        }];

        let graded = grade_confirmed(&root, &held, 0, Some(&skill), None).unwrap();
        assert_eq!(graded.label.as_deref(), Some("1/2"));
        let before_row = graded.items.iter().find(|i| i.case == "before").unwrap();
        assert!(!before_row.pass);

        // Changing section out of scope drops the before case and opens a fresh session.
        held[0].section = Some("essay".to_string());
        let scoped = grade_confirmed(&root, &held, 0, Some(&skill), None).unwrap();
        assert_eq!(scoped.label.as_deref(), Some("1/1"));
        assert!(scoped.fresh);
        assert_ne!(scoped.session, graded.session);

        // Non-UTF-8 after file does not crash and notes the missing readable after file.
        held[0].section = Some("notes".to_string());
        fs::write(
            root.join("gold").join(&slug).join("after.md"),
            b"\xff\xfe not utf-8",
        )
        .unwrap();
        let bad_after = grade_confirmed(&root, &held, 0, Some(&skill), None).unwrap();
        assert_eq!(bad_after.label.as_deref(), Some("0/1"));
        assert!(bad_after.items.iter().all(|i| i.case != "after"));
        assert!(
            bad_after
                .note
                .as_deref()
                .unwrap()
                .contains("no readable after file")
        );
        assert!(bad_after.fresh);
    }
}
