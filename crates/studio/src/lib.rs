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
pub mod fs_policy;
pub mod judge;
pub mod recovery;
pub mod runtime;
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
pub use fs_policy::{
    FileKind, file_kind, is_contained_in, is_protected_voice_path, is_protected_voice_relative,
    natural_cmp,
};
pub use judge::{
    NEEDS_BUILD_ERROR, StatsCache, StudioJudgeReport, StudioJudgeResponse, build_voice_project,
    build_voice_with_cache, judge_text, judge_text_with_cache,
};
pub use recovery::{
    RecoveryEntry, SessionRecovery, clear_recovery, default_lock_dir, default_recovery_dir,
    lock_path_for, read_recovery, recovery_path_for, with_path_lock, write_recovery,
};
pub use runtime::{EventSink, StudioService};
pub use watcher::{WATCH_DEBOUNCE, WatchBatch, WorkspaceWatcher, is_noise, is_voice_data};
pub use workspace::{WorkspaceTree, WorkspaceTreeNode, scan_workspace_tree};
