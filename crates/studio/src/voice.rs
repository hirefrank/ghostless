//! In-process voice-decision, session-lifecycle, promotion, and editorial-note
//! IPC handlers backed directly by `ghostless-core` (reusing the exact same
//! core functions as `crates/cli/src/bridge.rs`).
//!
//! All multi-step read-modify-write mutations (`rules.json`, `checks.json`,
//! `sessions/<id>/`, `gold/<slug>/meta.json`, `STYLE.md` / `AUDIENCE.md`) hold
//! an OS advisory lock under `lock_dir` (`std::fs::File::lock`, Plan Section 6)
//! so concurrent Studio operations cannot interleave. The CLI and bridge do not
//! take these locks yet, so CLI-vs-Studio lost updates remain possible.

use std::path::{Path, PathBuf};

use ghostless_core::checks::{checks_summary, confirm_check, reject_check, write_pair_checks};
use ghostless_core::io::py_repr_str;
use ghostless_core::learn::promote_final;
use ghostless_core::paths::{expanduser, find_project_with_source};
use ghostless_core::project::{require_contained_path, save_note as core_save_note};
use ghostless_core::rules::{confirm_rule, reject_rule, retire_rule, rules_summary};
use ghostless_core::schema::{BridgeNoteSaveResult, ChecksSummary, RuleSummary};
use ghostless_core::sessions::{finish_session, snapshot_session, start_session};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::StudioError;
use crate::judge::{StatsCache, build_voice_with_cache};
use crate::recovery::{default_lock_dir, with_path_lock};

/// Request payload for `rules_decide`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesDecideRequest {
    pub project: PathBuf,
    pub action: String,
    pub rule_id: String,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub global: bool,
}

/// Request payload for `checks_decide`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecksDecideRequest {
    pub project: PathBuf,
    pub action: String,
    pub target: String,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub global: bool,
    #[serde(default)]
    pub text: Option<String>,
}

/// Request payload for `session_start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStartRequest {
    pub project: PathBuf,
    pub draft: PathBuf,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default = "default_origin")]
    pub origin: String,
    #[serde(default)]
    pub sources: Vec<String>,
}

fn default_origin() -> String {
    "ai-first".to_string()
}

/// Request payload for `session_snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSnapshotRequest {
    pub project: PathBuf,
    pub session: String,
    pub after: String,
    pub notes: String,
}

/// Request payload for `session_finish`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFinishRequest {
    pub project: PathBuf,
    pub session: String,
    #[serde(default)]
    pub final_path: Option<PathBuf>,
    #[serde(default)]
    pub rebuild: bool,
    #[serde(default)]
    pub promote: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub checks: Vec<String>,
}

/// Request payload for `promote`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromoteRequest {
    pub project: PathBuf,
    pub slug: String,
    #[serde(default)]
    pub demote: bool,
}

/// Request payload for `save_note`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveNoteRequest {
    pub project: PathBuf,
    pub kind: String,
    pub text: String,
}

fn resolve_project_root(project: &Path) -> Result<PathBuf, StudioError> {
    let expanded = expanduser(project);
    let (root, _source) = find_project_with_source(Some(&expanded))?;
    Ok(root)
}

fn validate_confirm_scope(
    section: Option<&str>,
    make_global: bool,
) -> Result<(Option<&str>, bool), StudioError> {
    if make_global && section.is_some() {
        return Err(StudioError::project(
            "Parameter 'section' cannot be combined with 'global'.",
        ));
    }
    if make_global {
        Ok((None, true))
    } else {
        Ok((section, false))
    }
}

/// List mined hypotheses, confirmed, rejected, and retired voice rules.
///
/// Enforces decision precedence `rejected > retired > confirmed` via
/// `ghostless_core::rules::rules_summary`.
pub fn rules_list(project: &Path) -> Result<RuleSummary, StudioError> {
    let root = resolve_project_root(project)?;
    Ok(rules_summary(&root, None)?)
}

/// Apply a rule decision (`confirm`, `reject`, or `retire`) using the default advisory lock dir.
pub fn rules_decide(request: &RulesDecideRequest) -> Result<Map<String, Value>, StudioError> {
    let lock_dir = default_lock_dir();
    rules_decide_with_lock_dir(request, &lock_dir)
}

