//! Voice-project layout: manifest, source discovery, init, migrate, notes, data repo.
//! Mirrors `lib/ghostless/project.py`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value};

use crate::error::CoreError;
use crate::io::{atomic_write_json, atomic_write_text, py_repr_str, utc_today};
use crate::paths::resolve_path;
use crate::schema::{
    Confirmation, Kind, Manifest, ManifestFile, MigrationResult, NoteSaveResult,
    OVERRIDABLE_METRICS, Origin, ProvenanceJson, ProvenanceOrigin, Tier,
};
use crate::stats::{Piece, default_weights};
use crate::text::{casefold, split_frontmatter};

pub const TEXT_SUFFIXES: &[&str] = &[".md", ".markdown", ".txt"];
pub const SKIP_NAMES: &[&str] = &["readme.md", ".gitkeep"];

pub const GITIGNORE_MARKER: &str = "# ghostless: voice-data repository";
pub const GITIGNORE_BLOCK: &str = "\
# ghostless: voice-data repository
# Tracked on purpose: manifest.json, rules.json, checks.json, corpus/, transcripts/, gold/,
# sessions/, holdouts/, and the optional STYLE.md and AUDIENCE.md. Everything
# below is generated, temporary, or raw media.
voice-stats.json
voice-guide.md
voice-guide.paste.md
*.paste.md
edits-summary.md
edits-summary.json
/stats/
/exports/
/drafts/

# Temporary and editor files
*.tmp
*.swp
*.swo
*~
*.bak
.DS_Store
Thumbs.db

# Raw media. Keep the transcript, not the recording.
/raw/
*.wav
*.mp3
*.m4a
*.aac
*.flac
*.ogg
*.opus
*.aiff
*.aif
*.caf
*.mp4
*.mov
*.mkv
*.webm
";

pub const LEGACY_GITIGNORE_MARKER: &str = "# ghostless: local corpus (do not commit)";
pub const LEGACY_GITIGNORE_BLOCK: &str = "\
# ghostless: local corpus (do not commit)
# Your writing stays on this machine. The guide is derived from it.
corpus/
transcripts/
gold/
voice-stats.json
voice-guide.md
voice-guide.paste.md
edits-summary.md
edits-summary.json
";

pub const DATA_DIRS: &[&str] = &[
    "corpus/gold",
    "corpus/silver",
    "corpus/bronze",
    "corpus/spoken",
    "transcripts",
    "gold",
    "sessions",
    "holdouts",
];

pub const TRACKED_PATHS: &[&str] = &[
    "manifest.json",
    "rules.json",
    "checks.json",
    ".gitignore",
    "corpus",
    "transcripts",
    "gold",
    "sessions",
    "holdouts",
];

pub const NOTE_FILES: &[(&str, &str)] = &[("style", "STYLE.md"), ("audience", "AUDIENCE.md")];

fn slug_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^a-z0-9]+").unwrap())
}

fn triple_newline_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").unwrap())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    pub origin: Option<ProvenanceOrigin>,
    pub confirmation: Confirmation,
    pub model: Option<String>,
    pub tool: Option<String>,
}

pub fn parse_origin(value: &str, path: &str) -> Result<Origin, CoreError> {
    Origin::parse(value).ok_or_else(|| {
        CoreError::project(format!(
            "{path}: origin must be 'ai-first' or 'writer-first', got {}",
            py_repr_str(value)
        ))
    })
}

pub fn parse_provenance_origin(value: &str, path: &str) -> Result<ProvenanceOrigin, CoreError> {
    ProvenanceOrigin::parse(value).ok_or_else(|| {
        CoreError::project(format!(
            "{path}: provenance.origin must be 'unaided', 'writer-first', or 'ai-first', got {}",
            py_repr_str(value)
        ))
    })
}

pub fn parse_confirmation(value: &str, path: &str) -> Result<Confirmation, CoreError> {
    Confirmation::parse(value).ok_or_else(|| {
        CoreError::project(format!(
            "{path}: provenance.confirmation must be 'none', 'origin', or 'promoted', got {}",
            py_repr_str(value)
        ))
    })
}

