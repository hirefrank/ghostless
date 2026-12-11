//! Headless in-process IPC command handlers calling `ghostless-core` directly
//! (Plan Section 6: "in-process IPC").

use std::fs;
use std::path::{Path, PathBuf};

use ghostless_core::io::{atomic_write_text, sha256_text};
use ghostless_core::paths::{expanduser, find_project_with_source, resolve_path, version};
use ghostless_core::sessions::list_sessions;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::StudioError;
use crate::fs_policy::{FileKind, file_kind, is_contained_in, is_protected_voice_path};
use crate::recovery::{default_lock_dir, with_path_lock};
use crate::workspace::{WorkspaceTree, scan_workspace_tree};

/// Response for `ping`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResponse {
    pub version: String,
}

/// Response for `resolve_project`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveProjectResponse {
    pub project: Option<String>,
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Response for `open_file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenFileResponse {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rel_path: Option<String>,
    pub name: String,
    pub content: String,
    pub sha256: String,
    pub read_only: bool,
    pub kind: FileKind,
}

/// Request payload for `save_file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveFileRequest {
    pub path: PathBuf,
    pub content: String,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default)]
    pub workspace_root: Option<PathBuf>,
    #[serde(default)]
    pub force: bool,
}

/// Response for `save_file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveFileResponse {
    pub path: String,
    pub sha256: String,
    pub bytes_written: usize,
}

/// Enriched session list entry returned by `sessions_list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListItem {
    pub id: String,
    pub status: String,
    pub path: String,
    pub after_path: String,
    pub before_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_draft_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub learned_path: Option<String>,
}

/// Return the running Ghostless core version.
#[must_use]
pub fn ping() -> PingResponse {
    PingResponse { version: version() }
}

/// Resolve the active Ghostless voice project for an optional workspace path.
///
/// Mirrors `crates/cli/src/bridge.rs::resolve_project`: walks `path` and its
/// ancestors checking both `<dir>` and `<dir>/voice` when `path` is supplied,
/// or falls back to `ghostless_core::paths::find_project_with_source(None)`.
pub fn resolve_project(path: Option<&str>) -> Result<ResolveProjectResponse, StudioError> {
    let candidates: Vec<Option<PathBuf>> = if let Some(p) = path.filter(|s| !s.trim().is_empty()) {
        let workspace = resolve_path(&expanduser(Path::new(p)));
        let mut list = Vec::new();
        for ancestor in workspace.ancestors() {
            list.push(Some(ancestor.to_path_buf()));
            list.push(Some(ancestor.join("voice")));
        }
        list
    } else {
        vec![None]
    };

    for candidate in candidates {
        if let Ok((root, source)) = find_project_with_source(candidate.as_deref()) {
            let name = read_manifest_name(&root);
            return Ok(ResolveProjectResponse {
                project: Some(root.to_string_lossy().into_owned()),
                source: Some(source.to_string()),
                name,
            });
        }
    }

    Ok(ResolveProjectResponse {
        project: None,
        source: None,
        name: None,
    })
}

fn read_manifest_name(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("manifest.json")).ok()?;
    let Value::Object(map) = serde_json::from_str::<Value>(&raw).ok()? else {
        return None;
    };
    map.get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Scan a workspace directory for files and folders using `editor/src/workspace_tree.rs` semantics.
pub fn scan_workspace(
    root: &Path,
    voice_project: Option<&Path>,
    show_all_files: bool,
) -> Result<WorkspaceTree, StudioError> {
    let expanded_root = expanduser(root);
    let expanded_voice = voice_project.map(expanduser);
    scan_workspace_tree(&expanded_root, expanded_voice.as_deref(), show_all_files)
}

/// Open a UTF-8 file, compute its SHA-256 digest, and classify its kind and read-only status.
///
/// Enforces workspace containment when `workspace_root` is provided.
pub fn open_file(
    path: &Path,
    workspace_root: Option<&Path>,
    voice_project: Option<&Path>,
) -> Result<OpenFileResponse, StudioError> {
    let expanded = expanduser(path);
    let root_canon = if let Some(root) = workspace_root {
        let expanded_root = expanduser(root);
        if !is_contained_in(&expanded_root, &expanded) {
            return Err(StudioError::outside_workspace(format!(
                "Path is outside the workspace: {}",
                expanded.display()
            )));
        }
        expanded_root.canonicalize().ok()
    } else {
        None
    };

    if !expanded.exists() {
        return Err(StudioError::not_found(format!(
            "File not found: {}",
            expanded.display()
        )));
    }
    if !expanded.is_file() {
        return Err(StudioError::invalid_input(format!(
            "Path is not a file: {}",
            expanded.display()
        )));
    }

    let canonical = expanded.canonicalize()?;
    if let Some(root) = root_canon.as_deref()
        && !canonical.starts_with(root)
    {
        return Err(StudioError::outside_workspace(format!(
            "Path is outside the workspace: {}",
            canonical.display()
        )));
    }

    let content = fs::read_to_string(&canonical)
        .map_err(|err| StudioError::io(format!("Cannot read {}: {err}", canonical.display())))?;
    let sha256 = sha256_text(&content);

    let voice_canon = voice_project
        .map(expanduser)
        .and_then(|v| v.canonicalize().ok());
    let voice_rel = voice_canon
        .as_deref()
        .and_then(|v| canonical.strip_prefix(v).ok());

    let kind = file_kind(&canonical, voice_rel);
    let read_only = is_protected_voice_path(&canonical);

    let rel_path = root_canon
        .as_deref()
        .and_then(|root| canonical.strip_prefix(root).ok())
        .map(to_posix_rel);

    let name = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    Ok(OpenFileResponse {
        path: canonical.to_string_lossy().into_owned(),
        rel_path,
        name,
        content,
        sha256,
        read_only,
        kind,
    })
}

