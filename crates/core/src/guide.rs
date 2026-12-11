//! Render `voice-guide.md` and `voice-guide.paste.md` from compiled stats.
//! Mirrors `lib/ghostless/guide.py`.

use serde_json::{Map, Value};

use crate::io::{JsonStyle, to_python_json};
use crate::schema::{metric_label, structural_rule_label};
use crate::stats::{apply_overrides, as_mapping, corpus_confidence, metrics_of};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldExcerpt {
    pub section: String,
    pub text: String,
}

/// Render the standard local `voice-guide.md`.
pub fn render_guide(stats: &Map<String, Value>) -> String {
    render_internal(stats, false, None)
}

/// Render the self-contained paste-ready `voice-guide.paste.md`.
pub fn render_paste(stats: &Map<String, Value>, excerpts: Option<&[GoldExcerpt]>) -> String {
    render_internal(stats, true, excerpts)
}

fn render_internal(
    stats: &Map<String, Value>,
    paste: bool,
    excerpts: Option<&[GoldExcerpt]>,
) -> String {
    let empty = Map::new();
    let weighted = as_mapping(stats.get("weighted")).unwrap_or(&empty);
    let unweighted = as_mapping(stats.get("unweighted")).unwrap_or(&empty);
    let measured_metrics = metrics_of(Some(weighted)).unwrap_or(&empty);
    let display_metrics = apply_overrides(measured_metrics, overrides_dict(stats));
    let bare = metrics_of(Some(unweighted)).unwrap_or(&empty);

    let mut lines: Vec<String> = Vec::new();
    if paste {
        lines.push("# Voice guide (paste into a project)".to_string());
        lines.push(String::new());
        lines.push(
            "Self-contained voice target for a writer. Paste this whole file into \
             a Claude project or a ChatGPT project. It already holds the targets, \
             the ban list, signature phrases, per-section targets, the words \
             you cut or added in edits, and your STYLE.md and AUDIENCE.md when \
             present. Nothing else on disk is required to follow it."
                .to_string(),
        );
    } else {
        lines.push("# Voice guide".to_string());
        lines.push(String::new());
        lines.push(
            "Measured from the local corpus. Weighted numbers are the targets. \
             Unweighted numbers use the same pieces at weight 1, so you can see \
             what the weights changed. Check a draft with `ghostless judge`."
                .to_string(),
        );
    }
    lines.push(String::new());
    lines.extend(render_rules(stats, paste));
    lines.extend(render_voice_rules(stats));
    lines.extend(render_confirmed_checks(stats));
    lines.extend(render_style(stats));
    lines.extend(render_audience(stats));

    lines.push("## Targets".to_string());
    lines.push(String::new());
    lines.push("| Metric | Weighted | Unweighted |".to_string());
    lines.push("| --- | --- | --- |".to_string());
    let rows: &[(&str, &str, bool)] = &[
        (
            "Median sentence length (words)",
            "medianSentenceLength",
            false,
        ),
        ("Contractions per 1k words", "contractionsPer1k", false),
        ("First-person I per 1k words", "iPer1k", false),
        ("Em dashes per 1k words", "emDashesPer1k", false),
        ("Questions per 1k words", "questionsPer1k", false),
        ("Sentences opening with And/But/So", "openerShare", true),
        (
            "Median paragraph length (words)",
            "medianParagraphLength",
            false,
        ),
    ];
    for &(label, key, is_pct) in rows {
        let w = if is_pct {
            fmt_pct(display_metrics.get(key))
        } else {
            fmt_num(display_metrics.get(key))
        };
        let u = if is_pct {
            fmt_pct(bare.get(key))
        } else {
            fmt_num(bare.get(key))
        };
        lines.push(format!("| {label} | {w} | {u} |"));
    }
    lines.push(String::new());

    lines.extend(render_overrides(stats, measured_metrics, bare));
    lines.extend(render_sample_size(stats));

    lines.push("## Sentence length".to_string());
    lines.push(String::new());
    lines.push("Short is 1–10 words, medium is 11–20, long is 21 or more.".to_string());
    lines.push(String::new());
    lines.push(format!(
        "- Weighted: {}",
        fmt_distribution(measured_metrics.get("sentenceLengthDistribution"))
    ));
    lines.push(format!(
        "- Unweighted: {}",
        fmt_distribution(bare.get("sentenceLengthDistribution"))
    ));
    lines.push(String::new());

    lines.push("## Openers".to_string());
    lines.push(String::new());
    lines.push(fmt_openers(measured_metrics.get("openers"), "Weighted"));
    lines.push(fmt_openers(bare.get("openers"), "Unweighted"));
    lines.push(String::new());

    lines.extend(render_phrases(weighted));
    lines.extend(render_bans(weighted, stats));
    lines.extend(render_sections(stats));
    lines.extend(render_edits(stats.get("edits")));
    lines.extend(render_weights(stats));

    if paste
        && let Some(items) = excerpts
        && !items.is_empty()
    {
        lines.push("## Gold excerpts".to_string());
        lines.push(String::new());
        lines.push(
            "Short samples from the writer's own gold. Included because export was run with excerpts turned on."
                .to_string(),
        );
        lines.push(String::new());
        for (index, excerpt) in items.iter().enumerate() {
            let section = if excerpt.section.is_empty() {
                "unsectioned"
            } else {
                excerpt.section.as_str()
            };
            lines.push(format!("### Excerpt {} ({section})", index + 1));
            lines.push(String::new());
            lines.push(excerpt.text.trim().to_string());
            lines.push(String::new());
        }
    }

    if let Some(generated) = stats
        .get("generatedAt")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        lines.push(format!("Generated {generated}."));
        lines.push(String::new());
    }

    format!("{}\n", lines.join("\n").trim_end())
}

