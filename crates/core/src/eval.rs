//! Held-out evaluation: does the judge score track the writer's edits?
//! Mirrors `lib/ghostless/eval.py`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::checks::{empty_confirmed_checks, grade_confirmed};
use crate::error::CoreError;
use crate::io::{format_python_float, round_half_to_even};
use crate::judge::{JudgeOptions, judge_text};
use crate::learn::diff_texts;
use crate::mt19937::Mt19937;
use crate::project::{
    SKIP_NAMES, TEXT_SUFFIXES, discover, load_manifest, pair_file_path, rel_posix,
    require_contained_path, sorted_gold_metas,
};
use crate::schema::{
    AcceptanceSummary, CompiledStats, ConfidenceLevel, CorpusConfidence, CorrelationSummary,
    EvalItem, EvalReport, EvalTrainSummary, HoldoutCase, HoldoutEval, HoldoutSummary, Kind,
    Manifest, ScoreGroup, Tier,
};
use crate::stats::{Piece, compile_stats, corpus_confidence};
use crate::text::{raw_words, split_frontmatter};

/// A pair at or below this edit rate counts as accepted.
pub const ACCEPT_EDIT_RATE: f64 = 0.15;
pub const DEFAULT_HOLDOUT_SHARE: f64 = 0.3;
pub const MIN_CORRELATION_POINTS: usize = 3;
pub const MAX_ITEMS_IN_REPORT: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct EditPair {
    pub slug: String,
    pub section: Option<String>,
    pub origin: Option<String>,
    pub before: String,
    pub after: String,
    pub after_path: String,
    pub edit_rate: f64,
}

/// Read `gold/<slug>/` pairs and recompute the #10 edit rate from the files.
pub fn load_edit_pairs(root: &Path) -> (Vec<EditPair>, Vec<String>) {
    let mut pairs = Vec::new();
    let mut notes = Vec::new();
    let folder = root.join("gold");
    if !folder.is_dir() {
        return (pairs, notes);
    }

    for meta_path in sorted_gold_metas(root) {
        let pair_parent = meta_path.parent().unwrap_or(&folder);
        let pair_name = pair_parent
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let meta_str = meta_path.to_string_lossy().into_owned();

        let pair_dir = match require_contained_path(&folder, pair_parent, &meta_str) {
            Ok(dir) => dir,
            Err(_) => {
                notes.push(format!(
                    "Skipped {pair_name}: before/after file escapes pair directory."
                ));
                continue;
            }
        };

        let meta_val: Value = match fs::read_to_string(&meta_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        {
            Some(val) => val,
            None => {
                notes.push(format!("Skipped {pair_name}: unreadable meta.json."));
                continue;
            }
        };
        let Some(meta) = meta_val.as_object() else {
            notes.push(format!("Skipped {pair_name}: meta.json is not an object."));
            continue;
        };

        let before_path =
            match pair_file_path(meta, &meta_path, "beforeFile", "before.md", Some(&pair_dir)) {
                Ok(path) => path,
                Err(exc) => {
                    push_pair_path_note(&mut notes, &pair_name, &exc);
                    continue;
                }
            };
        let after_path =
            match pair_file_path(meta, &meta_path, "afterFile", "after.md", Some(&pair_dir)) {
                Ok(path) => path,
                Err(exc) => {
                    push_pair_path_note(&mut notes, &pair_name, &exc);
                    continue;
                }
            };

        if !before_path.is_file() || !after_path.is_file() {
            notes.push(format!(
                "Skipped {pair_name}: before/after file is missing."
            ));
            continue;
        }

        let (before, after) = match (
            fs::read_to_string(&before_path),
            fs::read_to_string(&after_path),
        ) {
            (Ok(b), Ok(a)) => (b, a),
            _ => {
                notes.push(format!("Skipped {pair_name}: pair is not readable UTF-8."));
                continue;
            }
        };

        if before.trim().is_empty() || after.trim().is_empty() {
            notes.push(format!("Skipped {pair_name}: empty before or after."));
            continue;
        }

        let section = meta
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin = meta
            .get("origin")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let relative_after = rel_posix(root, &after_path);
        let edit_rate = diff_texts(&before, &after).edit_rate;

        pairs.push(EditPair {
            slug: pair_name,
            section,
            origin,
            before,
            after,
            after_path: relative_after,
            edit_rate,
        });
    }

    (pairs, notes)
}

fn push_pair_path_note(notes: &mut Vec<String>, pair_name: &str, exc: &CoreError) {
    let msg = exc.to_string();
    if msg.contains("escapes") || msg.contains("not a valid path") {
        notes.push(format!(
            "Skipped {pair_name}: before/after file escapes pair directory."
        ));
    } else {
        notes.push(format!("Skipped {pair_name}: {msg}"));
    }
}

/// Seeded, deterministic train/holdout split using CPython-exact MT19937 sampling.
pub fn split_items<T: Clone>(items: &[T], holdout: Option<i64>, seed: i64) -> (Vec<T>, Vec<T>) {
    if items.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let raw_count = match holdout {
        Some(h) => h,
        None => {
            let share = round_half_to_even((items.len() as f64) * DEFAULT_HOLDOUT_SHARE, 0) as i64;
            share.max(1)
        }
    };
    let count = raw_count.clamp(1, items.len() as i64) as usize;
    let mut rng = Mt19937::from_seed(seed);
    let picked: HashSet<usize> = rng.sample_indices(items.len(), count).into_iter().collect();

    let mut train = Vec::with_capacity(items.len() - count);
    let mut held = Vec::with_capacity(count);
    for (index, item) in items.iter().enumerate() {
        if picked.contains(&index) {
            held.push(item.clone());
        } else {
            train.push(item.clone());
        }
    }
    (train, held)
}

/// Read prose files under `holdouts/` without letting them enter the build corpus.
pub fn load_holdouts(
    root: &Path,
    manifest: &Manifest,
) -> Result<(Vec<Piece>, Vec<String>), CoreError> {
    let folder = root.join("holdouts");
    if !folder.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }
    let gold_weight = manifest.weights[&Tier::Gold];
    let mut notes = Vec::new();
    let mut paths = Vec::new();
    collect_holdout_files(&folder, &folder, &mut paths);
    paths.sort_by(|a, b| a.components().cmp(b.components()));

    let mut pieces = Vec::new();
    for path in paths {
        let resolved = require_contained_path(&folder, &path, &path.to_string_lossy())?;
        let label = rel_posix(root, &resolved);
        let bytes = match fs::read(&resolved) {
            Ok(b) => b,
            Err(exc) => {
                notes.push(format!("Skipped {label}: {exc}"));
                continue;
            }
        };
        let raw = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                notes.push(format!("Skipped {label}: not valid UTF-8."));
                continue;
            }
        };
        let (meta, body) = split_frontmatter(&raw);
        let text = body.trim().to_string();
        if text.is_empty() {
            continue;
        }
        let relative = path.strip_prefix(&folder).unwrap_or(&path);
        let rel_parts: Vec<String> = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let meta_section = meta.get("section").filter(|s| !s.is_empty()).cloned();
        let section = meta_section.or_else(|| {
            if rel_parts.len() > 1 {
                Some(rel_parts[0].clone())
            } else {
                None
            }
        });
        pieces.push(Piece {
            path: label,
            tier: Tier::Gold,
            kind: Kind::Prose,
            section,
            weight: gold_weight,
            text,
            origin: Some("unaided".to_string()),
            learned: false,
            confirmation: Some("origin".to_string()),
            model: None,
            tool: None,
        });
    }
    pieces.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((pieces, notes))
}

