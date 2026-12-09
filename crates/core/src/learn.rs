//! Store a before/after edit and summarize what changed.
//! Mirrors `lib/ghostless/learn.py`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::checks::{new_pair_checks, prepare_checks};
use crate::difflib::{Opcode, SequenceMatcher};
use crate::error::CoreError;
use crate::io::{
    atomic_write_json, atomic_write_text, py_repr_str, round_half_to_even, sha256_text,
    text_preview, utc_today,
};
use crate::paths::resolve_path;
use crate::project::{
    fresh_directory, pair_file_path, parse_confirmation, parse_origin, placement_for,
    provenance_json, read_provenance, rel_posix, require_contained_path, slug_for,
    sorted_gold_metas, validate_date,
};
use crate::schema::{
    DiffSummary, EditLearnEntry, EditSummary, MovedSpan, PyNumber, TokenAlignment, WordCount,
};
use crate::stats::weighted_median;
use crate::text::{STOPWORDS, casefold, measure, normalize, paragraphs, track_token, word_tokens};

pub const DIFF_VERSION: i64 = 2;

pub const DIFF_SUMMARY_KEYS: &[&str] = &[
    "wordsBefore",
    "wordsAfter",
    "wordsRemoved",
    "wordsAdded",
    "medianSentenceLengthBefore",
    "medianSentenceLengthAfter",
    "contractionsPer1kBefore",
    "contractionsPer1kAfter",
    "removedWords",
    "addedWords",
    "tokenEdits",
    "unchangedTokens",
    "deletions",
    "insertions",
    "replacements",
    "movedTokens",
    "movedSpans",
    "editRate",
    "editRateDenominator",
    "paragraphsBefore",
    "paragraphsAfter",
    "sentencesBefore",
    "sentencesAfter",
    "structuralChanges",
    "structuralChangeCount",
];

pub const MOSTLY_MODEL_RATE: f64 = 0.25;

const PUNCTUATION: &str = ".,;:!?…—–-()[]{}\"'*_#/";

/// Compute the full sequence-aware and structural diff summary between `before` and `after`.
pub fn diff_texts(before: &str, after: &str) -> DiffSummary {
    let before_measured = measure(before);
    let after_measured = measure(after);

    let mut before_counts: HashMap<String, usize> = HashMap::new();
    for tok in word_tokens(before) {
        *before_counts.entry(tok).or_insert(0) += 1;
    }
    let mut after_counts: HashMap<String, usize> = HashMap::new();
    for tok in word_tokens(after) {
        *after_counts.entry(tok).or_insert(0) += 1;
    }

    let all_tokens: HashSet<&String> = before_counts.keys().chain(after_counts.keys()).collect();
    let mut removed_words: Vec<WordCount> = Vec::new();
    let mut added_words: Vec<WordCount> = Vec::new();
    for token in all_tokens {
        let b = before_counts.get(token).copied().unwrap_or(0) as isize;
        let a = after_counts.get(token).copied().unwrap_or(0) as isize;
        let delta = b - a;
        if delta > 0 && track_token(token) {
            removed_words.push(WordCount {
                word: token.clone(),
                count: delta as usize,
            });
        } else if delta < 0 && track_token(token) {
            added_words.push(WordCount {
                word: token.clone(),
                count: (-delta) as usize,
            });
        }
    }
    removed_words.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));
    added_words.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word)));

    let sequence = align_tokens(before, after);
    let (structural_changes, paragraphs_before, paragraphs_after) =
        structural_changes(before, after);

    let token_edits =
        sequence.deletions + sequence.insertions + sequence.replacements + sequence.moved_tokens;
    let unchanged_tokens = sequence.unchanged_tokens;
    let edit_denominator = token_edits + unchanged_tokens;
    let rate = if edit_denominator > 0 {
        (token_edits as f64) / (edit_denominator as f64)
    } else {
        0.0
    };
    let rounded_rate = round_half_to_even(rate, 4);
    let edit_rate = if rounded_rate > 0.0 && rounded_rate < 1.0 {
        rounded_rate
    } else {
        rate
    };

    let structural_change_count = structural_changes.len();

    DiffSummary {
        words_before: before_measured.words,
        words_after: after_measured.words,
        words_removed: sequence.deletions + sequence.replacements,
        words_added: sequence.insertions + sequence.replacements,
        median_sentence_length_before: median_of(&before_measured.sentence_lengths),
        median_sentence_length_after: median_of(&after_measured.sentence_lengths),
        contractions_per_1k_before: rate_per_1k(
            before_measured.contractions,
            before_measured.words,
        ),
        contractions_per_1k_after: rate_per_1k(after_measured.contractions, after_measured.words),
        removed_words,
        added_words,
        token_edits,
        unchanged_tokens,
        deletions: sequence.deletions,
        insertions: sequence.insertions,
        replacements: sequence.replacements,
        moved_tokens: sequence.moved_tokens,
        moved_spans: sequence.moved_spans,
        edit_rate,
        edit_rate_denominator: edit_denominator,
        paragraphs_before,
        paragraphs_after,
        sentences_before: before_measured.sentences,
        sentences_after: after_measured.sentences,
        structural_changes,
        structural_change_count,
    }
}

