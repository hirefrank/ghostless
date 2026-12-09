//! Portable, local edit sessions shared by the CLI and desktop editor.
//! Mirrors `lib/ghostless/sessions.py`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::checks::{prepare_checks, write_pair_checks};
use crate::error::CoreError;
use crate::io::{atomic_write_json, atomic_write_text, sha256_text, utc_now_iso, utc_today};
use crate::learn::{
    DIFF_SUMMARY_KEYS, LearnEditArgs, diff_texts, find_existing_learn_pair, learn_edit,
};
use crate::project::{new_session_id, parse_origin, placement_for, read_provenance, rel_posix};

fn session_id_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}(?:-[a-z0-9]+)*\z").unwrap())
}

fn load_json(path: &Path) -> Result<Map<String, Value>, CoreError> {
    let raw = fs::read_to_string(path).map_err(|exc| {
        CoreError::project(format!(
            "Cannot read session metadata at {}: {exc}",
            path.display()
        ))
    })?;
    let val: Value = serde_json::from_str(&raw).map_err(|exc| {
        CoreError::project(format!(
            "Cannot read session metadata at {}: {exc}",
            path.display()
        ))
    })?;
    match val {
        Value::Object(map) => Ok(map),
        _ => Err(CoreError::project(format!(
            "Invalid session metadata at {}.",
            path.display()
        ))),
    }
}

fn session_dir(root: &Path, session: Option<&str>) -> Result<PathBuf, CoreError> {
    if let Some(id) = session.filter(|s| !s.is_empty()) {
        if !session_id_re().is_match(id) {
            return Err(CoreError::project(
                "--session must be an ID printed by `ghostless start`.",
            ));
        }
        let folder = root.join("sessions").join(id);
        if !folder.join("session.json").is_file() {
            return Err(CoreError::project(format!(
                "Session {id} not found in {}.",
                root.display()
            )));
        }
        return Ok(folder);
    }

    let mut active: Vec<PathBuf> = Vec::new();
    let sessions_root = root.join("sessions");
    if sessions_root.is_dir()
        && let Ok(entries) = fs::read_dir(&sessions_root)
    {
        for entry in entries.flatten() {
            let folder = entry.path();
            if folder.join("session.json").is_file() && !folder.join("receipt.json").exists() {
                active.push(folder);
            }
        }
    }
    active.sort_by(|a, b| a.components().cmp(b.components()));
    if active.len() != 1 {
        return Err(CoreError::project(format!(
            "Found {} unfinished sessions. Pass --session with an ID from `ghostless sessions`.",
            active.len()
        )));
    }
    Ok(active.into_iter().next().unwrap())
}

fn is_absolute_source(source: &str) -> bool {
    if source.starts_with('/') || source.starts_with("\\\\") {
        return true;
    }
    let bytes = source.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Start a new edit session from `draft`.
pub fn start_session(
    root: &Path,
    draft: &Path,
    section: Option<&str>,
    origin: &str,
    sources: &[String],
) -> Result<Map<String, Value>, CoreError> {
    if !draft.is_file() {
        return Err(CoreError::project(format!(
            "Draft file not found: {}",
            draft.display()
        )));
    }
    let text = fs::read_to_string(draft)?;
    if text.trim().is_empty() {
        return Err(CoreError::project(format!(
            "Draft is empty: {}",
            draft.display()
        )));
    }
    let checked_origin = parse_origin(origin, "--origin")?;
    if sources.iter().any(|s| s.trim().is_empty()) {
        return Err(CoreError::project("--source values cannot be empty."));
    }
    if sources.iter().any(|s| is_absolute_source(s)) {
        return Err(CoreError::project(
            "--source must be a portable reference, URL, or project-relative path.",
        ));
    }

    let date_text = utc_today();
    let session_id = new_session_id(root, &date_text, section)?;
    let sessions_dir = root.join("sessions");
    fs::create_dir_all(&sessions_dir)?;
    let folder = sessions_dir.join(&session_id);
    if folder.exists() {
        return Err(CoreError::project(format!(
            "Session {session_id} already exists. Start again."
        )));
    }
    fs::create_dir(&folder).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AlreadyExists {
            CoreError::project(format!("Session {session_id} already exists. Start again."))
        } else {
            CoreError::Io(err)
        }
    })?;

    atomic_write_text(&folder.join("before.md"), &text)?;
    atomic_write_text(&folder.join("after.md"), &text)?;

    let draft_name = draft
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut metadata = Map::new();
    metadata.insert(
        "kind".into(),
        Value::String("ghostless-edit-session".into()),
    );
    metadata.insert("version".into(), json!(1));
    metadata.insert("id".into(), Value::String(session_id));
    metadata.insert("date".into(), Value::String(date_text));
    metadata.insert("createdAt".into(), Value::String(utc_now_iso()));
    metadata.insert(
        "section".into(),
        section.map_or(Value::Null, |s| Value::String(s.to_string())),
    );
    metadata.insert(
        "origin".into(),
        Value::String(checked_origin.as_str().into()),
    );
    metadata.insert(
        "sources".into(),
        Value::Array(sources.iter().cloned().map(Value::String).collect()),
    );
    metadata.insert("sourceDraftName".into(), Value::String(draft_name));
    metadata.insert("status".into(), Value::String("open".into()));
    metadata.insert("beforeFile".into(), Value::String("before.md".into()));
    metadata.insert("afterFile".into(), Value::String("after.md".into()));
    metadata.insert("notesFile".into(), Value::String("notes.md".into()));
    metadata.insert("receiptFile".into(), Value::String("receipt.json".into()));
    metadata.insert("beforeSha256".into(), Value::String(sha256_text(&text)));

    atomic_write_json(
        &folder.join("session.json"),
        &Value::Object(metadata.clone()),
        false,
        false,
    )?;

    let mut started = metadata;
    started.insert("path".into(), Value::String(rel_posix(root, &folder)));
    Ok(started)
}

