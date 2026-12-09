//! Single source of truth for path containment, voice-project file protection,
//! file classification, and natural filename ordering.
//!
//! Mirrors `editor/src/fs_io.rs` and `editor/src/workspace_tree.rs` per
//! `editor/AGENTS.md` ("Single file-protection and path-containment policy").

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Semantic category for a workspace file (mirrors `editor/src/workspace_tree.rs::FileKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Writing,
    EditorialNote,
    Corpus,
    ReadOnlyImmutable,
    Other,
}

/// Returns `true` when `path` has a recognized Markdown or plain-text writing extension.
#[must_use]
pub fn is_writing_file(path: &Path) -> bool {
    path.extension().and_then(OsStr::to_str).is_some_and(|ext| {
        ["md", "markdown", "txt"]
            .iter()
            .any(|writing_ext| ext.eq_ignore_ascii_case(writing_ext))
    })
}

/// Returns `true` when `dir/manifest.json` is a valid JSON object with `"kind": "ghostless"`.
#[must_use]
pub fn manifest_is_ghostless(dir: &Path) -> bool {
    let manifest = dir.join("manifest.json");
    if !manifest.is_file() {
        return false;
    }
    let Ok(raw) = fs::read_to_string(&manifest) else {
        return false;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    map.get("kind").and_then(Value::as_str) == Some("ghostless")
}

/// Returns `true` when a voice-project-relative path refers to an immutable generated
/// artifact or session file (`voice-guide.md`, `voice-stats.json`, `edits-summary.*`,
/// or `sessions/<id>/{before.md,after.md,notes.md,receipt.json,session.json}`).
#[must_use]
pub fn is_immutable_voice_relative(relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some(parent) = relative.parent() else {
        return false;
    };
    if parent.as_os_str().is_empty() {
        matches!(name, "voice-guide.md" | "voice-stats.json") || name.starts_with("edits-summary.")
    } else {
        matches!(
            name,
            "before.md" | "after.md" | "notes.md" | "receipt.json" | "session.json"
        ) && parent.parent() == Some(Path::new("sessions"))
    }
}

/// Returns `true` when a voice-project-relative path lives under `corpus/` or `transcripts/`.
#[must_use]
pub fn is_corpus_tree(relative: &Path) -> bool {
    relative.starts_with("corpus") || relative.starts_with("transcripts")
}

/// Returns `true` when a voice-project-relative path is protected read-only voice data.
///
/// Mirrors `editor/src/workspace_tree.rs::is_protected_voice_relative`.
#[must_use]
pub fn is_protected_voice_relative(relative: &Path) -> bool {
    relative == Path::new("manifest.json")
        || is_immutable_voice_relative(relative)
        || is_corpus_tree(relative)
        || ["gold", "holdouts", "sessions"]
            .iter()
            .any(|name| relative.starts_with(name))
}

fn in_protected_voice_project(path: &Path) -> bool {
    path.ancestors().skip(1).any(|base| {
        path.strip_prefix(base).is_ok_and(|relative| {
            is_protected_voice_relative(relative)
                && base.join("manifest.json").is_file()
                && manifest_is_ghostless(base)
        })
    })
}

/// Returns `true` when `path` (or its canonicalized target, including symlinks and
/// not-yet-created files whose parent exists) points inside a protected subtree of
/// any Ghostless voice project.
///
/// Mirrors `editor/src/workspace_tree.rs::is_protected_voice_path`.
#[must_use]
pub fn is_protected_voice_path(path: &Path) -> bool {
    if in_protected_voice_project(path) {
        return true;
    }
    let resolved = path.canonicalize().ok().or_else(|| {
        let name = path.file_name()?;
        Some(path.parent()?.canonicalize().ok()?.join(name))
    });
    resolved.as_deref().is_some_and(in_protected_voice_project)
}

/// Classify a workspace file relative to an optional voice project root.
#[must_use]
pub fn file_kind(path: &Path, voice_relative: Option<&Path>) -> FileKind {
    if let Some(relative) = voice_relative {
        if is_immutable_voice_relative(relative) {
            return FileKind::ReadOnlyImmutable;
        }
        if matches!(relative.to_str(), Some("STYLE.md" | "AUDIENCE.md")) {
            return FileKind::EditorialNote;
        }
        if relative.parent().is_some_and(is_corpus_tree) {
            return FileKind::Corpus;
        }
    }
    if is_writing_file(path) {
        FileKind::Writing
    } else {
        FileKind::Other
    }
}

/// Returns `true` when `candidate` resolves inside `root` after canonicalizing `root`
/// and the nearest existing ancestor of `candidate`, then normalizing `..` segments.
///
/// Mirrors `editor/src/fs_io.rs::is_contained_in`.
#[must_use]
pub fn is_contained_in(root: &Path, candidate: &Path) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let mut probe = candidate.to_path_buf();
    let mut tail = Vec::new();
    while !probe.exists() {
        let Some(name) = probe.file_name() else {
            return false;
        };
        tail.push(name.to_owned());
        if !probe.pop() {
            return false;
        }
    }
    let Ok(mut resolved) = probe.canonicalize() else {
        return false;
    };
    for part in tail.iter().rev() {
        resolved.push(part);
    }
    // Normalize lexical traversal after resolving the nearest existing parent.
    let mut normalized = PathBuf::new();
    for part in resolved.components() {
        match part {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            _ => normalized.push(part.as_os_str()),
        }
    }
    normalized.starts_with(root)
}

/// Returns `true` when `path` exists as a regular file without following symlinks.
#[must_use]
pub fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

/// Natural filename comparison: compares ASCII digit runs numerically and non-digit
/// text case-insensitively with exact tie-breaking, matching `rune_kit::natural_cmp`.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut a_rest = a;
    let mut b_rest = b;

    while !a_rest.is_empty() && !b_rest.is_empty() {
        let a_digit = a_rest.as_bytes()[0].is_ascii_digit();
        let b_digit = b_rest.as_bytes()[0].is_ascii_digit();

        if a_digit && b_digit {
            let a_end = a_rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(a_rest.len());
            let b_end = b_rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(b_rest.len());
            let a_num = &a_rest[..a_end];
            let b_num = &b_rest[..b_end];

            let a_trimmed = a_num.trim_start_matches('0');
            let b_trimmed = b_num.trim_start_matches('0');

            let ord = a_trimmed
                .len()
                .cmp(&b_trimmed.len())
                .then_with(|| a_trimmed.cmp(b_trimmed))
                .then_with(|| a_num.len().cmp(&b_num.len()));
            if ord != Ordering::Equal {
                return ord;
            }
            a_rest = &a_rest[a_end..];
            b_rest = &b_rest[b_end..];
        } else {
            let a_ch = a_rest.chars().next().unwrap();
            let b_ch = b_rest.chars().next().unwrap();
            let ord = a_ch.to_ascii_lowercase().cmp(&b_ch.to_ascii_lowercase());
            if ord != Ordering::Equal {
                return ord;
            }
            a_rest = &a_rest[a_ch.len_utf8()..];
            b_rest = &b_rest[b_ch.len_utf8()..];
        }
    }

    a_rest.len().cmp(&b_rest.len()).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_cmp_orders_numeric_runs_and_case() {
        let mut names = vec![
            "piece-10.md",
            "piece-2.md",
            "piece-1.md",
            "Alpha.md",
            "beta.md",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "Alpha.md",
                "beta.md",
                "piece-1.md",
                "piece-2.md",
                "piece-10.md"
            ]
        );
    }

    #[test]
    fn protected_voice_relative_matches_editor_rules() {
        for protected in [
            "manifest.json",
            "voice-guide.md",
            "voice-stats.json",
            "edits-summary.md",
            "edits-summary.json",
            "corpus/gold/a.md",
            "transcripts/a.txt",
            "gold/pair/after.md",
            "holdouts/b.markdown",
            "sessions/2026-11-23/before.md",
            "sessions/2026-11-23/after.md",
            "sessions/2026-11-23/notes.md",
            "sessions/2026-11-23/receipt.json",
            "sessions/2026-11-23/session.json",
        ] {
            assert!(
                is_protected_voice_relative(Path::new(protected)),
                "expected protected: {protected}"
            );
        }

        for writable in ["STYLE.md", "AUDIENCE.md", "drafts/a.md", "notes/idea.md"] {
            assert!(
                !is_protected_voice_relative(Path::new(writable)),
                "expected writable: {writable}"
            );
        }
    }
}