fn render_rules(stats: &Map<String, Value>, paste: bool) -> Vec<String> {
    let mut lines = vec!["## Rules".to_string(), String::new()];
    lines.push(
        "- Use the targets below as diagnostics. They are counts from the writer's own text, not a measure of writing quality."
            .to_string(),
    );
    lines.push(
        "- Review words and phrases on the absent-tell list in context, especially with a small corpus."
            .to_string(),
    );
    let token = stats
        .get("placeholder")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("WRITER");
    lines.push(format!(
        "- Do not invent quotes, statistics, anecdotes, or opinions. \
         Where the piece needs the writer's take, leave `[{token}: your take]` and say what is missing."
    ));
    lines.push(
        "- Avoid the tidy frames models default to: \"it's not X, it's Y\", neat triplets, and em dashes stacked past the target."
            .to_string(),
    );
    if stats
        .get("bronzeFormatOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let minimum = display_scalar(stats.get("goldVoiceMinimum"));
        let gold = display_scalar(stats.get("goldPieces"));
        lines.push(format!(
            "- Bronze is format-only right now ({gold} gold pieces, threshold {minimum}). \
             It can shape paragraph length. It does not set voice, phrases, or the ban list."
        ));
    } else {
        lines.push(
            "- Bronze still counts toward voice. It drops out of voice once gold reaches the threshold in the manifest, and stays on for paragraph length."
                .to_string(),
        );
    }
    lines.push(
        "- Spoken transcripts count only toward sentence length, contractions, first-person I, and And/But/So openers. They do not set paragraphs, em dashes, questions, phrases, or the ban list."
            .to_string(),
    );
    if !paste {
        lines.push("- Corpus files stay on this machine. Do not upload them.".to_string());
    }
    lines.push(String::new());
    lines
}