fn align_tokens(before: &str, after: &str) -> TokenAlignment {
    let before_tokens = word_tokens(before);
    let after_tokens = word_tokens(after);
    let matcher = SequenceMatcher::new(&before_tokens, &after_tokens, false);

    let mut delete_blocks: Vec<(usize, Vec<String>)> = Vec::new();
    let mut insert_blocks: Vec<(usize, Vec<String>)> = Vec::new();
    let mut deletions = 0usize;
    let mut insertions = 0usize;
    let mut replacements = 0usize;
    let mut unchanged = 0usize;

    for (tag, i1, i2, j1, j2) in matcher.get_opcodes() {
        match tag {
            Opcode::Equal => {
                unchanged += i2 - i1;
            }
            Opcode::Delete => {
                deletions += i2 - i1;
                delete_blocks.push((i1, before_tokens[i1..i2].to_vec()));
            }
            Opcode::Insert => {
                insertions += j2 - j1;
                insert_blocks.push((j1, after_tokens[j1..j2].to_vec()));
            }
            Opcode::Replace => {
                let before_run = &before_tokens[i1..i2];
                let after_run = &after_tokens[j1..j2];
                let paired = before_run.len().min(after_run.len());
                replacements += paired;
                if before_run.len() > paired {
                    deletions += before_run.len() - paired;
                    delete_blocks.push((i1 + paired, before_run[paired..].to_vec()));
                } else if after_run.len() > paired {
                    insertions += after_run.len() - paired;
                    insert_blocks.push((j1 + paired, after_run[paired..].to_vec()));
                }
            }
        }
    }

    let moved_spans = match_moved_spans(&delete_blocks, &insert_blocks);
    let moved_tokens: usize = moved_spans.iter().map(|s| s.tokens).sum();

    TokenAlignment {
        deletions: deletions - moved_tokens,
        insertions: insertions - moved_tokens,
        replacements,
        moved_tokens,
        moved_spans,
        unchanged_tokens: unchanged,
    }
}

fn valid_move_span(span: &[String]) -> bool {
    span.len() >= 3 || (span.len() == 2 && span.iter().any(|t| !STOPWORDS.contains(&t.as_str())))
}

fn best_common_span(
    del_slices: &[(usize, Vec<String>)],
    ins_slices: &[(usize, Vec<String>)],
) -> Option<(usize, usize, usize, usize, usize)> {
    let ins_positions: Vec<HashMap<&str, Vec<usize>>> = ins_slices
        .iter()
        .map(|(_, tokens)| {
            let mut pos_map: HashMap<&str, Vec<usize>> = HashMap::new();
            for (pos, tok) in tokens.iter().enumerate() {
                pos_map.entry(tok.as_str()).or_default().push(pos);
            }
            pos_map
        })
        .collect();

    let mut best: Option<(usize, usize, usize, usize, usize)> = None;
    let mut best_key: Option<(isize, usize, usize)> = None;

    for (del_idx, (del_start, del_tokens)) in del_slices.iter().enumerate() {
        if del_tokens.len() < 2 {
            continue;
        }
        for (ins_idx, (ins_start, ins_tokens)) in ins_slices.iter().enumerate() {
            if ins_tokens.len() < 2 {
                continue;
            }
            if let Some((neg_len, _, _)) = best_key
                && (del_tokens.len().min(ins_tokens.len()) as isize) < -neg_len
            {
                continue;
            }
            let pos_map = &ins_positions[ins_idx];
            let mut prev: HashMap<usize, usize> = HashMap::new();
            for (i, token) in del_tokens.iter().enumerate() {
                let Some(positions) = pos_map.get(token.as_str()) else {
                    prev.clear();
                    continue;
                };
                let mut curr: HashMap<usize, usize> = HashMap::new();
                for &j in positions {
                    let length = if j > 0 {
                        prev.get(&(j - 1)).copied().unwrap_or(0) + 1
                    } else {
                        1
                    };
                    curr.insert(j, length);
                    if length >= 2 {
                        let del_off = i + 1 - length;
                        let ins_off = j + 1 - length;
                        if valid_move_span(&del_tokens[del_off..=i]) {
                            let key =
                                (-(length as isize), del_start + del_off, ins_start + ins_off);
                            if best_key.is_none_or(|bk| key < bk) {
                                best_key = Some(key);
                                best = Some((del_idx, del_off, ins_idx, ins_off, length));
                            }
                        }
                    }
                }
                prev = curr;
            }
        }
    }
    best
}

fn split_slice(slices: &mut Vec<(usize, Vec<String>)>, index: usize, offset: usize, length: usize) {
    let (start, tokens) = slices.remove(index);
    let mut insert_at = index;
    if offset > 0 {
        slices.insert(insert_at, (start, tokens[..offset].to_vec()));
        insert_at += 1;
    }
    let tail = offset + length;
    if tail < tokens.len() {
        slices.insert(insert_at, (start + tail, tokens[tail..].to_vec()));
    }
}

