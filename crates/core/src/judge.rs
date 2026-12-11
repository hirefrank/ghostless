//! Score a draft against voice targets.
//! Mirrors `lib/ghostless/judge.py`.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value};

use crate::error::CoreError;
use crate::io::{py_repr_str, round_half_to_even};
use crate::schema::{
    BOTH_DIRECTIONS, BannedHit, ConfirmedRuleHit, JudgeCheck, JudgeReport, Kind, MetricBlock,
    PyNumber, StructureHitDict, Tier, metric_label,
};
use crate::stats::{Piece, apply_overrides, as_mapping, corpus_confidence, metrics_of, summarize};
use crate::tells::{ban_hits, structural_tells};
use crate::text::{casefold, strip_code_and_comments, strip_non_prose};

pub const DISTRIBUTION_ABS: f64 = 0.25;
pub const DISTRIBUTION_MIN_SENTENCES: f64 = 8.0;
pub const EM_DASH_ABS: f64 = 1.5;

fn tolerance_for(key: &str) -> Option<(f64, f64)> {
    match key {
        "medianSentenceLength" => Some((0.35, 4.0)),
        "contractionsPer1k" => Some((0.50, 8.0)),
        "iPer1k" => Some((0.50, 8.0)),
        "questionsPer1k" => Some((0.60, 3.0)),
        "openerShare" => Some((0.50, 0.12)),
        "medianParagraphLength" => Some((0.45, 20.0)),
        _ => None,
    }
}

fn placeholder_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[[A-Z][A-Z0-9 _\-]{1,}:[^\]]*\]").unwrap())
}

/// Build the case-insensitive regex matching `[<token>: ...]`.
pub fn placeholder_pattern(token: &str) -> Regex {
    let src = format!(r"(?i)\[{}:[^\]]*\]", regex::escape(token));
    Regex::new(&src).unwrap()
}

/// Find unfilled writer placeholders in prose and headings (ignoring code/comments/frontmatter).
pub fn find_placeholders(text: &str, placeholder: Option<&str>) -> Vec<String> {
    let cleaned = strip_code_and_comments(text);
    let mut found: Vec<String> = placeholder_re()
        .find_iter(&cleaned)
        .map(|m| m.as_str().to_string())
        .collect();
    if let Some(token) = placeholder
        && !token.is_empty()
    {
        let mut seen: HashSet<String> = found.iter().cloned().collect();
        let pat = placeholder_pattern(token);
        for m in pat.find_iter(&cleaned) {
            let hit = m.as_str().to_string();
            if seen.insert(hit.clone()) {
                found.push(hit);
            }
        }
    }
    found
}

/// Compute unweighted prose summary for a single draft string.
pub fn draft_summary(text: &str) -> MetricBlock {
    let piece = Piece::simple("draft", Tier::Gold, Kind::Prose, None, 1.0, text);
    summarize(&[piece], false, false)
}

/// Options for `judge_text`.
#[derive(Debug, Clone)]
pub struct JudgeOptions<'a> {
    pub section: Option<&'a str>,
    pub fail_under: i64,
    pub overrides: Option<&'a Map<String, Value>>,
    pub placeholder: Option<&'a str>,
}

impl Default for JudgeOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> JudgeOptions<'a> {
    pub fn new() -> Self {
        Self {
            section: None,
            fail_under: 70,
            overrides: None,
            placeholder: None,
        }
    }
}

