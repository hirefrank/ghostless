//! Turn recurring edit patterns into writer-confirmed voice rules.
//! Mirrors `lib/ghostless/rules.py`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use fancy_regex::Regex as FancyRegex;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::difflib::string_similarity_ratio;
use crate::error::CoreError;
use crate::io::{atomic_write_json, text_preview, utc_now_iso};
use crate::learn::load_edit_summary;
use crate::schema::{
    ConfirmedRule, RuleCandidate, RuleCounterexample, RuleExample, RuleStatus, RuleSummary,
    SuppressedRule,
};
use crate::text::{casefold, normalize, split_sentences, word_tokens};

pub const DEFAULT_MINIMUM_SUPPORT: usize = 3;
pub const EXAMPLE_LIMIT: usize = 3;
pub const SNIPPET_LIMIT: usize = 180;

const STRUCTURAL_RULES: &[(&str, &str, i64, Option<&str>)] = &[
    ("cut-em-dash", "em-dash", -1, Some("—")),
    ("add-em-dash", "em-dash", 1, Some("—")),
    ("cut-semicolon", "semicolon", -1, Some(";")),
    ("cut-exclamation", "exclamation", -1, Some("!")),
    ("split-paragraphs", "paragraphs", 1, None),
    ("merge-paragraphs", "paragraphs", -1, None),
];

#[derive(Debug, Clone)]
pub struct RulesState {
    pub confirmed: IndexMap<String, Map<String, Value>>,
    pub rejected: IndexMap<String, Map<String, Value>>,
    pub retired: IndexMap<String, Map<String, Value>>,
    pub scope: IndexMap<String, String>,
}

impl Default for RulesState {
    fn default() -> Self {
        Self::new()
    }
}

impl RulesState {
    pub fn new() -> Self {
        Self {
            confirmed: IndexMap::new(),
            rejected: IndexMap::new(),
            retired: IndexMap::new(),
            scope: IndexMap::new(),
        }
    }
}

/// Read `rules.minimumSupport` from `manifest.json` (default 3).
pub fn minimum_support(root: &Path) -> Result<usize, CoreError> {
    let path = root.join("manifest.json");
    if !path.is_file() {
        return Ok(DEFAULT_MINIMUM_SUPPORT);
    }
    let raw_text = fs::read_to_string(&path)?;
    let raw: Value = serde_json::from_str(&raw_text)
        .map_err(|exc| CoreError::project(format!("{}: {exc}", path.display())))?;
    let Some(obj) = raw.as_object() else {
        return Err(CoreError::project(format!(
            "{} must be an object.",
            path.display()
        )));
    };
    let Some(block_val) = obj.get("rules") else {
        return Ok(DEFAULT_MINIMUM_SUPPORT);
    };
    if block_val.is_null() {
        return Ok(DEFAULT_MINIMUM_SUPPORT);
    }
    let Some(block) = block_val.as_object() else {
        return Err(CoreError::project(format!(
            "{}: rules must be an object.",
            path.display()
        )));
    };
    let Some(val) = block.get("minimumSupport") else {
        return Ok(DEFAULT_MINIMUM_SUPPORT);
    };
    let number = val
        .as_i64()
        .or_else(|| val.as_f64().map(|f| f.trunc() as i64))
        .ok_or_else(|| {
            CoreError::project(format!(
                "{}: rules.minimumSupport must be an integer.",
                path.display()
            ))
        })?;
    if number < 1 {
        return Err(CoreError::project(format!(
            "{}: rules.minimumSupport must be at least 1.",
            path.display()
        )));
    }
    Ok(number as usize)
}

