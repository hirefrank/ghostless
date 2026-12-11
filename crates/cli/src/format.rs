//! Human-readable CLI reports.
//! Mirrors `lib/ghostless/format.py`.

use std::path::Path;

use serde_json::{Map, Value};

use ghostless_core::schema::{
    ChecksSummary, CompiledStats, ConfirmedRule, RuleSummary, structural_rule_label,
};

pub fn print_started(root: &Path, result: &Map<String, Value>) {
    let id = result.get("id").and_then(Value::as_str).unwrap_or("");
    let path = result.get("path").and_then(Value::as_str).unwrap_or("");
    println!("Started {id}");
    println!(
        "  original: {}",
        root.join(path).join("before.md").display()
    );
    println!("  working:  {}", root.join(path).join("after.md").display());
    println!("Finish with: ghostless finish --session {id}");
}

pub fn print_saved_checks(checks: Option<&Value>) {
    let Some(arr) = checks.and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return;
    };
    for item_val in arr {
        let Some(item) = item_val.as_object() else {
            continue;
        };
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("pending");
        let id = item.get("id").and_then(Value::as_str).unwrap_or("None");
        let text = item.get("text").and_then(Value::as_str).unwrap_or("None");
        println!("  check {id}: {status}");
        println!("    {text}");
    }
    println!("  A check is inactive until you run `ghostless checks confirm <id>`.");
}

pub fn format_checks(summary: &ChecksSummary) -> String {
    let mut lines = vec![
        "Edit checks (yes/no judgments the mechanical score cannot see)".to_string(),
        String::new(),
        "Confirmed (active)".to_string(),
    ];
    if summary.confirmed.is_empty() {
        lines.push("  none yet".to_string());
    }
    for item in &summary.confirmed {
        lines.push(check_heading(item));
    }
    lines.push(String::new());
    lines.push("Pending (saved from an edit, not active)".to_string());
    if summary.pending.is_empty() {
        lines.push("  none".to_string());
    }
    for item in &summary.pending {
        lines.push(check_heading(item));
    }
    lines.push(String::new());
    lines.push("Rejected (not brought back by a later edit)".to_string());
    if summary.rejected.is_empty() {
        lines.push("  none".to_string());
    }
    for item in &summary.rejected {
        lines.push(check_heading(item));
    }
    lines.push(String::new());
    lines
        .push("Decide one with: ghostless checks confirm|reject <id> [--section NAME]".to_string());
    lines.push(String::new());
    lines.join("\n").trim_end().to_string()
}

fn check_heading(item: &Map<String, Value>) -> String {
    let identifier = item
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("?");
    let text = item.get("text").and_then(Value::as_str).unwrap_or("");
    let scope = match item
        .get("section")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(sec) => format!("section {sec}"),
        None => "all sections".to_string(),
    };
    let where_str = match item
        .get("pair")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(pair) => format!("gold/{pair}"),
        None => "no pair".to_string(),
    };
    format!("  {identifier}  ({scope}; {where_str})\n    {text}")
}