/// Score `text` against compiled `stats` JSON object.
pub fn judge_text(
    text: &str,
    stats: &Map<String, Value>,
    options: &JudgeOptions<'_>,
) -> Result<JudgeReport, CoreError> {
    let (targets_opt, target_label) = targets_for(stats, options.section)?;
    let raw_overrides = stats.get("overrides").and_then(Value::as_object);
    let effective_overrides = options.overrides.or(raw_overrides);
    let empty_map = Map::new();
    let base_metrics = metrics_of(targets_opt).unwrap_or(&empty_map);
    let target_metrics = apply_overrides(base_metrics, effective_overrides);
    let confidence = corpus_confidence(stats, options.section);

    if text.trim().is_empty() {
        return Ok(JudgeReport {
            ok: false,
            score: 0,
            fail_under: options.fail_under,
            review_required: None,
            assessment: None,
            section: target_label,
            checks: Vec::new(),
            banned: Vec::new(),
            confirmed_rules: Vec::new(),
            structure: Vec::new(),
            placeholders: Vec::new(),
            draft: Map::new(),
            targets: target_metrics,
            confidence: confidence.clone(),
            low_confidence: !confidence.trustworthy,
            stale: None,
            stale_sources: None,
            error: Some("Draft is empty.".to_string()),
        });
    }

    if !has_comparable_targets(&target_metrics) {
        return Ok(JudgeReport {
            ok: false,
            score: 0,
            fail_under: options.fail_under,
            review_required: None,
            assessment: None,
            section: target_label,
            checks: Vec::new(),
            banned: Vec::new(),
            confirmed_rules: Vec::new(),
            structure: Vec::new(),
            placeholders: Vec::new(),
            draft: Map::new(),
            targets: target_metrics,
            confidence: confidence.clone(),
            low_confidence: !confidence.trustworthy,
            stale: None,
            stale_sources: None,
            error: Some(
                "No usable voice data yet. Add writing to corpus/ (or transcripts/) \
                 and run `ghostless build`, then judge again."
                    .to_string(),
            ),
        });
    }

    let draft = draft_summary(text);
    let draft_val = serde_json::to_value(&draft.metrics)?;
    let draft_metrics = match draft_val {
        Value::Object(map) => map,
        _ => Map::new(),
    };

    let ban_list = string_list(as_mapping(stats.get("weighted")).and_then(|w| w.get("banList")));
    let cleaned = strip_non_prose(text);
    let banned: Vec<BannedHit> = ban_hits(&cleaned, &ban_list)
        .into_iter()
        .map(|(tell, count)| BannedHit { tell, count })
        .collect();
    let banned_words: HashSet<String> = banned.iter().map(|b| casefold(&b.tell)).collect();

    let active_cuts = active_cut_rules(stats, options.section);
    let mut scope_by_word: HashMap<String, Option<String>> = HashMap::new();
    let mut remaining_words: Vec<String> = Vec::new();
    for (word, rule_scope) in active_cuts {
        let folded = casefold(&word);
        scope_by_word.insert(folded.clone(), rule_scope);
        if !banned_words.contains(&folded) {
            remaining_words.push(word);
        }
    }
    let confirmed_hits: Vec<ConfirmedRuleHit> = ban_hits(&cleaned, &remaining_words)
        .into_iter()
        .map(|(word, count)| {
            let scope = scope_by_word.get(&casefold(&word)).cloned().flatten();
            ConfirmedRuleHit {
                id: format!("cut:{word}"),
                word,
                scope,
                count,
            }
        })
        .collect();

    let mut structure: Vec<StructureHitDict> = structural_tells(&cleaned)
        .into_iter()
        .map(|hit| StructureHitDict {
            kind: hit.kind,
            excerpt: hit.excerpt,
        })
        .collect();
    let placeholders = find_placeholders(text, options.placeholder);

    let mut checks: Vec<JudgeCheck> = Vec::new();
    let mut penalty: i64 = 0;

    for &key in BOTH_DIRECTIONS {
        if let Some(result) = compare_metric(key, target_metrics.get(key), draft_metrics.get(key)) {
            penalty += result.penalty;
            checks.push(result);
        }
    }

    let (dist_checks, dist_penalty) = compare_distribution(
        target_metrics.get("sentenceLengthDistribution"),
        draft_metrics.get("sentenceLengthDistribution"),
        draft_metrics.get("rhythmSentences"),
    );
    checks.extend(dist_checks);
    penalty += dist_penalty;

    if let Some(em_check) = compare_em_dash(
        target_metrics.get("emDashesPer1k"),
        draft_metrics.get("emDashesPer1k"),
    ) {
        let is_out = em_check.status == "high" || em_check.status == "low";
        if is_out {
            structure.push(StructureHitDict {
                kind: "em-dash".to_string(),
                excerpt: format!("{} per 1k vs target {}", em_check.actual, em_check.target),
            });
            penalty += em_check.penalty;
        }
        checks.push(em_check);
    }

    let ban_penalty = (10 * banned.iter().map(|b| b.count as i64).sum::<i64>()).min(40);
    let rule_penalty = (8 * confirmed_hits.iter().map(|r| r.count as i64).sum::<i64>()).min(24);
    let structure_penalty =
        (8 * structure.iter().filter(|s| s.kind != "em-dash").count() as i64).min(24);
    penalty += ban_penalty + rule_penalty + structure_penalty;
    let score = (100 - penalty).max(0);
    let failed = score < options.fail_under;
    let review_required = !banned.is_empty()
        || !confirmed_hits.is_empty()
        || !structure.is_empty()
        || !placeholders.is_empty();

    Ok(JudgeReport {
        ok: !failed,
        score,
        fail_under: options.fail_under,
        review_required: Some(review_required),
        assessment: Some("mechanical-only".to_string()),
        section: target_label,
        checks,
        banned,
        confirmed_rules: confirmed_hits,
        structure,
        placeholders,
        draft: draft_metrics,
        targets: target_metrics,
        confidence: confidence.clone(),
        low_confidence: !confidence.trustworthy,
        stale: None,
        stale_sources: None,
        error: None,
    })
}