/// Mine cut/add word and structural candidates from `edits_summary`.
pub fn mine_candidates(
    root: &Path,
    edits_summary: &Map<String, Value>,
) -> Result<Vec<RuleCandidate>, CoreError> {
    let threshold = minimum_support(root)?;
    let learns = extract_learns(edits_summary);
    let receipts = receipt_index(root);
    let texts = pair_texts(root, &learns);

    let tokens: HashMap<&str, (HashSet<String>, HashSet<String>)> = texts
        .iter()
        .map(|(slug, (before, after))| {
            (
                slug.as_str(),
                (
                    word_tokens(before).into_iter().collect(),
                    word_tokens(after).into_iter().collect(),
                ),
            )
        })
        .collect();

    let mut cut_supports: HashMap<String, Vec<&Map<String, Value>>> = HashMap::new();
    let mut add_supports: HashMap<String, Vec<&Map<String, Value>>> = HashMap::new();
    for learn in &learns {
        for word in extract_words(learn.get("removedWords")) {
            cut_supports.entry(word).or_default().push(learn);
        }
        for word in extract_words(learn.get("addedWords")) {
            add_supports.entry(word).or_default().push(learn);
        }
    }

    let mut candidates: Vec<RuleCandidate> = Vec::new();
    for (kind, supports) in [("cut", &cut_supports), ("add", &add_supports)] {
        for (word, items) in supports {
            let distinct = distinct_by_slug(items);
            if distinct.len() < threshold {
                continue;
            }
            let supporting: BTreeSet<String> = distinct
                .iter()
                .map(|item| slug_of(item).to_string())
                .collect();
            let examples: Vec<RuleExample> = distinct
                .iter()
                .take(EXAMPLE_LIMIT)
                .map(|item| make_example(kind, word, item, &receipts, &texts))
                .collect();
            let counterexamples: Vec<RuleCounterexample> = learns
                .iter()
                .filter(|item| {
                    let slug = slug_of(item);
                    if supporting.contains(slug) {
                        return false;
                    }
                    tokens.get(slug).is_some_and(|(b, a)| {
                        if kind == "cut" {
                            b.contains(word)
                        } else {
                            a.contains(word)
                        }
                    })
                })
                .take(EXAMPLE_LIMIT)
                .map(|item| make_counterexample(kind, item, &receipts, &texts))
                .collect();

            candidates.push(RuleCandidate {
                id: format!("{kind}:{word}"),
                kind: kind.to_string(),
                word: word.clone(),
                support: distinct.len(),
                minimum_support: threshold,
                pieces: supporting.into_iter().collect(),
                receipts: distinct
                    .iter()
                    .map(|item| receipt_for(slug_of(item), &receipts))
                    .collect(),
                sections: distinct_values(&distinct, "section"),
                origins: distinct_values(&distinct, "origin"),
                examples,
                counterexamples,
            });
        }
    }

    let deltas_by_slug: HashMap<&str, HashMap<&'static str, i64>> = learns
        .iter()
        .map(|learn| (slug_of(learn), structural_deltas(learn)))
        .collect();

    for &(name, feature, sign, mark) in STRUCTURAL_RULES {
        let matched: Vec<&Map<String, Value>> = learns
            .iter()
            .filter(|learn| {
                deltas_by_slug
                    .get(slug_of(learn))
                    .and_then(|m| m.get(feature))
                    .copied()
                    .unwrap_or(0)
                    * sign
                    > 0
            })
            .copied()
            .collect();
        let distinct = distinct_by_slug(&matched);
        if distinct.len() < threshold {
            continue;
        }
        let supporting: BTreeSet<String> = distinct
            .iter()
            .map(|item| slug_of(item).to_string())
            .collect();
        let opposite_raw: Vec<&Map<String, Value>> = learns
            .iter()
            .filter(|learn| {
                let slug = slug_of(learn);
                !supporting.contains(slug)
                    && deltas_by_slug
                        .get(slug)
                        .and_then(|m| m.get(feature))
                        .copied()
                        .unwrap_or(0)
                        * sign
                        < 0
            })
            .copied()
            .collect();
        let opposite = distinct_by_slug(&opposite_raw);

        let examples: Vec<RuleExample> = distinct
            .iter()
            .take(EXAMPLE_LIMIT)
            .map(|item| structural_example(sign, mark, item, &receipts, &texts))
            .collect();
        let counterexamples: Vec<RuleCounterexample> = opposite
            .iter()
            .take(EXAMPLE_LIMIT)
            .map(|item| structural_counterexample(sign, mark, item, &receipts, &texts))
            .collect();

        candidates.push(RuleCandidate {
            id: format!("struct:{name}"),
            kind: "struct".to_string(),
            word: name.to_string(),
            support: distinct.len(),
            minimum_support: threshold,
            pieces: supporting.into_iter().collect(),
            receipts: distinct
                .iter()
                .map(|item| receipt_for(slug_of(item), &receipts))
                .collect(),
            sections: distinct_values(&distinct, "section"),
            origins: distinct_values(&distinct, "origin"),
            examples,
            counterexamples,
        });
    }

    candidates.sort_by(|a, b| b.support.cmp(&a.support).then_with(|| a.id.cmp(&b.id)));
    Ok(candidates)
}