pub fn format_rules(summary: &RuleSummary) -> String {
    let minimum = summary.minimum_support;
    let mut lines = vec![
        format!("Voice rules from edit receipts (minimum support: {minimum} distinct pieces)"),
        String::new(),
        "Confirmed (active)".to_string(),
    ];
    if summary.confirmed.is_empty() {
        lines.push("  none yet".to_string());
    } else {
        for rule in &summary.confirmed {
            lines.push(rule_heading(
                &rule.id,
                &rule.kind,
                &rule.word,
                rule.support,
                &rule.sections,
                rule.scope.as_deref(),
                rule.confirmed_at.as_deref(),
                true,
            ));
            if !rule.receipts.is_empty() {
                lines.push(format!("    receipts: {}", rule.receipts.join(", ")));
            }
        }
    }
    lines.push(String::new());

    lines.push("Hypotheses (unconfirmed, not active)".to_string());
    if summary.hypotheses.is_empty() {
        lines.push("  none".to_string());
    }
    for hyp in &summary.hypotheses {
        lines.push(rule_heading(
            &hyp.id,
            &hyp.kind,
            &hyp.word,
            hyp.support,
            &hyp.sections,
            None,
            None,
            false,
        ));
        for ex in &hyp.examples {
            let before = ex.before_snippet.trim();
            let after = ex.after_snippet.trim();
            lines.push(format!("    {}: \"{before}\" -> \"{after}\"", ex.slug));
            if !ex.receipt.is_empty() {
                lines.push(format!("      receipt: {}", ex.receipt));
            }
        }
        if !hyp.counterexamples.is_empty() {
            lines.push(format!(
                "    counterexamples: {}",
                hyp.counterexamples.len()
            ));
            for cx in hyp.counterexamples.iter().take(2) {
                lines.push(format!("      {}: \"{}\"", cx.slug, cx.snippet));
            }
        }
    }
    lines.push(String::new());

    for (heading, list) in [
        ("Rejected (never active)", &summary.rejected),
        ("Retired (no longer active)", &summary.retired),
    ] {
        lines.push(heading.to_string());
        if list.is_empty() {
            lines.push("  none".to_string());
        }
        for rule in list {
            let at = rule.at.as_deref().unwrap_or("");
            lines.push(format!("  {}  {at}", rule.id).trim_end().to_string());
        }
        lines.push(String::new());
    }

    if summary.confirmed.is_empty() && summary.hypotheses.is_empty() {
        lines.push(
            "No candidates yet. A word has to recur in enough distinct finished edits before it appears here."
                .to_string(),
        );
        lines.push(String::new());
    } else {
        lines.push(
            "Decide one with: ghostless rules confirm|reject <id> [--section NAME]".to_string(),
        );
        lines.push(String::new());
    }
    lines.join("\n").trim_end().to_string()
}

#[allow(clippy::too_many_arguments)]
fn rule_heading(
    id: &str,
    kind: &str,
    word: &str,
    support: usize,
    sections: &[String],
    scope: Option<&str>,
    confirmed_at: Option<&str>,
    confirmed: bool,
) -> String {
    let mut detail = vec![format!("{support} pieces")];
    if !sections.is_empty() {
        detail.push(format!("sections: {}", sections.join(", ")));
    }
    if confirmed {
        match scope.filter(|s| !s.is_empty()) {
            Some(s) => detail.push(format!("scope: {s}")),
            None => detail.push("scope: all".to_string()),
        }
        if let Some(at) = confirmed_at.filter(|s| !s.is_empty()) {
            let date: String = at.chars().take(10).collect();
            detail.push(format!("confirmed {date}"));
        }
    }
    let suffix = if detail.is_empty() {
        String::new()
    } else {
        format!("  ({})", detail.join("; "))
    };
    if kind == "struct" {
        let label = structural_rule_label(word).unwrap_or(word);
        return format!("  {id}  {label}{suffix}");
    }
    let verb = if kind == "cut" { "cut" } else { "add" };
    format!("  {verb} {word}{suffix}")
}

pub fn format_build(root: &Path, stats: &CompiledStats) -> String {
    let prose = &stats.counts.prose;
    let spoken = &stats.counts.spoken;
    let spoken_total = spoken.gold + spoken.silver + spoken.bronze + spoken.edited;
    let weighted_med = stats
        .weighted
        .metrics
        .median_sentence_length
        .map_or_else(|| "None".to_string(), |v| v.to_string());
    let unweighted_med = stats
        .unweighted
        .metrics
        .median_sentence_length
        .map_or_else(|| "None".to_string(), |v| v.to_string());
    let ban_count = stats.weighted.ban_list.len();
    let mut lines = vec![
        format!("voice guide: {}", root.join("voice-guide.md").display()),
        format!(
            "pieces: gold {}, silver {}, bronze {}, edited {}, spoken {spoken_total}",
            prose.gold, prose.silver, prose.bronze, prose.edited
        ),
        format!(
            "bronze format-only: {}",
            if stats.bronze_format_only {
                "yes"
            } else {
                "no"
            }
        ),
        format!(
            "gold prose pieces: {} of {} to drop bronze from voice",
            stats.gold_pieces, stats.gold_voice_minimum
        ),
        format!("median sentence: {weighted_med} words (unweighted {unweighted_med})"),
        format!("ban list: {ban_count}"),
    ];
    for warning in &stats.warnings {
        lines.push(format!("note: {warning}"));
    }
    lines.join("\n")
}

// Keep ConfirmedRule imported for future extensions if needed.
const _: Option<ConfirmedRule> = None;