fn collect_holdout_files(folder: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(relative) = path.strip_prefix(folder) else {
            continue;
        };
        let has_hidden = relative.components().any(|comp| {
            comp.as_os_str()
                .to_str()
                .is_some_and(|s| s.starts_with('.'))
        });
        if has_hidden {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_holdout_files(folder, &path, out);
        } else if path.is_file() {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower_name = name.to_lowercase();
            if SKIP_NAMES.contains(&lower_name.as_str()) {
                continue;
            }
            let has_suffix = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_lowercase()))
                .is_some_and(|s| TEXT_SUFFIXES.contains(&s.as_str()));
            if has_suffix {
                out.push(path);
            }
        }
    }
}

struct EvalContext<'a> {
    weights: &'a IndexMap<Tier, f64>,
    minimum: usize,
    fail_under: i64,
    overrides: &'a Map<String, Value>,
    placeholder: &'a str,
}

/// Run the held-out evaluation for one voice project.
pub fn evaluate(
    root: &Path,
    holdout: Option<i64>,
    seed: i64,
    cv: Option<bool>,
) -> Result<EvalReport, CoreError> {
    if cv == Some(true) && holdout.is_some() {
        return Err(CoreError::project(
            "Pass either --cv or --holdout, not both.",
        ));
    }
    let manifest = load_manifest(root)?;
    let pieces = discover(root, &manifest)?;
    let mut overrides_map = Map::new();
    for (k, v) in &manifest.overrides {
        if let Some(num) = serde_json::Number::from_f64(*v) {
            overrides_map.insert(k.clone(), Value::Number(num));
        }
    }
    let ctx = EvalContext {
        weights: &manifest.weights,
        minimum: manifest.gold_voice_minimum,
        fail_under: manifest.fail_under,
        overrides: &overrides_map,
        placeholder: &manifest.placeholder,
    };

    let (holdouts, holdout_notes) = load_holdouts(root, &manifest)?;
    let holdout_eval = evaluate_holdouts(&pieces, &holdouts, &ctx)?;

    let (pairs, pair_notes) = load_edit_pairs(root);
    let mut notes = holdout_notes;
    notes.extend(pair_notes);

    if cv == Some(true) && pairs.is_empty() {
        return Err(CoreError::project(
            "--cv needs learned edit pairs. Without them, eval holds out gold prose pieces.",
        ));
    }

    if !pairs.is_empty() {
        let use_cv = cv.unwrap_or(holdout.is_none() && (3..=30).contains(&pairs.len()));
        let (mut report, held_pairs) = if use_cv {
            let rep = evaluate_edits_cv(&pieces, &pairs, &ctx, seed, notes)?;
            (rep, pairs)
        } else {
            let rep = evaluate_edits(&pieces, &pairs, &ctx, holdout, seed, notes)?;
            let (_, held) = split_items(&pairs, holdout, seed);
            (rep, held)
        };
        report.holdouts = holdout_eval;
        let held_payload: Vec<HoldoutCase> = held_pairs
            .iter()
            .map(|pair| HoldoutCase {
                slug: pair.slug.clone(),
                section: pair.section.clone(),
                before: pair.before.clone(),
            })
            .collect();
        report.confirmed_checks = Some(grade_confirmed(root, &held_payload, seed, None, None)?);
        return Ok(report);
    }

    let gold_prose_count = pieces
        .iter()
        .filter(|piece| piece.tier == Tier::Gold && piece.kind == Kind::Prose)
        .count();
    if let Some(he) = holdout_eval.as_ref()
        && gold_prose_count < 2
    {
        return Ok(EvalReport {
            ok: true,
            mode: "holdouts".to_string(),
            cv: false,
            error: None,
            seed,
            total_count: holdouts.len(),
            holdout_count: holdouts.len(),
            train: Some(he.train.clone()),
            holdout: Some(he.summary.clone()),
            correlation: Some(CorrelationSummary {
                pearson: None,
                spearman: None,
                n: 0,
            }),
            acceptance: None,
            direction: "unknown".to_string(),
            verdict: "Evaluated files in holdouts/ against the corpus targets (no edit pairs yet)."
                .to_string(),
            items: he.items.clone(),
            holdouts: holdout_eval,
            confirmed_checks: Some(empty_confirmed_checks(
                "No edit pairs, so there are no confirmed checks to grade.",
            )),
            notes,
        });
    }

    let mut report = evaluate_prose(&pieces, &ctx, holdout, seed, notes)?;
    report.cv = false;
    report.holdouts = holdout_eval;
    report.confirmed_checks = Some(empty_confirmed_checks(
        "No edit pairs, so there are no confirmed checks to grade.",
    ));
    Ok(report)
}