/// Read provenance from a learn `meta.json`, with v0.1 defaults.
pub fn read_provenance(meta: &Map<String, Value>, path: &str) -> Result<Provenance, CoreError> {
    let nested_map = match meta.get("provenance") {
        None | Some(Value::Null) => None,
        Some(Value::Object(obj)) => Some(obj),
        Some(_) => {
            return Err(CoreError::project(format!(
                "{path}: provenance must be an object."
            )));
        }
    };

    let origin_value = nested_map
        .and_then(|n| n.get("origin"))
        .or_else(|| meta.get("origin"));
    let origin = match origin_value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(parse_provenance_origin(s, path)?),
        Some(_) => {
            return Err(CoreError::project(format!(
                "{path}: provenance.origin must be a string."
            )));
        }
    };

    let confirmation_value = nested_map.and_then(|n| n.get("confirmation"));
    let confirmation = match confirmation_value {
        None | Some(Value::Null) => {
            if origin == Some(ProvenanceOrigin::WriterFirst) {
                Confirmation::Origin
            } else {
                Confirmation::None
            }
        }
        Some(Value::String(s)) => parse_confirmation(s, path)?,
        Some(_) => {
            return Err(CoreError::project(format!(
                "{path}: provenance.confirmation must be a string."
            )));
        }
    };

    let model = optional_text(nested_map.and_then(|n| n.get("model")));
    let tool = optional_text(nested_map.and_then(|n| n.get("tool")));

    Ok(Provenance {
        origin,
        confirmation,
        model,
        tool,
    })
}

/// Which measured tier a learned final belongs in.
pub fn placement_for(provenance: &Provenance) -> Tier {
    if provenance.confirmation == Confirmation::Promoted {
        return Tier::Gold;
    }
    if provenance.origin == Some(ProvenanceOrigin::WriterFirst)
        && provenance.confirmation == Confirmation::Origin
    {
        return Tier::Gold;
    }
    Tier::Edited
}

pub fn provenance_json(
    origin: Option<&str>,
    confirmation: &str,
    model: Option<&str>,
    tool: Option<&str>,
) -> ProvenanceJson {
    ProvenanceJson {
        origin: origin.map(str::to_string),
        confirmation: confirmation.to_string(),
        model: model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        tool: tool
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    }
}

fn optional_text(value: Option<&Value>) -> Option<String> {
    let s = value?.as_str()?.trim();
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

pub fn default_manifest() -> ManifestFile {
    let defaults = default_weights();
    let mut weights = IndexMap::with_capacity(4);
    for tier in Tier::ALL {
        weights.insert(tier.as_str().to_string(), defaults[&tier]);
    }
    ManifestFile {
        kind: "ghostless".to_string(),
        version: 1,
        weights,
        gold_voice_minimum: 10,
        update_check: true,
        fail_under: 70,
    }
}

fn read_utf8(path: &Path) -> Result<String, CoreError> {
    let bytes = fs::read(path)?;
    String::from_utf8(bytes)
        .map_err(|_| CoreError::project(format!("{} is not valid UTF-8.", path.display())))
}

/// Load and validate `manifest.json` from `root`.
pub fn load_manifest(root: &Path) -> Result<Manifest, CoreError> {
    let path = root.join("manifest.json");
    if !path.is_file() {
        return Err(CoreError::project(format!(
            "Missing manifest.json in {}. Run `ghostless init`.",
            root.display()
        )));
    }
    let raw_text = read_utf8(&path)?;
    let raw_val: Value = serde_json::from_str(&raw_text)
        .map_err(|exc| CoreError::project(format!("{}: {exc}", path.display())))?;
    let Some(raw) = raw_val.as_object() else {
        return Err(CoreError::project(format!(
            "{} is not a ghostless manifest (kind must be \"ghostless\").",
            path.display()
        )));
    };
    if raw.get("kind").and_then(Value::as_str) != Some("ghostless") {
        return Err(CoreError::project(format!(
            "{} is not a ghostless manifest (kind must be \"ghostless\").",
            path.display()
        )));
    }

    let mut weights = default_weights();
    let empty_obj = Map::new();
    let custom = match raw.get("weights") {
        None | Some(Value::Null) => &empty_obj,
        Some(Value::Object(obj)) => obj,
        Some(v) if is_python_falsy(v) => &empty_obj,
        Some(_) => {
            return Err(CoreError::project(format!(
                "{}: weights must be an object.",
                path.display()
            )));
        }
    };

    for tier in Tier::ALL {
        let key = tier.as_str();
        let Some(raw_weight) = custom.get(key) else {
            continue;
        };
        let number = parse_weight_number(raw_weight).ok_or_else(|| {
            CoreError::project(format!(
                "{}: weights.{key} must be a number.",
                path.display()
            ))
        })?;
        if !number.is_finite() {
            return Err(CoreError::project(format!(
                "{}: weights.{key} must be a number.",
                path.display()
            )));
        }
        if number <= 0.0 {
            return Err(CoreError::project(format!(
                "{}: weights.{key} must be positive.",
                path.display()
            )));
        }
        weights.insert(tier, number);
    }

    let minimum = match raw.get("goldVoiceMinimum") {
        None => 10usize,
        Some(v) => positive_int(v, &path, "goldVoiceMinimum")?,
    };

    let fail_under_int = match raw.get("failUnder") {
        None => 70_i64,
        Some(v) => parse_fail_under(v, &path)?,
    };

    let update_check = match raw.get("updateCheck") {
        None => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err(CoreError::project(format!(
                "{}: updateCheck must be true or false.",
                path.display()
            )));
        }
    };

    let overrides = validate_overrides(raw.get("overrides"), &path)?;

    let placeholder = match raw.get("placeholder") {
        None | Some(Value::Null) => "WRITER".to_string(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || s.chars().any(|c| matches!(c, '[' | ']' | ':')) {
                return Err(CoreError::project(format!(
                    "{}: placeholder must be a plain name such as \"FRANK\" (no brackets or colon).",
                    path.display()
                )));
            }
            trimmed.to_string()
        }
        Some(_) => {
            return Err(CoreError::project(format!(
                "{}: placeholder must be a plain name such as \"FRANK\" (no brackets or colon).",
                path.display()
            )));
        }
    };

    let pieces = match raw.get("pieces") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(arr)) => arr.clone(),
        Some(v) if is_python_falsy(v) => Vec::new(),
        Some(_) => {
            return Err(CoreError::project(format!(
                "{}: pieces must be a list.",
                path.display()
            )));
        }
    };

    Ok(Manifest {
        root: root.to_path_buf(),
        weights,
        gold_voice_minimum: minimum,
        fail_under: fail_under_int,
        update_check,
        overrides,
        placeholder,
        pieces,
    })
}