/// List all edit sessions under `sessions/`.
pub fn list_sessions(root: &Path) -> Result<Vec<Map<String, Value>>, CoreError> {
    let sessions_dir = root.join("sessions");
    if !sessions_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut session_files: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(&sessions_dir) {
        for entry in entries.flatten() {
            let p = entry.path().join("session.json");
            if p.is_file() {
                session_files.push(p);
            }
        }
    }
    session_files.sort_by(|a, b| a.components().cmp(b.components()));

    let mut found = Vec::new();
    for path in session_files {
        let metadata = load_json(&path)?;
        let parent = path.parent().unwrap_or(&sessions_dir);
        let status = if parent.join("receipt.json").is_file() {
            "finished"
        } else {
            "editing"
        };
        let mut row = Map::new();
        row.insert(
            "id".into(),
            metadata.get("id").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "createdAt".into(),
            metadata.get("createdAt").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "sourceDraftName".into(),
            metadata
                .get("sourceDraftName")
                .cloned()
                .unwrap_or(Value::Null),
        );
        row.insert("status".into(), Value::String(status.into()));
        row.insert("path".into(), Value::String(rel_posix(root, parent)));
        found.push(row);
    }
    Ok(found)
}

/// Save working text and notes to an open session.
pub fn snapshot_session(
    root: &Path,
    session: &str,
    after: &str,
    notes: &str,
) -> Result<Map<String, Value>, CoreError> {
    let folder = session_dir(root, Some(session))?;
    if folder.join("receipt.json").exists() {
        return Err(CoreError::project(
            "This session is already finished. Start a new session to edit again.",
        ));
    }
    let metadata = load_json(&folder.join("session.json"))?;
    let before = fs::read_to_string(folder.join("before.md"))?;
    if metadata.get("beforeSha256").and_then(Value::as_str) != Some(sha256_text(&before).as_str()) {
        return Err(CoreError::project(format!(
            "The immutable baseline has changed in {}.",
            folder.display()
        )));
    }
    atomic_write_text(&folder.join("after.md"), after)?;
    atomic_write_text(&folder.join("notes.md"), notes)?;

    let mut out = Map::new();
    out.insert("id".into(), Value::String(session.to_string()));
    out.insert("path".into(), Value::String(rel_posix(root, &folder)));
    out.insert("savedAt".into(), Value::String(utc_now_iso()));
    Ok(out)
}