fn stats_to_map(stats: &CompiledStats) -> Result<Map<String, Value>, CoreError> {
    match serde_json::to_value(stats)? {
        Value::Object(map) => Ok(map),
        _ => Err(CoreError::project("compiled stats must be an object")),
    }
}

fn evaluate_holdouts(
    pieces: &[Piece],
    holdouts: &[Piece],
    ctx: &EvalContext<'_>,
) -> Result<Option<HoldoutEval>, CoreError> {
    if holdouts.is_empty() || pieces.is_empty() {
        return Ok(None);
    }
    let stats = compile_stats(pieces, ctx.weights, ctx.minimum, None);
    let stats_map = stats_to_map(&stats)?;
    let confidence = corpus_confidence(&stats_map, None);
    let mut items = Vec::with_capacity(holdouts.len());
    for piece in holdouts {
        items.push(judge_prose_piece(piece, &stats_map, ctx)?);
    }
    Ok(Some(HoldoutEval {
        pieces: holdouts.len(),
        train: train_block(pieces, &confidence),
        summary: holdout_block(&items),
        items,
    }))
}

fn evaluate_edits(
    pieces: &[Piece],
    pairs: &[EditPair],
    ctx: &EvalContext<'_>,
    holdout: Option<i64>,
    seed: i64,
    mut notes: Vec<String>,
) -> Result<EvalReport, CoreError> {
    let (_, held) = split_items(pairs, holdout, seed);
    let held_paths: HashSet<&str> = held.iter().map(|p| p.after_path.as_str()).collect();
    let train_pieces: Vec<Piece> = pieces
        .iter()
        .filter(|p| !held_paths.contains(p.path.as_str()))
        .cloned()
        .collect();
    if train_pieces.is_empty() {
        return Ok(failure_report(
            "edits",
            "Holding out every edit pair left no corpus to build targets from. \
             Add writing to corpus/ or hold out fewer pairs.",
            notes,
            seed,
            false,
        ));
    }
    let stats = compile_stats(&train_pieces, ctx.weights, ctx.minimum, None);
    let stats_map = stats_to_map(&stats)?;
    let confidence = corpus_confidence(&stats_map, None);
    if confidence.level == ConfidenceLevel::Low {
        notes.push(
            "The train sample is small, so treat the correlation as a direction, not a verdict."
                .to_string(),
        );
    }
    let mut items = Vec::with_capacity(held.len());
    for pair in &held {
        items.push(judge_edit_pair(pair, &stats_map, ctx)?);
    }
    Ok(finalize_edits_report(
        pairs,
        &train_pieces,
        &confidence,
        items,
        seed,
        notes,
        false,
    ))
}

fn evaluate_edits_cv(
    pieces: &[Piece],
    pairs: &[EditPair],
    ctx: &EvalContext<'_>,
    seed: i64,
    mut notes: Vec<String>,
) -> Result<EvalReport, CoreError> {
    let mut items = Vec::with_capacity(pairs.len());
    let mut fold_trains: Vec<(Vec<Piece>, CorpusConfidence)> = Vec::new();
    for pair in pairs {
        let train_pieces: Vec<Piece> = pieces
            .iter()
            .filter(|p| p.path != pair.after_path)
            .cloned()
            .collect();
        if train_pieces.is_empty() {
            items.push(edit_item(
                pair,
                None,
                false,
                Some(
                    "Holding out this edit pair left no corpus to build targets from.".to_string(),
                ),
            ));
            continue;
        }
        let stats = compile_stats(&train_pieces, ctx.weights, ctx.minimum, None);
        let stats_map = stats_to_map(&stats)?;
        let confidence = corpus_confidence(&stats_map, None);
        fold_trains.push((train_pieces, confidence));
        items.push(judge_edit_pair(pair, &stats_map, ctx)?);
    }
    if fold_trains.is_empty() {
        return Ok(failure_report(
            "edits",
            "Holding out an edit pair left no corpus to build targets from. Add writing to corpus/.",
            notes,
            seed,
            true,
        ));
    }
    let (smallest_train, smallest_confidence) = fold_trains
        .iter()
        .min_by_key(|(train, conf)| (train.len(), conf.words))
        .expect("fold_trains is non-empty");
    if smallest_confidence.level == ConfidenceLevel::Low {
        notes.push(
            "The train sample is small, so treat the correlation as a direction, not a verdict."
                .to_string(),
        );
    }
    Ok(finalize_edits_report(
        pairs,
        smallest_train,
        smallest_confidence,
        items,
        seed,
        notes,
        true,
    ))
}

