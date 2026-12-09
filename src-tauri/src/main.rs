//! Unified dual-mode `ghostless` binary (Plan Sections 6 & 7).
//!
//! Dispatches CLI arguments *before* any Tauri/GTK initialization so every
//! headless CLI invocation runs on stdio and exits without needing a display.
//! Only GUI-mode launches apply the Linux Wayland DMA-BUF guard (when unset)
//! and boot the Tauri v2 shell.
//!
//! All testable IPC command logic lives in the headless `ghostless-studio`
//! crate; this module stays a thin Tauri command registration shell.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use ghostless_cmd::dispatch::{self, LaunchOptions, Mode};
use ghostless_studio::{
    OpenFileResponse, PingResponse, ResolveProjectResponse, SaveFileRequest, SaveFileResponse,
    SessionListItem, StudioError, WorkspaceTree,
};

#[cfg(target_os = "linux")]
const WEBKIT_DISABLE_DMABUF_RENDERER: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

#[cfg(target_os = "linux")]
fn apply_linux_dmabuf_guard() {
    if dispatch::should_set_linux_dmabuf_guard(
        std::env::var_os(WEBKIT_DISABLE_DMABUF_RENDERER).as_deref(),
    ) {
        // SAFETY: Called on the main thread before spawning worker threads or
        // initializing GTK/WebKitGTK/Tauri (Plan Section 6).
        unsafe {
            std::env::set_var(WEBKIT_DISABLE_DMABUF_RENDERER, "1");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn apply_linux_dmabuf_guard() {}

#[tauri::command]
fn get_launch_options(state: tauri::State<'_, LaunchOptions>) -> LaunchOptions {
    state.inner().clone()
}

#[tauri::command]
fn ping() -> PingResponse {
    ghostless_studio::ping()
}

#[tauri::command]
fn resolve_project(path: Option<String>) -> Result<ResolveProjectResponse, StudioError> {
    ghostless_studio::resolve_project(path.as_deref())
}

#[tauri::command]
fn scan_workspace(
    root: String,
    voice_project: Option<String>,
    show_all_files: Option<bool>,
) -> Result<WorkspaceTree, StudioError> {
    ghostless_studio::scan_workspace(
        Path::new(&root),
        voice_project.as_deref().map(Path::new),
        show_all_files.unwrap_or(false),
    )
}

#[tauri::command]
fn open_file(
    path: String,
    workspace_root: Option<String>,
    voice_project: Option<String>,
) -> Result<OpenFileResponse, StudioError> {
    ghostless_studio::open_file(
        Path::new(&path),
        workspace_root.as_deref().map(Path::new),
        voice_project.as_deref().map(Path::new),
    )
}

#[tauri::command]
fn save_file(
    path: String,
    content: String,
    expected_sha256: Option<String>,
    workspace_root: Option<String>,
    force: Option<bool>,
) -> Result<SaveFileResponse, StudioError> {
    ghostless_studio::save_file(&SaveFileRequest {
        path: PathBuf::from(path),
        content,
        expected_sha256,
        workspace_root: workspace_root.map(PathBuf::from),
        force: force.unwrap_or(false),
    })
}

#[tauri::command]
fn sessions_list(project: String) -> Result<Vec<SessionListItem>, StudioError> {
    ghostless_studio::sessions_list(Path::new(&project))
}

fn run_gui(launch: LaunchOptions) {
    apply_linux_dmabuf_guard();

    tauri::Builder::default()
        .manage(launch)
        .invoke_handler(tauri::generate_handler![
            get_launch_options,
            ping,
            resolve_project,
            scan_workspace,
            open_file,
            save_file,
            sessions_list,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Ghostless desktop application");
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    match dispatch::dispatch(&args) {
        Ok(Mode::Cli) => {
            let code = ghostless_cmd::run(args);
            std::process::exit(code);
        }
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(err.exit_code);
        }
        Ok(Mode::Gui(launch)) => run_gui(launch),
    }
}
