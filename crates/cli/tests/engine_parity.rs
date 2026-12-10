//! Ported unit and integration tests from Python's:
//! - `tests/test_judge.py`
//! - `tests/test_project.py`
//! - `tests/test_validation.py`
//! - `tests/test_provenance.py`

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value, json};
use tempfile::TempDir;

use ghostless_core::build::{build_voice, stale_inputs};
use ghostless_core::guide::fmt_num;
use ghostless_core::judge::{JudgeOptions, draft_summary, find_placeholders, judge_text};
use ghostless_core::learn::{LearnEditArgs, learn_edit, promote_final, refresh_edit_summary};
use ghostless_core::paths::find_project_with_source;
use ghostless_core::project::{
    GITIGNORE_MARKER, LEGACY_GITIGNORE_BLOCK, LEGACY_GITIGNORE_MARKER, discover, init_project,
    load_manifest, migrate_project, new_session_id, require_contained_path, save_note,
    validate_date,
};
use ghostless_core::schema::{Kind, PyNumber, Tier};
use ghostless_core::stats::apply_overrides;
use ghostless_core::tells::{ban_hits, structural_tells};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn copy_sample(dst: &Path) {
    fn copy_dir(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let ft = entry.file_type().unwrap();
            let target = dst.join(entry.file_name());
            if ft.is_dir() {
                copy_dir(&entry.path(), &target);
            } else if ft.is_file() {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    copy_dir(&repo_root().join("fixtures/sample-voice"), dst);
}

fn stats_to_map(stats: &ghostless_core::schema::CompiledStats) -> Map<String, Value> {
    serde_json::to_value(stats)
        .unwrap()
        .as_object()
        .cloned()
        .unwrap()
}

fn stats_from_draft(draft: &str, extra_targets: &[(&str, Value)]) -> Map<String, Value> {
    let mut metrics = serde_json::to_value(draft_summary(draft).metrics)
        .unwrap()
        .as_object()
        .cloned()
        .unwrap();
    for (k, v) in extra_targets {
        metrics.insert((*k).to_string(), v.clone());
    }
    json!({
        "weighted": {
            "metrics": metrics,
            "banList": []
        }
    })
    .as_object()
    .cloned()
    .unwrap()
}

fn run_cli(args: &[&str]) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_ghostless");
    Command::new(bin)
        .args(args)
        .env("GHOSTLESS_NO_UPDATE", "1")
        .output()
        .unwrap()
}

fn set_mtime(path: &Path, target_time: SystemTime) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(target_time).unwrap();
}

fn git_cmd(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn git_ignored(cwd: &Path, rel: &str) -> bool {
    git_cmd(cwd, &["check-ignore", "-q", rel]).status.success()
}

fn write_v01_project(project: &Path) -> PathBuf {
    fs::create_dir_all(project.join("corpus/gold")).unwrap();
    fs::create_dir_all(project.join("gold/2026-01-02-notes")).unwrap();
    fs::write(
        project.join("manifest.json"),
        json!({
            "kind": "ghostless",
            "version": 1,
            "weights": {"gold": 3, "silver": 1, "bronze": 0.5},
            "goldVoiceMinimum": 10,
            "failUnder": 70
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        project.join(".gitignore"),
        format!("node_modules/\n\n{LEGACY_GITIGNORE_BLOCK}"),
    )
    .unwrap();
    fs::write(
        project.join("corpus/gold/desk.md"),
        "I write at the desk.\n",
    )
    .unwrap();
    fs::write(
        project.join("gold/2026-01-02-notes/before.md"),
        "Furthermore we leverage robust alignment.\n",
    )
    .unwrap();
    fs::write(
        project.join("gold/2026-01-02-notes/after.md"),
        "I keep the note short.\n",
    )
    .unwrap();
    fs::write(
        project.join("gold/2026-01-02-notes/meta.json"),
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
    project.to_path_buf()
}

// =========================================================================
// Ported from tests/test_judge.py
// =========================================================================

#[test]
fn judge_ai_draft_fails_and_closer_draft_beats_it() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);
    let stats = stats_to_map(&build_voice(&project).unwrap());
    let ai_text = fs::read_to_string(project.join("drafts/ai-ish.md")).unwrap();
    let closer_text = fs::read_to_string(project.join("drafts/closer.md")).unwrap();

    let ai = judge_text(&ai_text, &stats, &JudgeOptions::new()).unwrap();
    let closer = judge_text(&closer_text, &stats, &JudgeOptions::new()).unwrap();

    assert!(!ai.ok);
    assert!(ai.banned.iter().any(|b| b.tell == "delve"));
    assert!(ai.banned.iter().any(|b| b.tell == "furthermore"));
    assert!(ai.structure.iter().any(|s| s.kind == "not-x-its-y"));
    assert!(ai.structure.iter().any(|s| s.kind == "triplet"));
    assert!(ai.structure.iter().any(|s| s.kind == "em-dash"));
    assert!(closer.score > ai.score);
    assert!(closer.banned.is_empty());
    assert!(closer.structure.is_empty());
    assert!(closer.ok);
}

#[test]
fn judge_structural_hit_is_review_not_automatic_failure() {
    let draft = "It's not a shortcut, it's a practice.";
    let stats = stats_from_draft(draft, &[]);
    let report = judge_text(draft, &stats, &JudgeOptions::new()).unwrap();
    assert!(report.ok);
    assert_eq!(report.review_required, Some(true));
    assert_eq!(report.assessment.as_deref(), Some("mechanical-only"));
}

#[test]
fn judge_empty_project_cannot_pass() {
    let stats = json!({"weighted": {"metrics": {}, "banList": []}})
        .as_object()
        .cloned()
        .unwrap();
    let report = judge_text(
        "An ordinary draft with a few sentences.",
        &stats,
        &JudgeOptions::new(),
    )
    .unwrap();
    assert!(!report.ok);
    assert_eq!(report.score, 0);
    assert!(
        report
            .error
            .as_deref()
            .unwrap()
            .contains("No usable voice data")
    );
}

#[test]
fn judge_section_targets_differ() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);
    let stats = stats_to_map(&build_voice(&project).unwrap());
    let draft = fs::read_to_string(project.join("drafts/closer.md")).unwrap();

    let mut opts_notes = JudgeOptions::new();
    opts_notes.section = Some("notes");
    let notes = judge_text(&draft, &stats, &opts_notes).unwrap();

    let mut opts_archive = JudgeOptions::new();
    opts_archive.section = Some("archive");
    let archive = judge_text(&draft, &stats, &opts_archive).unwrap();

    assert_eq!(notes.section, "notes");
    assert_eq!(archive.section, "archive");
    assert_ne!(
        notes.targets.get("medianSentenceLength"),
        archive.targets.get("medianSentenceLength")
    );
}