fn is_python_falsy(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
    }
}

fn parse_weight_number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn positive_int(value: &Value, path: &Path, field: &str) -> Result<usize, CoreError> {
    let number: i64 = match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).map_err(|_| {
                    CoreError::project(format!("{}: {field} must be an integer.", path.display()))
                })?
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() {
                    return Err(CoreError::project(format!(
                        "{}: {field} must be an integer.",
                        path.display()
                    )));
                }
                f.trunc() as i64
            } else {
                return Err(CoreError::project(format!(
                    "{}: {field} must be an integer.",
                    path.display()
                )));
            }
        }
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| {
            CoreError::project(format!("{}: {field} must be an integer.", path.display()))
        })?,
        _ => {
            return Err(CoreError::project(format!(
                "{}: {field} must be an integer.",
                path.display()
            )));
        }
    };
    if number < 1 {
        return Err(CoreError::project(format!(
            "{}: {field} must be at least 1.",
            path.display()
        )));
    }
    Ok(number as usize)
}

fn parse_fail_under(value: &Value, path: &Path) -> Result<i64, CoreError> {
    let err_int =
        || CoreError::project(format!("{}: failUnder must be an integer.", path.display()));
    let number: i64 = match value {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).map_err(|_| err_int())?
            } else if let Some(f) = n.as_f64() {
                if !f.is_finite() || f.fract() != 0.0 {
                    return Err(err_int());
                }
                f as i64
            } else {
                return Err(err_int());
            }
        }
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| err_int())?,
        _ => return Err(err_int()),
    };
    if !(0..=100).contains(&number) {
        return Err(CoreError::project(format!(
            "{}: failUnder must be between 0 and 100.",
            path.display()
        )));
    }
    Ok(number)
}

fn validate_overrides(
    value: Option<&Value>,
    path: &Path,
) -> Result<IndexMap<String, f64>, CoreError> {
    let Some(val) = value else {
        return Ok(IndexMap::new());
    };
    if val.is_null() {
        return Ok(IndexMap::new());
    }
    let Some(map) = val.as_object() else {
        return Err(CoreError::project(format!(
            "{}: overrides must be an object.",
            path.display()
        )));
    };
    let mut validated = IndexMap::new();
    for (key, number_val) in map {
        if !OVERRIDABLE_METRICS.contains(&key.as_str()) {
            let known = OVERRIDABLE_METRICS.join(", ");
            return Err(CoreError::project(format!(
                "{}: overrides has unknown metric {}. Known: {known}.",
                path.display(),
                py_repr_str(key)
            )));
        }
        let Some(number) = number_val.as_f64() else {
            return Err(CoreError::project(format!(
                "{}: overrides.{key} must be a number.",
                path.display()
            )));
        };
        if number < 0.0 {
            return Err(CoreError::project(format!(
                "{}: overrides.{key} must be zero or more.",
                path.display()
            )));
        }
        if key == "openerShare" && number > 1.0 {
            return Err(CoreError::project(format!(
                "{}: overrides.openerShare must be between 0 and 1.",
                path.display()
            )));
        }
        validated.insert(key.clone(), number);
    }
    Ok(validated)
}