/// Like [`rules_decide`], using an explicit advisory `lock_dir`.
pub fn rules_decide_with_lock_dir(
    request: &RulesDecideRequest,
    lock_dir: &Path,
) -> Result<Map<String, Value>, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let section = request.section.as_deref();
    if request.action == "confirm" {
        let (sec, global) = validate_confirm_scope(section, request.global)?;
        return with_path_lock(lock_dir, &root.join("rules.json"), || {
            Ok(confirm_rule(
                &root,
                &request.rule_id,
                if global { None } else { sec },
            )?)
        });
    }
    if section.is_some() || request.global {
        return Err(StudioError::project(
            "Parameters 'section' and 'global' apply to confirm.",
        ));
    }
    match request.action.as_str() {
        "reject" => with_path_lock(lock_dir, &root.join("rules.json"), || {
            Ok(reject_rule(&root, &request.rule_id)?)
        }),
        "retire" => with_path_lock(lock_dir, &root.join("rules.json"), || {
            Ok(retire_rule(&root, &request.rule_id)?)
        }),
        other => Err(StudioError::project(format!(
            "Unknown rule action {}.",
            py_repr_str(other)
        ))),
    }
}

/// List confirmed, pending, and rejected edit checks.
///
/// Enforces decision precedence `rejected > confirmed` via
/// `ghostless_core::checks::checks_summary`.
pub fn checks_list(project: &Path) -> Result<ChecksSummary, StudioError> {
    let root = resolve_project_root(project)?;
    Ok(checks_summary(&root)?)
}

/// Apply a check decision (`confirm`, `reject`, or `add`) using the default advisory lock dir.
pub fn checks_decide(request: &ChecksDecideRequest) -> Result<Value, StudioError> {
    let lock_dir = default_lock_dir();
    checks_decide_with_lock_dir(request, &lock_dir)
}

/// Like [`checks_decide`], using an explicit advisory `lock_dir`.
pub fn checks_decide_with_lock_dir(
    request: &ChecksDecideRequest,
    lock_dir: &Path,
) -> Result<Value, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let section = request.section.as_deref();
    if request.action == "confirm" {
        let (sec, clear_section) = validate_confirm_scope(section, request.global)?;
        let res = with_path_lock(lock_dir, &root.join("checks.json"), || {
            Ok(confirm_check(&root, &request.target, sec, clear_section)?)
        })?;
        return Ok(Value::Object(res));
    }
    if section.is_some() || request.global {
        return Err(StudioError::project(
            "Parameters 'section' and 'global' apply to confirm.",
        ));
    }
    match request.action.as_str() {
        "reject" => {
            let res = with_path_lock(lock_dir, &root.join("checks.json"), || {
                Ok(reject_check(&root, &request.target)?)
            })?;
            Ok(Value::Object(res))
        }
        "add" => {
            if request.target.is_empty()
                || request.target == "."
                || request.target == ".."
                || request.target.contains('/')
                || request.target.contains('\\')
            {
                return Err(StudioError::project(format!(
                    "Invalid learned pair slug: {}",
                    py_repr_str(&request.target)
                )));
            }
            let gold = root.join("gold");
            require_contained_path(&gold, &gold.join(&request.target), "slug")?;
            let Some(text) = request.text.clone() else {
                return Err(StudioError::project(
                    "Parameter 'text' must be a string.".to_string(),
                ));
            };
            let lock_target = gold.join(&request.target).join("meta.json");
            let res = with_path_lock(lock_dir, &lock_target, || {
                Ok(write_pair_checks(&root, &request.target, &[text])?)
            })?;
            Ok(Value::Array(res.into_iter().map(Value::Object).collect()))
        }
        other => Err(StudioError::project(format!(
            "Unknown check action {}.",
            py_repr_str(other)
        ))),
    }
}

/// Start a new edit session for a draft file via `ghostless_core::sessions::start_session`.
pub fn session_start(request: &SessionStartRequest) -> Result<Map<String, Value>, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let draft = expanduser(&request.draft);
    Ok(start_session(
        &root,
        &draft,
        request.section.as_deref(),
        &request.origin,
        &request.sources,
    )?)
}

/// Save a working snapshot (`after.md` and `notes.md`) for an open session.
pub fn session_snapshot(
    request: &SessionSnapshotRequest,
) -> Result<Map<String, Value>, StudioError> {
    let lock_dir = default_lock_dir();
    session_snapshot_with_lock_dir(request, &lock_dir)
}