#[test]
fn judge_em_dash_underuse_and_override_zero() {
    let draft = "I write short lines. I keep them plain. I stop when the thought ends. \
                 I start again. I write daily. I cut what I do not need. \
                 I read it aloud. I fix the clumsy line. I ship the piece. I move on.";
    let stats = stats_from_draft(draft, &[("emDashesPer1k", json!(8.1))]);
    let report = judge_text(draft, &stats, &JudgeOptions::new()).unwrap();
    let check = report
        .checks
        .iter()
        .find(|c| c.metric == "emDashesPer1k")
        .unwrap();
    assert_eq!(check.status, "low");
    assert_eq!(check.low, 4.05);
    assert!(check.penalty > 0);
    assert!(report.structure.iter().any(|s| s.kind == "em-dash"));
    assert_eq!(report.review_required, Some(true));

    // Single em dash in ~1000-word draft still fails when emDashesPer1k is overridden to 0.
    let mut long_draft = "I write short lines. ".repeat(250);
    long_draft.push_str("One line — with a dash.");
    let long_stats = stats_from_draft(&long_draft, &[]);
    let ov = json!({"emDashesPer1k": 0}).as_object().cloned().unwrap();
    let mut opts = JudgeOptions::new();
    opts.overrides = Some(&ov);
    let report = judge_text(&long_draft, &long_stats, &opts).unwrap();
    let check = report
        .checks
        .iter()
        .find(|c| c.metric == "emDashesPer1k")
        .unwrap();
    assert_eq!(check.target, PyNumber::Int(0));
    assert!(check.actual.as_f64() > 0.0 && check.actual.as_f64() < 1.5);
    assert_eq!(check.high, 0.0);
    assert_eq!(check.status, "high");
    assert!(check.penalty > 0);
    assert!(report.structure.iter().any(|s| s.kind == "em-dash"));

    let base = json!({"emDashesPer1k": 8.1}).as_object().cloned().unwrap();
    let applied = apply_overrides(&base, Some(&ov));
    assert_eq!(applied.get("emDashesPer1k"), Some(&json!(0)));
}

#[test]
fn judge_override_preserves_measured_targets_and_unpins_without_rebuild() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);
    let dash_prose = "I write short lines — then I pause — and then I write again.\n\
         We keep the cadence clear — never ornate — and stop on time.\n"
        .repeat(3);
    fs::write(project.join("corpus/gold/notes/dashes.md"), dash_prose).unwrap();

    let manifest_path = project.join("manifest.json");
    let mut manifest_val: Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest_val["overrides"] = json!({"emDashesPer1k": 0});
    fs::write(&manifest_path, manifest_val.to_string()).unwrap();

    let stats = build_voice(&project).unwrap();
    let measured_em = stats.weighted.metrics.em_dashes_per_1k.unwrap();
    let section_measured_em = stats.sections["notes"]
        .weighted
        .metrics
        .em_dashes_per_1k
        .unwrap();
    assert!(measured_em > 0.0);
    assert!(section_measured_em > 0.0);

    let guide = fs::read_to_string(project.join("voice-guide.md")).unwrap();
    assert!(guide.contains("| Em dashes per 1k words | 0 |"));
    assert!(guide.contains(&format!(
        "target pinned to 0 (measured {})",
        fmt_num(Some(&json!(measured_em)))
    )));

    let draft = project.join("draft.md");
    let draft_text = format!(
        "{}\n\nOne more line — with a dash.\n",
        fs::read_to_string(project.join("drafts/closer.md")).unwrap()
    );
    fs::write(&draft, &draft_text).unwrap();

    let out = run_cli(&[
        "judge",
        draft.to_str().unwrap(),
        "--json",
        "--project",
        project.to_str().unwrap(),
    ]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let check = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["metric"] == "emDashesPer1k")
        .unwrap();
    assert_eq!(check["target"], 0);
    assert_eq!(check["status"], "high");

    // Remove override from manifest without rebuilding; judge picks up unpinned measured target and flags stale.
    manifest_val.as_object_mut().unwrap().remove("overrides");
    fs::write(&manifest_path, manifest_val.to_string()).unwrap();
    let stats_mtime = fs::metadata(project.join("voice-stats.json"))
        .unwrap()
        .modified()
        .unwrap();
    set_mtime(&manifest_path, stats_mtime + Duration::from_secs(2));

    let out2 = run_cli(&[
        "judge",
        draft.to_str().unwrap(),
        "--json",
        "--project",
        project.to_str().unwrap(),
    ]);
    let restored: Value = serde_json::from_slice(&out2.stdout).unwrap();
    let restored_check = restored["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["metric"] == "emDashesPer1k")
        .unwrap();
    assert_eq!(restored_check["target"].as_f64().unwrap(), measured_em);
    assert_eq!(restored["stale"], true);
    assert!(
        restored["staleSources"]
            .as_array()
            .unwrap()
            .contains(&json!("manifest.json"))
    );
    assert!(String::from_utf8_lossy(&out2.stderr).contains("manifest.json"));
}