fn render_voice_rules(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Voice rules".to_string(), String::new()];
    let Some(block) = as_mapping(stats.get("rules")).filter(|m| !m.is_empty()) else {
        lines.push(
            "No rule data in this build. Run `ghostless build` to mine candidates from your edit receipts."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    let minimum = block
        .get("minimumSupport")
        .and_then(Value::as_i64)
        .unwrap_or(3);
    lines.push(format!(
        "Rules come from your edit receipts, not from the measured targets. A word or structural \
         pattern becomes a candidate only after it recurs across {minimum} distinct pieces, and it is active \
         only after you confirm it. Measured targets live under Targets. Hypotheses are not \
         instructions; they are waiting for your decision."
    ));
    lines.push(String::new());

    let confirmed: Vec<&Map<String, Value>> = block
        .get("confirmed")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    lines.push("### Confirmed rules".to_string());
    lines.push(String::new());
    if !confirmed.is_empty() {
        for item in confirmed {
            lines.push(rule_line(item, true));
        }
    } else {
        lines.push(
            "None yet. Review a hypothesis, then run `ghostless rules confirm <id>`.".to_string(),
        );
    }
    lines.push(String::new());

    let hypotheses: Vec<&Map<String, Value>> = block
        .get("hypotheses")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    lines.push("### Hypotheses (unconfirmed, not active)".to_string());
    lines.push(String::new());
    if !hypotheses.is_empty() {
        for item in hypotheses {
            lines.push(rule_line(item, false));
            if let Some(examples) = item.get("examples").and_then(Value::as_array) {
                for example in examples.iter().take(1) {
                    if let Some(ex) = example.as_object() {
                        let before = ex
                            .get("before_snippet")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        let after = ex
                            .get("after_snippet")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        if !before.is_empty() || !after.is_empty() {
                            let slug = display_scalar(ex.get("slug"));
                            lines.push(format!("  - {slug}: \"{before}\" → \"{after}\""));
                        }
                    }
                }
            }
            if let Some(counterexamples) = item
                .get("counterexamples")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
            {
                let reason = if item.get("kind").and_then(Value::as_str) == Some("struct") {
                    "moved the other way"
                } else {
                    "kept the word"
                };
                lines.push(format!(
                    "  - Counterexample: {} piece(s) {reason}, so read the pattern before trusting it.",
                    counterexamples.len()
                ));
            }
        }
    } else {
        lines
            .push("None yet. A pattern needs repeated support before it appears here.".to_string());
    }
    lines.push(String::new());

    let mut suppressed: Vec<&Map<String, Value>> = Vec::new();
    for key in ["rejected", "retired"] {
        if let Some(arr) = block.get(key).and_then(Value::as_array) {
            suppressed.extend(arr.iter().filter_map(Value::as_object));
        }
    }
    if !suppressed.is_empty() {
        let parts: Vec<String> = suppressed
            .into_iter()
            .filter_map(|item| {
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())?;
                let status = display_scalar(item.get("status"));
                Some(format!("{id} ({status})"))
            })
            .collect();
        lines.push(format!(
            "Rejected or retired (not active): {}.",
            parts.join(", ")
        ));
        lines.push(String::new());
    }
    lines
}

fn rule_line(item: &Map<String, Value>, confirmed: bool) -> String {
    let kind = item
        .get("kind")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("cut");
    let word = item
        .get("word")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("?");
    let mut detail: Vec<String> = Vec::new();
    if kind == "struct" {
        let rule_id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("struct:{word}"));
        detail.push(format!("`{rule_id}`"));
    }
    if let Some(support) = item.get("support").and_then(Value::as_i64) {
        detail.push(format!("{support} piece(s)"));
    }
    if let Some(sections) = item
        .get("sections")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let joined = sections
            .iter()
            .map(|v| display_scalar(Some(v)))
            .collect::<Vec<_>>()
            .join(", ");
        detail.push(format!("sections: {joined}"));
    }
    if confirmed {
        let scope_str = match item
            .get("scope")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            Some(s) => format!("scope: {s}"),
            None => "scope: all sections".to_string(),
        };
        detail.push(scope_str);
        if let Some(at) = item
            .get("confirmedAt")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let date: String = at.chars().take(10).collect();
            detail.push(format!("confirmed {date}"));
        }
        if let Some(receipts) = item
            .get("receipts")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
        {
            let joined = receipts
                .iter()
                .take(4)
                .map(|v| display_scalar(Some(v)))
                .collect::<Vec<_>>()
                .join(", ");
            detail.push(format!("receipts: {joined}"));
        }
    }
    let suffix = if detail.is_empty() {
        String::new()
    } else {
        format!(" ({})", detail.join("; "))
    };
    if kind == "struct" {
        let label = structural_rule_label(word).unwrap_or(word);
        return format!("- {label}{suffix}");
    }
    let verb = if kind == "cut" { "Cut" } else { "Add" };
    format!("- {verb} `{word}`{suffix}")
}