/// Like [`session_snapshot`], using an explicit advisory `lock_dir`.
pub fn session_snapshot_with_lock_dir(
    request: &SessionSnapshotRequest,
    lock_dir: &Path,
) -> Result<Map<String, Value>, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let lock_target = root.join("sessions").join(&request.session);
    with_path_lock(lock_dir, &lock_target, || {
        Ok(snapshot_session(
            &root,
            &request.session,
            &request.after,
            &request.notes,
        )?)
    })
}

/// Finish an edit session, optionally promoting an `ai-first` learned final to gold
/// and rebuilding the voice guide (invalidating `cache`).
///
/// Mirrors `crates/cli/src/bridge.rs::Worker::finish` verbatim.
pub fn session_finish_with_cache(
    cache: &mut StatsCache,
    request: &SessionFinishRequest,
    lock_dir: &Path,
) -> Result<Map<String, Value>, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let final_path = request.final_path.as_deref().map(expanduser);
    let session_lock = root.join("sessions").join(&request.session);

    let mut result = with_path_lock(lock_dir, &session_lock, || {
        Ok(finish_session(
            &root,
            final_path.as_deref(),
            Some(&request.session),
            request.note.as_deref(),
            &request.checks,
        )?)
    })?;

    let learned = result
        .get("learnedPath")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut warnings: Vec<String> = Vec::new();

    if request.promote
        && result.get("origin").and_then(Value::as_str) == Some("ai-first")
        && let Some(ref lp) = learned
        && let Some(slug) = lp.strip_prefix("gold/")
    {
        let meta_lock = root.join("gold").join(slug).join("meta.json");
        match with_path_lock(lock_dir, &meta_lock, || {
            Ok(promote_final(&root, slug, true)?)
        }) {
            Ok(promo) => {
                result.insert("promotion".into(), Value::Object(promo));
            }
            Err(exc) => {
                warnings.push(format!("Promotion failed: {exc}"));
            }
        }
    }

    if request.rebuild {
        match build_voice_with_cache(cache, &root) {
            Ok(_) => {
                result.insert("rebuilt".into(), Value::Bool(true));
            }
            Err(exc) => {
                warnings.push(format!("Rebuild failed: {exc}"));
            }
        }
    }

    if !warnings.is_empty() {
        result.insert(
            "warnings".into(),
            serde_json::to_value(&warnings).map_err(|err| StudioError::io(err.to_string()))?,
        );
    }

    Ok(result)
}

/// Stateless convenience wrapper around [`session_finish_with_cache`].
pub fn session_finish(request: &SessionFinishRequest) -> Result<Map<String, Value>, StudioError> {
    let mut cache = StatsCache::new();
    let lock_dir = default_lock_dir();
    session_finish_with_cache(&mut cache, request, &lock_dir)
}

/// Promote or demote a learned AI-first edit pair between `edited` and `gold`.
pub fn promote(request: &PromoteRequest) -> Result<Map<String, Value>, StudioError> {
    let lock_dir = default_lock_dir();
    promote_with_lock_dir(request, &lock_dir)
}

/// Like [`promote`], using an explicit advisory `lock_dir`.
pub fn promote_with_lock_dir(
    request: &PromoteRequest,
    lock_dir: &Path,
) -> Result<Map<String, Value>, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let meta_lock = root.join("gold").join(&request.slug).join("meta.json");
    with_path_lock(lock_dir, &meta_lock, || {
        Ok(promote_final(&root, &request.slug, !request.demote)?)
    })
}

/// Append a durable editorial rule (`style`) or reader note (`audience`) to
/// `STYLE.md` or `AUDIENCE.md`.
pub fn save_note(request: &SaveNoteRequest) -> Result<BridgeNoteSaveResult, StudioError> {
    let lock_dir = default_lock_dir();
    save_note_with_lock_dir(request, &lock_dir)
}

/// Like [`save_note`], using an explicit advisory `lock_dir`.
pub fn save_note_with_lock_dir(
    request: &SaveNoteRequest,
    lock_dir: &Path,
) -> Result<BridgeNoteSaveResult, StudioError> {
    let root = resolve_project_root(&request.project)?;
    let note_file = match request.kind.as_str() {
        "style" => "STYLE.md",
        "audience" => "AUDIENCE.md",
        _ => "STYLE.md",
    };
    with_path_lock(lock_dir, &root.join(note_file), || {
        let saved = core_save_note(&root, &request.kind, &request.text)?;
        Ok(BridgeNoteSaveResult {
            path: saved.path.to_string_lossy().into_owned(),
            created: saved.created,
            appended: saved.appended,
        })
    })
}
