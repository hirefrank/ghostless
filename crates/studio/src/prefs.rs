//! Persistent editor preferences and workspace state (`~/.ghostless/editor-state.json`).
//!
//! Field names, enum encodings, defaults, and clamping match `editor/src/prefs.rs`
//! and `editor/src/theme.rs` verbatim so the Rune editor and the Tauri Studio can
//! read and update the same `editor-state.json` file without losing each other's
//! keys (`recent_workspaces`, `last_workspace`, `last_open_files`, `session_links`,
//! `ui`, or future extra keys).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ghostless_core::io::atomic_write_text;
use ghostless_core::paths::{data_home, expanduser};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::StudioError;
use crate::recovery::{default_lock_dir, with_path_lock};

/// Filename under `GHOSTLESS_HOME` / `~/.ghostless/`.
pub const EDITOR_STATE_FILENAME: &str = "editor-state.json";

/// Default editor prose font size in px (matches `editor/src/prefs.rs`).
pub const DEFAULT_FONT_SIZE: f32 = 16.5;
/// Minimum allowed editor prose font size in px.
pub const MIN_FONT_SIZE: f32 = 13.0;
/// Maximum allowed editor prose font size in px.
pub const MAX_FONT_SIZE: f32 = 24.0;
/// Default sidebar width in px.
pub const DEFAULT_SIDEBAR_WIDTH: f32 = 250.0;
/// Default inspector width in px.
pub const DEFAULT_INSPECTOR_WIDTH: f32 = 310.0;
/// Maximum retained recent workspaces.
pub const MAX_RECENT_WORKSPACES: usize = 10;

/// Theme mode compatible with `editor/src/prefs.rs::ThemeMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    Paper,
}

/// Prose font family compatible with `editor/src/prefs.rs::FontChoice`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontChoice {
    #[default]
    Sans,
    Serif,
    Mono,
}

/// Column measure preset compatible with `editor/src/prefs.rs::MeasurePreset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeasurePreset {
    Narrow,
    #[default]
    Medium,
    Wide,
    Full,
}

impl MeasurePreset {
    /// Maximum prose width in px matching `editor/src/theme.rs::measure_max_width`.
    #[must_use]
    pub const fn max_width_px(self) -> Option<f32> {
        match self {
            Self::Narrow => Some(620.0),
            Self::Medium => Some(720.0),
            Self::Wide => Some(860.0),
            Self::Full => None,
        }
    }
}

/// Persisted UI preferences using the exact `snake_case` keys of `editor/src/prefs.rs::UiPrefs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub inspector_open: bool,
    pub inspector_width: f32,
    pub autosave_workspace_files: bool,
    pub theme: ThemeMode,
    pub font_family: FontChoice,
    pub font_size: f32,
    pub measure: MeasurePreset,
    pub show_all_files: bool,
    pub voice_lens: bool,
    pub spellcheck: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            sidebar_open: true,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            inspector_open: false,
            inspector_width: DEFAULT_INSPECTOR_WIDTH,
            autosave_workspace_files: true,
            theme: ThemeMode::default(),
            font_family: FontChoice::default(),
            font_size: DEFAULT_FONT_SIZE,
            measure: MeasurePreset::default(),
            show_all_files: false,
            voice_lens: false,
            spellcheck: false,
        }
    }
}

impl UiPrefs {
    /// Clamp numeric preferences to valid finite bounds (matching `editor/src/prefs.rs`).
    pub fn sanitize(&mut self) {
        if !self.font_size.is_finite() {
            self.font_size = DEFAULT_FONT_SIZE;
        }
        self.font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);

        if !self.sidebar_width.is_finite() || self.sidebar_width <= 0.0 {
            self.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
        }
        if !self.inspector_width.is_finite() || self.inspector_width <= 0.0 {
            self.inspector_width = DEFAULT_INSPECTOR_WIDTH;
        }
    }
}

/// Partial update patch for [`UiPrefs`] so updates preserve all untouched fields.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspector_open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspector_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autosave_workspace_files: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<FontChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure: Option<MeasurePreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_all_files: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_lens: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spellcheck: Option<bool>,
}