fn edit_item(pair: &EditPair, score: Option<i64>, ok: bool, error: Option<String>) -> EvalItem {
    EvalItem::Edit {
        slug: pair.slug.clone(),
        section: pair.section.clone(),
        origin: pair.origin.clone(),
        words: raw_words(&pair.before).len(),
        score,
        ok,
        edit_rate: round_half_to_even(pair.edit_rate, 4),
        accepted: pair.edit_rate <= ACCEPT_EDIT_RATE,
        error: error.filter(|e| !e.is_empty()),
    }
}

fn judge_edit_pair(
    pair: &EditPair,
    stats: &Map<String, Value>,
    ctx: &EvalContext<'_>,
) -> Result<EvalItem, CoreError> {
    let section = if section_exists(stats, pair.section.as_deref()) {
        pair.section.as_deref()
    } else {
        None
    };
    let report = judge_text(
        &pair.before,
        stats,
        &JudgeOptions {
            section,
            fail_under: ctx.fail_under,
            overrides: Some(ctx.overrides),
            placeholder: Some(ctx.placeholder),
        },
    )?;
    let score = if report.error.as_deref().is_some_and(|e| !e.is_empty()) {
        None
    } else {
        Some(report.score)
    };
    Ok(edit_item(pair, score, report.ok, report.error))
}

fn finalize_edits_report(
    pairs: &[EditPair],
    train_pieces: &[Piece],
    confidence: &CorpusConfidence,
    items: Vec<EvalItem>,
    seed: i64,
    mut notes: Vec<String>,
    cv: bool,
) -> EvalReport {
    let scored: Vec<&EvalItem> = items.iter().filter(|item| item.score().is_some()).collect();
    let n = scored.len();
    let mut pairs_for_stats: Vec<(f64, f64)> = Vec::with_capacity(n);
    for item in &scored {
        if let (Some(score), Some(rate)) = (item.score(), item.edit_rate()) {
            pairs_for_stats.push((score as f64, rate));
        }
    }
    let pearson_val = pearson(&pairs_for_stats);
    let spearman_val = spearman(&pairs_for_stats);
    let direction_val = direction(pearson_val, spearman_val);

    if n < items.len() {
        notes.push(format!(
            "{} held-out pair(s) could not be scored.",
            items.len() - n
        ));
    }
    if n < MIN_CORRELATION_POINTS {
        notes.push(format!(
            "Only {n} held-out pair(s) produced a score. Three or more are needed to say anything about correlation."
        ));
    }

    let accepted_scores: Vec<f64> = scored
        .iter()
        .filter(|item| item.accepted())
        .filter_map(|item| item.score().map(|s| s as f64))
        .collect();
    let revised_scores: Vec<f64> = scored
        .iter()
        .filter(|item| !item.accepted())
        .filter_map(|item| item.score().map(|s| s as f64))
        .collect();
    let accepted_mean = mean(&accepted_scores);
    let revised_mean = mean(&revised_scores);
    let acceptance = AcceptanceSummary {
        threshold: ACCEPT_EDIT_RATE,
        accepted: ScoreGroup {
            count: accepted_scores.len(),
            mean_score: accepted_mean,
        },
        revised: ScoreGroup {
            count: revised_scores.len(),
            mean_score: revised_mean,
        },
        score_gap: gap(accepted_mean, revised_mean),
    };

    let holdout_summary = holdout_block(&items);
    EvalReport {
        ok: true,
        mode: "edits".to_string(),
        cv,
        error: None,
        seed,
        total_count: pairs.len(),
        holdout_count: items.len(),
        train: Some(train_block(train_pieces, confidence)),
        holdout: Some(holdout_summary),
        correlation: Some(CorrelationSummary {
            pearson: pearson_val,
            spearman: spearman_val,
            n,
        }),
        acceptance: Some(acceptance),
        direction: direction_val.to_string(),
        verdict: verdict(n, direction_val, spearman_val.or(pearson_val)),
        items,
        holdouts: None,
        confirmed_checks: None,
        notes,
    }
}

fn evaluate_prose(
    pieces: &[Piece],
    ctx: &EvalContext<'_>,
    holdout: Option<i64>,
    seed: i64,
    mut notes: Vec<String>,
) -> Result<EvalReport, CoreError> {
    let gold: Vec<Piece> = pieces
        .iter()
        .filter(|p| p.tier == Tier::Gold && p.kind == Kind::Prose)
        .cloned()
        .collect();
    if gold.len() < 2 {
        return Ok(failure_report(
            "prose",
            "Need at least two gold prose pieces to hold one out. Add writing to corpus/gold or learn an edit pair.",
            notes,
            seed,
            false,
        ));
    }
    let (_, held) = split_items(&gold, holdout, seed);
    let held_paths: HashSet<&str> = held.iter().map(|p| p.path.as_str()).collect();
    let train_pieces: Vec<Piece> = pieces
        .iter()
        .filter(|p| !held_paths.contains(p.path.as_str()))
        .cloned()
        .collect();
    if train_pieces.is_empty() {
        return Ok(failure_report(
            "prose",
            "Holding out every gold piece left no corpus to build targets from. Hold out fewer pieces.",
            notes,
            seed,
            false,
        ));
    }

    let stats = compile_stats(&train_pieces, ctx.weights, ctx.minimum, None);
    let stats_map = stats_to_map(&stats)?;
    let confidence = corpus_confidence(&stats_map, None);

    let mut items = Vec::with_capacity(held.len());
    for piece in &held {
        items.push(judge_prose_piece(piece, &stats_map, ctx)?);
    }

    notes.push(
        "No edit pairs captured yet. This only checks that the score generalizes \
         to unseen gold; run `ghostless learn` after an editing session to test acceptance."
            .to_string(),
    );
    let unscored = items.iter().filter(|item| item.score().is_none()).count();
    if unscored > 0 {
        notes.push(format!("{unscored} held-out piece(s) could not be scored."));
    }

    let holdout_summary = holdout_block(&items);
    Ok(EvalReport {
        ok: true,
        mode: "prose".to_string(),
        cv: false,
        error: None,
        seed,
        total_count: gold.len(),
        holdout_count: held.len(),
        train: Some(train_block(&train_pieces, &confidence)),
        holdout: Some(holdout_summary),
        correlation: Some(CorrelationSummary {
            pearson: None,
            spearman: None,
            n: 0,
        }),
        acceptance: None,
        direction: "unknown".to_string(),
        verdict: "No edit pairs yet, so acceptance cannot be measured. \
             The held-out score only shows whether the targets travel."
            .to_string(),
        items,
        holdouts: None,
        confirmed_checks: None,
        notes,
    })
}