fn match_moved_spans(
    delete_blocks: &[(usize, Vec<String>)],
    insert_blocks: &[(usize, Vec<String>)],
) -> Vec<MovedSpan> {
    let mut del_slices: Vec<(usize, Vec<String>)> = delete_blocks
        .iter()
        .filter(|(_, t)| !t.is_empty())
        .cloned()
        .collect();
    let mut ins_slices: Vec<(usize, Vec<String>)> = insert_blocks
        .iter()
        .filter(|(_, t)| !t.is_empty())
        .cloned()
        .collect();
    let mut spans: Vec<MovedSpan> = Vec::new();

    while !del_slices.is_empty() && !ins_slices.is_empty() {
        let Some((del_idx, del_off, ins_idx, ins_off, length)) =
            best_common_span(&del_slices, &ins_slices)
        else {
            break;
        };
        let (del_start, ref del_tokens) = del_slices[del_idx];
        let (ins_start, _) = ins_slices[ins_idx];
        let span_text = del_tokens[del_off..del_off + length].join(" ");
        spans.push(MovedSpan {
            tokens: length,
            text: span_text,
            from: del_start + del_off,
            to: ins_start + ins_off,
        });
        split_slice(&mut del_slices, del_idx, del_off, length);
        split_slice(&mut ins_slices, ins_idx, ins_off, length);
    }

    spans.sort_by_key(|item| (item.from, item.to));
    spans
}

fn structural_changes(before: &str, after: &str) -> (Vec<Map<String, Value>>, usize, usize) {
    let before_text = normalize(before);
    let after_text = normalize(after);
    let before_seq: Vec<char> = before_text
        .chars()
        .filter(|&c| PUNCTUATION.contains(c))
        .collect();
    let after_seq: Vec<char> = after_text
        .chars()
        .filter(|&c| PUNCTUATION.contains(c))
        .collect();

    let mut before_marks: HashMap<char, usize> = HashMap::new();
    for &c in &before_seq {
        *before_marks.entry(c).or_insert(0) += 1;
    }
    let mut after_marks: HashMap<char, usize> = HashMap::new();
    for &c in &after_seq {
        *after_marks.entry(c).or_insert(0) += 1;
    }

    let all_marks: BTreeSet<char> = before_marks
        .keys()
        .chain(after_marks.keys())
        .copied()
        .collect();
    let mut changes: Vec<Map<String, Value>> = Vec::new();
    for mark in all_marks {
        let b = before_marks.get(&mark).copied().unwrap_or(0);
        let a = after_marks.get(&mark).copied().unwrap_or(0);
        let delta = (a as isize) - (b as isize);
        if delta != 0 {
            let mut obj = Map::new();
            obj.insert("kind".into(), Value::String("punctuation".into()));
            obj.insert("mark".into(), Value::String(mark.to_string()));
            obj.insert("before".into(), json!(b));
            obj.insert("after".into(), json!(a));
            obj.insert("delta".into(), json!(delta));
            changes.push(obj);
        }
    }
    if before_marks == after_marks && before_seq != after_seq {
        let mut obj = Map::new();
        obj.insert("kind".into(), Value::String("punctuation".into()));
        obj.insert("change".into(), Value::String("order".into()));
        obj.insert("before".into(), json!(before_seq.len()));
        obj.insert("after".into(), json!(after_seq.len()));
        changes.push(obj);
    }

    let before_paragraphs = paragraphs(before);
    let after_paragraphs = paragraphs(after);
    if before_paragraphs.len() != after_paragraphs.len() {
        let mut obj = Map::new();
        obj.insert("kind".into(), Value::String("paragraphs".into()));
        obj.insert("before".into(), json!(before_paragraphs.len()));
        obj.insert("after".into(), json!(after_paragraphs.len()));
        obj.insert(
            "delta".into(),
            json!((after_paragraphs.len() as isize) - (before_paragraphs.len() as isize)),
        );
        changes.push(obj);
    }
    changes.extend(paragraph_moves(&before_paragraphs, &after_paragraphs));
    (changes, before_paragraphs.len(), after_paragraphs.len())
}

