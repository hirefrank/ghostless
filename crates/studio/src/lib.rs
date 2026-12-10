//! Headless studio backend crate for Ghostless Writing Studio.
//!
//! Boundary invariant: this crate must NEVER depend on `tauri` or `clap`.
//! All testable IPC handlers, workspace scanning, path-protection policies,
//! conflict-checked file I/O, Rust-owned autosave, recovery files, and
//! `notify` watching live here so they compile and run tests headlessly on
//! hosts without WebKitGTK/GTK headers while `src-tauri/` stays a thin Tauri
//! command shell.

pub mod autosave;
pub mod commands;
pub mod error;
pub mod external;
pub mod fs_policy;
pub mod hunks;
pub mod judge;
pub mod prefs;
pub mod recovery;
pub mod runtime;
pub mod search;
pub mod voice;
pub mod watcher;
pub mod workspace;

pub use autosave::{
    AutosaveManager, ConflictResolution, ConflictResolveResult, DocumentChangeAck,
    DocumentRegistration, ExternalConflictInfo, FILE_AUTOSAVE_DELAY, FILE_AUTOSAVE_DELAY_MS,
    FlushReason, FlushReport, SESSION_AUTOSAVE_DELAY, SESSION_AUTOSAVE_DELAY_MS, StudioEvent,
    TrackedDocument,
};
pub use commands::{
    OpenFileResponse, PingResponse, ResolveProjectResponse, SaveFileRequest, SaveFileResponse,
    SessionListItem, open_file, ping, resolve_project, save_file, save_file_with_lock_dir,
    scan_workspace, sessions_list,
};
pub use error::StudioError;
pub use external::{is_external_url, open_external_url};
pub use fs_policy::{
    FileKind, file_kind, is_contained_in, is_protected_voice_path, is_protected_voice_relative,
    natural_cmp,
};
pub use ghostless_core::schema::{
    BridgeBuildSummary, BridgeNoteSaveResult, ChecksSummary, RuleSummary,
};
pub use hunks::{
    DiffHunkDto, DiffHunksResponse, RevertHunkResponse, TextHunk, apply_revert_hunk,
    compute_diff_hunks, count_words, diff_hunks, revert_hunk_text,
};
pub use judge::{
    NEEDS_BUILD_ERROR, StatsCache, StudioJudgeReport, StudioJudgeResponse, build_voice_project,
    build_voice_with_cache, judge_text, judge_text_with_cache,
};
pub use prefs::{
    DEFAULT_FONT_SIZE, DEFAULT_INSPECTOR_WIDTH, DEFAULT_SIDEBAR_WIDTH, EDITOR_STATE_FILENAME,
    EditorStateStore, FontChoice, MAX_FONT_SIZE, MAX_RECENT_WORKSPACES, MIN_FONT_SIZE,
    MeasurePreset, SessionLink, ThemeMode, UiPrefs, UiPrefsPatch, default_state_path,
    load_editor_state, load_editor_state_from, record_workspace_at, save_editor_state,
    save_editor_state_to, update_ui_prefs_at,
};
pub use recovery::{
    RecoveryEntry, SessionRecovery, clear_recovery, default_lock_dir, default_recovery_dir,
    lock_path_for, read_recovery, recovery_path_for, with_path_lock, write_recovery,
};
pub use runtime::{EventSink, StudioService};
pub use search::{
    DEFAULT_MAX_SEARCH_RESULTS, FolderSearchMatch, FolderSearchRequest, FolderSearchResult,
    MAX_SEARCH_FILE_BYTES, SEARCH_READ_CHUNK_BYTES, SearchController, SearchToken, match_ranges,
    search_workspace_with_cancel, utf8_byte_to_utf16,
};
pub use serde_json::{Map as JsonMap, Value as JsonValue};
pub use voice::{
    ChecksDecideRequest, PromoteRequest, RulesDecideRequest, SaveNoteRequest, SessionFinishRequest,
    SessionSnapshotRequest, SessionStartRequest, checks_decide, checks_decide_with_lock_dir,
    checks_list, promote, promote_with_lock_dir, rules_decide, rules_decide_with_lock_dir,
    rules_list, save_note, save_note_with_lock_dir, session_finish, session_finish_with_cache,
    session_snapshot, session_snapshot_with_lock_dir, session_start,
};
pub use watcher::{WATCH_DEBOUNCE, WatchBatch, WorkspaceWatcher, is_noise, is_voice_data};
pub use workspace::{WorkspaceTree, WorkspaceTreeNode, scan_workspace_tree};