/// Persisted link between an edit session and a workspace draft (`editor/src/prefs.rs::SessionLink`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionLink {
    pub workspace_file: PathBuf,
    pub last_synced_sha256: String,
}

/// Full contents of `~/.ghostless/editor-state.json`, compatible with `editor/src/prefs.rs::EditorStateStore`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorStateStore {
    pub recent_workspaces: Vec<PathBuf>,
    pub last_workspace: Option<PathBuf>,
    pub last_open_files: BTreeMap<String, Vec<String>>,
    pub session_links: BTreeMap<String, SessionLink>,
    pub ui: UiPrefs,
    /// Forward-compatible bucket preserving any unknown top-level keys on round-trip.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl EditorStateStore {
    /// Record an opened workspace directory in `recent_workspaces` (deduped, max 10)
    /// and update `last_workspace` (matching `editor/src/prefs.rs`).
    pub fn record_workspace(&mut self, dir: &Path) {
        let expanded = expanduser(dir);
        let dir = expanded.canonicalize().unwrap_or(expanded);
        self.recent_workspaces.retain(|p| p != &dir);
        self.recent_workspaces.insert(0, dir.clone());
        self.recent_workspaces.truncate(MAX_RECENT_WORKSPACES);
        self.last_workspace = Some(dir);
    }

    /// Compute the session-link map key matching `editor/src/prefs.rs::session_link_key`.
    #[must_use]
    pub fn session_link_key(project: &Path, session_id: &str) -> String {
        let expanded = expanduser(project);
        let resolved = expanded.canonicalize().unwrap_or(expanded);
        format!("{}::{session_id}", resolved.display())
    }

    /// Apply a partial [`UiPrefsPatch`] and sanitize numeric bounds.
    pub fn apply_ui_patch(&mut self, patch: &UiPrefsPatch) {
        if let Some(v) = patch.sidebar_open {
            self.ui.sidebar_open = v;
        }
        if let Some(v) = patch.sidebar_width {
            self.ui.sidebar_width = v;
        }
        if let Some(v) = patch.inspector_open {
            self.ui.inspector_open = v;
        }
        if let Some(v) = patch.inspector_width {
            self.ui.inspector_width = v;
        }
        if let Some(v) = patch.autosave_workspace_files {
            self.ui.autosave_workspace_files = v;
        }
        if let Some(v) = patch.theme {
            self.ui.theme = v;
        }
        if let Some(v) = patch.font_family {
            self.ui.font_family = v;
        }
        if let Some(v) = patch.font_size {
            self.ui.font_size = v;
        }
        if let Some(v) = patch.measure {
            self.ui.measure = v;
        }
        if let Some(v) = patch.show_all_files {
            self.ui.show_all_files = v;
        }
        if let Some(v) = patch.voice_lens {
            self.ui.voice_lens = v;
        }
        if let Some(v) = patch.spellcheck {
            self.ui.spellcheck = v;
        }
        self.ui.sanitize();
    }
}

/// Default path for `~/.ghostless/editor-state.json` (respecting `GHOSTLESS_HOME`).
#[must_use]
pub fn default_state_path() -> PathBuf {
    data_home().join(EDITOR_STATE_FILENAME)
}

/// Load `editor-state.json` from the default `GHOSTLESS_HOME` location.
#[must_use]
pub fn load_editor_state() -> EditorStateStore {
    load_editor_state_from(&default_state_path())
}

/// Load `editor-state.json` from an explicit path, falling back to defaults when missing or invalid.
#[must_use]
pub fn load_editor_state_from(path: &Path) -> EditorStateStore {
    let Ok(text) = fs::read_to_string(path) else {
        return EditorStateStore::default();
    };
    match serde_json::from_str::<EditorStateStore>(&text) {
        Ok(mut state) => {
            state.ui.sanitize();
            state
        }
        Err(_) => EditorStateStore::default(),
    }
}

/// Atomically persist `store` to the default `editor-state.json` under an advisory lock.
pub fn save_editor_state(store: &EditorStateStore) -> Result<(), StudioError> {
    save_editor_state_to(&default_state_path(), &default_lock_dir(), store)
}