fn paragraph_moves(
    before_paragraphs: &[String],
    after_paragraphs: &[String],
) -> Vec<Map<String, Value>> {
    let before_keys: Vec<String> = before_paragraphs
        .iter()
        .map(|b| casefold(&b.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();
    let after_keys: Vec<String> = after_paragraphs
        .iter()
        .map(|b| casefold(&b.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();
    let matcher = SequenceMatcher::new(&before_keys, &after_keys, false);
    let mut matched_before: HashSet<usize> = HashSet::new();
    let mut matched_after: HashSet<usize> = HashSet::new();
    for (tag, i1, i2, j1, j2) in matcher.get_opcodes() {
        if tag == Opcode::Equal {
            matched_before.extend(i1..i2);
            matched_after.extend(j1..j2);
        }
    }
    let deleted: Vec<(usize, &str)> = before_keys
        .iter()
        .enumerate()
        .filter(|(idx, _)| !matched_before.contains(idx))
        .map(|(idx, k)| (idx, k.as_str()))
        .collect();
    let inserted: Vec<(usize, &str)> = after_keys
        .iter()
        .enumerate()
        .filter(|(idx, _)| !matched_after.contains(idx))
        .map(|(idx, k)| (idx, k.as_str()))
        .collect();

    let mut used: HashSet<usize> = HashSet::new();
    let mut moves = Vec::new();
    for (from_index, key) in deleted {
        for &(to_index, candidate) in &inserted {
            if used.contains(&to_index) || candidate != key {
                continue;
            }
            used.insert(to_index);
            let mut obj = Map::new();
            obj.insert("kind".into(), Value::String("paragraph".into()));
            obj.insert("change".into(), Value::String("moved".into()));
            obj.insert("from".into(), json!(from_index));
            obj.insert("to".into(), json!(to_index));
            obj.insert(
                "preview".into(),
                Value::String(text_preview(&before_paragraphs[from_index], 80)),
            );
            moves.push(obj);
            break;
        }
    }
    moves
}

/// Return an existing learned pair directory whose before/after texts match.
pub fn find_existing_learn_pair(root: &Path, before: &str, after: &str) -> Option<PathBuf> {
    let before_norm = before.trim_end_matches('\n');
    let after_norm = after.trim_end_matches('\n');
    for meta_path in sorted_gold_metas(root) {
        let Some(pair_dir) = meta_path.parent() else {
            continue;
        };
        let prior_before = pair_dir.join("before.md");
        let prior_after = pair_dir.join("after.md");
        if prior_before.is_file()
            && prior_after.is_file()
            && let (Ok(pb), Ok(pa)) = (
                fs::read_to_string(&prior_before),
                fs::read_to_string(&prior_after),
            )
            && pb.trim_end_matches('\n') == before_norm
            && pa.trim_end_matches('\n') == after_norm
        {
            return Some(pair_dir.to_path_buf());
        }
    }
    None
}

pub struct LearnEditArgs<'a> {
    pub before: &'a Path,
    pub after: &'a Path,
    pub section: Option<&'a str>,
    pub origin: &'a str,
    pub date: Option<&'a str>,
    pub model: Option<&'a str>,
    pub tool: Option<&'a str>,
    pub promote: bool,
    pub checks: &'a [String],
}

/// Store a before/after pair under `gold/<slug>/` and refresh edit summaries.
pub fn learn_edit(root: &Path, args: &LearnEditArgs<'_>) -> Result<Map<String, Value>, CoreError> {
    if !args.before.is_file() {
        return Err(CoreError::project(format!(
            "Before file not found: {}",
            args.before.display()
        )));
    }
    if !args.after.is_file() {
        return Err(CoreError::project(format!(
            "After file not found: {}",
            args.after.display()
        )));
    }
    if resolve_path(args.before) == resolve_path(args.after) {
        return Err(CoreError::project("Before and after are the same file."));
    }
    let checked_origin = parse_origin(args.origin, "--origin")?;
    let date_text = match args.date {
        Some(d) => d.to_string(),
        None => utc_today(),
    };
    validate_date(&date_text, "--date")?;
    let slug = slug_for(&date_text, args.section);
    let before_text = fs::read_to_string(args.before)?;
    let after_text = fs::read_to_string(args.after)?;
    if let Some(duplicate) = find_existing_learn_pair(root, &before_text, &after_text) {
        let name = duplicate
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(CoreError::project(format!(
            "This edit pair was already learned in {name}."
        )));
    }
    let prepared = if !args.checks.is_empty() {
        prepare_checks(root, &before_text, &after_text, args.checks)?
    } else {
        Vec::new()
    };

    let gold_dir = root.join("gold");
    fs::create_dir_all(&gold_dir)?;
    let destination = fresh_directory(&gold_dir, &slug);
    fs::create_dir(&destination)?;

    let stored_before = trailing_newline(&before_text);
    let stored_after = trailing_newline(&after_text);
    atomic_write_text(&destination.join("before.md"), &stored_before)?;
    atomic_write_text(&destination.join("after.md"), &stored_after)?;
    let summary = diff_texts(&stored_before, &stored_after);

    let confirmation = if args.promote {
        "promoted"
    } else if checked_origin == crate::schema::Origin::WriterFirst {
        "origin"
    } else {
        "none"
    };
    let provenance = provenance_json(
        Some(checked_origin.as_str()),
        confirmation,
        args.model,
        args.tool,
    );
    let mut prov_wrapper = Map::new();
    prov_wrapper.insert("provenance".into(), serde_json::to_value(&provenance)?);
    let parsed_prov = read_provenance(&prov_wrapper, &destination.to_string_lossy())?;
    let placement = placement_for(&parsed_prov);

    let mut meta = Map::new();
    meta.insert("date".into(), Value::String(date_text));
    meta.insert(
        "section".into(),
        args.section
            .map_or(Value::Null, |s| Value::String(s.to_string())),
    );
    meta.insert(
        "origin".into(),
        Value::String(checked_origin.as_str().into()),
    );
    meta.insert("provenance".into(), serde_json::to_value(&provenance)?);
    meta.insert("kind".into(), Value::String("prose".into()));
    meta.insert("beforeFile".into(), Value::String("before.md".into()));
    meta.insert("afterFile".into(), Value::String("after.md".into()));
    meta.insert("diffVersion".into(), json!(DIFF_VERSION));
    meta.insert(
        "beforeSha256".into(),
        Value::String(sha256_text(&stored_before)),
    );
    meta.insert(
        "afterSha256".into(),
        Value::String(sha256_text(&stored_after)),
    );

    let stored_checks = new_pair_checks(&prepared);
    if !stored_checks.is_empty() {
        meta.insert(
            "checks".into(),
            Value::Array(stored_checks.into_iter().map(Value::Object).collect()),
        );
    }
    if let Value::Object(summary_map) = serde_json::to_value(&summary)? {
        for (k, v) in summary_map {
            meta.insert(k, v);
        }
    }
    atomic_write_json(
        &destination.join("meta.json"),
        &Value::Object(meta.clone()),
        false,
        false,
    )?;
    let edits = refresh_edit_summary(root)?;

    let warning = if placement == crate::schema::Tier::Gold
        && checked_origin == crate::schema::Origin::AiFirst
    {
        mostly_model_warning(&summary)
    } else {
        None
    };

    let dest_name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("slug".into(), Value::String(dest_name));
    out.insert("path".into(), Value::String(rel_posix(root, &destination)));
    out.insert("meta".into(), Value::Object(meta));
    out.insert("edits".into(), serde_json::to_value(&edits)?);
    out.insert(
        "origin".into(),
        Value::String(checked_origin.as_str().into()),
    );
    out.insert("confirmation".into(), Value::String(confirmation.into()));
    out.insert("tier".into(), Value::String(placement.as_str().into()));
    out.insert(
        "model".into(),
        args.model
            .map_or(Value::Null, |s| Value::String(s.to_string())),
    );
    out.insert(
        "tool".into(),
        args.tool
            .map_or(Value::Null, |s| Value::String(s.to_string())),
    );
    out.insert(
        "checks".into(),
        Value::Array(prepared.into_iter().map(Value::Object).collect()),
    );
    out.insert("warning".into(), warning.map_or(Value::Null, Value::String));
    Ok(out)
}

/// Deliberately move a learned final into (or back out of) gold.
pub fn promote_final(root: &Path, slug: &str, gold: bool) -> Result<Map<String, Value>, CoreError> {
    if slug.is_empty() || slug == "." || slug == ".." || slug.contains('/') || slug.contains('\\') {
        return Err(CoreError::project(format!(
            "Invalid learned pair slug: {}",
            py_repr_str(slug)
        )));
    }
    let gold_dir = root.join("gold");
    let pair_dir = require_contained_path(&gold_dir, &gold_dir.join(slug), "slug")?;
    let meta_path = pair_dir.join("meta.json");
    if !meta_path.is_file() {
        return Err(CoreError::project(format!(
            "No learned pair at gold/{slug}."
        )));
    }
    let raw = fs::read_to_string(&meta_path)?;
    let mut meta_val: Value = serde_json::from_str(&raw)
        .map_err(|exc| CoreError::project(format!("{}: {exc}", meta_path.display())))?;
    let Some(meta) = meta_val.as_object_mut() else {
        return Err(CoreError::project(format!(
            "{} must be an object.",
            meta_path.display()
        )));
    };
    let meta_str = meta_path.to_string_lossy().into_owned();
    let provenance = read_provenance(meta, &meta_str)?;
    let previous = placement_for(&provenance);
    if !gold && provenance.origin == Some(crate::schema::ProvenanceOrigin::WriterFirst) {
        return Err(CoreError::project(format!(
            "gold/{slug} is writer-first, so it is gold through its origin. Demote only an AI-first final."
        )));
    }
    let confirmation = if gold { "promoted" } else { "none" };
    let checked = parse_confirmation(confirmation, &meta_str)?;
    let block = provenance_json(
        provenance.origin.map(|o| o.as_str()),
        checked.as_str(),
        provenance.model.as_deref(),
        provenance.tool.as_deref(),
    );
    meta.insert("provenance".into(), serde_json::to_value(&block)?);
    if let Some(orig) = provenance.origin {
        meta.insert("origin".into(), Value::String(orig.as_str().into()));
    }
    atomic_write_json(&meta_path, &Value::Object(meta.clone()), false, false)?;
    let placement = placement_for(&read_provenance(meta, &meta_str)?);
    let edits = refresh_edit_summary(root)?;

    let before_p = pair_file_path(meta, &meta_path, "beforeFile", "before.md", Some(&pair_dir))?;
    let after_p = pair_file_path(meta, &meta_path, "afterFile", "after.md", Some(&pair_dir))?;
    let summary = if before_p.is_file() && after_p.is_file() {
        Some(diff_texts(
            &fs::read_to_string(&before_p)?,
            &fs::read_to_string(&after_p)?,
        ))
    } else {
        None
    };
    let warning = if placement == crate::schema::Tier::Gold
        && matches!(
            provenance.origin,
            None | Some(crate::schema::ProvenanceOrigin::AiFirst)
        ) {
        summary.as_ref().and_then(mostly_model_warning)
    } else {
        None
    };

    let mut out = Map::new();
    out.insert("slug".into(), Value::String(slug.to_string()));
    out.insert("previous".into(), Value::String(previous.as_str().into()));
    out.insert("tier".into(), Value::String(placement.as_str().into()));
    out.insert("changed".into(), Value::Bool(placement != previous));
    out.insert(
        "origin".into(),
        provenance
            .origin
            .map_or(Value::Null, |o| Value::String(o.as_str().into())),
    );
    out.insert(
        "confirmation".into(),
        Value::String(checked.as_str().into()),
    );
    out.insert(
        "model".into(),
        provenance.model.map_or(Value::Null, Value::String),
    );
    out.insert(
        "tool".into(),
        provenance.tool.map_or(Value::Null, Value::String),
    );
    out.insert("meta".into(), Value::Object(meta.clone()));
    out.insert("edits".into(), serde_json::to_value(&edits)?);
    out.insert("warning".into(), warning.map_or(Value::Null, Value::String));
    Ok(out)
}

fn mostly_model_warning(summary: &DiffSummary) -> Option<String> {
    if summary.edit_rate >= MOSTLY_MODEL_RATE {
        return None;
    }
    let rate_str = PyNumber::Float(summary.edit_rate).to_string();
    Some(format!(
        "edit rate {rate_str} is below {MOSTLY_MODEL_RATE}: \
         {} of {} aligned tokens are still as the model wrote them, \
         so this final is mostly model prose. Gold weight will teach the guide \
         that voice. Promote only a final you rewrote in your own words.",
        summary.unchanged_tokens, summary.edit_rate_denominator
    ))
}

fn cached_summary(
    meta: &Map<String, Value>,
    before_text: &str,
    after_text: &str,
) -> Option<DiffSummary> {
    if meta.get("diffVersion").and_then(Value::as_i64) != Some(DIFF_VERSION) {
        return None;
    }
    if meta.get("beforeSha256").and_then(Value::as_str) != Some(sha256_text(before_text).as_str()) {
        return None;
    }
    if meta.get("afterSha256").and_then(Value::as_str) != Some(sha256_text(after_text).as_str()) {
        return None;
    }
    if !DIFF_SUMMARY_KEYS.iter().all(|k| meta.contains_key(*k)) {
        return None;
    }
    let mut sub = Map::new();
    for &key in DIFF_SUMMARY_KEYS {
        sub.insert(key.to_string(), meta.get(key)?.clone());
    }
    let mut parsed: DiffSummary = serde_json::from_value(Value::Object(sub)).ok()?;
    if parsed.edit_rate_denominator > 0 && (parsed.edit_rate == 0.0 || parsed.edit_rate == 1.0) {
        parsed.edit_rate = (parsed.token_edits as f64) / (parsed.edit_rate_denominator as f64);
    }
    Some(parsed)
}

/// Recompute `edits-summary.json` and `edits-summary.md` from all pairs under `gold/`.
pub fn refresh_edit_summary(root: &Path) -> Result<EditSummary, CoreError> {
    let mut learns: Vec<EditLearnEntry> = Vec::new();
    let folder = root.join("gold");
    if folder.is_dir() {
        for meta_path in sorted_gold_metas(root) {
            let parent = meta_path.parent().unwrap_or(&folder);
            let meta_str = meta_path.to_string_lossy().into_owned();
            let pair_dir = require_contained_path(&folder, parent, &meta_str)?;
            let raw = fs::read_to_string(&meta_path)?;
            let meta_val: Value = serde_json::from_str(&raw)?;
            let Some(meta) = meta_val.as_object() else {
                continue;
            };
            let before_path =
                pair_file_path(meta, &meta_path, "beforeFile", "before.md", Some(&pair_dir))?;
            let after_path =
                pair_file_path(meta, &meta_path, "afterFile", "after.md", Some(&pair_dir))?;
            if !before_path.is_file() || !after_path.is_file() {
                continue;
            }
            let before_text = fs::read_to_string(&before_path)?;
            let after_text = fs::read_to_string(&after_path)?;
            let summary = cached_summary(meta, &before_text, &after_text)
                .unwrap_or_else(|| diff_texts(&before_text, &after_text));
            let provenance = read_provenance(meta, &meta_str)?;
            let tier = placement_for(&provenance);
            let slug = parent
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            learns.push(EditLearnEntry {
                slug,
                date: meta.get("date").cloned().unwrap_or(Value::Null),
                section: meta.get("section").cloned().unwrap_or(Value::Null),
                origin: provenance.origin,
                confirmation: provenance.confirmation,
                model: provenance.model,
                tool: provenance.tool,
                tier,
                words_before: summary.words_before,
                words_after: summary.words_after,
                words_removed: summary.words_removed,
                words_added: summary.words_added,
                median_sentence_length_before: summary.median_sentence_length_before,
                median_sentence_length_after: summary.median_sentence_length_after,
                contractions_per_1k_before: summary.contractions_per_1k_before,
                contractions_per_1k_after: summary.contractions_per_1k_after,
                removed_words: summary.removed_words,
                added_words: summary.added_words,
                token_edits: summary.token_edits,
                unchanged_tokens: summary.unchanged_tokens,
                deletions: summary.deletions,
                insertions: summary.insertions,
                replacements: summary.replacements,
                moved_tokens: summary.moved_tokens,
                moved_spans: summary.moved_spans,
                edit_rate: summary.edit_rate,
                edit_rate_denominator: summary.edit_rate_denominator,
                paragraphs_before: summary.paragraphs_before,
                paragraphs_after: summary.paragraphs_after,
                sentences_before: summary.sentences_before,
                sentences_after: summary.sentences_after,
                structural_changes: summary.structural_changes,
                structural_change_count: summary.structural_change_count,
            });
        }
    }

    let mut removals: HashMap<String, usize> = HashMap::new();
    let mut additions: HashMap<String, usize> = HashMap::new();
    for item in &learns {
        let rem_set: HashSet<&str> = item.removed_words.iter().map(|e| e.word.as_str()).collect();
        for w in rem_set {
            *removals.entry(w.to_string()).or_insert(0) += 1;
        }
        let add_set: HashSet<&str> = item.added_words.iter().map(|e| e.word.as_str()).collect();
        for w in add_set {
            *additions.entry(w.to_string()).or_insert(0) += 1;
        }
    }

    let payload = EditSummary {
        learns,
        repeated_removals: repeated_counts(removals),
        repeated_additions: repeated_counts(additions),
    };

    let summary_json = root.join("edits-summary.json");
    let summary_md = root.join("edits-summary.md");
    if !payload.learns.is_empty() {
        atomic_write_json(&summary_json, &payload, false, false)?;
        let val = serde_json::to_value(&payload)?;
        if let Value::Object(map) = val {
            atomic_write_text(&summary_md, &render_edits_markdown(&map))?;
        }
    } else {
        if summary_json.exists() {
            fs::remove_file(&summary_json)?;
        }
        if summary_md.exists() {
            fs::remove_file(&summary_md)?;
        }
    }
    Ok(payload)
}

/// Load `edits-summary.json` if present and valid; otherwise return empty summary.
pub fn load_edit_summary(root: &Path) -> Map<String, Value> {
    let path = root.join("edits-summary.json");
    if let Ok(raw) = fs::read_to_string(&path)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
    {
        return map;
    }
    let mut empty = Map::new();
    empty.insert("learns".into(), Value::Array(Vec::new()));
    empty.insert("repeatedRemovals".into(), Value::Object(Map::new()));
    empty.insert("repeatedAdditions".into(), Value::Object(Map::new()));
    empty
}

/// Render `edits-summary.md` identically to Python's `render_edits_markdown`.
pub fn render_edits_markdown(payload: &Map<String, Value>) -> String {
    let mut lines = vec![
        "# Edit summary".to_string(),
        String::new(),
        "Local only. Each entry is an AI draft (or earlier draft) next to the writer's final."
            .to_string(),
        String::new(),
    ];
    let learns = payload.get("learns").and_then(Value::as_array);
    let Some(learns) = learns.filter(|a| !a.is_empty()) else {
        lines.push("No edits captured yet.".to_string());
        lines.push(String::new());
        return lines.join("\n");
    };

    for item_val in learns {
        let Some(item) = item_val.as_object() else {
            continue;
        };
        lines.push(format!("## {}", display_val(item.get("slug"))));
        lines.push(String::new());
        let origin = item
            .get("origin")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unspecified");
        lines.push(format!("- Origin: {origin}"));
        let tier = item
            .get("tier")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");
        let conf_note = match item.get("confirmation").and_then(Value::as_str) {
            Some("origin") => "the origin settles it",
            Some("promoted") => "you promoted it",
            _ => "not confirmed as yours",
        };
        lines.push(format!("- Measured as: {tier} ({conf_note})"));
        let model = item
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let tool = item
            .get("tool")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        if model.is_some() || tool.is_some() {
            let m = model.unwrap_or("unnamed model");
            let via = tool.map(|t| format!(" via {t}")).unwrap_or_default();
            lines.push(format!("- Model/tool: {m}{via}"));
        }
        let section = item
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unsectioned");
        lines.push(format!("- Section: {section}"));
        lines.push(format!("- Date: {}", display_val(item.get("date"))));
        lines.push(format!(
            "- Words: {} → {} (removed {} tokens, added {})",
            display_val(item.get("wordsBefore")),
            display_val(item.get("wordsAfter")),
            display_val(item.get("wordsRemoved")),
            display_val(item.get("wordsAdded")),
        ));
        lines.push(format!(
            "- Edit rate: {} ({} token edits / {} aligned positions)",
            format_number(item.get("editRate")),
            item.get("tokenEdits")
                .map(|v| display_val(Some(v)))
                .unwrap_or_else(|| "0".to_string()),
            item.get("editRateDenominator")
                .map(|v| display_val(Some(v)))
                .unwrap_or_else(|| "0".to_string()),
        ));
        lines.push(format!("- Moved: {}", format_moves(item.get("movedSpans"))));
        lines.push(format!(
            "- Structure: {}",
            format_structure(item.get("structuralChanges"))
        ));
        lines.push(format!(
            "- Median sentence length: {} → {}",
            display_val(item.get("medianSentenceLengthBefore")),
            display_val(item.get("medianSentenceLengthAfter")),
        ));
        lines.push(format!(
            "- Contractions per 1k: {} → {}",
            display_val(item.get("contractionsPer1kBefore")),
            display_val(item.get("contractionsPer1kAfter")),
        ));
        lines.push(format!(
            "- Words removed: {}",
            format_words(item.get("removedWords"))
        ));
        lines.push(format!(
            "- Words added: {}",
            format_words(item.get("addedWords"))
        ));
        lines.push(String::new());
    }
    lines.push("## Removed more than once".to_string());
    lines.push(String::new());
    lines.push(format_repeated(payload.get("repeatedRemovals")));
    lines.push(String::new());
    lines.push("## Added more than once".to_string());
    lines.push(String::new());
    lines.push(format_repeated(payload.get("repeatedAdditions")));
    lines.push(String::new());
    lines.join("\n")
}

fn display_val(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                PyNumber::Float(f).to_string()
            } else {
                n.to_string()
            }
        }
        Some(other) => other.to_string(),
    }
}