fn render_confirmed_checks(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Confirmed checks".to_string(), String::new()];
    let Some(block) = as_mapping(stats.get("checks")) else {
        lines.push(
            "No check data in this build. A check is a yes/no judgment from an edit \
             that the mechanical score cannot see. Run `ghostless build` after you save one."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    lines.push(
        "Yes/no judgments you saved from an edit. They are not measured targets and \
         they do not change the mechanical score. Nothing here is active until you \
         confirm it. A rejected check stays rejected until you confirm it again on purpose."
            .to_string(),
    );
    lines.push(String::new());

    let confirmed: Vec<&Map<String, Value>> = block
        .get("confirmed")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    lines.push("### Confirmed".to_string());
    lines.push(String::new());
    if !confirmed.is_empty() {
        for item in confirmed {
            lines.push(check_line(item, true));
        }
    } else {
        lines.push(
            "None yet. Save one with `ghostless learn --check` or `ghostless finish --check`, \
             then `ghostless checks confirm <id>`."
                .to_string(),
        );
    }
    lines.push(String::new());

    let pending: Vec<&Map<String, Value>> = block
        .get("pending")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    lines.push("### Not confirmed yet".to_string());
    lines.push(String::new());
    if !pending.is_empty() {
        for item in pending {
            lines.push(check_line(item, false));
        }
    } else {
        lines.push("None.".to_string());
    }
    lines.push(String::new());

    if let Some(rejected) = block
        .get("rejected")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let parts: Vec<String> = rejected
            .iter()
            .filter_map(|v| {
                v.as_object()?
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .collect();
        if !parts.is_empty() {
            lines.push(format!(
                "Rejected, and still rejected: {}.",
                parts.join(", ")
            ));
            lines.push(String::new());
        }
    }
    lines
}

fn check_line(item: &Map<String, Value>, active: bool) -> String {
    let text = item
        .get("text")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("?");
    let mut detail: Vec<String> = Vec::new();
    match item
        .get("section")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(sec) => detail.push(format!("section {sec}")),
        None => detail.push("all sections".to_string()),
    }
    if let Some(pair) = item
        .get("pair")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        detail.push(format!("gold/{pair}"));
    }
    let polarity = item.get("polarity").and_then(Value::as_str);
    if let Some(span) = item
        .get("span")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        match polarity {
            Some("forbid") => detail.push(format!("the edit cut \"{span}\"")),
            Some("require") => detail.push(format!("the edit added \"{span}\"")),
            _ => {}
        }
    }
    if !active {
        detail.push("not active".to_string());
    }
    format!("- {text} ({})", detail.join("; "))
}