/// Atomically persist `store` to `path` under an advisory `File::lock`.
pub fn save_editor_state_to(
    path: &Path,
    lock_dir: &Path,
    store: &EditorStateStore,
) -> Result<(), StudioError> {
    let mut normalized = store.clone();
    normalized.ui.sanitize();
    let text = serde_json::to_string_pretty(&normalized)
        .map_err(|err| StudioError::io(format!("Cannot serialize editor state: {err}")))?;
    with_path_lock(lock_dir, path, || {
        atomic_write_text(path, &(text + "\n"))?;
        Ok(())
    })
}

/// Atomically read-modify-write `editor-state.json` with a [`UiPrefsPatch`] under an advisory lock,
/// preserving Rune's `recent_workspaces`, `last_workspace`, `last_open_files`, `session_links`,
/// and any unknown extra keys.
pub fn update_ui_prefs_at(
    path: &Path,
    lock_dir: &Path,
    patch: &UiPrefsPatch,
) -> Result<EditorStateStore, StudioError> {
    with_path_lock(lock_dir, path, || {
        let mut store = load_editor_state_from(path);
        store.apply_ui_patch(patch);
        let text = serde_json::to_string_pretty(&store)
            .map_err(|err| StudioError::io(format!("Cannot serialize editor state: {err}")))?;
        atomic_write_text(path, &(text + "\n"))?;
        Ok(store)
    })
}