#[test]
fn judge_placeholders_and_non_prose_stripping() {
    assert_eq!(
        find_placeholders("[WRITER: your take]", None),
        vec!["[WRITER: your take]"]
    );
    assert_eq!(
        find_placeholders("[TODO: fill this in]", None),
        vec!["[TODO: fill this in]"]
    );
    assert!(find_placeholders("[see page 3]", None).is_empty());
    assert!(find_placeholders("[2024: a year]", None).is_empty());

    let draft = "I write short lines. [frank: add the story here]";
    let stats = stats_from_draft(draft, &[]);
    assert!(
        judge_text(draft, &stats, &JudgeOptions::new())
            .unwrap()
            .placeholders
            .is_empty()
    );
    let mut opts = JudgeOptions::new();
    opts.placeholder = Some("Frank");
    let report = judge_text(draft, &stats, &opts).unwrap();
    assert_eq!(report.review_required, Some(true));
    assert_eq!(report.placeholders, vec!["[frank: add the story here]"]);

    let md = "\
---
title: delve
---
## [WRITER: heading gap]

I write short lines. I keep them plain. [WRITER: prose gap]

```python
# It's not a note, it's a framework.
delve = '[TODO: inside code]'
```

Inline `delve` and `[TODO: inline]` stay ignored.
See [this guide](https://example.com/delve) <!-- delve [TODO: comment] -->.
";
    let mut md_stats = stats_from_draft("I write short lines. I keep them plain.", &[]);
    md_stats["weighted"]["banList"] = json!(["delve"]);
    let md_report = judge_text(md, &md_stats, &JudgeOptions::new()).unwrap();
    assert!(md_report.banned.is_empty());
    assert!(
        md_report
            .structure
            .iter()
            .filter(|s| s.kind != "em-dash")
            .count()
            == 0
    );
    assert_eq!(
        md_report.placeholders,
        vec!["[WRITER: heading gap]", "[WRITER: prose gap]"]
    );

    // Curly apostrophe tells and structural frames.
    let curly = "It\u{2019}s worth noting. It\u{2019}s not a note, it\u{2019}s a framework.";
    assert_eq!(
        ban_hits(curly, &["it's worth noting"]),
        vec![("it's worth noting".to_string(), 1)]
    );
    assert!(
        structural_tells(curly)
            .iter()
            .any(|h| h.kind == "not-x-its-y")
    );
}

#[test]
fn judge_stale_inputs_detects_all_kinds_and_deletions() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);
    fs::write(project.join("STYLE.md"), "Be direct.\n").unwrap();
    fs::write(project.join("AUDIENCE.md"), "Builders.\n").unwrap();
    fs::create_dir_all(project.join("transcripts")).unwrap();
    fs::write(project.join("transcripts/talk.md"), "I said this aloud.\n").unwrap();
    fs::create_dir_all(project.join("gold/2026-01-02-notes")).unwrap();
    fs::write(project.join("gold/2026-01-02-notes/before.md"), "Before.\n").unwrap();
    fs::write(
        project.join("gold/2026-01-02-notes/after.md"),
        "After the edit.\n",
    )
    .unwrap();
    fs::write(
        project.join("gold/2026-01-02-notes/meta.json"),
        json!({"date": "2026-01-02", "origin": "writer-first", "beforeFile": "before.md", "afterFile": "after.md"}).to_string(),
    )
    .unwrap();
    fs::write(
        project.join("rules.json"),
        json!({
            "kind": "ghostless-rules",
            "version": 1,
            "confirmed": {"cut:delve": {"at": "2026-01-02T00:00:00Z", "receipts": [], "pieces": []}},
            "rejected": {},
            "retired": {},
            "scope": {}
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        project.join("checks.json"),
        json!({
            "kind": "ghostless-checks",
            "version": 1,
            "confirmed": {
                "chk-1": {
                    "at": "2026-01-02T00:00:00Z",
                    "text": "Keep it.",
                    "span": "Keep",
                    "polarity": "require",
                    "pair": "pair",
                    "section": "notes"
                }
            },
            "rejected": {}
        })
        .to_string(),
    )
    .unwrap();

    build_voice(&project).unwrap();
    assert!(stale_inputs(&project).is_empty());

    // Non-inputs must not trigger staleness.
    let stats_mtime = fs::metadata(project.join("voice-stats.json"))
        .unwrap()
        .modified()
        .unwrap();
    set_mtime(
        &project.join("drafts/closer.md"),
        stats_mtime + Duration::from_secs(2),
    );
    fs::write(project.join("corpus/gold/README.md"), "# Ignore me\n").unwrap();
    set_mtime(
        &project.join("corpus/gold/README.md"),
        stats_mtime + Duration::from_secs(2),
    );
    assert!(stale_inputs(&project).is_empty());

    // Deleted inputs mark voice-stats.json stale.
    let deleted = [
        "corpus/gold/notes/desk.md",
        "transcripts/talk.md",
        "gold/2026-01-02-notes/after.md",
        "STYLE.md",
        "AUDIENCE.md",
        "rules.json",
        "checks.json",
    ];
    for rel in deleted {
        fs::remove_file(project.join(rel)).unwrap();
    }
    let stale = stale_inputs(&project);
    for rel in deleted {
        assert!(
            stale.contains(&rel.to_string()),
            "missing {rel} in {stale:?}"
        );
    }
}

// =========================================================================
// Ported from tests/test_project.py
// =========================================================================

#[test]
fn project_build_tiers_sections_bans_and_bronze_threshold() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);

    let stats = build_voice(&project).unwrap();
    assert!(!stats.bronze_format_only);
    assert!(stats.weighted.ban_list.contains(&"delve".to_string()));
    assert!(stats.weighted.tells_in_use.contains(&"foster".to_string()));
    assert!(!stats.weighted.ban_list.contains(&"foster".to_string()));
    assert!(
        stats
            .weighted
            .signature_phrases
            .iter()
            .any(|p| p.phrase == "cold coffee")
    );
    assert_eq!(stats.weighted.metrics.em_dashes_per_1k, Some(0.0));

    let manifest_path = project.join("manifest.json");
    let mut m: Value = serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    m["goldVoiceMinimum"] = json!(1);
    fs::write(&manifest_path, m.to_string()).unwrap();

    let limited = build_voice(&project).unwrap();
    assert!(limited.bronze_format_only);
    assert!(limited.weighted.ban_list.contains(&"foster".to_string()));
    assert!(
        !limited
            .weighted
            .tells_in_use
            .contains(&"foster".to_string())
    );
    assert!(
        limited.sections["archive"]
            .weighted
            .metrics
            .median_sentence_length
            .is_none()
    );
    assert!(
        limited.sections["archive"]
            .weighted
            .metrics
            .median_paragraph_length
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn project_walkers_do_not_follow_symlinked_directories() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    init_project(&project, false, false).unwrap();
    fs::write(project.join("corpus/gold/a.md"), "Real prose.\n").unwrap();

    // A self-referential directory link must not be walked (Python's rglob
    // never descends into symlinked directories).
    std::os::unix::fs::symlink(project.join("corpus"), project.join("corpus/gold/loop")).unwrap();

    // Neither may a directory link to a folder outside the project.
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("notes.md"), "Outside prose.\n").unwrap();
    std::os::unix::fs::symlink(&outside, project.join("corpus/gold/notes")).unwrap();

    let pieces = discover(&project, &load_manifest(&project).unwrap()).unwrap();
    let paths: Vec<&str> = pieces.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(paths, ["corpus/gold/a.md"]);

    build_voice(&project).unwrap();
    assert!(stale_inputs(&project).is_empty());
}