/// Read `rules.json`. A missing file means no decisions yet.
pub fn load_rules(root: &Path) -> Result<RulesState, CoreError> {
    let path = root.join("rules.json");
    let mut state = RulesState::new();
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
    if let Some(val) = obj.get("retired")
        && !val.is_null()
    {
        let Some(map) = val.as_object() else {
            return Err(CoreError::project(format!(
                "{}: retired must be an object.",
                path.display()
            )));
        };
        for (k, v) in map {
            state
                .retired
                .insert(k.clone(), v.as_object().cloned().unwrap_or_default());
        }
    }
    if let Some(val) = obj.get("scope")
        && !val.is_null()
    {
        let Some(map) = val.as_object() else {
            return Err(CoreError::project(format!(
                "{}: scope must be an object.",
                path.display()
            )));
        };
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                state.scope.insert(k.clone(), s.to_string());
            }
        }
    }
    Ok(state)
}

/// Write `rules.json` atomically.
pub fn save_rules(root: &Path, state: &RulesState) -> Result<(), CoreError> {
    let path = root.join("rules.json");
    let to_obj = |m: &IndexMap<String, Map<String, Value>>| -> Value {
        let mut out = Map::new();
        for (k, v) in m {
            out.insert(k.clone(), Value::Object(v.clone()));
        }
        Value::Object(out)
    };
    let mut scope_map = Map::new();
    for (k, v) in &state.scope {
        scope_map.insert(k.clone(), Value::String(v.clone()));
    }
    let payload = json!({
        "kind": "ghostless-rules",
        "version": 1,
        "confirmed": to_obj(&state.confirmed),
        "rejected": to_obj(&state.rejected),
        "retired": to_obj(&state.retired),
        "scope": Value::Object(scope_map),
    });
    atomic_write_json(&path, &payload, true, false)
}

/// Resolve a candidate against the writer's decisions (`rejected > retired > confirmed`).
pub fn derive_status(candidate: &RuleCandidate, state: &RulesState) -> RuleStatus {
    if state.rejected.contains_key(&candidate.id) {
        return RuleStatus::Rejected;
    }
    if state.retired.contains_key(&candidate.id) {
        return RuleStatus::Retired;
    }
    if state.confirmed.contains_key(&candidate.id) {
        return RuleStatus::Confirmed;
    }
    if candidate.support >= candidate.minimum_support {
        RuleStatus::Hypothesis
    } else {
        RuleStatus::Sparse
    }
}