/// Finalize an edit session and learn its pair once (idempotent on retry with same final).
pub fn finish_session(
    root: &Path,
    final_path: Option<&Path>,
    session: Option<&str>,
    note: Option<&str>,
    checks: &[String],
) -> Result<Map<String, Value>, CoreError> {
    let folder = session_dir(root, session)?;
    let mut metadata = load_json(&folder.join("session.json"))?;
    if metadata.get("kind").and_then(Value::as_str) != Some("ghostless-edit-session")
        || metadata.get("version").and_then(Value::as_i64) != Some(1)
    {
        return Err(CoreError::project(format!(
            "Unsupported session format in {}.",
            folder.display()
        )));
    }
    let before = fs::read_to_string(folder.join("before.md"))?;
    if metadata.get("beforeSha256").and_then(Value::as_str) != Some(sha256_text(&before).as_str()) {
        return Err(CoreError::project(format!(
            "The immutable baseline has changed in {}.",
            folder.display()
        )));
    }
    let default_after = folder.join("after.md");
    let source = final_path.unwrap_or(&default_after);
    if !source.is_file() {
        return Err(CoreError::project(format!(
            "Final file not found: {}",
            source.display()
        )));
    }
    let after = fs::read_to_string(source)?;
    if after.trim().is_empty() {
        return Err(CoreError::project(format!(
            "Final file is empty: {}",
            source.display()
        )));
    }

    let receipt_path = folder.join("receipt.json");
    if receipt_path.is_file() {
        let mut receipt = load_json(&receipt_path)?;
        if metadata.get("status").and_then(Value::as_str) != Some("final") {
            metadata.insert("status".into(), Value::String("final".into()));
            atomic_write_json(
                &folder.join("session.json"),
                &Value::Object(metadata),
                false,
                false,
            )?;
        }
        if receipt.get("finalSha256").and_then(Value::as_str) == Some(sha256_text(&after).as_str())
        {
            if !checks.is_empty() {
                attach_checks(root, &mut receipt, checks)?;
                atomic_write_json(&receipt_path, &Value::Object(receipt.clone()), false, false)?;
            }
            return Ok(receipt);
        }
        return Err(CoreError::project(
            "This session is already finished with a different final. Start a new session.",
        ));
    }

    if before.trim_end_matches('\n') == after.trim_end_matches('\n') {
        return Err(CoreError::project(
            "The final is identical to the original draft. Make an edit before finishing.",
        ));
    }
    if !checks.is_empty() {
        prepare_checks(root, &before, &after, checks)?;
    }
    if let Some(n) = note {
        atomic_write_text(&folder.join("notes.md"), n)?;
    }
    let notes_path = folder.join("notes.md");
    let notes = if notes_path.is_file() {
        fs::read_to_string(&notes_path)?
    } else {
        String::new()
    };
    atomic_write_text(&folder.join("after.md"), &after)?;

    let existing = find_existing_learn_pair(root, &before, &after).map(|d| rel_posix(root, &d));
    let (learned_path, tier, confirmation, changes, prepared) = if let Some(existing_rel) = existing
    {
        let (t, c) = existing_placement(root, &existing_rel)?;
        let diff_val = serde_json::to_value(diff_texts(&before, &after))?;
        let changes_map = diff_val.as_object().cloned().unwrap_or_default();
        let prep = if !checks.is_empty() {
            Some(write_pair_checks(
                root,
                slug_from_learned(&existing_rel)?,
                checks,
            )?)
        } else {
            None
        };
        (existing_rel, Some(t), Some(c), changes_map, prep)
    } else {
        let section = metadata.get("section").and_then(Value::as_str);
        let date = metadata.get("date").and_then(Value::as_str);
        let origin = metadata.get("origin").and_then(Value::as_str).unwrap_or("");
        let result = learn_edit(
            root,
            &LearnEditArgs {
                before: &folder.join("before.md"),
                after: &folder.join("after.md"),
                section,
                origin,
                date,
                model: None,
                tool: None,
                promote: false,
                checks,
            },
        )?;
        let learned = result
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let t = result
            .get("tier")
            .and_then(Value::as_str)
            .map(str::to_string);
        let c = result
            .get("confirmation")
            .and_then(Value::as_str)
            .map(str::to_string);
        let changes_map = if let Some(result_meta) = result.get("meta").and_then(Value::as_object) {
            let mut sub = Map::new();
            for &key in DIFF_SUMMARY_KEYS {
                if let Some(val) = result_meta.get(key) {
                    sub.insert(key.to_string(), val.clone());
                }
            }
            sub
        } else {
            serde_json::to_value(diff_texts(&before, &after))?
                .as_object()
                .cloned()
                .unwrap_or_default()
        };
        let prep = result
            .get("checks")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_object)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty());
        (learned, t, c, changes_map, prep)
    };

    let mut receipt = Map::new();
    receipt.insert(
        "kind".into(),
        Value::String("ghostless-edit-receipt".into()),
    );
    receipt.insert("version".into(), json!(1));
    receipt.insert(
        "sessionId".into(),
        metadata.get("id").cloned().unwrap_or(Value::Null),
    );
    receipt.insert("finishedAt".into(), Value::String(utc_now_iso()));
    receipt.insert(
        "origin".into(),
        metadata.get("origin").cloned().unwrap_or(Value::Null),
    );
    receipt.insert(
        "section".into(),
        metadata.get("section").cloned().unwrap_or(Value::Null),
    );
    receipt.insert(
        "sources".into(),
        metadata
            .get("sources")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    receipt.insert(
        "sourceDraftName".into(),
        metadata
            .get("sourceDraftName")
            .cloned()
            .unwrap_or(Value::Null),
    );
    receipt.insert(
        "beforeSha256".into(),
        metadata.get("beforeSha256").cloned().unwrap_or(Value::Null),
    );
    receipt.insert("finalSha256".into(), Value::String(sha256_text(&after)));
    receipt.insert("beforeFile".into(), Value::String("before.md".into()));
    receipt.insert("finalFile".into(), Value::String("after.md".into()));
    receipt.insert(
        "notesFile".into(),
        if notes.is_empty() {
            Value::Null
        } else {
            Value::String("notes.md".into())
        },
    );
    receipt.insert(
        "notesSha256".into(),
        if notes.is_empty() {
            Value::Null
        } else {
            Value::String(sha256_text(&notes))
        },
    );
    receipt.insert("learnedPath".into(), Value::String(learned_path));
    receipt.insert("tier".into(), tier.map_or(Value::Null, Value::String));
    receipt.insert(
        "confirmation".into(),
        confirmation.map_or(Value::Null, Value::String),
    );
    receipt.insert("changes".into(), Value::Object(changes));
    if let Some(prep) = prepared {
        receipt.insert(
            "checks".into(),
            Value::Array(prep.into_iter().map(Value::Object).collect()),
        );
    }

    atomic_write_json(&receipt_path, &Value::Object(receipt.clone()), false, false)?;
    metadata.insert("status".into(), Value::String("final".into()));
    atomic_write_json(
        &folder.join("session.json"),
        &Value::Object(metadata),
        false,
        false,
    )?;
    Ok(receipt)
}