/// Format a `JudgeReport` identically to `lib/ghostless/judge.py:format_report`.
pub fn format_report(report: &JudgeReport) -> String {
    let status = if report.ok { "pass" } else { "fail" };
    let mut lines: Vec<String> = vec![
        format!(
            "ghostless mechanical check: {}/100 ({status})",
            report.score
        ),
        format!("section: {}", report.section),
    ];
    if let Some(error) = &report.error
        && !error.is_empty()
    {
        lines.push(error.clone());
        lines.push(String::new());
        return lines.join("\n");
    }

    let confidence = &report.confidence;
    lines.push(format!(
        "corpus: {} pieces, {} measured words ({} written), {} sentences",
        confidence.pieces, confidence.words, confidence.written_words, confidence.sentences
    ));
    if !confidence.note.is_empty() {
        lines.push(format!(
            "confidence: {} — {}",
            confidence.level.as_str(),
            confidence.note
        ));
    } else {
        lines.push(format!("confidence: {}", confidence.level.as_str()));
    }

    lines.push(
        "This checks measured patterns; it does not verify facts or whether the draft sounds like the writer."
            .to_string(),
    );
    if report.review_required.unwrap_or(false) {
        lines.push("Review flagged patterns and placeholders before publishing.".to_string());
    }
    lines.push(String::new());
    lines.push("Targets".to_string());
    if !report.checks.is_empty() {
        for check in &report.checks {
            lines.push(format!(
                "  {}: {}  target {}  {}",
                check.label, check.actual, check.target, check.status
            ));
        }
    } else {
        lines.push("  (no comparable targets)".to_string());
    }
    lines.push(String::new());
    lines.push("Banned words".to_string());
    if !report.banned.is_empty() {
        for item in &report.banned {
            lines.push(format!("  {} ({})", item.tell, item.count));
        }
    } else {
        lines.push("  none".to_string());
    }
    if !report.confirmed_rules.is_empty() {
        lines.push(String::new());
        lines.push("Confirmed rules".to_string());
        for item in &report.confirmed_rules {
            let scope_note = match &item.scope {
                Some(s) if !s.is_empty() => format!(" [{s}]"),
                _ => String::new(),
            };
            lines.push(format!("  {} ({}){}", item.id, item.count, scope_note));
        }
    }
    lines.push(String::new());
    lines.push("Structure".to_string());
    if !report.structure.is_empty() {
        for item in &report.structure {
            lines.push(format!("  {}: {}", item.kind, item.excerpt));
        }
    } else {
        lines.push("  none".to_string());
    }
    if !report.placeholders.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Placeholders left for the writer: {}",
            report.placeholders.len()
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

type TargetsResult<'a> = Result<(Option<&'a Map<String, Value>>, String), CoreError>;