fn judge_prose_piece(
    piece: &Piece,
    stats: &Map<String, Value>,
    ctx: &EvalContext<'_>,
) -> Result<EvalItem, CoreError> {
    let section = if section_exists(stats, piece.section.as_deref()) {
        piece.section.as_deref()
    } else {
        None
    };
    let report = judge_text(
        &piece.text,
        stats,
        &JudgeOptions {
            section,
            fail_under: ctx.fail_under,
            overrides: Some(ctx.overrides),
            placeholder: Some(ctx.placeholder),
        },
    )?;
    let score = if report.error.as_deref().is_some_and(|e| !e.is_empty()) {
        None
    } else {
        Some(report.score)
    };
    Ok(EvalItem::Piece {
        path: piece.path.clone(),
        section: piece.section.clone(),
        words: raw_words(&piece.text).len(),
        score,
        ok: report.ok,
        error: report.error.filter(|e| !e.is_empty()),
    })
}

fn failure_report(
    mode: &str,
    message: &str,
    notes: Vec<String>,
    seed: i64,
    cv: bool,
) -> EvalReport {
    EvalReport {
        ok: false,
        mode: mode.to_string(),
        cv,
        error: Some(message.to_string()),
        seed,
        total_count: 0,
        holdout_count: 0,
        train: None,
        holdout: None,
        correlation: None,
        acceptance: None,
        direction: "unknown".to_string(),
        verdict: String::new(),
        items: Vec::new(),
        holdouts: None,
        confirmed_checks: None,
        notes,
    }
}

fn section_exists(stats: &Map<String, Value>, section: Option<&str>) -> bool {
    let Some(sec) = section.filter(|s| !s.is_empty()) else {
        return false;
    };
    stats
        .get("sections")
        .and_then(Value::as_object)
        .is_some_and(|sections| sections.contains_key(sec))
}

fn train_block(pieces: &[Piece], confidence: &CorpusConfidence) -> EvalTrainSummary {
    EvalTrainSummary {
        pieces: pieces.len(),
        words: confidence.words,
        written_words: confidence.written_words,
        sentences: confidence.sentences,
        confidence: confidence.level,
    }
}

/// Summarize judged holdout items into mean/min/max score, mean edit rate, and pass rate.
pub fn holdout_block(items: &[EvalItem]) -> HoldoutSummary {
    let scores: Vec<f64> = items
        .iter()
        .filter_map(|item| item.score().map(|s| s as f64))
        .collect();
    let rates: Vec<f64> = items.iter().filter_map(EvalItem::edit_rate).collect();
    let judged = scores.len();
    let passed = items
        .iter()
        .filter(|item| item.score().is_some() && item.ok())
        .count();
    HoldoutSummary {
        pieces: items.len(),
        judged,
        mean_score: mean(&scores),
        min_score: scores.iter().copied().reduce(f64::min),
        max_score: scores.iter().copied().reduce(f64::max),
        mean_edit_rate: mean(&rates),
        pass_rate: if judged > 0 {
            Some(round_half_to_even((passed as f64) / (judged as f64), 4))
        } else {
            None
        },
    }
}

fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let sum: f64 = values.iter().sum();
    Some(round_half_to_even(sum / (values.len() as f64), 4))
}

fn gap(accepted: Option<f64>, revised: Option<f64>) -> Option<f64> {
    Some(round_half_to_even(accepted? - revised?, 4))
}

fn pearson(pairs: &[(f64, f64)]) -> Option<f64> {
    if pairs.len() < MIN_CORRELATION_POINTS {
        return None;
    }
    let n = pairs.len() as f64;
    let mean_x = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
    let mean_y = pairs.iter().map(|&(_, y)| y).sum::<f64>() / n;
    let numerator: f64 = pairs
        .iter()
        .map(|&(x, y)| (x - mean_x) * (y - mean_y))
        .sum();
    let sum_x: f64 = pairs.iter().map(|&(x, _)| (x - mean_x).powi(2)).sum();
    let sum_y: f64 = pairs.iter().map(|&(_, y)| (y - mean_y).powi(2)).sum();
    if sum_x <= 0.0 || sum_y <= 0.0 {
        return None;
    }
    Some(round_half_to_even(numerator / (sum_x * sum_y).sqrt(), 4))
}