/// Atomically record an opened workspace directory in `editor-state.json` under an advisory lock.
pub fn record_workspace_at(
    path: &Path,
    lock_dir: &Path,
    dir: &Path,
) -> Result<EditorStateStore, StudioError> {
    with_path_lock(lock_dir, path, || {
        let mut store = load_editor_state_from(path);
        store.record_workspace(dir);
        store.ui.sanitize();
        let text = serde_json::to_string_pretty(&store)
            .map_err(|err| StudioError::io(format!("Cannot serialize editor state: {err}")))?;
        atomic_write_text(path, &(text + "\n"))?;
        Ok(store)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn round_trip_and_rune_file_compatibility() {
        let tmp = TempDir::new().unwrap();
        let state_file = tmp.path().join("editor-state.json");
        let lock_dir = tmp.path().join("locks");

        // Exact JSON structure written by Rune's `editor/src/prefs.rs::save_store`.
        let rune_json = r#"{
  "recent_workspaces": [
    "/tmp/writing",
    "/tmp/essays"
  ],
  "last_workspace": "/tmp/writing",
  "last_open_files": {
    "/tmp/writing": ["drafts/one.md", "drafts/two.md"]
  },
  "session_links": {
    "/tmp/writing/voice::2026-12-09-essay": {
      "workspace_file": "/tmp/writing/drafts/one.md",
      "last_synced_sha256": "deadbeef"
    }
  },
  "ui": {
    "sidebar_open": false,
    "sidebar_width": 280.0,
    "inspector_open": true,
    "inspector_width": 340.0,
    "autosave_workspace_files": false,
    "theme": "paper",
    "font_family": "serif",
    "font_size": 19.5,
    "measure": "wide",
    "show_all_files": true,
    "voice_lens": true,
    "spellcheck": true
  },
  "future_plugin_key": { "enabled": true }
}
"#;
        fs::write(&state_file, rune_json).unwrap();

        let loaded = load_editor_state_from(&state_file);
        assert_eq!(loaded.last_workspace, Some(PathBuf::from("/tmp/writing")));
        assert_eq!(loaded.recent_workspaces.len(), 2);
        assert_eq!(
            loaded.last_open_files.get("/tmp/writing"),
            Some(&vec!["drafts/one.md".into(), "drafts/two.md".into()])
        );
        assert_eq!(
            loaded
                .session_links
                .get("/tmp/writing/voice::2026-12-09-essay")
                .map(|l| l.last_synced_sha256.as_str()),
            Some("deadbeef")
        );
        assert!(!loaded.ui.sidebar_open);
        assert_eq!(loaded.ui.sidebar_width, 280.0);
        assert!(loaded.ui.inspector_open);
        assert_eq!(loaded.ui.inspector_width, 340.0);
        assert!(!loaded.ui.autosave_workspace_files);
        assert_eq!(loaded.ui.theme, ThemeMode::Paper);
        assert_eq!(loaded.ui.font_family, FontChoice::Serif);
        assert_eq!(loaded.ui.font_size, 19.5);
        assert_eq!(loaded.ui.measure, MeasurePreset::Wide);
        assert!(loaded.ui.show_all_files);
        assert!(loaded.ui.voice_lens);
        assert!(loaded.ui.spellcheck);

        // Partial UI patch updates only specified fields while preserving all Rune keys.
        let updated = update_ui_prefs_at(
            &state_file,
            &lock_dir,
            &UiPrefsPatch {
                theme: Some(ThemeMode::Dark),
                font_family: Some(FontChoice::Mono),
                font_size: Some(99.0), // clamped to 24.0
                measure: Some(MeasurePreset::Narrow),
                ..UiPrefsPatch::default()
            },
        )
        .unwrap();

        assert_eq!(updated.ui.theme, ThemeMode::Dark);
        assert_eq!(updated.ui.font_family, FontChoice::Mono);
        assert_eq!(updated.ui.font_size, MAX_FONT_SIZE);
        assert_eq!(updated.ui.measure, MeasurePreset::Narrow);
        // Untouched UI fields and Rune fields remain intact.
        assert!(!updated.ui.sidebar_open);
        assert!(updated.ui.inspector_open);
        assert_eq!(
            updated
                .session_links
                .get("/tmp/writing/voice::2026-12-09-essay")
                .map(|l| l.workspace_file.as_path()),
            Some(Path::new("/tmp/writing/drafts/one.md"))
        );

        // Verify raw JSON on disk uses exact Rune snake_case keys and keeps extra keys.
        let raw_text = fs::read_to_string(&state_file).unwrap();
        assert!(raw_text.ends_with('\n'));
        let raw_value: Value = serde_json::from_str(&raw_text).unwrap();
        assert_eq!(raw_value["ui"]["theme"], "dark");
        assert_eq!(raw_value["ui"]["font_family"], "mono");
        assert_eq!(raw_value["ui"]["font_size"], 24.0);
        assert_eq!(raw_value["ui"]["measure"], "narrow");
        assert_eq!(raw_value["ui"]["autosave_workspace_files"], false);
        assert_eq!(raw_value["future_plugin_key"]["enabled"], true);
    }

    #[test]
    fn corrupt_or_missing_file_returns_defaults_and_clamps_bounds() {
        let tmp = TempDir::new().unwrap();
        let state_file = tmp.path().join("editor-state.json");
        let lock_dir = tmp.path().join("locks");

        assert_eq!(
            load_editor_state_from(&state_file),
            EditorStateStore::default()
        );

        fs::write(&state_file, "{ not valid json").unwrap();
        assert_eq!(
            load_editor_state_from(&state_file),
            EditorStateStore::default()
        );

        // Font size below minimum clamps to 13.0.
        fs::write(&state_file, r#"{"ui": {"font_size": 4.0}}"#).unwrap();
        assert_eq!(
            load_editor_state_from(&state_file).ui.font_size,
            MIN_FONT_SIZE
        );

        // Measure widths match `editor/src/theme.rs`.
        assert_eq!(MeasurePreset::Narrow.max_width_px(), Some(620.0));
        assert_eq!(MeasurePreset::Medium.max_width_px(), Some(720.0));
        assert_eq!(MeasurePreset::Wide.max_width_px(), Some(860.0));
        assert_eq!(MeasurePreset::Full.max_width_px(), None);

        // Recent workspaces deduplicates and caps at 10.
        for n in 0..12 {
            let dir = tmp.path().join(format!("ws-{n}"));
            fs::create_dir_all(&dir).unwrap();
            let _ = record_workspace_at(&state_file, &lock_dir, &dir).unwrap();
        }
        let target = tmp.path().join("ws-5");
        let after = record_workspace_at(&state_file, &lock_dir, &target).unwrap();
        assert_eq!(after.recent_workspaces.len(), MAX_RECENT_WORKSPACES);
        assert_eq!(after.recent_workspaces[0], target.canonicalize().unwrap());
        assert_eq!(after.last_workspace, Some(target.canonicalize().unwrap()));
    }
}