/// Load optional `STYLE.md` and `AUDIENCE.md` from `root`.
pub fn load_notes(root: &Path) -> Result<HashMap<&'static str, Option<String>>, CoreError> {
    let mut notes = HashMap::new();
    for &(key, name) in NOTE_FILES {
        let path = root.join(name);
        if !path.is_file() {
            notes.insert(key, None);
            continue;
        }
        let text = read_utf8(&path)?;
        let trimmed = text.trim();
        notes.insert(
            key,
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            },
        );
    }
    Ok(notes)
}

/// Append one confirmed editorial rule to `STYLE.md` or `AUDIENCE.md`.
pub fn save_note(root: &Path, kind: &str, text: &str) -> Result<NoteSaveResult, CoreError> {
    let (name, heading) = match kind {
        "style" => ("STYLE.md", "# Style\n"),
        "audience" => ("AUDIENCE.md", "# Audience\n"),
        _ => return Err(CoreError::project("save needs --style or --audience.")),
    };
    let rule = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if rule.is_empty() {
        return Err(CoreError::project("The rule text must not be empty."));
    }
    let path = root.join(name);
    let line = format!("- {} {rule}", utc_today());
    if !path.is_file() {
        atomic_write_text(&path, &format!("{heading}\n{line}\n"))?;
        return Ok(NoteSaveResult {
            path,
            created: true,
            appended: true,
        });
    }
    let existing = read_utf8(&path)?;
    if existing.lines().any(|l| l == line) {
        return Ok(NoteSaveResult {
            path,
            created: false,
            appended: false,
        });
    }
    if existing.trim().is_empty() {
        atomic_write_text(&path, &format!("{heading}\n{line}\n"))?;
        return Ok(NoteSaveResult {
            path,
            created: true,
            appended: true,
        });
    }
    let body = format!("{}\n\n{line}\n", existing.trim_end_matches('\n'));
    atomic_write_text(&path, &body)?;
    Ok(NoteSaveResult {
        path,
        created: false,
        appended: true,
    })
}

/// Create the voice-data layout, manifest, ignore rules, and optional local Git history.
pub fn init_project(directory: &Path, force: bool, git: bool) -> Result<PathBuf, CoreError> {
    fs::create_dir_all(directory)?;
    let manifest_path = directory.join("manifest.json");
    if manifest_path.exists() && !force {
        return Err(CoreError::project(format!(
            "{} already exists. Pass --force to rewrite the manifest defaults.",
            manifest_path.display()
        )));
    }
    let gitignore_path = directory.join(".gitignore");
    if gitignore_path.exists() && read_utf8(&gitignore_path)?.contains(LEGACY_GITIGNORE_MARKER) {
        return Err(CoreError::project(format!(
            "{} still has the v0.1 ignore block, which keeps your writing \
             out of Git. Run `ghostless migrate --project {}` to review the change \
             before anything is committed.",
            gitignore_path.display(),
            directory.display()
        )));
    }
    ensure_layout(directory)?;
    atomic_write_json(&manifest_path, &default_manifest(), false, true)?;
    ensure_gitignore(&gitignore_path)?;
    if git {
        ensure_local_git(directory)?;
    }
    Ok(directory.to_path_buf())
}

/// Create the data-repo directories and `.gitkeep` files. Returns created relative names.
pub fn ensure_layout(directory: &Path) -> Result<Vec<String>, CoreError> {
    fs::create_dir_all(directory)?;
    let mut created = Vec::new();
    for &relative in DATA_DIRS {
        let folder = directory.join(relative);
        if !folder.is_dir() {
            created.push(relative.to_string());
        }
        fs::create_dir_all(&folder)?;
        let keep = folder.join(".gitkeep");
        if !keep.exists() {
            fs::write(&keep, b"")?;
        }
    }
    Ok(created)
}

fn ensure_gitignore(path: &Path) -> Result<(), CoreError> {
    let existing = if path.exists() {
        read_utf8(path)?
    } else {
        String::new()
    };
    if existing.contains(GITIGNORE_MARKER) {
        return Ok(());
    }
    let mut prefix = existing;
    if !prefix.is_empty() && !prefix.ends_with('\n') {
        prefix.push('\n');
    }
    if !prefix.is_empty() && !prefix.ends_with("\n\n") {
        prefix.push('\n');
    }
    prefix.push_str(GITIGNORE_BLOCK);
    atomic_write_text(path, &prefix)
}