/// Atomically save UTF-8 text to a file with path-protection, containment,
/// advisory locking (`std::fs::File::lock`), and SHA-256 external-conflict checking.
///
/// Mirrors `editor/src/worker.rs::execute_write_op` and `write_workspace_file`:
/// - Always rejects protected Ghostless voice paths (even when `force` is `true`).
/// - Enforces workspace containment when `workspace_root` is supplied.
/// - Holds an exclusive OS advisory lock (`File::lock`) across the SHA-256
///   conflict check and `atomic_write_text` rename so concurrent Studio
///   saves cannot interleave between check and write (the CLI does not take it).
/// - When `expected_sha256` is non-empty and `!force`, hashes the current on-disk
///   contents (or `""` if missing) and returns `StudioError::Conflict` on mismatch.
pub fn save_file(request: &SaveFileRequest) -> Result<SaveFileResponse, StudioError> {
    let lock_dir = default_lock_dir();
    save_file_with_lock_dir(request, &lock_dir)
}

/// Like [`save_file`], using an explicit advisory `lock_dir` (for deterministic tests
/// and `AutosaveManager` instances with custom data directories).
pub fn save_file_with_lock_dir(
    request: &SaveFileRequest,
    lock_dir: &Path,
) -> Result<SaveFileResponse, StudioError> {
    let expanded = expanduser(&request.path);

    if let Some(root) = request.workspace_root.as_deref() {
        let expanded_root = expanduser(root);
        if !is_contained_in(&expanded_root, &expanded) {
            return Err(StudioError::outside_workspace(format!(
                "Path is outside the workspace: {}",
                expanded.display()
            )));
        }
    }

    if is_protected_voice_path(&expanded) {
        return Err(StudioError::protected_path(format!(
            "Protected voice data is read-only: {}",
            expanded.display()
        )));
    }

    with_path_lock(lock_dir, &expanded, || {
        if !request.force
            && let Some(expected) = request
                .expected_sha256
                .as_deref()
                .filter(|hash| !hash.is_empty())
        {
            let current = if expanded.is_file() {
                let disk_text = fs::read_to_string(&expanded).map_err(|err| {
                    StudioError::io(format!("Cannot read {}: {err}", expanded.display()))
                })?;
                sha256_text(&disk_text)
            } else {
                String::new()
            };
            if current != expected {
                return Err(StudioError::conflict(
                    format!(
                        "File changed on disk since it was last loaded: {}",
                        expanded.display()
                    ),
                    expected,
                    current,
                ));
            }
        }

        atomic_write_text(&expanded, &request.content)?;
        let canonical = expanded.canonicalize().unwrap_or_else(|_| expanded.clone());
        let sha256 = sha256_text(&request.content);

        Ok(SaveFileResponse {
            path: canonical.to_string_lossy().into_owned(),
            sha256,
            bytes_written: request.content.len(),
        })
    })
}

/// List edit sessions for a Ghostless voice project by calling `ghostless_core::sessions::list_sessions`.
///
/// Enriches each session with `section`, `origin`, `editRate`, `learnedPath`, and absolute
/// `afterPath`/`beforePath`, sorted with active `"editing"` sessions first, then newest
/// `createdAt` descending, then `id` descending (matching `editor/src/workspace_tree.rs`).
pub fn sessions_list(project: &Path) -> Result<Vec<SessionListItem>, StudioError> {
    let expanded = expanduser(project);
    let (root, _source) = find_project_with_source(Some(&expanded))?;
    let rows = list_sessions(&root)?;

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let status = row
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("editing")
            .to_string();
        let rel_path = row
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let created_at = row
            .get("createdAt")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let source_draft_name = row
            .get("sourceDraftName")
            .and_then(Value::as_str)
            .map(str::to_owned);

        let folder = root.join(&rel_path);
        let metadata = read_json_object(&folder.join("session.json"));
        let section = metadata
            .as_ref()
            .and_then(|m| m.get("section"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let origin = metadata
            .as_ref()
            .and_then(|m| m.get("origin"))
            .and_then(Value::as_str)
            .map(str::to_owned);

        let receipt = read_json_object(&folder.join("receipt.json"));
        let edit_rate = receipt
            .as_ref()
            .and_then(|r| r.get("changes"))
            .and_then(Value::as_object)
            .and_then(|c| c.get("editRate"))
            .and_then(Value::as_f64);
        let learned_path = receipt
            .as_ref()
            .and_then(|r| r.get("learnedPath"))
            .and_then(Value::as_str)
            .map(str::to_owned);

        items.push(SessionListItem {
            id,
            status,
            path: rel_path,
            after_path: folder.join("after.md").to_string_lossy().into_owned(),
            before_path: folder.join("before.md").to_string_lossy().into_owned(),
            created_at,
            source_draft_name,
            section,
            origin,
            edit_rate,
            learned_path,
        });
    }

    items.sort_by(|a, b| {
        (a.status == "finished")
            .cmp(&(b.status == "finished"))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| b.id.cmp(&a.id))
    });

    Ok(items)
}

fn read_json_object(path: &Path) -> Option<Map<String, Value>> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&raw).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn to_posix_rel(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