#[test]
fn project_save_note_idempotency_prefix_and_newline_collapse() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    init_project(&project, false, false).unwrap();

    let r1 = save_note(&project, "style", "Every claim needs a source, and a link.").unwrap();
    assert!(r1.created && r1.appended);
    let r2 = save_note(&project, "style", "Every claim needs a source, and a link.").unwrap();
    assert!(!r2.appended);
    // Prefix must NOT be mistaken for duplicate.
    let r3 = save_note(&project, "style", "Every claim needs a source").unwrap();
    assert!(r3.appended);
    let content = fs::read_to_string(project.join("STYLE.md")).unwrap();
    assert_eq!(content.matches("Every claim needs a source").count(), 2);

    // Newlines collapse to single line and remain idempotent.
    let r4 = save_note(&project, "audience", "Engineers\nwho skim.").unwrap();
    assert!(r4.appended);
    let r5 = save_note(&project, "audience", "Engineers\nwho skim.").unwrap();
    assert!(!r5.appended);
    let aud = fs::read_to_string(project.join("AUDIENCE.md")).unwrap();
    assert!(aud.contains("Engineers who skim."));
    assert!(!aud.contains("Engineers\n"));

    // Empty rule rejected.
    assert!(save_note(&project, "style", "   ").is_err());
}

