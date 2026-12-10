//! Compile weighted voice statistics and render the local voice guide.
//! Mirrors `lib/ghostless/build.py`.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::checks::checks_summary;
use crate::error::CoreError;
use crate::guide::render_guide;
use crate::io::{atomic_write_json, atomic_write_text, utc_now_iso};
use crate::learn::refresh_edit_summary;
use crate::project::{NOTE_FILES, SKIP_NAMES, TEXT_SUFFIXES, discover, load_manifest, load_notes};
use crate::rules::rules_summary;
use crate::schema::CompiledStats;
use crate::stats::compile_stats;

const GOLD_INPUT_SUFFIXES: &[&str] = &[".md", ".markdown", ".txt", ".json"];

/// Compile all corpus sources in `root` and write `voice-stats.json` and `voice-guide.md`.
pub fn build_voice(root: &Path) -> Result<CompiledStats, CoreError> {
    let manifest = load_manifest(root)?;
    let pieces = discover(root, &manifest)?;
    let edits = refresh_edit_summary(root)?;
    let mut stats = compile_stats(
        &pieces,
        &manifest.weights,
        manifest.gold_voice_minimum,
        Some(edits.clone()),
    );
    stats.generated_at = Some(utc_now_iso());
    stats.fail_under = Some(manifest.fail_under);
    stats.overrides = Some(manifest.overrides.clone());
    stats.placeholder = Some(Some(manifest.placeholder.clone()));

    let edits_val = serde_json::to_value(&edits)?;
    let edits_map = edits_val.as_object().cloned().unwrap_or_default();
    stats.rules = Some(rules_summary(root, Some(&edits_map))?);
    stats.checks = Some(checks_summary(root)?);

    let notes = load_notes(root)?;
    stats.style = Some(notes.get("style").cloned().flatten());
    stats.audience = Some(notes.get("audience").cloned().flatten());

    atomic_write_json(&root.join("voice-stats.json"), &stats, false, false)?;
    let stats_val = serde_json::to_value(&stats)?;
    let stats_map = stats_val.as_object().cloned().unwrap_or_default();
    atomic_write_text(&root.join("voice-guide.md"), &render_guide(&stats_map))?;
    Ok(stats)
}

/// Return sorted relative POSIX paths of tracked inputs newer than (or deleted since) `voice-stats.json`.
pub fn stale_inputs(root: &Path) -> Vec<String> {
    let stats_path = root.join("voice-stats.json");
    if !stats_path.is_file() {
        return Vec::new();
    }
    let Ok(stats_meta) = fs::metadata(&stats_path) else {
        return Vec::new();
    };
    let Ok(stats_mtime) = stats_meta.modified() else {
        return Vec::new();
    };

    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut fixed_names: Vec<&str> = vec!["manifest.json", "rules.json", "checks.json"];
    for &(_, name) in NOTE_FILES {
        fixed_names.push(name);
    }
    for name in fixed_names {
        let candidate = root.join(name);
        if candidate.is_file() {
            candidates.push(candidate);
        }
    }

    candidates.extend(iter_input_files(&root.join("corpus"), root, TEXT_SUFFIXES));
    candidates.extend(iter_input_files(
        &root.join("transcripts"),
        root,
        TEXT_SUFFIXES,
    ));
    candidates.extend(iter_input_files(
        &root.join("gold"),
        root,
        GOLD_INPUT_SUFFIXES,
    ));

    let mut stale: BTreeSet<String> = BTreeSet::new();
    let mut present: HashSet<String> = HashSet::new();

    for path in candidates {
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        present.insert(rel.clone());
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let Ok(mtime) = meta.modified() else {
            continue;
        };
        if mtime > stats_mtime {
            stale.insert(rel);
        }
    }

    for missing in deleted_inputs(root, &present) {
        stale.insert(missing);
    }
    stale.into_iter().collect()
}

fn deleted_inputs(root: &Path, present: &HashSet<String>) -> Vec<String> {
    let Some(stats) = read_stats(&root.join("voice-stats.json")) else {
        return Vec::new();
    };
    let mut missing = Vec::new();
    for rel in recorded_paths(&stats) {
        if present.contains(&rel) || root.join(&rel).is_file() {
            continue;
        }
        missing.push(rel);
    }
    for &(key, name) in NOTE_FILES {
        if let Some(recorded) = stats.get(key).and_then(Value::as_str)
            && !recorded.trim().is_empty()
            && !present.contains(name)
        {
            missing.push(name.to_string());
        }
    }
    if has_decisions(stats.get("rules")) && !present.contains("rules.json") {
        missing.push("rules.json".to_string());
    }
    if has_decisions(stats.get("checks")) && !present.contains("checks.json") {
        missing.push("checks.json".to_string());
    }
    missing
}

fn read_stats(path: &Path) -> Option<Map<String, Value>> {
    let raw = fs::read_to_string(path).ok()?;
    let Value::Object(map) = serde_json::from_str::<Value>(&raw).ok()? else {
        return None;
    };
    Some(map)
}

fn recorded_paths(stats: &Map<String, Value>) -> Vec<String> {
    let Some(files) = stats.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    files
        .iter()
        .filter_map(|row| {
            row.as_object()?
                .get("path")?
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .collect()
}

fn has_decisions(block: Option<&Value>) -> bool {
    let Some(obj) = block.and_then(Value::as_object) else {
        return false;
    };
    for key in ["confirmed", "rejected", "retired"] {
        match obj.get(key) {
            Some(Value::Array(arr)) if !arr.is_empty() => return true,
            Some(Value::Object(map)) if !map.is_empty() => return true,
            _ => {}
        }
    }
    false
}

fn iter_input_files(folder: &Path, root: &Path, suffixes: &[&str]) -> Vec<PathBuf> {
    if !folder.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    walk_inputs(folder, root, suffixes, &mut found);
    found
}

fn walk_inputs(dir: &Path, root: &Path, suffixes: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // Match the Python oracle (`Path.rglob`): never descend into symlinked
        // directories, which would loop forever or track untracked inputs.
        if ft.is_dir() {
            walk_inputs(&path, root, suffixes, out);
        } else if ft.is_file() || (ft.is_symlink() && path.is_file()) {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            if rel
                .components()
                .any(|c| c.as_os_str().to_str().is_some_and(|s| s.starts_with('.')))
            {
                continue;
            }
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
                .is_some_and(|s| suffixes.contains(&s.as_str()));
            if has_suffix {
                out.push(path);
            }
        }
    }
}