fn spearman(pairs: &[(f64, f64)]) -> Option<f64> {
    if pairs.len() < MIN_CORRELATION_POINTS {
        return None;
    }
    let xs: Vec<f64> = pairs.iter().map(|&(x, _)| x).collect();
    let ys: Vec<f64> = pairs.iter().map(|&(_, y)| y).collect();
    let ranked: Vec<(f64, f64)> = ranks(&xs).into_iter().zip(ranks(&ys)).collect();
    pearson(&ranked)
}

fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut out = vec![0.0; values.len()];
    let mut index = 0;
    while index < order.len() {
        let mut last = index;
        while last + 1 < order.len() && values[order[last + 1]] == values[order[index]] {
            last += 1;
        }
        let rank = ((index + last) as f64) / 2.0 + 1.0;
        for &pos in &order[index..=last] {
            out[pos] = rank;
        }
        index = last + 1;
    }
    out
}

fn direction(pearson_val: Option<f64>, spearman_val: Option<f64>) -> &'static str {
    let Some(value) = spearman_val.or(pearson_val) else {
        return "unknown";
    };
    if value.abs() < 0.3 {
        return "none";
    }
    if value < 0.0 { "negative" } else { "positive" }
}

fn verdict(n: usize, direction_val: &str, value: Option<f64>) -> String {
    if n < MIN_CORRELATION_POINTS {
        return format!(
            "Only {n} held-out pair(s) produced a score; too few to measure a correlation."
        );
    }
    let Some(v) = value else {
        return "Scores or edit rates did not vary across the held-out pairs.".to_string();
    };
    match direction_val {
        "negative" => format!("Higher scores came with lighter edits (r={v:.2}, n={n})."),
        "positive" => {
            format!(
                "Higher scores came with heavier edits, so the score points the wrong way (r={v:.2}, n={n})."
            )
        }
        "none" => format!("Scores and edit rates moved independently (r={v:.2}, n={n})."),
        _ => "There is not enough variation to judge the score.".to_string(),
    }
}

/// Human-readable evaluation report matching `lib/ghostless/eval.py::format_eval`.
pub fn format_eval(report: &EvalReport) -> String {
    if !report.ok {
        let err_text = report
            .error
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("evaluation could not run");
        let mut lines = vec![format!("ghostless eval: {err_text}")];
        lines.extend(format_checks(report));
        for note in report.notes.iter().filter(|n| !n.is_empty()) {
            lines.push(format!("note: {note}"));
        }
        return format!("{}\n", lines.join("\n").trim_end());
    }

    let mode = report.mode.as_str();
    let headline = if report.cv {
        format!(
            "Leave-one-out evaluation: {} edit pairs (out-of-sample)",
            report.holdout_count
        )
    } else if mode == "holdouts" {
        format!(
            "Holdouts evaluation: {} piece(s) from holdouts/",
            report.holdout_count
        )
    } else {
        let peer = if mode == "edits" {
            "edit pairs"
        } else {
            "gold pieces"
        };
        format!(
            "Held-out evaluation: {} of {} {peer} held out (seed {})",
            report.holdout_count, report.total_count, report.seed
        )
    };

    let mut lines = vec![headline];
    if let Some(train) = &report.train {
        lines.push(format!(
            "train: {} pieces, {} words, {} sentences, {} confidence",
            train.pieces,
            train.words,
            train.sentences,
            train.confidence.as_str()
        ));
    }
    if let Some(holdout) = &report.holdout {
        lines.push(summary_line("held out", holdout, mode == "edits"));
    }
    if mode != "holdouts"
        && let Some(holdouts_block) = &report.holdouts
    {
        lines.push(summary_line("holdouts/", &holdouts_block.summary, false));
    }
    if mode == "edits"
        && let Some(corr) = &report.correlation
    {
        lines.push(format!(
            "correlation: pearson {}, spearman {} (n={})",
            fmt_opt_f64(corr.pearson),
            fmt_opt_f64(corr.spearman),
            corr.n
        ));
    }
    if !report.verdict.is_empty() {
        lines.push(report.verdict.clone());
    }
    lines.extend(format_checks(report));
    if mode == "edits"
        && let Some(acc) = &report.acceptance
    {
        let thresh =
            format_python_float(acc.threshold).unwrap_or_else(|| acc.threshold.to_string());
        lines.push(format!(
            "acceptance (edit rate <= {thresh}): {} accepted (mean score {}), {} revised (mean score {}), gap {}",
            acc.accepted.count,
            fmt_opt_f64(acc.accepted.mean_score),
            acc.revised.count,
            fmt_opt_f64(acc.revised.mean_score),
            fmt_opt_f64(acc.score_gap)
        ));
    }
    if !report.items.is_empty() {
        lines.push(String::new());
        lines.push("items:".to_string());
        for item in report.items.iter().take(MAX_ITEMS_IN_REPORT) {
            let mut line = format!("  {}  score {}", item.label(), fmt_opt_i64(item.score()));
            if mode == "edits" {
                line.push_str(&format!("  edit rate {}", fmt_opt_f64(item.edit_rate())));
                line.push_str(if item.accepted() {
                    "  accepted"
                } else {
                    "  revised"
                });
            }
            if let Some(err) = item.error().filter(|e| !e.is_empty()) {
                line.push_str(&format!("  ({err})"));
            }
            lines.push(line);
        }
        if report.items.len() > MAX_ITEMS_IN_REPORT {
            lines.push(format!(
                "  ... {} more",
                report.items.len() - MAX_ITEMS_IN_REPORT
            ));
        }
    }
    let notes: Vec<&str> = report
        .notes
        .iter()
        .map(String::as_str)
        .filter(|n| !n.is_empty())
        .collect();
    if !notes.is_empty() {
        lines.push(String::new());
        for note in notes {
            lines.push(format!("note: {note}"));
        }
    }
    format!("{}\n", lines.join("\n").trim_end())
}