#[test]
fn project_init_git_rules_and_migrate_v01() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    let out = run_cli(&["init", project.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(project.join(".git").is_dir());
    let ignore = fs::read_to_string(project.join(".gitignore")).unwrap();
    assert!(ignore.contains(GITIGNORE_MARKER));
    assert!(!ignore.contains(LEGACY_GITIGNORE_MARKER));

    for tracked in [
        "manifest.json",
        "corpus/gold/desk.md",
        "corpus/gold/drafts/note.md",
        "gold/2026-01-02-notes/after.md",
        "sessions/2026-01-02-notes/before.md",
        "holdouts/kept.md",
    ] {
        assert!(!git_ignored(&project, tracked), "should track {tracked}");
    }
    for ignored in [
        "voice-stats.json",
        "voice-guide.md",
        "voice-guide.paste.md",
        "drafts/ai.md",
        "raw/take.wav",
        "take.mp3",
    ] {
        assert!(git_ignored(&project, ignored), "should ignore {ignored}");
    }

    // Re-init without --force fails with exit 2.
    let dup = run_cli(&["init", project.to_str().unwrap()]);
    assert_eq!(dup.status.code(), Some(2));

    // Migrate v0.1 project.
    let v01 = write_v01_project(&tmp.path().join("v01-voice"));
    let mig = run_cli(&["migrate", "--project", v01.to_str().unwrap()]);
    assert_eq!(mig.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&mig.stdout);
    assert!(stdout.contains("1 AI-first pair(s) are measured as edited"));
    assert!(stdout.contains("ghostless promote <slug>"));
    let v01_ignore = fs::read_to_string(v01.join(".gitignore")).unwrap();
    assert!(!v01_ignore.contains(LEGACY_GITIGNORE_MARKER));
    assert!(v01_ignore.contains(GITIGNORE_MARKER));
    assert!(v01_ignore.contains("node_modules/"));
    // Nothing staged or committed.
    assert!(
        String::from_utf8_lossy(&git_cmd(&v01, &["ls-files"]).stdout)
            .trim()
            .is_empty()
    );

    // Hand-edited v0.1 block fails closed.
    let edited_v01 = write_v01_project(&tmp.path().join("edited-v01"));
    fs::write(
        edited_v01.join(".gitignore"),
        LEGACY_GITIGNORE_BLOCK.replace("gold/\n", ""),
    )
    .unwrap();
    let err = migrate_project(&edited_v01).unwrap_err();
    assert!(err.to_string().contains("was edited"));
    assert!(
        !fs::read_to_string(edited_v01.join(".gitignore"))
            .unwrap()
            .contains(GITIGNORE_MARKER)
    );
}

#[test]
fn project_export_excerpts_opt_in_and_judge_exit_codes() {
    let tmp = TempDir::new().unwrap();
    let project = tmp.path().join("voice");
    copy_sample(&project);
    assert_eq!(
        run_cli(&["build", "--project", project.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
    assert_eq!(
        run_cli(&["export", "--project", project.to_str().unwrap()])
            .status
            .code(),
        Some(0)
    );
    let paste = fs::read_to_string(project.join("voice-guide.paste.md")).unwrap();
    assert!(!paste.contains("purple hedgehog"));
    assert!(paste.contains("cold coffee"));

    assert_eq!(
        run_cli(&[
            "export",
            "--project",
            project.to_str().unwrap(),
            "--excerpts"
        ])
        .status
        .code(),
        Some(0)
    );
    let with_bits = fs::read_to_string(project.join("voice-guide.paste.md")).unwrap();
    assert!(with_bits.contains("purple hedgehog"));

    assert_eq!(
        run_cli(&[
            "judge",
            project.join("drafts/ai-ish.md").to_str().unwrap(),
            "--project",
            project.to_str().unwrap()
        ])
        .status
        .code(),
        Some(1)
    );
    assert_eq!(
        run_cli(&[
            "judge",
            project.join("drafts/closer.md").to_str().unwrap(),
            "--project",
            project.to_str().unwrap()
        ])
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        run_cli(&[
            "judge",
            project.join("drafts/closer.md").to_str().unwrap(),
            "--project",
            project.to_str().unwrap(),
            "--section",
            "missing"
        ])
        .status
        .code(),
        Some(2)
    );
}

// =========================================================================
// Ported from tests/test_validation.py
// =========================================================================

#[test]
fn validation_frontmatter_overrides_and_learned_tier_protection() {
    let tmp = TempDir::new().unwrap();
    let project = init_project(&tmp.path().join("voice"), false, false).unwrap();

    fs::create_dir_all(project.join("corpus/gold/notes")).unwrap();
    fs::write(
        project.join("corpus/gold/notes/dictation.md"),
        "---\nkind: spoken\n---\nI spoke this draft aloud before writing.\n",
    )
    .unwrap();
    let pieces = discover(&project, &load_manifest(&project).unwrap()).unwrap();
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].tier, Tier::Gold);
    assert_eq!(pieces[0].kind, Kind::Spoken);
    assert_eq!(pieces[0].section.as_deref(), Some("notes"));

    // Unpromoted AI-first cannot escalate to gold via frontmatter.
    let before = tmp.path().join("before.md");
    let after = tmp.path().join("after.md");
    fs::write(&before, "Furthermore, we leverage robust alignment.\n").unwrap();
    fs::write(
        &after,
        "---\ntier: gold\n---\nI keep the draft plain and cut the filler.\n",
    )
    .unwrap();
    let receipt = learn_edit(
        &project,
        &LearnEditArgs {
            before: &before,
            after: &after,
            section: Some("notes"),
            origin: "ai-first",
            date: Some("2026-03-15"),
            model: None,
            tool: None,
            promote: false,
            checks: &[],
        },
    )
    .unwrap();
    assert_eq!(receipt.get("tier").and_then(Value::as_str), Some("edited"));
    let manifest = load_manifest(&project).unwrap();
    let discovered = discover(&project, &manifest).unwrap();
    let learned: Vec<_> = discovered.iter().filter(|p| p.learned).collect();
    assert_eq!(learned.len(), 1);
    assert_eq!(learned[0].tier, Tier::Edited);
    assert_eq!(learned[0].weight, manifest.weights[&Tier::Edited]);
}

#[test]
fn validation_manifest_dates_and_path_containment() {
    let tmp = TempDir::new().unwrap();
    let project = init_project(&tmp.path().join("voice"), false, false).unwrap();
    let manifest_path = project.join("manifest.json");

    // Non-object manifests fail cleanly.
    for payload in ["[]", "\"x\"", "123", "true"] {
        fs::write(&manifest_path, format!("{payload}\n")).unwrap();
        let err = find_project_with_source(Some(&project)).unwrap_err();
        assert!(err.to_string().contains("Not a ghostless project"));
    }

    // Rewrite valid manifest, then test bad fields.
    init_project(&project, true, false).unwrap();
    let write_update = |updates: Value| {
        init_project(&project, true, false).unwrap();
        let mut data: Value =
            serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
        for (k, v) in updates.as_object().unwrap() {
            data[k] = v.clone();
        }
        fs::write(&manifest_path, data.to_string()).unwrap();
    };

    for tier in ["gold", "silver", "bronze", "edited"] {
        for bad_bool in [true, false] {
            write_update(json!({"weights": {tier: bad_bool}}));
            let err = load_manifest(&project).unwrap_err().to_string();
            assert!(err.contains(&format!("weights.{tier} must be a number")));
        }
    }
    for bad in ["nan", "inf", "-inf"] {
        write_update(json!({"weights": {"gold": bad}}));
        let err = load_manifest(&project).unwrap_err().to_string();
        assert!(err.contains("weights.gold must be a number"));
    }
    for bad in [json!(true), json!(false), json!(70.5), json!("70.5")] {
        write_update(json!({"failUnder": bad}));
        let err = load_manifest(&project).unwrap_err().to_string();
        assert!(err.contains("failUnder must be an integer"));
    }
    write_update(json!({"placeholder": "[FRANK]"}));
    assert!(load_manifest(&project).is_err());
    for bad_ov in [
        json!({"noSuchMetric": 1}),
        json!({"emDashesPer1k": -1}),
        json!({"openerShare": 1.5}),
        json!({"emDashesPer1k": "none"}),
    ] {
        write_update(json!({"overrides": bad_ov}));
        assert!(load_manifest(&project).is_err());
    }

    // Date validation.
    for bad in [
        "2026-02-30",
        "2026-99-99",
        "2025-02-29",
        "2026-00-01",
        "2026-2-3",
        "01/02/2026",
    ] {
        assert!(validate_date(bad, "Test date").is_err(), "{bad}");
        assert!(new_session_id(&project, bad, None).is_err(), "{bad}");
    }
    assert_eq!(
        validate_date("2024-02-29", "Test date").unwrap(),
        "2024-02-29"
    );
    assert_eq!(
        new_session_id(&project, "2026-01-02", Some("Field Notes")).unwrap(),
        "2026-01-02-field-notes"
    );

    // Path containment & symlink escape.
    init_project(&project, true, false).unwrap();
    let outside = tmp.path().join("secret.md");
    fs::write(&outside, "Outside secret prose.\n").unwrap();
    assert!(require_contained_path(&project, &project.join("../secret.md"), "piece").is_err());
    assert!(require_contained_path(&project, Path::new("/etc/passwd"), "piece").is_err());

    #[cfg(unix)]
    {
        let link = project.join("corpus/gold/escape-link.md");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(require_contained_path(&project, &link, "piece").is_err());
        fs::remove_file(&link).unwrap();
    }

    write_update(json!({"pieces": [{"path": "../secret.md", "tier": "gold"}]}));
    assert!(
        discover(&project, &load_manifest(&project).unwrap())
            .unwrap_err()
            .to_string()
            .contains("escapes")
    );

    // Escaped pair files rejected by discover and refresh_edit_summary.
    init_project(&project, true, false).unwrap();
    let pair_dir = project.join("gold/2026-01-01-after");
    fs::create_dir_all(&pair_dir).unwrap();
    fs::write(pair_dir.join("before.md"), "Before.\n").unwrap();
    fs::write(pair_dir.join("after.md"), "After.\n").unwrap();
    fs::write(
        pair_dir.join("meta.json"),
        json!({
            "date": "2026-01-01",
            "origin": "ai-first",
            "beforeFile": "before.md",
            "afterFile": "../../secret.md"
        })
        .to_string(),
    )
    .unwrap();
    assert!(
        discover(&project, &load_manifest(&project).unwrap())
            .unwrap_err()
            .to_string()
            .contains("escapes")
    );
    assert!(
        refresh_edit_summary(&project)
            .unwrap_err()
            .to_string()
            .contains("escapes")
    );

    // Invalid slugs rejected by promote_final.
    for bad_slug in ["", ".", "..", "../escape", "a/b", "a\\b"] {
        assert!(
            promote_final(&project, bad_slug, true)
                .unwrap_err()
                .to_string()
                .contains("Invalid learned pair slug")
        );
    }
}

// =========================================================================
// Ported from tests/test_provenance.py
// =========================================================================

#[test]
fn provenance_edited_cap_and_promotion_lifecycle() {
    let tmp = TempDir::new().unwrap();
    let project = init_project(&tmp.path().join("voice"), false, false).unwrap();
    fs::write(
        project.join("corpus/gold/desk.md"),
        "I write at the desk.\n\nI stop when the coffee is cold.\n\nI walk to the window.\n",
    )
    .unwrap();
    let baseline = build_voice(&project).unwrap();
    assert_eq!(baseline.gold_pieces, 1);

    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    for idx in 0..20 {
        let draft = format!(
            "Delve into the tapestry of ideas in draft number {idx}. \
             Furthermore it is worth noting that the frame is robust."
        );
        let edited = draft.replace("robust", "quite robust");
        let b = src.join(format!("b-{idx}.md"));
        let a = src.join(format!("a-{idx}.md"));
        fs::write(&b, &draft).unwrap();
        fs::write(&a, &edited).unwrap();
        learn_edit(
            &project,
            &LearnEditArgs {
                before: &b,
                after: &a,
                section: Some("notes"),
                origin: "ai-first",
                date: Some(&format!("2026-02-{:02}", idx + 1)),
                model: None,
                tool: None,
                promote: false,
                checks: &[],
            },
        )
        .unwrap();
    }

    let stats = build_voice(&project).unwrap();
    assert_eq!(stats.gold_pieces, 1);
    assert!(!stats.bronze_format_only);
    assert_eq!(stats.counts.prose.edited, 20);
    assert_eq!(stats.edited.pieces, 20);
    assert!(stats.edited.counted_weight.as_f64() <= stats.edited.max_share * 3.0 + 1e-9);
    assert_eq!(
        stats.weighted.metrics.median_sentence_length,
        baseline.weighted.metrics.median_sentence_length
    );
    assert_eq!(stats.weighted.ban_list, baseline.weighted.ban_list);
    assert!(stats.weighted.ban_list.contains(&"delve".to_string()));
    assert!(!stats.weighted.tells_in_use.contains(&"delve".to_string()));
    assert!(stats.warnings.iter().any(|w| w.contains("capped at 25%")));

    // Section containing only edited finals is NOT a judge target.
    assert!(!stats.sections.contains_key("notes"));

    // Promote moves AI-first final to gold with mostly-model warning, and demote restores it.
    let promoted = promote_final(&project, "2026-02-01-notes", true).unwrap();
    assert_eq!(promoted.get("tier").and_then(Value::as_str), Some("gold"));
    assert!(
        promoted
            .get("warning")
            .and_then(Value::as_str)
            .unwrap()
            .contains("mostly model prose")
    );
    let after_promote = build_voice(&project).unwrap();
    assert_eq!(after_promote.gold_pieces, 2);

    let demoted = promote_final(&project, "2026-02-01-notes", false).unwrap();
    assert_eq!(demoted.get("tier").and_then(Value::as_str), Some("edited"));
    let after_demote = build_voice(&project).unwrap();
    assert_eq!(after_demote.gold_pieces, 1);
}

#[test]
fn provenance_v01_pair_defaults_and_unknown_origin_warning() {
    let tmp = TempDir::new().unwrap();
    let project = init_project(&tmp.path().join("voice"), false, false).unwrap();

    for (slug, origin) in [
        ("2026-01-02-notes", Some("ai-first")),
        ("2026-01-03-notes", Some("writer-first")),
        ("2026-01-04-notes", None),
    ] {
        let pair = project.join("gold").join(slug);
        fs::create_dir_all(&pair).unwrap();
        fs::write(pair.join("before.md"), "I write at my desk.\n").unwrap();
        fs::write(pair.join("after.md"), "I write at the desk.\n").unwrap();
        let mut meta = json!({
            "date": &slug[..10],
            "section": "notes",
            "kind": "prose",
            "beforeFile": "before.md",
            "afterFile": "after.md"
        });
        if let Some(o) = origin {
            meta["origin"] = json!(o);
        }
        fs::write(pair.join("meta.json"), meta.to_string()).unwrap();
    }

    let pieces = discover(&project, &load_manifest(&project).unwrap()).unwrap();
    let tier_of = |rel: &str| pieces.iter().find(|p| p.path == rel).unwrap().tier;
    assert_eq!(tier_of("gold/2026-01-02-notes/after.md"), Tier::Edited);
    assert_eq!(tier_of("gold/2026-01-03-notes/after.md"), Tier::Gold);
    assert_eq!(tier_of("gold/2026-01-04-notes/after.md"), Tier::Edited);

    let stats = build_voice(&project).unwrap();
    assert_eq!(stats.gold_pieces, 1);
    assert_eq!(stats.counts.prose.edited, 2);
    assert_eq!(stats.provenance.unknown, 1);
    assert!(
        stats
            .warnings
            .iter()
            .any(|w| w.contains("no recorded origin"))
    );
}

#[test]
fn eval_installed_skill_copy_change_opens_fresh_grade_session() {
    let tmp = TempDir::new().unwrap();
    let project = init_project(&tmp.path().join("voice"), false, false).unwrap();
    fs::write(
        project.join("corpus/gold/desk.md"),
        "I keep the note short. I don't polish the first line.\n",
    )
    .unwrap();
    let pair = project.join("gold/2026-01-02-notes");
    fs::create_dir_all(&pair).unwrap();
    fs::write(
        pair.join("before.md"),
        "Level 9: starts the note. Then we stop.\n",
    )
    .unwrap();
    fs::write(
        pair.join("after.md"),
        "The correction starts the note. Then we stop.\n",
    )
    .unwrap();
    fs::write(
        pair.join("meta.json"),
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
    fs::write(
        project.join("checks.json"),
        json!({
            "kind": "ghostless-checks",
            "version": 1,
            "confirmed": {
                "check:the-opener-does-not-copy-a-raw-label-91f2a0": {
                    "at": "2026-01-02T00:00:00Z",
                    "pair": "2026-01-02-notes",
                    "polarity": "forbid",
                    "section": "notes",
                    "span": "Level 9",
                    "text": "The opener does not copy a raw label."
                }
            },
            "rejected": {}
        })
        .to_string(),
    )
    .unwrap();

    let skills_dir = tmp.path().join("custom-skills");
    let draft_dir = skills_dir.join("ghostless-draft");
    fs::create_dir_all(&draft_dir).unwrap();
    fs::write(
        draft_dir.join(".ghostless-installed"),
        "ghostless:ghostless-draft\n",
    )
    .unwrap();
    let installed_skill = draft_dir.join("SKILL.md");
    fs::write(&installed_skill, "# Draft skill v1\n").unwrap();

    let bin = env!("CARGO_BIN_EXE_ghostless");
    let run_eval = || {
        let out = Command::new(bin)
            .args([
                "eval",
                "--project",
                project.to_str().unwrap(),
                "--holdout",
                "1",
                "--json",
            ])
            .env("GHOSTLESS_NO_UPDATE", "1")
            .env("GHOSTLESS_SKILLS_DIR", &skills_dir)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };

    let first = run_eval();
    assert_eq!(first["confirmedChecks"]["label"], "1/2");
    assert_eq!(first["confirmedChecks"]["fresh"], true);

    fs::write(&installed_skill, "# Draft skill v2\nAlways start plain.\n").unwrap();
    let changed = run_eval();
    assert_eq!(changed["confirmedChecks"]["fresh"], true);
    assert_ne!(
        first["confirmedChecks"]["skillSha256"],
        changed["confirmedChecks"]["skillSha256"]
    );
    assert_ne!(
        first["confirmedChecks"]["session"],
        changed["confirmedChecks"]["session"]
    );

    let repeated = run_eval();
    assert_eq!(repeated["confirmedChecks"]["fresh"], false);
    assert_eq!(
        repeated["confirmedChecks"]["session"],
        changed["confirmedChecks"]["session"]
    );
}

#[test]
fn eval_matches_python_test_fixture_eval_golden_json() {
    let tmp = TempDir::new().unwrap();
    let root = init_project(tmp.path(), false, false).unwrap();
    let writer = "I keep the note short. I don't polish the first line.\n\n\
        And I stop when the coffee is cold. So the page stays messy.";
    let ai_draft = "Furthermore, we must delve into a seamless tapestry that elevates the work \
        and fosters alignment across every layer of the organization.";
    fs::write(root.join("corpus/gold/desk.md"), writer).unwrap();
    fs::write(
        root.join("corpus/gold/walk.md"),
        "I take the long way home. So the walk clears my head.\n\nAnd I leave the phone behind when I go.",
    )
    .unwrap();
    for (date, before) in [
        ("2026-01-01", writer.replace("messy", "plain")),
        ("2026-01-02", ai_draft.to_string()),
        (
            "2026-01-03",
            "It's not a note, it's a framework. We inspire, empower, and transform.".to_string(),
        ),
    ] {
        let dir = root.join("gold").join(format!("{date}-notes"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("before.md"), before).unwrap();
        fs::write(dir.join("after.md"), writer).unwrap();
        fs::write(
            dir.join("meta.json"),
            json!({
                "date": date,
                "section": "notes",
                "origin": "ai-first",
                "kind": "prose",
                "beforeFile": "before.md",
                "afterFile": "after.md"
            })
            .to_string(),
        )
        .unwrap();
    }
    fs::write(
        root.join("holdouts/clinic.md"),
        "Dr. Chen filed the U.S. paperwork. She printed a copy.",
    )
    .unwrap();

    let out = run_cli(&[
        "eval",
        "--project",
        root.to_str().unwrap(),
        "--cv",
        "--seed",
        "27",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let actual: Value = serde_json::from_slice(&out.stdout).unwrap();
    let expected: Value = serde_json::from_str(
        &fs::read_to_string(repo_root().join("tests/fixtures/eval-golden.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(actual, expected);
}