/// Move a v0.1 voice directory to the data-repo layout.
pub fn migrate_project(directory: &Path) -> Result<MigrationResult, CoreError> {
    let directory = resolve_path(directory);
    load_manifest(&directory)?;
    let gitignore_path = directory.join(".gitignore");
    let existing = if gitignore_path.exists() {
        read_utf8(&gitignore_path)?
    } else {
        String::new()
    };
    let legacy_removed = existing.contains(LEGACY_GITIGNORE_MARKER);
    if legacy_removed && !existing.contains(LEGACY_GITIGNORE_BLOCK) {
        return Err(CoreError::project(format!(
            "{} has the v0.1 ghostless ignore block, but it was edited. \
             Remove the lines under '{LEGACY_GITIGNORE_MARKER}' by hand (they ignore corpus/, \
             transcripts/, and gold/), then run `ghostless migrate` again.",
            gitignore_path.display()
        )));
    }
    let updated = data_repo_gitignore(&existing, legacy_removed);
    let changed = updated != existing;
    if changed {
        atomic_write_text(&gitignore_path, &updated)?;
    }
    let created = ensure_layout(&directory)?;
    Ok(MigrationResult {
        root: directory,
        gitignore: gitignore_path,
        changed,
        legacy_removed,
        created,
        tracked: TRACKED_PATHS.to_vec(),
    })
}

fn data_repo_gitignore(existing: &str, drop_legacy: bool) -> String {
    let text = if drop_legacy {
        existing.replacen(LEGACY_GITIGNORE_BLOCK, "", 1)
    } else {
        existing.to_string()
    };
    if text.contains(GITIGNORE_MARKER) {
        if !drop_legacy {
            return existing.to_string();
        }
        return format!("{}\n", clean_gitignore(&text));
    }
    let body = if drop_legacy {
        clean_gitignore(&text)
    } else {
        text.trim_end_matches('\n').to_string()
    };
    if body.is_empty() {
        return GITIGNORE_BLOCK.to_string();
    }
    format!("{body}\n\n{GITIGNORE_BLOCK}")
}

fn clean_gitignore(text: &str) -> String {
    let trimmed = text.trim_matches('\n');
    triple_newline_re()
        .replace_all(trimmed, "\n\n")
        .into_owned()
}

fn run_git(args: &[&str], cwd: &Path) -> Option<Output> {
    Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()
}

/// The work-tree root that contains `directory`, if any.
pub fn git_toplevel(directory: &Path) -> Option<PathBuf> {
    let output = run_git(&["rev-parse", "--show-toplevel"], directory)?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

/// Create local Git history when `directory` is not already in a repo.
pub fn ensure_local_git(directory: &Path) -> Result<String, CoreError> {
    if let Some(top) = git_toplevel(directory) {
        if resolve_path(&top) == resolve_path(directory) {
            return Ok("existing".to_string());
        }
        return Ok(format!("parent:{}", top.display()));
    }
    let Some(output) = run_git(&["init", "--quiet"], directory) else {
        return Ok("unavailable".to_string());
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(CoreError::project(format!(
            "git init failed in {}: {stderr}",
            directory.display()
        )));
    }
    Ok("created".to_string())
}

/// Resolve `candidate` and reject paths that escape `base`.
pub fn require_contained_path(
    base: &Path,
    candidate: &Path,
    label: &str,
) -> Result<PathBuf, CoreError> {
    let base_resolved = resolve_path(base);
    let candidate_resolved = resolve_path_following_dangling_symlink(candidate);
    if !candidate_resolved.starts_with(&base_resolved) {
        return Err(CoreError::project(format!(
            "{label} escapes {}: {}",
            base_resolved.display(),
            candidate.display()
        )));
    }
    Ok(candidate_resolved)
}

fn resolve_path_following_dangling_symlink(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    if let Ok(target) = fs::read_link(path) {
        let joined = if target.is_absolute() {
            target
        } else {
            path.parent().unwrap_or_else(|| Path::new(".")).join(target)
        };
        return resolve_path(&joined);
    }
    resolve_path(path)
}

/// Resolve `beforeFile`/`afterFile` inside a learned pair directory.
pub fn pair_file_path(
    meta: &Map<String, Value>,
    meta_path: &Path,
    field: &str,
    default: &str,
    base: Option<&Path>,
) -> Result<PathBuf, CoreError> {
    let name = match meta.get(field) {
        None | Some(Value::Null) => default,
        Some(Value::String(s)) => {
            if s.is_empty() {
                default
            } else {
                s.as_str()
            }
        }
        Some(_) => {
            return Err(CoreError::project(format!(
                "{}: {field} must be a string.",
                meta_path.display()
            )));
        }
    };
    let parent = base.unwrap_or_else(|| meta_path.parent().unwrap_or_else(|| Path::new(".")));
    require_contained_path(
        parent,
        &parent.join(name),
        &format!("{} {field}", meta_path.display()),
    )
}

/// Verify `value` is a real calendar date in `YYYY-MM-DD` format.
pub fn validate_date(value: &str, label: &str) -> Result<String, CoreError> {
    let err = || CoreError::project(format!("{label} must be a valid YYYY-MM-DD date."));
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || !bytes[0..4].iter().all(u8::is_ascii_digit)
        || bytes[4] != b'-'
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || bytes[7] != b'-'
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return Err(err());
    }
    let year: u32 = value[0..4].parse().map_err(|_| err())?;
    let month: u32 = value[5..7].parse().map_err(|_| err())?;
    let day: u32 = value[8..10].parse().map_err(|_| err())?;
    if !(1..=12).contains(&month) || day == 0 {
        return Err(err());
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => unreachable!(),
    };
    if day > max_day {
        return Err(err());
    }
    Ok(value.to_string())
}