fn summary_line(prefix: &str, block: &HoldoutSummary, include_edit_rate: bool) -> String {
    let mut line = format!(
        "{prefix}: {} judged, mean score {}",
        block.judged,
        fmt_opt_f64(block.mean_score)
    );
    if include_edit_rate {
        line.push_str(&format!(
            ", mean edit rate {}",
            fmt_opt_f64(block.mean_edit_rate)
        ));
    } else if let Some(pass_rate) = block.pass_rate {
        line.push_str(&format!(", pass rate {:.0}%", pass_rate * 100.0));
    }
    line
}

fn format_checks(report: &EvalReport) -> Vec<String> {
    let Some(block) = &report.confirmed_checks else {
        return Vec::new();
    };
    let line = if let Some(label) = block.label.as_deref().filter(|l| !l.is_empty()) {
        let mut s = format!("confirmed checks: {label}");
        if block.fresh {
            s.push_str(" (fresh session)");
        } else if block.session.as_deref().is_some_and(|id| !id.is_empty()) {
            s.push_str(" (same session)");
        }
        s
    } else {
        "confirmed checks: none".to_string()
    };
    let mut lines = vec![line];
    if let Some(note) = block.note.as_deref().filter(|n| !n.is_empty()) {
        lines.push(format!("  {note}"));
    }
    let failing: Vec<_> = block.items.iter().filter(|item| !item.pass).collect();
    if !failing.is_empty() {
        lines.push("  failing:".to_string());
        for item in failing.iter().take(8) {
            lines.push(format!("    {} {}: {}", item.slug, item.case, item.text));
        }
        if failing.len() > 8 {
            lines.push(format!("    ... {} more", failing.len() - 8));
        }
    }
    lines
}

fn fmt_opt_i64(value: Option<i64>) -> String {
    match value {
        None => "n/a".to_string(),
        Some(v) => v.to_string(),
    }
}

