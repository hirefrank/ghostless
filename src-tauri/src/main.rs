//! Unified dual-mode `ghostless` binary (Plan Sections 6 & 7).
//!
//! Dispatches CLI arguments *before* any Tauri/GTK initialization so every
//! headless CLI invocation runs on stdio and exits without needing a display.
//! Only GUI-mode launches apply the Linux Wayland DMA-BUF guard (when unset)
//! and boot the Tauri v2 shell.
//!
//! All testable IPC command, autosave, recovery, and watcher logic lives in the
//! headless `ghostless-studio` crate; this module stays a thin Tauri command
//! registration and window-lifecycle shell.
//!
//! Handlers that touch the disk or do CPU work are registered with
//! `#[tauri::command(async)]` so Tauri runs them on its async runtime instead of
//! the webview's main thread; cheap in-memory handlers stay synchronous.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ghostless_cmd::dispatch::{self, LaunchOptions, Mode};
use ghostless_studio::{
    BridgeBuildSummary, BridgeNoteSaveResult, ChecksDecideRequest, ChecksSummary,
    ConflictResolution, ConflictResolveResult, DiffHunksResponse, DocumentChangeAck,
    DocumentRegistration, EditorStateStore, FlushReason, FlushReport, FolderSearchRequest,
    FolderSearchResult, JsonMap, JsonValue, OpenFileResponse, PingResponse, PromoteRequest,
    RecoveryEntry, ResolveProjectResponse, RevertHunkResponse, RuleSummary, RulesDecideRequest,
    SaveFileRequest, SaveFileResponse, SaveNoteRequest, SessionFinishRequest, SessionListItem,
    SessionSnapshotRequest, SessionStartRequest, StudioError, StudioJudgeResponse, StudioService,
    UiPrefsPatch, WorkspaceTree,
};
use tauri::{Emitter, Manager};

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

#[tauri::command(async)]
fn resolve_project(path: Option<String>) -> Result<ResolveProjectResponse, StudioError> {
    ghostless_studio::resolve_project(path.as_deref())
}

#[tauri::command(async)]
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

#[tauri::command(async)]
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
    service: tauri::State<'_, StudioService>,
    path: String,
    content: String,
    expected_sha256: Option<String>,
    workspace_root: Option<String>,
    force: Option<bool>,
) -> Result<SaveFileResponse, StudioError> {
    let response = ghostless_studio::save_file(&SaveFileRequest {
        path: PathBuf::from(&path),
        content: content.clone(),
        expected_sha256,
        workspace_root: workspace_root.map(PathBuf::from),
        force: force.unwrap_or(false),
    })?;
    service.note_external_save_by_path(Path::new(&response.path), &content, &response.sha256);
    Ok(response)
}

#[tauri::command(async)]
fn sessions_list(project: String) -> Result<Vec<SessionListItem>, StudioError> {
    ghostless_studio::sessions_list(Path::new(&project))
}

#[tauri::command(async)]
fn judge_text(
    service: tauri::State<'_, StudioService>,
    project: String,
    text: String,
    section: Option<String>,
) -> Result<StudioJudgeResponse, StudioError> {
    service.judge_text(Path::new(&project), &text, section.as_deref())
}

#[tauri::command(async)]
fn build(
    service: tauri::State<'_, StudioService>,
    project: String,
) -> Result<BridgeBuildSummary, StudioError> {
    service.build_voice(Path::new(&project))
}

#[tauri::command(async)]
fn rules_list(
    service: tauri::State<'_, StudioService>,
    project: String,
) -> Result<RuleSummary, StudioError> {
    service.rules_list(Path::new(&project))
}

#[tauri::command(async)]
fn rules_decide(
    service: tauri::State<'_, StudioService>,
    project: String,
    action: String,
    rule_id: String,
    section: Option<String>,
    global: Option<bool>,
) -> Result<JsonMap<String, JsonValue>, StudioError> {
    service.rules_decide(&RulesDecideRequest {
        project: PathBuf::from(project),
        action,
        rule_id,
        section,
        global: global.unwrap_or(false),
    })
}

#[tauri::command(async)]
fn checks_list(
    service: tauri::State<'_, StudioService>,
    project: String,
) -> Result<ChecksSummary, StudioError> {
    service.checks_list(Path::new(&project))
}

