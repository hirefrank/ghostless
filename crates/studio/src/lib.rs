//! Headless studio backend crate for Ghostless Writing Studio.
//!
//! Boundary invariant: this crate must NEVER depend on `tauri` or `clap`.
//! All testable IPC handlers, workspace scanning, path-protection policies,
//! and conflict-checked file I/O live here so they compile and run tests
//! headlessly on hosts without WebKitGTK/GTK headers while `src-tauri/` stays
//! a thin Tauri command shell.

pub mod commands;
pub mod error;
pub mod fs_policy;
pub mod workspace;

pub use commands::{
    OpenFileResponse, PingResponse, ResolveProjectResponse, SaveFileRequest, SaveFileResponse,
    SessionListItem, open_file, ping, resolve_project, save_file, scan_workspace, sessions_list,
};
pub use error::StudioError;
pub use fs_policy::{
    FileKind, file_kind, is_contained_in, is_protected_voice_path, is_protected_voice_relative,
    natural_cmp,
};
pub use workspace::{WorkspaceTree, WorkspaceTreeNode, scan_workspace_tree};