fn fmt_opt_f64(value: Option<f64>) -> String {
    let Some(v) = value else {
        return "n/a".to_string();
    };
    let formatted = format!("{v:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::init_project;
    use serde_json::json;
    use tempfile::TempDir;

    const WRITER: &str = "I keep the note short. I don't polish the first line.\n\n\
        And I stop when the coffee is cold. So the page stays messy.";
    const AI_DRAFT: &str = "Furthermore, we must delve into a seamless tapestry that elevates the work \
        and fosters alignment across every layer of the organization.";

    fn write_pair(root: &Path, slug: &str, origin: &str, before: &str, after: &str) {
        let dir = root.join("gold").join(slug);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("before.md"), before).unwrap();
        fs::write(dir.join("after.md"), after).unwrap();
        fs::write(
            dir.join("meta.json"),
            json!({
                "date": &slug[..10],
                "section": "notes",
                "origin": origin,
                "kind": "prose",
                "beforeFile": "before.md",
                "afterFile": "after.md"
            })
            .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn split_items_matches_python_rounding_and_seeds() {
        let items: Vec<usize> = (0..10).collect();
        let (train, held) = split_items(&items, None, 7);
        assert_eq!(held, vec![2, 5, 6]);
        assert_eq!(train, vec![0, 1, 3, 4, 7, 8, 9]);

        // Half-to-even rounding on default share 0.3: 5*0.3=1.5 -> 2, 15*0.3=4.5 -> 4
        let (_, held5) = split_items(&(0..5).collect::<Vec<_>>(), None, 0);
        assert_eq!(held5.len(), 2);
        let (_, held15) = split_items(&(0..15).collect::<Vec<_>>(), None, 0);
        assert_eq!(held15.len(), 4);

        let (train_all, held_all) = split_items(&[1, 2], Some(2), 0);
        assert!(train_all.is_empty());
        assert_eq!(held_all, vec![1, 2]);

        let (empty_t, empty_h) = split_items::<usize>(&[], None, 0);
        assert!(empty_t.is_empty());
        assert!(empty_h.is_empty());
    }

    #[test]
    fn holdout_block_uses_judged_denominator() {
        let items = vec![
            EvalItem::Piece {
                path: "a.md".into(),
                section: None,
                words: 10,
                score: Some(90),
                ok: true,
                error: None,
            },
            EvalItem::Piece {
                path: "b.md".into(),
                section: None,
                words: 10,
                score: Some(40),
                ok: false,
                error: None,
            },
            EvalItem::Piece {
                path: "c.md".into(),
                section: None,
                words: 0,
                score: None,
                ok: false,
                error: Some("Draft is empty.".into()),
            },
        ];
        let summary = holdout_block(&items);
        assert_eq!(summary.pieces, 3);
        assert_eq!(summary.judged, 2);
        assert_eq!(summary.mean_score, Some(65.0));
        assert_eq!(summary.min_score, Some(40.0));
        assert_eq!(summary.max_score, Some(90.0));
        assert_eq!(summary.pass_rate, Some(0.5));

        let empty = holdout_block(&[]);
        assert_eq!(empty.pieces, 0);
        assert_eq!(empty.judged, 0);
        assert_eq!(empty.mean_score, None);
        assert_eq!(empty.pass_rate, None);
    }

    #[test]
    fn correlation_helpers_handle_ties_constants_and_small_n() {
        assert_eq!(pearson(&[(1.0, 2.0), (2.0, 1.0)]), None);
        assert_eq!(spearman(&[(1.0, 2.0), (2.0, 1.0)]), None);
        assert_eq!(pearson(&[(5.0, 1.0), (5.0, 2.0), (5.0, 3.0)]), None);
        assert_eq!(
            pearson(&[(90.0, 0.05), (60.0, 0.5), (30.0, 0.95)]),
            Some(-1.0)
        );
        assert_eq!(
            spearman(&[(90.0, 0.05), (60.0, 0.5), (60.0, 0.95)]),
            Some(-0.866)
        );
        assert_eq!(ranks(&[10.0, 20.0, 20.0, 30.0]), vec![1.0, 2.5, 2.5, 4.0]);
    }

    #[test]
    fn load_holdouts_filters_ignored_and_non_utf8_files() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        let holdouts = root.join("holdouts");
        fs::write(holdouts.join("README.md"), "Ignored readme.\n").unwrap();
        fs::write(holdouts.join(".hidden.md"), "Ignored dotfile.\n").unwrap();
        fs::create_dir_all(holdouts.join(".hidden-dir")).unwrap();
        fs::write(holdouts.join(".hidden-dir/secret.md"), "Ignored.\n").unwrap();
        fs::write(holdouts.join("image.png"), "not prose\n").unwrap();
        fs::write(holdouts.join("empty.md"), "   \n").unwrap();
        fs::write(
            holdouts.join("only-frontmatter.md"),
            "---\nsection: notes\n---\n\n",
        )
        .unwrap();
        fs::write(holdouts.join("plain.txt"), "Top level holdout prose.\n").unwrap();
        fs::create_dir_all(holdouts.join("notes")).unwrap();
        fs::write(holdouts.join("notes/first.md"), "Subfolder holdout.\n").unwrap();
        fs::write(
            holdouts.join("notes/override.markdown"),
            "---\nsection: essays\n---\nFrontmatter section wins.\n",
        )
        .unwrap();
        fs::write(holdouts.join("bad.md"), b"\xff\xfe not utf-8").unwrap();

        let manifest = load_manifest(&root).unwrap();
        let (pieces, notes) = load_holdouts(&root, &manifest).unwrap();
        assert_eq!(notes, vec!["Skipped holdouts/bad.md: not valid UTF-8."]);
        let paths: Vec<&str> = pieces.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "holdouts/notes/first.md",
                "holdouts/notes/override.markdown",
                "holdouts/plain.txt",
            ]
        );
        let sections: Vec<Option<&str>> = pieces.iter().map(|p| p.section.as_deref()).collect();
        assert_eq!(sections, vec![Some("notes"), Some("essays"), None]);
    }

    #[test]
    fn loocv_excludes_pair_after_tell_from_own_fold() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        let pair1_before = "I keep the delve short. I don't polish the first line.\n\n\
            And I stop when the coffee is cold. So the page stays messy.\n";
        let pair1_after = "I keep the delve short. I don't polish the first line.\n\n\
            And I stop when the coffee is cold. So the page stays tidy.\n";
        write_pair(
            &root,
            "2026-01-01-notes",
            "writer-first",
            pair1_before,
            pair1_after,
        );
        write_pair(&root, "2026-01-02-notes", "writer-first", WRITER, WRITER);

        // Two pairs: auto-CV is off by default.
        let default_rep = evaluate(&root, None, 0, None).unwrap();
        assert!(!default_rep.cv);
        assert_eq!(default_rep.holdout_count, 1);

        // Explicit CV scores both pairs out-of-sample without leaking pair 1's "delve".
        let cv_rep = evaluate(&root, None, 0, Some(true)).unwrap();
        assert!(cv_rep.ok);
        assert!(cv_rep.cv);
        assert_eq!(cv_rep.holdout_count, 2);
        let score_of = |slug: &str| {
            cv_rep
                .items
                .iter()
                .find(|i| i.label() == slug)
                .and_then(EvalItem::score)
                .unwrap()
        };
        assert!(score_of("2026-01-01-notes") <= 90);
        assert_eq!(score_of("2026-01-02-notes"), 100);
    }

    #[test]
    fn evaluate_recomputes_stale_meta_edit_rate_and_correlates_negatively() {
        let tmp = TempDir::new().unwrap();
        let root = init_project(&tmp.path().join("voice"), false, false).unwrap();
        fs::write(root.join("corpus/gold/desk.md"), WRITER).unwrap();
        fs::write(
            root.join("corpus/gold/walk.md"),
            "I take the long way home. So the walk clears my head.\n\nAnd I leave the phone behind when I go.",
        )
        .unwrap();
        write_pair(&root, "2026-01-01-notes", "ai-first", WRITER, WRITER);
        write_pair(&root, "2026-01-02-notes", "ai-first", WRITER, WRITER);
        write_pair(&root, "2026-01-03-notes", "ai-first", AI_DRAFT, WRITER);
        write_pair(&root, "2026-01-04-notes", "ai-first", AI_DRAFT, WRITER);

        let report = evaluate(&root, Some(3), 0, None).unwrap();
        assert!(report.ok);
        assert_eq!(report.mode, "edits");
        assert!(!report.cv);
        assert_eq!(report.holdout_count, 3);
        assert_eq!(report.direction, "negative");
        let corr = report.correlation.as_ref().unwrap();
        assert_eq!(corr.n, 3);
        assert!(corr.pearson.unwrap() < 0.0);
        assert!(corr.spearman.unwrap() < 0.0);
        assert!(report.acceptance.as_ref().unwrap().score_gap.unwrap() > 0.0);
    }
}