fn targets_for<'a>(stats: &'a Map<String, Value>, section: Option<&str>) -> TargetsResult<'a> {
    let Some(sec) = section.filter(|s| !s.is_empty()) else {
        return Ok((as_mapping(stats.get("weighted")), "all".to_string()));
    };
    let sections = stats.get("sections").and_then(Value::as_object);
    let Some(sections_map) = sections else {
        return Err(CoreError::project(format!(
            "No targets for section {}.",
            py_repr_str(sec)
        )));
    };
    let Some(block_val) = sections_map.get(sec) else {
        let mut known: Vec<&str> = sections_map.keys().map(String::as_str).collect();
        known.sort();
        let extra = if known.is_empty() {
            String::new()
        } else {
            format!(" Known sections: {}.", known.join(", "))
        };
        return Err(CoreError::project(format!(
            "No targets for section {}.{}",
            py_repr_str(sec),
            extra
        )));
    };
    let Some(block) = block_val.as_object() else {
        return Err(CoreError::project(format!(
            "No targets for section {}.",
            py_repr_str(sec)
        )));
    };
    let Some(section_weighted) = block.get("weighted").and_then(Value::as_object) else {
        return Err(CoreError::project(format!(
            "No targets for section {}.",
            py_repr_str(sec)
        )));
    };
    Ok((Some(section_weighted), sec.to_string()))
}

fn compare_metric(key: &str, target: Option<&Value>, actual: Option<&Value>) -> Option<JudgeCheck> {
    let target_f = target.and_then(Value::as_f64)?;
    let actual_f = actual.and_then(Value::as_f64)?;
    let (rel, abs_slack) = tolerance_for(key)?;
    let slack = abs_slack.max(target_f.abs() * rel);
    let low = (target_f - slack).max(0.0);
    let mut high = target_f + slack;
    if key == "openerShare" {
        high = high.min(1.0);
    }
    let status = if actual_f < low {
        "low"
    } else if actual_f > high {
        "high"
    } else {
        "ok"
    };
    let penalty = if status == "ok" {
        0
    } else {
        distance_penalty(actual_f, low, high)
    };
    Some(JudgeCheck {
        metric: key.to_string(),
        label: metric_label(key).unwrap_or(key).to_string(),
        target: PyNumber::clean(target_f),
        actual: PyNumber::clean(actual_f),
        low: round_half_to_even(low, 4),
        high: round_half_to_even(high, 4),
        status: status.to_string(),
        penalty,
    })
}

fn compare_em_dash(target: Option<&Value>, actual: Option<&Value>) -> Option<JudgeCheck> {
    let target_f = target.and_then(Value::as_f64)?;
    let actual_f = actual.and_then(Value::as_f64)?;
    let slack = if target_f == 0.0 {
        0.0
    } else {
        EM_DASH_ABS.max(target_f.abs() * 0.5)
    };
    let low = (target_f - slack).max(0.0);
    let high = target_f + slack;
    let status = if actual_f < low {
        "low"
    } else if actual_f > high {
        "high"
    } else {
        "ok"
    };
    let penalty = if status == "ok" {
        0
    } else {
        distance_penalty(actual_f, low, high)
    };
    Some(JudgeCheck {
        metric: "emDashesPer1k".to_string(),
        label: metric_label("emDashesPer1k")
            .unwrap_or("emDashesPer1k")
            .to_string(),
        target: PyNumber::clean(target_f),
        actual: PyNumber::clean(actual_f),
        low: round_half_to_even(low, 4),
        high: round_half_to_even(high, 4),
        status: status.to_string(),
        penalty,
    })
}