#[tauri::command(async)]
fn checks_decide(
    service: tauri::State<'_, StudioService>,
    project: String,
    action: String,
    target: String,
    section: Option<String>,
    global: Option<bool>,
    text: Option<String>,
) -> Result<JsonValue, StudioError> {
    service.checks_decide(&ChecksDecideRequest {
        project: PathBuf::from(project),
        action,
        target,
        section,
        global: global.unwrap_or(false),
        text,
    })
}

#[tauri::command(async)]
fn session_start(
    service: tauri::State<'_, StudioService>,
    project: String,
    draft: String,
    section: Option<String>,
    origin: Option<String>,
    sources: Option<Vec<String>>,
) -> Result<JsonMap<String, JsonValue>, StudioError> {
    service.session_start(&SessionStartRequest {
        project: PathBuf::from(project),
        draft: PathBuf::from(draft),
        section,
        origin: origin.unwrap_or_else(|| "ai-first".to_string()),
        sources: sources.unwrap_or_default(),
    })
}

#[tauri::command(async)]
fn session_snapshot(
    service: tauri::State<'_, StudioService>,
    project: String,
    session: String,
    after: String,
    notes: String,
) -> Result<JsonMap<String, JsonValue>, StudioError> {
    service.session_snapshot(&SessionSnapshotRequest {
        project: PathBuf::from(project),
        session,
        after,
        notes,
    })
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
fn session_finish(
    service: tauri::State<'_, StudioService>,
    project: String,
    session: String,
    final_path: Option<String>,
    rebuild: Option<bool>,
    promote: Option<bool>,
    note: Option<String>,
    checks: Option<Vec<String>>,
) -> Result<JsonMap<String, JsonValue>, StudioError> {
    service.session_finish(&SessionFinishRequest {
        project: PathBuf::from(project),
        session,
        final_path: final_path.map(PathBuf::from),
        rebuild: rebuild.unwrap_or(false),
        promote: promote.unwrap_or(false),
        note,
        checks: checks.unwrap_or_default(),
    })
}

#[tauri::command(async)]
fn promote(
    service: tauri::State<'_, StudioService>,
    project: String,
    slug: String,
    demote: Option<bool>,
) -> Result<JsonMap<String, JsonValue>, StudioError> {
    service.promote(&PromoteRequest {
        project: PathBuf::from(project),
        slug,
        demote: demote.unwrap_or(false),
    })
}

#[tauri::command(async)]
fn save_note(
    service: tauri::State<'_, StudioService>,
    project: String,
    kind: String,
    text: String,
) -> Result<BridgeNoteSaveResult, StudioError> {
    service.save_note(&SaveNoteRequest {
        project: PathBuf::from(project),
        kind,
        text,
    })
}

#[tauri::command]
fn register_document(service: tauri::State<'_, StudioService>, registration: DocumentRegistration) {
    service.register_document(registration);
}

#[tauri::command]
fn unregister_document(service: tauri::State<'_, StudioService>, doc_id: String) -> bool {
    service.unregister_document(&doc_id)
}

#[tauri::command]
fn document_changed(
    service: tauri::State<'_, StudioService>,
    doc_id: String,
    content: String,
    notes: Option<String>,
) -> Result<DocumentChangeAck, StudioError> {
    service.document_changed(&doc_id, content, notes)
}

#[tauri::command]
fn flush_autosave(
    service: tauri::State<'_, StudioService>,
    reason: Option<FlushReason>,
) -> FlushReport {
    service.flush_autosave(reason.unwrap_or(FlushReason::Manual))
}

#[tauri::command]
fn set_autosave_enabled(service: tauri::State<'_, StudioService>, enabled: bool) -> bool {
    service.set_autosave_enabled(enabled)
}

#[tauri::command(async)]
fn check_recovery(
    service: tauri::State<'_, StudioService>,
    path: String,
    is_session: Option<bool>,
) -> Result<Option<RecoveryEntry>, StudioError> {
    service.check_recovery(Path::new(&path), is_session.unwrap_or(false))
}

#[tauri::command(async)]
fn clear_recovery(
    service: tauri::State<'_, StudioService>,
    path: String,
    is_session: Option<bool>,
) -> Result<bool, StudioError> {
    service.clear_recovery(Path::new(&path), is_session.unwrap_or(false))
}

#[tauri::command]
fn start_watching(
    service: tauri::State<'_, StudioService>,
    workspace_root: Option<String>,
    voice_project: Option<String>,
) -> Result<u64, StudioError> {
    service.start_watching(
        workspace_root.map(PathBuf::from),
        voice_project.map(PathBuf::from),
    )
}

#[tauri::command]
fn stop_watching(service: tauri::State<'_, StudioService>) {
    service.stop_watching();
}

#[tauri::command(async)]
fn resolve_external_conflict(
    service: tauri::State<'_, StudioService>,
    doc_id: String,
    resolution: ConflictResolution,
) -> Result<ConflictResolveResult, StudioError> {
    service.resolve_external_conflict(&doc_id, resolution)
}

#[tauri::command(async)]
fn search_workspace(
    service: tauri::State<'_, StudioService>,
    request: FolderSearchRequest,
) -> Result<FolderSearchResult, StudioError> {
    service.search_workspace(&request)
}

#[tauri::command]
fn cancel_workspace_search(service: tauri::State<'_, StudioService>) -> u64 {
    service.cancel_workspace_search()
}

#[tauri::command]
fn diff_hunks(before: String, after: String) -> DiffHunksResponse {
    ghostless_studio::compute_diff_hunks(&before, &after)
}

#[tauri::command]
fn revert_hunk(
    before: String,
    after: String,
    index: usize,
) -> Result<RevertHunkResponse, StudioError> {
    ghostless_studio::apply_revert_hunk(&before, &after, index)
}

#[tauri::command]
fn load_editor_state(service: tauri::State<'_, StudioService>) -> EditorStateStore {
    service.load_editor_state()
}

#[tauri::command]
fn update_ui_prefs(
    service: tauri::State<'_, StudioService>,
    patch: UiPrefsPatch,
) -> Result<EditorStateStore, StudioError> {
    service.update_ui_prefs(&patch)
}

#[tauri::command]
fn record_workspace(
    service: tauri::State<'_, StudioService>,
    path: String,
) -> Result<EditorStateStore, StudioError> {
    service.record_workspace(Path::new(&path))
}

/// Close the window after a blocked close (unresolved conflict or persistent
/// save error) when the user explicitly chooses to quit anyway.
///
/// The `CloseRequested` flush has already written quit-recovery copies for
/// every still-dirty document; this re-flushes (so edits made since the toast
/// are also recoverable) and then destroys the window without running the
/// close guard again, so a blocked close can never trap the user.
#[tauri::command]
fn close_window(service: tauri::State<'_, StudioService>, window: tauri::Window) {
    let _ = service.flush_autosave(FlushReason::CloseRequested);
    let _ = window.destroy();
}

/// Open a preview link in the system browser or mail client.
///
/// Rendered previews keep live `https:`/`mailto:` anchors, and the WebView has
/// no navigation guard, so the frontend routes every link click here instead of
/// letting it navigate the window away from the app.
#[tauri::command]
fn open_external(url: String) -> Result<(), StudioError> {
    ghostless_studio::open_external_url(&url)
}

fn run_gui(launch: LaunchOptions) {
    apply_linux_dmabuf_guard();

    tauri::Builder::default()
        .manage(launch)
        .setup(|app| {
            let handle = app.handle().clone();
            let service = StudioService::start(Arc::new(move |event| {
                let _ = handle.emit("studio:event", event);
            }));
            app.manage(service);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Focused(false) => {
                if let Some(service) = window.try_state::<StudioService>() {
                    let _ = service.flush_autosave(FlushReason::FocusLoss);
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if let Some(service) = window.try_state::<StudioService>() {
                    let report = service.flush_autosave(FlushReason::CloseRequested);
                    if report.blocked_close {
                        api.prevent_close();
                        let _ = window.emit("studio:close-blocked", report);
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_launch_options,
            ping,
            resolve_project,
            scan_workspace,
            open_file,
            save_file,
            sessions_list,
            session_start,
            session_snapshot,
            session_finish,
            judge_text,
            build,
            rules_list,
            rules_decide,
            checks_list,
            checks_decide,
            promote,
            save_note,
            register_document,
            unregister_document,
            document_changed,
            flush_autosave,
            set_autosave_enabled,
            check_recovery,
            clear_recovery,
            start_watching,
            stop_watching,
            resolve_external_conflict,
            search_workspace,
            cancel_workspace_search,
            diff_hunks,
            revert_hunk,
            load_editor_state,
            update_ui_prefs,
            record_workspace,
            close_window,
            open_external,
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