pub fn confirm_rule(
    root: &Path,
    rule_id: &str,
    section: Option<&str>,
) -> Result<Map<String, Value>, CoreError> {
    let mut state = load_rules(root)?;
    let candidate = find_candidate(root, rule_id)?;
    if candidate.is_none() && !is_decided(&state, rule_id) {
        return Err(CoreError::project(format!(
            "No voice-rule candidate {rule_id}. Run `ghostless rules` to list candidates."
        )));
    }
    let checked = checked_section(section)?;
    let previous = state.confirmed.get(rule_id);
    let receipts: Vec<String> = match &candidate {
        Some(c) => c.receipts.clone(),
        None => previous
            .and_then(|p| p.get("receipts"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    };
    let pieces: Vec<String> = match &candidate {
        Some(c) => c.pieces.clone(),
        None => previous
            .and_then(|p| p.get("pieces"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    };

    let mut rec = Map::new();
    rec.insert("at".into(), Value::String(utc_now_iso()));
    rec.insert(
        "receipts".into(),
        Value::Array(receipts.iter().cloned().map(Value::String).collect()),
    );
    rec.insert(
        "pieces".into(),
        Value::Array(pieces.iter().cloned().map(Value::String).collect()),
    );

    state.confirmed.insert(rule_id.to_string(), rec);
    state.rejected.shift_remove(rule_id);
    state.retired.shift_remove(rule_id);
    if let Some(sec) = checked {
        state.scope.insert(rule_id.to_string(), sec);
    } else {
        state.scope.shift_remove(rule_id);
    }
    save_rules(root, &state)?;

    let mut out = Map::new();
    out.insert("id".into(), Value::String(rule_id.to_string()));
    out.insert("status".into(), Value::String("confirmed".into()));
    out.insert(
        "scope".into(),
        state
            .scope
            .get(rule_id)
            .map_or(Value::Null, |s| Value::String(s.clone())),
    );
    out.insert(
        "receipts".into(),
        Value::Array(receipts.into_iter().map(Value::String).collect()),
    );
    out.insert(
        "pieces".into(),
        Value::Array(pieces.into_iter().map(Value::String).collect()),
    );
    Ok(out)
}

pub fn reject_rule(root: &Path, rule_id: &str) -> Result<Map<String, Value>, CoreError> {
    let mut state = load_rules(root)?;
    if find_candidate(root, rule_id)?.is_none() && !is_decided(&state, rule_id) {
        return Err(CoreError::project(format!(
            "No voice-rule candidate {rule_id}. Run `ghostless rules` to list candidates."
        )));
    }
    let at = utc_now_iso();
    let mut rec = Map::new();
    rec.insert("at".into(), Value::String(at.clone()));
    state.rejected.insert(rule_id.to_string(), rec);
    state.confirmed.shift_remove(rule_id);
    state.retired.shift_remove(rule_id);
    state.scope.shift_remove(rule_id);
    save_rules(root, &state)?;

    let mut out = Map::new();
    out.insert("id".into(), Value::String(rule_id.to_string()));
    out.insert("status".into(), Value::String("rejected".into()));
    out.insert("at".into(), Value::String(at));
    Ok(out)
}

pub fn retire_rule(root: &Path, rule_id: &str) -> Result<Map<String, Value>, CoreError> {
    let mut state = load_rules(root)?;
    if !state.confirmed.contains_key(rule_id) {
        return Err(CoreError::project(format!(
            "{rule_id} is not a confirmed rule, so there is nothing to retire."
        )));
    }
    let at = utc_now_iso();
    let mut rec = Map::new();
    rec.insert("at".into(), Value::String(at.clone()));
    state.retired.insert(rule_id.to_string(), rec);
    state.confirmed.shift_remove(rule_id);
    state.scope.shift_remove(rule_id);
    state.rejected.shift_remove(rule_id);
    save_rules(root, &state)?;

    let mut out = Map::new();
    out.insert("id".into(), Value::String(rule_id.to_string()));
    out.insert("status".into(), Value::String("retired".into()));
    out.insert("at".into(), Value::String(at));
    Ok(out)
}

/// Everything the guide and `ghostless rules` need, split by status.
pub fn rules_summary(
    root: &Path,
    edits: Option<&Map<String, Value>>,
) -> Result<RuleSummary, CoreError> {
    let threshold = minimum_support(root)?;
    let state = load_rules(root)?;
    let loaded_edits;
    let edit_data = match edits {
        Some(e) => e,
        None => {
            loaded_edits = load_edit_summary(root);
            &loaded_edits
        }
    };
    let candidates = mine_candidates(root, edit_data)?;
    let by_id: HashMap<&str, &RuleCandidate> =
        candidates.iter().map(|c| (c.id.as_str(), c)).collect();

    let rejected_ids: HashSet<&str> = state.rejected.keys().map(String::as_str).collect();
    let retired_ids: HashSet<&str> = state
        .retired
        .keys()
        .map(String::as_str)
        .filter(|id| !rejected_ids.contains(id))
        .collect();
    let confirmed_ids: HashSet<&str> = state
        .confirmed
        .keys()
        .map(String::as_str)
        .filter(|id| !rejected_ids.contains(id) && !retired_ids.contains(id))
        .collect();

    let mut confirmed: Vec<ConfirmedRule> = Vec::new();
    for (rule_id, decision) in &state.confirmed {
        if !confirmed_ids.contains(rule_id.as_str()) {
            continue;
        }
        let candidate = by_id
            .get(rule_id.as_str())
            .copied()
            .cloned()
            .unwrap_or_else(|| candidate_from_id(rule_id, threshold));
        let receipts = decision
            .get("receipts")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(value_to_string).collect())
            .unwrap_or_else(|| candidate.receipts.clone());
        let pieces = decision
            .get("pieces")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(value_to_string).collect())
            .unwrap_or_else(|| candidate.pieces.clone());
        confirmed.push(ConfirmedRule {
            id: candidate.id,
            kind: candidate.kind,
            word: candidate.word,
            support: candidate.support,
            minimum_support: candidate.minimum_support,
            pieces,
            receipts,
            sections: candidate.sections,
            origins: candidate.origins,
            examples: candidate.examples,
            counterexamples: candidate.counterexamples,
            scope: state.scope.get(rule_id).cloned(),
            confirmed_at: decision
                .get("at")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }

    let hypotheses: Vec<RuleCandidate> = candidates
        .iter()
        .filter(|c| derive_status(c, &state) == RuleStatus::Hypothesis)
        .cloned()
        .collect();

    let mut rejected_list: Vec<SuppressedRule> = Vec::new();
    for (rule_id, decision) in &state.rejected {
        let candidate = by_id
            .get(rule_id.as_str())
            .copied()
            .cloned()
            .unwrap_or_else(|| candidate_from_id(rule_id, threshold));
        rejected_list.push(SuppressedRule {
            id: rule_id.clone(),
            kind: candidate.kind,
            word: candidate.word,
            status: "rejected".to_string(),
            at: decision
                .get("at")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }

    let mut retired_list: Vec<SuppressedRule> = Vec::new();
    for (rule_id, decision) in &state.retired {
        if !retired_ids.contains(rule_id.as_str()) {
            continue;
        }
        let candidate = by_id
            .get(rule_id.as_str())
            .copied()
            .cloned()
            .unwrap_or_else(|| candidate_from_id(rule_id, threshold));
        retired_list.push(SuppressedRule {
            id: rule_id.clone(),
            kind: candidate.kind,
            word: candidate.word,
            status: "retired".to_string(),
            at: decision
                .get("at")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }

    Ok(RuleSummary {
        minimum_support: threshold,
        confirmed,
        hypotheses,
        rejected: rejected_list,
        retired: retired_list,
    })
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn extract_learns(edits_summary: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    edits_summary
        .get("learns")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_object)
                .filter(|obj| obj.get("slug").and_then(Value::as_str).is_some())
                .collect()
        })
        .unwrap_or_default()
}

fn slug_of(item: &Map<String, Value>) -> &str {
    item.get("slug").and_then(Value::as_str).unwrap_or("")
}

fn extract_words(value: Option<&Value>) -> HashSet<String> {
    let mut words = HashSet::new();
    if let Some(arr) = value.and_then(Value::as_array) {
        for item in arr {
            if let Some(word) = item
                .as_object()
                .and_then(|o| o.get("word"))
                .and_then(Value::as_str)
            {
                words.insert(word.to_string());
            }
        }
    }
    words
}

fn distinct_by_slug<'a>(items: &[&'a Map<String, Value>]) -> Vec<&'a Map<String, Value>> {
    let mut seen: HashMap<&str, &'a Map<String, Value>> = HashMap::new();
    for &item in items {
        seen.entry(slug_of(item)).or_insert(item);
    }
    let mut slugs: Vec<&str> = seen.keys().copied().collect();
    slugs.sort();
    slugs.into_iter().map(|s| seen[s]).collect()
}

fn distinct_values(items: &[&Map<String, Value>], key: &str) -> Vec<String> {
    let mut vals: BTreeSet<String> = BTreeSet::new();
    for item in items {
        if let Some(s) = item
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            vals.insert(s.to_string());
        }
    }
    vals.into_iter().collect()
}

fn receipt_index(root: &Path) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let folder = root.join("sessions");
    if !folder.is_dir() {
        return found;
    }
    let Ok(entries) = fs::read_dir(&folder) else {
        return found;
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|e| e.path().join("receipt.json"))
        .filter(|p| p.is_file())
        .collect();
    paths.sort_by(|a, b| a.components().cmp(b.components()));
    for path in paths {
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(Value::Object(receipt)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(learned) = receipt
            .get("learnedPath")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            && let Ok(rel) = path.strip_prefix(root)
        {
            found.insert(
                learned.to_string(),
                rel.to_string_lossy().replace('\\', "/"),
            );
        }
    }
    found
}

fn receipt_for(slug: &str, receipts: &HashMap<String, String>) -> String {
    let key = format!("gold/{slug}");
    receipts.get(&key).cloned().unwrap_or(key)
}

fn pair_texts(root: &Path, learns: &[&Map<String, Value>]) -> HashMap<String, (String, String)> {
    let mut texts = HashMap::new();
    for learn in learns {
        let slug = slug_of(learn);
        if texts.contains_key(slug) {
            continue;
        }
        let folder = root.join("gold").join(slug);
        let pair = match (
            fs::read_to_string(folder.join("before.md")),
            fs::read_to_string(folder.join("after.md")),
        ) {
            (Ok(b), Ok(a)) => (b, a),
            _ => (String::new(), String::new()),
        };
        texts.insert(slug.to_string(), pair);
    }
    texts
}

fn make_example(
    kind: &str,
    word: &str,
    learn: &Map<String, Value>,
    receipts: &HashMap<String, String>,
    texts: &HashMap<String, (String, String)>,
) -> RuleExample {
    let slug = slug_of(learn);
    let (before, after) = texts
        .get(slug)
        .map(|(b, a)| (b.as_str(), a.as_str()))
        .unwrap_or(("", ""));
    let (before_snippet, after_snippet) = snippets(before, after, word, kind);
    RuleExample {
        slug: slug.to_string(),
        receipt: receipt_for(slug, receipts),
        before_snippet,
        after_snippet,
    }
}

fn make_counterexample(
    kind: &str,
    learn: &Map<String, Value>,
    receipts: &HashMap<String, String>,
    texts: &HashMap<String, (String, String)>,
) -> RuleCounterexample {
    let slug = slug_of(learn);
    let (before, after) = texts
        .get(slug)
        .map(|(b, a)| (b.as_str(), a.as_str()))
        .unwrap_or(("", ""));
    let source = if kind == "cut" { before } else { after };
    RuleCounterexample {
        slug: slug.to_string(),
        receipt: receipt_for(slug, receipts),
        snippet: text_preview(source, SNIPPET_LIMIT),
    }
}

fn structural_deltas(learn: &Map<String, Value>) -> HashMap<&'static str, i64> {
    let mut deltas = HashMap::new();
    let Some(changes) = learn.get("structuralChanges").and_then(Value::as_array) else {
        return deltas;
    };
    for item_val in changes {
        let Some(item) = item_val.as_object() else {
            continue;
        };
        let Some(raw_delta) = item.get("delta").and_then(Value::as_i64) else {
            continue;
        };
        match item.get("kind").and_then(Value::as_str) {
            Some("punctuation") => {
                let feature = match item.get("mark").and_then(Value::as_str) {
                    Some("—") => Some("em-dash"),
                    Some(";") => Some("semicolon"),
                    Some("!") => Some("exclamation"),
                    _ => None,
                };
                if let Some(f) = feature {
                    *deltas.entry(f).or_insert(0) += raw_delta;
                }
            }
            Some("paragraphs") => {
                *deltas.entry("paragraphs").or_insert(0) += raw_delta;
            }
            _ => {}
        }
    }
    deltas
}

fn structural_example(
    sign: i64,
    mark: Option<&str>,
    learn: &Map<String, Value>,
    receipts: &HashMap<String, String>,
    texts: &HashMap<String, (String, String)>,
) -> RuleExample {
    let slug = slug_of(learn);
    let (before, after) = texts
        .get(slug)
        .map(|(b, a)| (b.as_str(), a.as_str()))
        .unwrap_or(("", ""));
    let (before_snippet, after_snippet) = if let Some(m) = mark {
        let before_sentences = split_sentences(before);
        let after_sentences = split_sentences(after);
        let (source, target) = if sign < 0 {
            (&before_sentences, &after_sentences)
        } else {
            (&after_sentences, &before_sentences)
        };
        let matched = source.iter().find(|s| normalize(s).contains(m));
        let counterpart = matched.and_then(|s| closest_sentence(s, target));
        if let (Some(mat), Some(cp)) = (matched, counterpart) {
            if sign < 0 {
                (
                    text_preview(mat, SNIPPET_LIMIT),
                    text_preview(cp, SNIPPET_LIMIT),
                )
            } else {
                (
                    text_preview(cp, SNIPPET_LIMIT),
                    text_preview(mat, SNIPPET_LIMIT),
                )
            }
        } else {
            (
                text_preview(before, SNIPPET_LIMIT),
                text_preview(after, SNIPPET_LIMIT),
            )
        }
    } else {
        (
            text_preview(before, SNIPPET_LIMIT),
            text_preview(after, SNIPPET_LIMIT),
        )
    };

    RuleExample {
        slug: slug.to_string(),
        receipt: receipt_for(slug, receipts),
        before_snippet,
        after_snippet,
    }
}

fn structural_counterexample(
    sign: i64,
    mark: Option<&str>,
    learn: &Map<String, Value>,
    receipts: &HashMap<String, String>,
    texts: &HashMap<String, (String, String)>,
) -> RuleCounterexample {
    let slug = slug_of(learn);
    let (before, after) = texts
        .get(slug)
        .map(|(b, a)| (b.as_str(), a.as_str()))
        .unwrap_or(("", ""));
    let snippet_text = if let Some(m) = mark {
        let source = if sign < 0 { after } else { before };
        let sentences = split_sentences(source);
        sentences
            .into_iter()
            .find(|s| normalize(s).contains(m))
            .unwrap_or_else(|| source.to_string())
    } else {
        after.to_string()
    };
    RuleCounterexample {
        slug: slug.to_string(),
        receipt: receipt_for(slug, receipts),
        snippet: text_preview(&snippet_text, SNIPPET_LIMIT),
    }
}

fn snippets(before: &str, after: &str, word: &str, kind: &str) -> (String, String) {
    let before_sentences = split_sentences(before);
    let after_sentences = split_sentences(after);
    let (source, target) = if kind == "cut" {
        (&before_sentences, &after_sentences)
    } else {
        (&after_sentences, &before_sentences)
    };
    let Some(matched) = source.iter().find(|s| contains_word(s, word)) else {
        return (
            text_preview(before, SNIPPET_LIMIT),
            text_preview(after, SNIPPET_LIMIT),
        );
    };
    let Some(counterpart) = closest_sentence(matched, target) else {
        return (
            text_preview(before, SNIPPET_LIMIT),
            text_preview(after, SNIPPET_LIMIT),
        );
    };
    if kind == "cut" {
        (
            text_preview(matched, SNIPPET_LIMIT),
            text_preview(counterpart, SNIPPET_LIMIT),
        )
    } else {
        (
            text_preview(counterpart, SNIPPET_LIMIT),
            text_preview(matched, SNIPPET_LIMIT),
        )
    }
}

fn contains_word(text: &str, word: &str) -> bool {
    let src = format!(r"(?i)(?<!\w){}(?!\w)", regex::escape(word));
    FancyRegex::new(&src)
        .ok()
        .and_then(|re| re.is_match(text).ok())
        .unwrap_or(false)
}

fn closest_sentence<'a>(source: &str, sentences: &'a [String]) -> Option<&'a str> {
    let folded = casefold(source);
    let mut best: Option<(f64, &'a str)> = None;
    for sentence in sentences {
        let ratio = string_similarity_ratio(&folded, &casefold(sentence));
        if best.is_none_or(|(b, _)| ratio > b) {
            best = Some((ratio, sentence.as_str()));
        }
    }
    best.map(|(_, s)| s)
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

fn find_candidate(root: &Path, rule_id: &str) -> Result<Option<RuleCandidate>, CoreError> {
    let summary = load_edit_summary(root);
    let candidates = mine_candidates(root, &summary)?;
    Ok(candidates.into_iter().find(|c| c.id == rule_id))
}

fn is_decided(state: &RulesState, rule_id: &str) -> bool {
    state.confirmed.contains_key(rule_id)
        || state.rejected.contains_key(rule_id)
        || state.retired.contains_key(rule_id)
}

fn candidate_from_id(rule_id: &str, threshold: usize) -> RuleCandidate {
    let (kind, word) = match rule_id.split_once(':') {
        Some((k, w)) => (k, w),
        None => ("cut", rule_id),
    };
    RuleCandidate {
        id: rule_id.to_string(),
        kind: kind.to_string(),
        word: word.to_string(),
        support: 0,
        minimum_support: threshold,
        pieces: Vec::new(),
        receipts: Vec::new(),
        sections: Vec::new(),
        origins: Vec::new(),
        examples: Vec::new(),
        counterexamples: Vec::new(),
    }
}
