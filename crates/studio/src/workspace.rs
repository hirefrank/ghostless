//! Headless workspace tree scanner mirroring `editor/src/workspace_tree.rs`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::StudioError;
use crate::fs_policy::{
    FileKind, file_kind, is_protected_voice_path, is_protected_voice_relative, is_regular_file,
    is_writing_file, natural_cmp,
};

const SKIPPED_DIRECTORIES: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "__pycache__",
    ".venv",
    ".private",
];

/// A single directory or file entry in the scanned workspace tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTreeNode {
    pub name: String,
    pub rel_path: String,
    pub abs_path: String,
    pub dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<FileKind>,
    pub read_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<WorkspaceTreeNode>,
}

/// Complete scanned workspace tree returned to the frontend sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceTree {
    pub root: String,
    pub voice_project: Option<String>,
    pub nodes: Vec<WorkspaceTreeNode>,
    pub default_expanded: Vec<String>,
}

#[derive(Debug, Clone)]
struct ScannedFile {
    abs_path: PathBuf,
    rel_path: String,
    kind: FileKind,
    read_only: bool,
}

/// Scan a writing workspace directory using `editor/src/workspace_tree.rs` semantics:
///
/// - Skips `.git`, `node_modules`, `target`, `__pycache__`, `.venv`, `.private`,
///   and symlinks (`!file_type.is_dir() && !file_type.is_file()`).
/// - When `show_all_files` is `false`:
///   - Loads `.gitignore` from `root` and (when inside `root`) `voice_project`.
///   - Hides voice-project `sessions/`, `gold/`, and `voice-guide.md`.
///   - Keeps `drafts/` and `seeds/` folders visible even when gitignored or empty.
///   - Keeps only writing files (`.md`, `.markdown`, `.txt`).
/// - Sorts directories first, then by `natural_cmp` on entry name.
/// - Marks top-level `seeds` and `drafts` directories in `default_expanded`.
pub fn scan_workspace_tree(
    root: &Path,
    voice_project: Option<&Path>,
    show_all_files: bool,
) -> Result<WorkspaceTree, StudioError> {
    if !root.exists() {
        return Err(StudioError::not_found(format!(
            "Workspace directory not found: {}",
            root.display()
        )));
    }
    if !root.is_dir() {
        return Err(StudioError::invalid_input(format!(
            "Workspace path is not a directory: {}",
            root.display()
        )));
    }
    let root = root.canonicalize()?;
    let voice_canon = voice_project.and_then(|project| project.canonicalize().ok());
    let voice_in_root = voice_canon
        .as_ref()
        .filter(|project| project.starts_with(&root))
        .cloned();

    let mut ignores = Vec::new();
    if !show_all_files {
        ignores.push(IgnoreRules::load(&root));
        if let Some(voice) = &voice_in_root
            && *voice != root
        {
            ignores.push(IgnoreRules::load(voice));
        }
    }

    let mut scan = WorkspaceScan {
        root: &root,
        voice: voice_in_root.as_deref(),
        ignores,
        show_all_files,
        entries: Vec::new(),
        directories: Vec::new(),
    };
    scan.collect(&root, "");

    let nodes = build_tree(&root, scan.entries, scan.directories);
    let mut default_expanded = Vec::new();
    for folder in ["seeds", "drafts"] {
        if nodes.iter().any(|node| node.dir && node.rel_path == folder) {
            default_expanded.push(folder.to_string());
        }
    }

    Ok(WorkspaceTree {
        root: root.to_string_lossy().into_owned(),
        voice_project: voice_canon.map(|p| p.to_string_lossy().into_owned()),
        nodes,
        default_expanded,
    })
}

struct WorkspaceScan<'a> {
    root: &'a Path,
    voice: Option<&'a Path>,
    ignores: Vec<IgnoreRules>,
    show_all_files: bool,
    entries: Vec<ScannedFile>,
    directories: Vec<String>,
}

impl WorkspaceScan<'_> {
    fn collect(&mut self, directory: &Path, relative: &str) -> bool {
        let Ok(children) = fs::read_dir(directory) else {
            return false;
        };
        let mut visible = false;
        for item in children.flatten() {
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            let path = item.path();
            let dir = file_type.is_dir();
            if name == ".git" || (dir && SKIPPED_DIRECTORIES.contains(&name)) {
                continue;
            }
            if !dir && !file_type.is_file() {
                continue;
            }

            let voice_relative = self.voice.and_then(|voice| path.strip_prefix(voice).ok());
            let work_folder = dir && matches!(name, "drafts" | "seeds");
            if !self.show_all_files {
                if voice_relative.is_some_and(|rel| {
                    matches!(rel.to_str(), Some("sessions" | "gold" | "voice-guide.md"))
                }) {
                    continue;
                }
                // Ghostless ignores its scratch drafts in Git, but they belong in the editor.
                if !work_folder
                    && self
                        .ignores
                        .iter()
                        .filter_map(|rules| rules.matches(&path, dir))
                        .next_back()
                        == Some(true)
                {
                    continue;
                }
            }

            let rel_path = if relative.is_empty() {
                name.to_owned()
            } else {
                format!("{relative}/{name}")
            };
            if dir {
                if self.collect(&path, &rel_path) || work_folder || self.show_all_files {
                    self.directories.push(rel_path);
                    visible = true;
                }
            } else if self.show_all_files || is_writing_file(&path) {
                let kind = file_kind(&path, voice_relative);
                let read_only = voice_relative.is_some_and(is_protected_voice_relative)
                    || is_protected_voice_path(&path);
                debug_assert!(path.starts_with(self.root));
                self.entries.push(ScannedFile {
                    abs_path: path,
                    rel_path,
                    kind,
                    read_only,
                });
                visible = true;
            }
        }
        visible
    }
}