/// `YYYY-MM-DD` plus a section slug, matching learn and session ids.
pub fn slug_for(date_text: &str, section: Option<&str>) -> String {
    if let Some(sec) = section
        && !sec.is_empty()
    {
        let folded = casefold(sec);
        let extra = slug_re().replace_all(&folded, "-");
        let trimmed = extra.trim_matches('-');
        if !trimmed.is_empty() {
            return format!("{date_text}-{trimmed}");
        }
    }
    date_text.to_string()
}

/// Return a sibling path that does not exist yet, suffixed `-2`, `-3`, ... when needed.
pub fn fresh_directory(parent: &Path, slug: &str) -> PathBuf {
    let candidate = parent.join(slug);
    if !candidate.exists() {
        return candidate;
    }
    let mut number = 2usize;
    while parent.join(format!("{slug}-{number}")).exists() {
        number += 1;
    }
    parent.join(format!("{slug}-{number}"))
}

/// Return an unused edit-session id: `YYYY-MM-DD[-section][-N]`.
pub fn new_session_id(root: &Path, date: &str, section: Option<&str>) -> Result<String, CoreError> {
    validate_date(date, "Session date")?;
    let dir = fresh_directory(&root.join("sessions"), &slug_for(date, section));
    Ok(dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// Discover all measured pieces in `root` according to `manifest`.
pub fn discover(root: &Path, manifest: &Manifest) -> Result<Vec<Piece>, CoreError> {
    let weights = &manifest.weights;
    let mut pieces: Vec<Piece> = Vec::new();
    let specs: [(PathBuf, Tier, Kind); 5] = [
        (root.join("corpus/gold"), Tier::Gold, Kind::Prose),
        (root.join("corpus/silver"), Tier::Silver, Kind::Prose),
        (root.join("corpus/bronze"), Tier::Bronze, Kind::Prose),
        (root.join("corpus/spoken"), Tier::Silver, Kind::Spoken),
        (root.join("transcripts"), Tier::Silver, Kind::Spoken),
    ];

    for (folder, tier, kind) in &specs {
        for path in iter_texts(folder) {
            pieces.push(piece_from_file(
                root,
                &path,
                *tier,
                *kind,
                weights,
                PieceMeta {
                    learned: false,
                    origin: Some("unaided".to_string()),
                    confirmation: Some("origin".to_string()),
                    model: None,
                    tool: None,
                    section_hint: None,
                    source_folder: Some(folder.as_path()),
                    allow_tier_override: true,
                },
            )?);
        }
    }

    pieces.extend(learned_pieces(root, weights)?);
    pieces = apply_piece_overrides(root, pieces, &manifest.pieces, weights)?;
    pieces.retain(|p| !p.text.trim().is_empty());
    pieces.sort_by(|a, b| {
        a.tier
            .as_str()
            .cmp(b.tier.as_str())
            .then_with(|| a.kind.as_str().cmp(b.kind.as_str()))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(pieces)
}

fn iter_texts(folder: &Path) -> Vec<PathBuf> {
    if !folder.is_dir() {
        return Vec::new();
    }
    let mut found = Vec::new();
    walk_texts(folder, &mut found);
    found.sort_by(|a, b| a.components().cmp(b.components()));
    found
}

fn walk_texts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        // Match the Python oracle (`Path.rglob`): never descend into symlinked
        // directories, which would duplicate pieces or recurse forever.
        if ft.is_dir() {
            walk_texts(&path, out);
        } else if ft.is_file() || (ft.is_symlink() && path.is_file()) {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower_name = name.to_lowercase();
            if name.starts_with('.') || SKIP_NAMES.contains(&lower_name.as_str()) {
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

struct PieceMeta<'a> {
    learned: bool,
    origin: Option<String>,
    confirmation: Option<String>,
    model: Option<String>,
    tool: Option<String>,
    section_hint: Option<String>,
    source_folder: Option<&'a Path>,
    allow_tier_override: bool,
}

fn piece_from_file(
    root: &Path,
    path: &Path,
    default_tier: Tier,
    default_kind: Kind,
    weights: &IndexMap<Tier, f64>,
    opts: PieceMeta<'_>,
) -> Result<Piece, CoreError> {
    let raw = read_utf8(path)?;
    let (meta, body) = split_frontmatter(&raw);
    let path_str = path.to_string_lossy();
    let tier = if opts.allow_tier_override {
        override_tier(
            meta.get("tier").map(String::as_str),
            default_tier,
            &path_str,
        )?
    } else {
        default_tier
    };
    let kind = override_kind(
        meta.get("kind").map(String::as_str),
        default_kind,
        &path_str,
    )?;
    let section = meta
        .get("section")
        .filter(|s| !s.is_empty())
        .cloned()
        .or_else(|| opts.section_hint.filter(|s| !s.is_empty()))
        .or_else(|| section_from_path(path, root, default_tier, default_kind, opts.source_folder));

    Ok(Piece {
        path: rel_posix(root, path),
        tier,
        kind,
        section,
        weight: weights[&tier],
        text: body.trim().to_string(),
        origin: opts.origin,
        learned: opts.learned,
        confirmation: opts.confirmation,
        model: opts.model,
        tool: opts.tool,
    })
}

fn section_from_path(
    path: &Path,
    root: &Path,
    tier: Tier,
    kind: Kind,
    source_folder: Option<&Path>,
) -> Option<String> {
    if let Some(folder) = source_folder {
        let relative = path.strip_prefix(folder).ok()?;
        let parts: Vec<_> = relative.components().collect();
        return if parts.len() > 1 {
            Some(parts[0].as_os_str().to_string_lossy().into_owned())
        } else {
            None
        };
    }
    let bases: Vec<PathBuf> = match kind {
        Kind::Spoken => vec![root.join("corpus/spoken"), root.join("transcripts")],
        Kind::Prose => vec![root.join("corpus").join(tier.as_str())],
    };
    for folder in bases {
        if let Ok(relative) = path.strip_prefix(&folder) {
            let parts: Vec<_> = relative.components().collect();
            return if parts.len() > 1 {
                Some(parts[0].as_os_str().to_string_lossy().into_owned())
            } else {
                None
            };
        }
    }
    None
}

/// Return sorted `gold/*/meta.json` paths under `root`.
pub fn sorted_gold_metas(root: &Path) -> Vec<PathBuf> {
    let folder = root.join("gold");
    if !folder.is_dir() {
        return Vec::new();
    }
    let mut metas = Vec::new();
    let Ok(entries) = fs::read_dir(&folder) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if dir.is_dir() {
            let meta = dir.join("meta.json");
            if meta.is_file() {
                metas.push(meta);
            }
        }
    }
    metas.sort_by(|a, b| a.components().cmp(b.components()));
    metas
}

fn learned_pieces(root: &Path, weights: &IndexMap<Tier, f64>) -> Result<Vec<Piece>, CoreError> {
    let folder = root.join("gold");
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut pieces = Vec::new();
    for meta_path in sorted_gold_metas(root) {
        let parent = meta_path.parent().unwrap_or(&folder);
        let meta_str = meta_path.to_string_lossy().into_owned();
        let pair_dir = require_contained_path(&folder, parent, &meta_str)?;
        let raw_text = read_utf8(&meta_path)?;
        let meta_val: Value = serde_json::from_str(&raw_text)
            .map_err(|exc| CoreError::project(format!("{meta_str}: {exc}")))?;
        let Some(meta) = meta_val.as_object() else {
            return Err(CoreError::project(format!("{meta_str} must be an object.")));
        };
        let after = pair_file_path(meta, &meta_path, "afterFile", "after.md", Some(&pair_dir))?;
        if !after.is_file() {
            return Err(CoreError::project(format!(
                "{meta_str} points at a missing after file."
            )));
        }
        let provenance = read_provenance(meta, &meta_str)?;
        let section_hint = meta
            .get("section")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let default_kind = match meta.get("kind").and_then(Value::as_str) {
            Some(k) if !k.is_empty() => override_kind(Some(k), Kind::Prose, &meta_str)?,
            _ => Kind::Prose,
        };
        let piece = piece_from_file(
            root,
            &after,
            placement_for(&provenance),
            default_kind,
            weights,
            PieceMeta {
                learned: true,
                origin: provenance.origin.map(|o| o.as_str().to_string()),
                confirmation: Some(provenance.confirmation.as_str().to_string()),
                model: provenance.model,
                tool: provenance.tool,
                section_hint,
                source_folder: None,
                allow_tier_override: false,
            },
        )?;
        pieces.push(piece);
    }
    Ok(pieces)
}

fn apply_piece_overrides(
    root: &Path,
    pieces: Vec<Piece>,
    entries: &[Value],
    weights: &IndexMap<Tier, f64>,
) -> Result<Vec<Piece>, CoreError> {
    if entries.is_empty() {
        return Ok(pieces);
    }
    let mut by_path: IndexMap<String, Piece> =
        pieces.into_iter().map(|p| (p.path.clone(), p)).collect();
    for entry_val in entries {
        let Some(entry) = entry_val.as_object() else {
            return Err(CoreError::project("manifest pieces entries need a path."));
        };
        let Some(rel) = entry
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        else {
            return Err(CoreError::project("manifest pieces entries need a path."));
        };
        let path = require_contained_path(root, &root.join(rel), "manifest piece")?;
        if !path.is_file() {
            return Err(CoreError::project(format!(
                "manifest piece not found: {rel}"
            )));
        }
        let norm_rel = rel_posix(root, &path);
        let rel_slash = rel.replace('\\', "/");
        let existing = by_path
            .get(&norm_rel)
            .or_else(|| by_path.get(&rel_slash))
            .cloned();
        let default_tier = existing.as_ref().map_or(Tier::Silver, |p| p.tier);
        let default_kind = existing.as_ref().map_or(Kind::Prose, |p| p.kind);

        let entry_tier = value_as_nonempty_str(entry.get("tier"));
        let entry_kind = value_as_nonempty_str(entry.get("kind"));
        let tier = override_tier(entry_tier.as_deref(), default_tier, rel)?;
        let kind = override_kind(entry_kind.as_deref(), default_kind, rel)?;

        let section = match entry.get("section") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(_) => None,
            None => existing.as_ref().and_then(|p| p.section.clone()),
        };

        let raw = read_utf8(&path)?;
        let (_, body) = split_frontmatter(&raw);
        let piece = Piece {
            path: norm_rel.clone(),
            tier,
            kind,
            section,
            weight: weights[&tier],
            text: body.trim().to_string(),
            origin: existing.as_ref().and_then(|p| p.origin.clone()),
            learned: existing.as_ref().is_some_and(|p| p.learned),
            confirmation: existing.as_ref().and_then(|p| p.confirmation.clone()),
            model: existing.as_ref().and_then(|p| p.model.clone()),
            tool: existing.as_ref().and_then(|p| p.tool.clone()),
        };
        by_path.insert(norm_rel, piece);
    }
    Ok(by_path.into_values().collect())
}

fn value_as_nonempty_str(value: Option<&Value>) -> Option<String> {
    let val = value?;
    if is_python_falsy(val) {
        return None;
    }
    match val {
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

fn override_tier(value: Option<&str>, default: Tier, path: &str) -> Result<Tier, CoreError> {
    let Some(val) = value.filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    Tier::parse(val)
        .ok_or_else(|| CoreError::project(format!("{path}: unknown tier {}", py_repr_str(val))))
}

fn override_kind(value: Option<&str>, default: Kind, path: &str) -> Result<Kind, CoreError> {
    let Some(val) = value.filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    Kind::parse(val)
        .ok_or_else(|| CoreError::project(format!("{path}: unknown kind {}", py_repr_str(val))))
}

pub fn rel_posix(root: &Path, path: &Path) -> String {
    let resolved_root = resolve_path(root);
    let resolved_path = resolve_path(path);
    resolved_path
        .strip_prefix(&resolved_root)
        .unwrap_or(&resolved_path)
        .to_string_lossy()
        .replace('\\', "/")
}