fn format_number(value: Option<&Value>) -> String {
    let Some(val) = value else {
        return "n/a".to_string();
    };
    if val.is_null() || val.is_boolean() {
        return "n/a".to_string();
    }
    if let Some(n) = val.as_number() {
        if let Some(i) = n.as_i64() {
            return i.to_string();
        }
        if let Some(u) = n.as_u64() {
            return u.to_string();
        }
        if let Some(f) = n.as_f64() {
            return format!("{f:.4}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string();
        }
    }
    display_val(Some(val))
}

fn format_moves(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return "none".to_string();
    };
    let spans: Vec<&Map<String, Value>> = arr.iter().filter_map(Value::as_object).collect();
    let tokens: i64 = spans
        .iter()
        .filter_map(|s| s.get("tokens").and_then(Value::as_i64))
        .sum();
    let previews: Vec<String> = spans
        .iter()
        .take(3)
        .filter_map(|s| {
            let text = s
                .get("text")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())?;
            Some(format!("\"{text}\""))
        })
        .collect();
    let detail = if previews.is_empty() {
        String::new()
    } else {
        format!(": {}", previews.join(", "))
    };
    format!("{tokens} tokens in {} span(s){detail}", spans.len())
}

fn format_structure(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return "none".to_string();
    };
    let mut parts = Vec::new();
    for item_val in arr {
        let Some(item) = item_val.as_object() else {
            continue;
        };
        match item.get("kind").and_then(Value::as_str) {
            Some("punctuation") => {
                if item.get("change").and_then(Value::as_str) == Some("order") {
                    parts.push("punctuation order".to_string());
                } else {
                    parts.push(format!(
                        "{} {} → {}",
                        display_val(item.get("mark")),
                        display_val(item.get("before")),
                        display_val(item.get("after")),
                    ));
                }
            }
            Some("paragraphs") => {
                parts.push(format!(
                    "paragraphs {} → {}",
                    display_val(item.get("before")),
                    display_val(item.get("after")),
                ));
            }
            Some("paragraph") if item.get("change").and_then(Value::as_str) == Some("moved") => {
                parts.push(format!(
                    "paragraph {} → {}: \"{}\"",
                    display_val(item.get("from")),
                    display_val(item.get("to")),
                    display_val(item.get("preview")),
                ));
            }
            _ => {}
        }
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join("; ")
    }
}