fn compare_distribution(
    target: Option<&Value>,
    actual: Option<&Value>,
    sentences: Option<&Value>,
) -> (Vec<JudgeCheck>, i64) {
    let Some(sent_f) = sentences.and_then(Value::as_f64) else {
        return (Vec::new(), 0);
    };
    if sent_f < DISTRIBUTION_MIN_SENTENCES {
        return (Vec::new(), 0);
    }
    let Some(target_map) = target.and_then(Value::as_object) else {
        return (Vec::new(), 0);
    };
    let Some(actual_map) = actual.and_then(Value::as_object) else {
        return (Vec::new(), 0);
    };

    let mut checks = Vec::new();
    let mut penalty = 0_i64;
    for name in ["short", "medium", "long"] {
        let Some(target_f) = target_map.get(name).and_then(Value::as_f64) else {
            continue;
        };
        let Some(actual_f) = actual_map.get(name).and_then(Value::as_f64) else {
            continue;
        };
        let delta = (actual_f - target_f).abs();
        let status = if delta <= DISTRIBUTION_ABS {
            "ok"
        } else {
            "off"
        };
        let point_penalty = if status == "ok" { 0 } else { 8 };
        penalty += point_penalty;
        checks.push(JudgeCheck {
            metric: format!("distribution.{name}"),
            label: format!("sentence share {name}"),
            target: PyNumber::clean(target_f),
            actual: PyNumber::clean(actual_f),
            low: round_half_to_even((target_f - DISTRIBUTION_ABS).max(0.0), 4),
            high: round_half_to_even((target_f + DISTRIBUTION_ABS).min(1.0), 4),
            status: status.to_string(),
            penalty: point_penalty,
        });
    }
    (checks, penalty)
}

fn distance_penalty(actual: f64, low: f64, high: f64) -> i64 {
    let (gap, span) = if actual < low {
        (low - actual, low.max(1.0))
    } else {
        (actual - high, high.max(1.0))
    };
    (round_half_to_even(4.0 + (gap / span) * 8.0, 0) as i64).min(12)
}

fn has_comparable_targets(target_metrics: &Map<String, Value>) -> bool {
    BOTH_DIRECTIONS
        .iter()
        .any(|&key| target_metrics.get(key).is_some_and(Value::is_number))
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    let Some(arr) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

fn active_cut_rules(
    stats: &Map<String, Value>,
    section: Option<&str>,
) -> Vec<(String, Option<String>)> {
    let Some(rules) = as_mapping(stats.get("rules")) else {
        return Vec::new();
    };
    let Some(confirmed) = rules.get("confirmed").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut by_word: IndexMap<String, (String, Option<String>)> = IndexMap::new();
    for item in confirmed {
        let Some(obj) = item.as_object() else {
            continue;
        };
        if obj.get("kind").and_then(Value::as_str) != Some("cut") {
            continue;
        }
        let Some(raw_word) = obj.get("word").and_then(Value::as_str) else {
            continue;
        };
        let word = raw_word.trim();
        if word.is_empty() {
            continue;
        }
        let rule_scope = obj
            .get("scope")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref scope) = rule_scope
            && section != Some(scope.as_str())
        {
            continue;
        }
        let key = casefold(word);
        match by_word.get(&key) {
            None => {
                by_word.insert(key, (word.to_string(), rule_scope));
            }
            Some((_, Some(_))) if rule_scope.is_none() => {
                by_word.insert(key, (word.to_string(), None));
            }
            _ => {}
        }
    }
    by_word.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::JudgeOptions;

    #[test]
    fn default_options_keep_the_documented_threshold() {
        let options = JudgeOptions::default();
        assert_eq!(options.fail_under, 70);
        assert_eq!(options.fail_under, JudgeOptions::new().fail_under);
    }
}