fn build_tree(
    root: &Path,
    files: Vec<ScannedFile>,
    directories: Vec<String>,
) -> Vec<WorkspaceTreeNode> {
    let mut children_map: HashMap<String, Vec<WorkspaceTreeNode>> = HashMap::new();
    let mut dir_set: HashMap<String, PathBuf> = HashMap::new();

    for dir_rel in directories {
        register_dir_chain(root, &dir_rel, &mut dir_set);
    }

    for file in files {
        let (parent, name) = split_parent(&file.rel_path);
        if !parent.is_empty() {
            register_dir_chain(root, parent, &mut dir_set);
        }
        children_map
            .entry(parent.to_owned())
            .or_default()
            .push(WorkspaceTreeNode {
                name: name.to_owned(),
                rel_path: file.rel_path,
                abs_path: file.abs_path.to_string_lossy().into_owned(),
                dir: false,
                kind: Some(file.kind),
                read_only: file.read_only,
                children: Vec::new(),
            });
    }

    // Sort directory paths deepest-first so each directory can take its already-assembled children.
    let mut dir_paths: Vec<String> = dir_set.keys().cloned().collect();
    dir_paths.sort_by(|a, b| {
        b.matches('/')
            .count()
            .cmp(&a.matches('/').count())
            .then_with(|| a.cmp(b))
    });

    for dir_rel in dir_paths {
        let mut kids = children_map.remove(&dir_rel).unwrap_or_default();
        sort_nodes(&mut kids);
        let (parent, name) = split_parent(&dir_rel);
        let abs_path = dir_set
            .get(&dir_rel)
            .cloned()
            .unwrap_or_else(|| root.join(&dir_rel));
        let read_only = is_protected_voice_path(&abs_path);
        children_map
            .entry(parent.to_owned())
            .or_default()
            .push(WorkspaceTreeNode {
                name: name.to_owned(),
                rel_path: dir_rel,
                abs_path: abs_path.to_string_lossy().into_owned(),
                dir: true,
                kind: None,
                read_only,
                children: kids,
            });
    }

    let mut top = children_map.remove("").unwrap_or_default();
    sort_nodes(&mut top);
    top
}

fn register_dir_chain(root: &Path, rel: &str, dir_set: &mut HashMap<String, PathBuf>) {
    let mut current = String::new();
    for part in rel.split('/') {
        if part.is_empty() {
            continue;
        }
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(part);
        dir_set
            .entry(current.clone())
            .or_insert_with(|| root.join(&current));
    }
}

fn split_parent(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

fn sort_nodes(nodes: &mut [WorkspaceTreeNode]) {
    nodes.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
}

struct IgnoreRules {
    base: PathBuf,
    rules: Vec<IgnoreRule>,
}

struct IgnoreRule {
    pattern: String,
    directory_only: bool,
    anchored: bool,
    ignored: bool,
}

impl IgnoreRules {
    fn load(base: &Path) -> Self {
        let path = base.join(".gitignore");
        let contents = if is_regular_file(&path) {
            fs::read_to_string(path).unwrap_or_default()
        } else {
            String::new()
        };
        let rules = contents
            .lines()
            .filter_map(|line| {
                let line = line.trim_end();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let (pattern, ignored) = line
                    .strip_prefix('!')
                    .map_or((line, true), |pattern| (pattern, false));
                let directory_only = pattern.ends_with('/');
                let anchored = pattern.starts_with('/');
                let pattern = pattern.trim_matches('/');
                (!pattern.is_empty()).then(|| IgnoreRule {
                    pattern: pattern.to_owned(),
                    directory_only,
                    anchored: anchored || pattern.contains('/'),
                    ignored,
                })
            })
            .collect();
        Self {
            base: base.to_owned(),
            rules,
        }
    }

    fn matches(&self, path: &Path, dir: bool) -> Option<bool> {
        let relative = path.strip_prefix(&self.base).ok()?;
        self.rules.iter().rev().find_map(|rule| {
            if rule.directory_only && !dir {
                return None;
            }
            let matched = if rule.anchored {
                let parts = relative.iter().map_while(OsStr::to_str).collect::<Vec<_>>();
                match_path(&rule.pattern.split('/').collect::<Vec<_>>(), &parts)
            } else {
                relative
                    .file_name()
                    .and_then(OsStr::to_str)
                    .is_some_and(|name| match_component(&rule.pattern, name))
            };
            matched.then_some(rule.ignored)
        })
    }
}

fn match_path(pattern: &[&str], path: &[&str]) -> bool {
    match (pattern.split_first(), path.split_first()) {
        (None, _) => path.is_empty(),
        (Some((&"**", rest)), _) => (0..=path.len()).any(|start| match_path(rest, &path[start..])),
        (Some((prefix, rest)), Some((name, tail))) => {
            match_component(prefix, name) && match_path(rest, tail)
        }
        _ => false,
    }
}

fn match_component(pattern: &str, name: &str) -> bool {
    let mut pattern = pattern.chars();
    let mut name = name.chars();
    let mut retry = None;
    loop {
        let remaining = name.clone();
        match (pattern.next(), name.next()) {
            (None, None) => return true,
            (Some('*'), _) => {
                name = remaining.clone();
                retry = Some((pattern.clone(), remaining));
            }
            (Some(p), Some(n)) if p == '?' || p == n => {}
            _ => {
                let Some((after_star, rest)) = &mut retry else {
                    return false;
                };
                if rest.next().is_none() {
                    return false;
                }
                pattern = after_star.clone();
                name = rest.clone();
            }
        }
    }
}