fn format_words(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array) else {
        return "none".to_string();
    };
    let entries: Vec<String> = arr
        .iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            let word = obj.get("word")?.as_str()?;
            let count = obj.get("count")?.as_i64()?;
            Some(format!("{word} ({count})"))
        })
        .take(16)
        .collect();
    if entries.is_empty() {
        "none".to_string()
    } else {
        entries.join(", ")
    }
}

fn format_repeated(value: Option<&Value>) -> String {
    let Some(map) = value.and_then(Value::as_object).filter(|m| !m.is_empty()) else {
        return "none yet".to_string();
    };
    let mut items: Vec<(&str, i64)> = map
        .iter()
        .filter_map(|(w, v)| Some((w.as_str(), v.as_i64()?)))
        .collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    items
        .into_iter()
        .map(|(w, c)| format!("{w} ({c})"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn median_of(lengths: &[usize]) -> Option<PyNumber> {
    let obs: Vec<(f64, f64)> = lengths.iter().map(|&l| (l as f64, 1.0)).collect();
    weighted_median(&obs).map(PyNumber::clean)
}

fn rate_per_1k(count: usize, words: usize) -> Option<f64> {
    if words == 0 {
        return None;
    }
    Some(round_half_to_even(
        1000.0 * (count as f64) / (words as f64),
        4,
    ))
}

fn trailing_newline(text: &str) -> String {
    if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

fn repeated_counts(counts: HashMap<String, usize>) -> IndexMap<String, usize> {
    let mut items: Vec<(String, usize)> = counts.into_iter().filter(|&(_, c)| c >= 2).collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items.into_iter().collect()
}