fn attach_checks(
    root: &Path,
    receipt: &mut Map<String, Value>,
    checks: &[String],
) -> Result<(), CoreError> {
    let Some(learned) = receipt.get("learnedPath").and_then(Value::as_str) else {
        return Err(CoreError::project(
            "This session has no learned pair to attach a check to.",
        ));
    };
    let prepared = write_pair_checks(root, slug_from_learned(learned)?, checks)?;
    let fresh_ids: HashSet<String> = prepared
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let mut kept: Vec<Value> = Vec::new();
    if let Some(previous) = receipt.get("checks").and_then(Value::as_array) {
        for item in previous {
            if let Some(obj) = item.as_object() {
                let id = obj.get("id").and_then(Value::as_str).unwrap_or("");
                if !fresh_ids.contains(id) {
                    kept.push(Value::Object(obj.clone()));
                }
            }
        }
    }
    for item in prepared {
        kept.push(Value::Object(item));
    }
    receipt.insert("checks".into(), Value::Array(kept));
    Ok(())
}

fn slug_from_learned(learned: &str) -> Result<&str, CoreError> {
    match learned.strip_prefix("gold/") {
        Some(rest) if !rest.is_empty() => Ok(rest),
        _ => Err(CoreError::project(format!(
            "Learned path {learned} is not a gold pair."
        ))),
    }
}

fn existing_placement(root: &Path, relative: &str) -> Result<(String, String), CoreError> {
    let meta_path = root.join(relative).join("meta.json");
    let meta = load_json(&meta_path)?;
    let prov = read_provenance(&meta, &meta_path.to_string_lossy())?;
    Ok((
        placement_for(&prov).as_str().to_string(),
        prov.confirmation.as_str().to_string(),
    ))
}