fn render_style(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Style".to_string(), String::new()];
    let Some(text) = stats
        .get("style")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    else {
        lines.push(
            "No STYLE.md yet. This optional file holds what a piece must do, \
             contain, and prove — argument, evidence, structure, readiness. \
             Voice stays measured, not described."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    lines.push(
        "Substantive standards, not voice. Wording and rhythm come from the Targets table."
            .to_string(),
    );
    lines.push(String::new());
    lines.push(note_body(text));
    lines.push(String::new());
    lines
}

fn render_audience(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Audience".to_string(), String::new()];
    let Some(text) = stats
        .get("audience")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    else {
        lines.push(
            "No AUDIENCE.md yet. This optional file holds who reads the piece — \
             situation, knowledge, wants, interests, resistance."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    lines.push("Who reads the piece. This is reader context, not voice.".to_string());
    lines.push(String::new());
    lines.push(note_body(text));
    lines.push(String::new());
    lines
}

fn note_body(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    if lines
        .first()
        .is_some_and(|l| l.trim_start().starts_with("# "))
    {
        lines.remove(0);
        while lines.first().is_some_and(|l| l.trim().is_empty()) {
            lines.remove(0);
        }
    }
    lines.join("\n").trim().to_string()
}

fn render_overrides(
    stats: &Map<String, Value>,
    weighted: &Map<String, Value>,
    unweighted: &Map<String, Value>,
) -> Vec<String> {
    let Some(raw) = overrides_dict(stats).filter(|m| !m.is_empty()) else {
        return Vec::new();
    };
    let mut lines = vec![
        "Overrides from the manifest. These pin the target — the Weighted column \
         above shows the pinned value, the measured weighted value is shown below, \
         and the Unweighted column shows the unweighted corpus measurement. \
         They apply to the whole project and every section."
            .to_string(),
        String::new(),
    ];
    let mut keys: Vec<&String> = raw.keys().collect();
    keys.sort();
    for key in keys {
        let value = raw.get(key);
        let measured = weighted
            .get(key)
            .filter(|v| !v.is_null())
            .or_else(|| unweighted.get(key));
        let label = metric_label(key).unwrap_or(key.as_str());
        let (val_str, meas_str) = if key == "openerShare" {
            (fmt_pct(value), fmt_pct(measured))
        } else {
            (fmt_num(value), fmt_num(measured))
        };
        lines.push(format!(
            "- {label}: target pinned to {val_str} (measured {meas_str})"
        ));
    }
    lines.push(String::new());
    lines
}

fn render_sample_size(stats: &Map<String, Value>) -> Vec<String> {
    let confidence = corpus_confidence(stats, None);
    let counts = as_mapping(stats.get("counts"));
    let written_pieces = sum_counts(counts.and_then(|c| as_mapping(c.get("prose"))));
    let spoken_pieces = sum_counts(counts.and_then(|c| as_mapping(c.get("spoken"))));
    let mut lines = vec!["## Sample size".to_string(), String::new()];
    lines.push(format!(
        "- Pieces: {} measured ({written_pieces} written, {spoken_pieces} spoken)",
        confidence.pieces
    ));
    lines.push(format!(
        "- Words: {} measured, {} written prose",
        confidence.words, confidence.written_words
    ));
    lines.push(format!("- Sentences: {}", confidence.sentences));
    if !confidence.note.is_empty() {
        lines.push(format!(
            "- Confidence: {}. {}",
            confidence.level.as_str(),
            confidence.note
        ));
    } else {
        lines.push(format!("- Confidence: {}.", confidence.level.as_str()));
    }
    lines.push(String::new());
    lines
}

fn sum_counts(block: Option<&Map<String, Value>>) -> i64 {
    let Some(map) = block else {
        return 0;
    };
    map.values().filter_map(Value::as_i64).sum()
}

fn render_phrases(block: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Signature phrases".to_string(), String::new()];
    let Some(raw) = block
        .get("signaturePhrases")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        lines.push(
            "None yet. A phrase has to show up at least twice in the written voice pool."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    lines.push(
        "These show up at least twice in the written voice pool. Use one only when it actually fits."
            .to_string(),
    );
    lines.push(String::new());
    for item in raw {
        if let Some(obj) = item.as_object()
            && let Some(phrase) = obj.get("phrase").and_then(Value::as_str)
        {
            let count = display_scalar(obj.get("count"));
            lines.push(format!("- {phrase} ({count})"));
        }
    }
    lines.push(String::new());
    lines
}

fn render_bans(block: &Map<String, Value>, stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Ban list".to_string(), String::new()];
    if block
        .get("dictionEmpty")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        lines.push(
            "Not inferred. There is no written prose in the voice pool yet, and spoken lines cannot fill a ban list."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    }
    let ban = block.get("banList").and_then(Value::as_array);
    let used = block.get("tellsInUse").and_then(Value::as_array);
    if let Some(arr) = ban.filter(|a| !a.is_empty()) {
        lines.push("Catalog AI-tells that do not appear in the written voice pool:".to_string());
        lines.push(String::new());
        for tell in arr {
            if let Some(s) = tell.as_str() {
                lines.push(format!("- {s}"));
            }
        }
        lines.push(String::new());
    } else {
        lines.push(
            "None. Every catalog tell showed up in the written voice pool, so nothing was banned."
                .to_string(),
        );
        lines.push(String::new());
    }
    if let Some(arr) = used.filter(|a| !a.is_empty()) {
        lines.push("Present in the written voice pool, so not banned:".to_string());
        lines.push(String::new());
        for tell in arr {
            if let Some(s) = tell.as_str() {
                lines.push(format!("- {s}"));
            }
        }
        lines.push(String::new());
    }
    if let Some(warnings) = stats.get("warnings").and_then(Value::as_array) {
        for warning in warnings {
            if let Some(w) = warning.as_str()
                && !lines.join("\n").contains(w)
            {
                lines.push(format!("Note: {w}"));
                lines.push(String::new());
            }
        }
    }
    lines
}

fn render_sections(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Sections".to_string(), String::new()];
    let Some(raw) = as_mapping(stats.get("sections")).filter(|m| !m.is_empty()) else {
        lines.push(
            "No section tags yet. Add `section:` in frontmatter, or put files in a subfolder of a tier, and rebuild."
                .to_string(),
        );
        lines.push(String::new());
        return lines;
    };
    lines.push(
        "Pass `--section` to `ghostless judge` to use a section's weighted targets. The ban list stays global."
            .to_string(),
    );
    lines.push(String::new());

    let overrides = overrides_dict(stats);
    let empty = Map::new();
    let mut names: Vec<&String> = raw.keys().collect();
    names.sort();
    for name in names {
        let Some(block) = raw.get(name).and_then(Value::as_object) else {
            continue;
        };
        let weighted_base = metrics_of(as_mapping(block.get("weighted"))).unwrap_or(&empty);
        let weighted = apply_overrides(weighted_base, overrides);
        lines.push(format!("### {name}"));
        lines.push(String::new());
        lines.push(format!("- Pieces: {}", display_scalar(block.get("pieces"))));
        lines.push(format!(
            "- Median sentence length: {} words",
            fmt_num(weighted.get("medianSentenceLength"))
        ));
        lines.push(format!(
            "- Contractions per 1k: {}",
            fmt_num(weighted.get("contractionsPer1k"))
        ));
        lines.push(format!("- I per 1k: {}", fmt_num(weighted.get("iPer1k"))));
        lines.push(format!(
            "- And/But/So openers: {}",
            fmt_pct(weighted.get("openerShare"))
        ));
        lines.push(format!(
            "- Em dashes per 1k: {}",
            fmt_num(weighted.get("emDashesPer1k"))
        ));
        lines.push(format!(
            "- Median paragraph length: {} words",
            fmt_num(weighted.get("medianParagraphLength"))
        ));
        lines.push(String::new());
    }
    lines
}

fn render_edits(edits: Option<&Value>) -> Vec<String> {
    let Some(edits_map) = as_mapping(edits) else {
        return Vec::new();
    };
    let Some(learns) = edits_map
        .get("learns")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    else {
        return Vec::new();
    };
    let mut lines = vec!["## What your edits do".to_string(), String::new()];
    lines.push(
        "Each pair you kept with `ghostless learn` is edit evidence. A writer-first final is gold; an AI-first final is measured as edited until you `ghostless promote` it. The shifts below are before → after."
            .to_string(),
    );
    lines.push(String::new());
    for item_val in learns {
        let Some(item) = item_val.as_object() else {
            continue;
        };
        let slug = display_scalar(item.get("slug"));
        let origin = item
            .get("origin")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unspecified");
        let section = item
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("unsectioned");
        lines.push(format!("### {slug}"));
        lines.push(String::new());
        lines.push(format!("- {origin}, section {section}"));
        lines.push(format!(
            "- Words: {} → {} (removed {} tokens, added {})",
            fmt_num(item.get("wordsBefore")),
            fmt_num(item.get("wordsAfter")),
            fmt_num(item.get("wordsRemoved")),
            fmt_num(item.get("wordsAdded")),
        ));
        lines.push(format!(
            "- Edit rate: {} ({} token edits / {} aligned positions)",
            fmt_num(item.get("editRate")),
            fmt_num(item.get("tokenEdits")),
            fmt_num(item.get("editRateDenominator")),
        ));
        lines.push(format!(
            "- Moved: {} tokens in {} span(s)",
            fmt_num(item.get("movedTokens")),
            span_count(item.get("movedSpans")),
        ));
        lines.push(format!(
            "- Structure: {}",
            fmt_structure(item.get("structuralChanges"))
        ));
        lines.push(format!(
            "- Median sentence length: {} → {}",
            fmt_num(item.get("medianSentenceLengthBefore")),
            fmt_num(item.get("medianSentenceLengthAfter")),
        ));
        lines.push(format!(
            "- Contractions per 1k: {} → {}",
            fmt_num(item.get("contractionsPer1kBefore")),
            fmt_num(item.get("contractionsPer1kAfter")),
        ));
        lines.push(format!(
            "- Cut: {}",
            fmt_word_list(item.get("removedWords"))
        ));
        lines.push(format!(
            "- Added: {}",
            fmt_word_list(item.get("addedWords"))
        ));
        lines.push(String::new());
    }
    lines.push(format!(
        "Cut more than once: {}",
        fmt_repeat(edits_map.get("repeatedRemovals"))
    ));
    lines.push(String::new());
    lines.push(format!(
        "Added more than once: {}",
        fmt_repeat(edits_map.get("repeatedAdditions"))
    ));
    lines.push(String::new());
    lines
}

fn render_weights(stats: &Map<String, Value>) -> Vec<String> {
    let mut lines = vec!["## Weights".to_string(), String::new()];
    if let Some(weights) = as_mapping(stats.get("weights")) {
        let mut parts = vec![
            format!("gold {}", fmt_num(weights.get("gold"))),
            format!("silver {}", fmt_num(weights.get("silver"))),
            format!("bronze {}", fmt_num(weights.get("bronze"))),
        ];
        if let Some(edited_weight) = weights.get("edited").filter(|v| !v.is_null()) {
            let max_share = as_mapping(stats.get("edited"))
                .and_then(|e| e.get("maxShare"))
                .filter(|v| v.is_number());
            let cap = match max_share {
                Some(ms) => format!(", capped at {}", fmt_pct(Some(ms))),
                None => String::new(),
            };
            parts.push(format!(
                "edited {} (paragraph length only{cap})",
                fmt_num(Some(edited_weight))
            ));
        }
        lines.push(format!("- {}", parts.join(", ")));
    }
    lines.push(format!(
        "- Gold pieces: {}. Bronze becomes format-only at {}.",
        display_scalar(stats.get("goldPieces")),
        display_scalar(stats.get("goldVoiceMinimum")),
    ));
    if let Some(counts) = stats.get("counts").filter(|v| v.is_object()) {
        let compact = json_compact(counts);
        lines.push(format!("- Counts: `{compact}`"));
    }
    lines.push(String::new());
    lines
}

pub fn json_compact(value: &Value) -> String {
    to_python_json(value, JsonStyle::Default, true, true).unwrap_or_else(|_| value.to_string())
}

fn overrides_dict(stats: &Map<String, Value>) -> Option<&Map<String, Value>> {
    as_mapping(stats.get("overrides"))
}

/// Format a numeric value matching `lib/ghostless/guide.py:_num`.
pub fn fmt_num(value: Option<&Value>) -> String {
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
            if f.is_finite() && f.fract() == 0.0 && f >= (i64::MIN as f64) && f <= (i64::MAX as f64)
            {
                return (f as i64).to_string();
            }
            return format!("{f:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string();
        }
    }
    display_scalar(Some(val))
}

/// Format a fraction as an integer percentage matching `lib/ghostless/guide.py:_pct`.
pub fn fmt_pct(value: Option<&Value>) -> String {
    let Some(f) = value.and_then(Value::as_f64) else {
        return "n/a".to_string();
    };
    format!("{:.0}%", f * 100.0)
}

fn fmt_distribution(value: Option<&Value>) -> String {
    let Some(map) = as_mapping(value) else {
        return "n/a".to_string();
    };
    format!(
        "{} short, {} medium, {} long",
        fmt_pct(map.get("short")),
        fmt_pct(map.get("medium")),
        fmt_pct(map.get("long")),
    )
}

fn fmt_openers(value: Option<&Value>, label: &str) -> String {
    let Some(map) = as_mapping(value) else {
        return format!("- {label}: n/a");
    };
    format!(
        "- {label}: And {}, But {}, So {}",
        fmt_pct(map.get("and")),
        fmt_pct(map.get("but")),
        fmt_pct(map.get("so")),
    )
}

fn fmt_word_list(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return "nothing tracked".to_string();
    };
    let parts: Vec<String> = arr
        .iter()
        .take(12)
        .filter_map(|v| {
            let obj = v.as_object()?;
            let word = obj.get("word")?.as_str()?;
            let count = display_scalar(obj.get("count"));
            Some(format!("{word} ({count})"))
        })
        .collect();
    if parts.is_empty() {
        "nothing tracked".to_string()
    } else {
        parts.join(", ")
    }
}

fn fmt_repeat(value: Option<&Value>) -> String {
    let Some(map) = as_mapping(value).filter(|m| !m.is_empty()) else {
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

fn span_count(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array) else {
        return "0".to_string();
    };
    arr.iter().filter(|v| v.is_object()).count().to_string()
}

fn fmt_structure(value: Option<&Value>) -> String {
    let Some(arr) = value.and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return "no structural change".to_string();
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
                        display_scalar(item.get("mark")),
                        display_scalar(item.get("before")),
                        display_scalar(item.get("after")),
                    ));
                }
            }
            Some("paragraphs") => {
                parts.push(format!(
                    "paragraphs {} → {}",
                    display_scalar(item.get("before")),
                    display_scalar(item.get("after")),
                ));
            }
            Some("paragraph") => {
                parts.push(format!(
                    "paragraph moved {} → {}",
                    display_scalar(item.get("from")),
                    display_scalar(item.get("to")),
                ));
            }
            _ => {}
        }
    }
    if parts.is_empty() {
        "no structural change".to_string()
    } else {
        parts.join("; ")
    }
}

fn display_scalar(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => other.to_string(),
    }
}
