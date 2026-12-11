//! Thread-safe Studio runtime coordinator pairing [`AutosaveManager`] with a
//! background autosave timer thread and an isolated [`WorkspaceWatcher`].
//!
//! Headless and zero-`tauri`: in tests, attach a recording [`EventSink`]; in
//! `src-tauri/src/main.rs`, mount `StudioService` in `tauri::State` with an
//! `EventSink` calling `app_handle.emit("studio:event", &event)`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ghostless_core::schema::{
    BridgeBuildSummary, BridgeNoteSaveResult, ChecksSummary, RuleSummary,
};
use serde_json::{Map, Value};

use crate::autosave::{
    AutosaveManager, ConflictResolution, ConflictResolveResult, DocumentChangeAck,
    DocumentRegistration, FlushReason, FlushReport, StudioEvent,
};
use crate::error::StudioError;
use crate::judge::{
    StatsCache, StudioJudgeResponse, build_voice_with_cache, judge_text_with_cache,
};
use crate::prefs::{
    EDITOR_STATE_FILENAME, EditorStateStore, UiPrefsPatch, default_state_path,
    load_editor_state_from, record_workspace_at, update_ui_prefs_at,
};
use crate::recovery::{RecoveryEntry, default_lock_dir, default_recovery_dir};
use crate::search::{
    FolderSearchRequest, FolderSearchResult, SearchController, search_workspace_with_cancel,
};
use crate::voice::{
    ChecksDecideRequest, PromoteRequest, RulesDecideRequest, SaveNoteRequest, SessionFinishRequest,
    SessionSnapshotRequest, SessionStartRequest, checks_decide_with_lock_dir, checks_list,
    promote_with_lock_dir, rules_decide_with_lock_dir, rules_list, save_note_with_lock_dir,
    session_finish_with_cache, session_snapshot_with_lock_dir, session_start,
};
use crate::watcher::{WATCH_DEBOUNCE, WorkspaceWatcher};

/// Backoff applied when an elapsed autosave deadline was not serviced by a poll.
const MIN_DEADLINE_RETRY: Duration = Duration::from_millis(10);

/// Callback receiving emitted [`StudioEvent`] payloads.
pub type EventSink = Arc<dyn Fn(StudioEvent) + Send + Sync>;

struct Inner {
    manager: AutosaveManager,
    watcher: Option<WorkspaceWatcher>,
    sink: EventSink,
    started_at: Instant,
    stopped: bool,
}

impl Inner {
    fn now_ms(&self) -> u64 {
        self.started_at
            .elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX)
    }
}

/// Thread-safe coordinator owning Rust autosave timers, recovery files, the
/// `notify` workspace/voice watcher, and an isolated mtime-keyed judge stats cache.
pub struct StudioService {
    inner: Arc<(Mutex<Inner>, Condvar)>,
    judge_cache: Arc<Mutex<StatsCache>>,
    search_controller: SearchController,
    lock_dir: PathBuf,
    state_path: PathBuf,
    timer_thread: Option<thread::JoinHandle<()>>,
}

impl StudioService {
    /// Start a `StudioService` using the default `~/.ghostless/{recovery,locks,editor-state.json}` paths.
    #[must_use]
    pub fn start(sink: EventSink) -> Self {
        Self::start_with_paths(
            default_recovery_dir(),
            default_lock_dir(),
            default_state_path(),
            sink,
        )
    }

    /// Start a `StudioService` with explicit recovery and lock directories (ideal for tests).
    #[must_use]
    pub fn start_with_dirs(recovery_dir: PathBuf, lock_dir: PathBuf, sink: EventSink) -> Self {
        let state_path = recovery_dir
            .parent()
            .unwrap_or(&recovery_dir)
            .join(EDITOR_STATE_FILENAME);
        Self::start_with_paths(recovery_dir, lock_dir, state_path, sink)
    }

    /// Start a `StudioService` with explicit recovery, lock, and `editor-state.json` paths.
    #[must_use]
    pub fn start_with_paths(
        recovery_dir: PathBuf,
        lock_dir: PathBuf,
        state_path: PathBuf,
        sink: EventSink,
    ) -> Self {
        let inner = Arc::new((
            Mutex::new(Inner {
                manager: AutosaveManager::new(recovery_dir, lock_dir.clone()),
                watcher: None,
                sink,
                started_at: Instant::now(),
                stopped: false,
            }),
            Condvar::new(),
        ));

        let loop_ref = Arc::clone(&inner);
        let timer_thread = thread::Builder::new()
            .name("ghostless-autosave-timer".into())
            .spawn(move || Self::timer_loop(loop_ref))
            .ok();

        Self {
            inner,
            judge_cache: Arc::new(Mutex::new(StatsCache::new())),
            search_controller: SearchController::new(),
            lock_dir,
            state_path,
            timer_thread,
        }
    }

    fn timer_loop(shared: Arc<(Mutex<Inner>, Condvar)>) {
        let (lock, cvar) = &*shared;
        loop {
            let events_and_sink = {
                let mut guard = lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if guard.stopped {
                    return;
                }
                let now = guard.now_ms();
                if let Some(deadline) = guard.manager.next_deadline_ms() {
                    if deadline > now {
                        let wait = Duration::from_millis(deadline - now);
                        let (next_guard, _) = cvar
                            .wait_timeout(guard, wait)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard = next_guard;
                        if guard.stopped {
                            return;
                        }
                    }
                    let now_after = guard.now_ms();
                    let events = guard.manager.poll_due(now_after);
                    // A deadline `poll_due` cannot service would be recomputed
                    // unchanged and spin this loop at full CPU; back off instead.
                    if guard
                        .manager
                        .next_deadline_ms()
                        .is_some_and(|next| next <= now_after)
                    {
                        let (next_guard, _) = cvar
                            .wait_timeout(guard, MIN_DEADLINE_RETRY)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard = next_guard;
                        if guard.stopped {
                            return;
                        }
                    }
                    (events, Arc::clone(&guard.sink))
                } else {
                    let _guard = cvar
                        .wait(guard)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    continue;
                }
            };

            for event in events_and_sink.0 {
                (events_and_sink.1)(event);
            }
        }
    }

    fn emit_all(&self, events: &[StudioEvent]) {
        if events.is_empty() {
            return;
        }
        let sink = {
            let guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(&guard.sink)
        };
        for event in events {
            sink(event.clone());
        }
    }

    /// Register an open document for autosave and external-change tracking.
    pub fn register_document(&self, reg: DocumentRegistration) {
        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.manager.register_document(reg);
        self.inner.1.notify_all();
    }

    /// Unregister a closed document.
    pub fn unregister_document(&self, doc_id: &str) -> bool {
        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let removed = guard.manager.unregister_document(doc_id);
        self.inner.1.notify_all();
        removed
    }

    /// Notify the service of an explicit `save_file` completion so hash tracking stays in sync.
    pub fn note_external_save(&self, doc_id: &str, content: &str, sha256: &str) {
        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.manager.note_external_save(doc_id, content, sha256);
        self.inner.1.notify_all();
    }

    /// Notify the service of an explicit `save_file` completion by path.
    pub fn note_external_save_by_path(&self, path: &Path, content: &str, sha256: &str) {
        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .manager
            .note_external_save_by_path(path, content, sha256);
        self.inner.1.notify_all();
    }

    /// Record an edit and arm the Rust-owned 1.5 s / 800 ms autosave timer.
    pub fn document_changed(
        &self,
        doc_id: &str,
        content: String,
        notes: Option<String>,
    ) -> Result<DocumentChangeAck, StudioError> {
        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = guard.now_ms();
        let ack = guard
            .manager
            .document_changed(doc_id, content, notes, now)?;
        self.inner.1.notify_all();
        Ok(ack)
    }

    /// Toggle workspace-file autosave mode (`true` flushes immediately; `false` switches to recovery).
    pub fn set_autosave_enabled(&self, enabled: bool) -> bool {
        let events = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = guard.now_ms();
            let ev = guard.manager.set_autosave_workspace_files(enabled, now);
            self.inner.1.notify_all();
            ev
        };
        self.emit_all(&events);
        enabled
    }

    /// Flush all dirty documents (focus loss, close-requested, tab switch, or manual save).
    pub fn flush_autosave(&self, reason: FlushReason) -> FlushReport {
        let report = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = guard.now_ms();
            let rep = guard.manager.flush_all(reason, now);
            self.inner.1.notify_all();
            rep
        };
        self.emit_all(&report.events);
        report
    }

    /// Check for an existing crash-recovery copy for `path`.
    pub fn check_recovery(
        &self,
        path: &Path,
        is_session: bool,
    ) -> Result<Option<RecoveryEntry>, StudioError> {
        let guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.manager.check_recovery(path, is_session)
    }

    /// Clear any existing crash-recovery copy for `path`.
    pub fn clear_recovery(&self, path: &Path, is_session: bool) -> Result<bool, StudioError> {
        let guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.manager.clear_recovery(path, is_session)
    }

    /// Resolve an active external conflict (`KeepMine`, `ReloadFromDisk`, or `Compare`).
    pub fn resolve_external_conflict(
        &self,
        doc_id: &str,
        resolution: ConflictResolution,
    ) -> Result<ConflictResolveResult, StudioError> {
        let (result, events) = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let now = guard.now_ms();
            let res = guard.manager.resolve_conflict(doc_id, resolution, now)?;
            self.inner.1.notify_all();
            res
        };
        self.emit_all(&events);
        Ok(result)
    }

    /// Start (or restart) the recursive `notify` watcher for `workspace` and/or `voice`.
    pub fn start_watching(
        &self,
        workspace: Option<PathBuf>,
        voice: Option<PathBuf>,
    ) -> Result<u64, StudioError> {
        self.start_watching_with_debounce(workspace, voice, WATCH_DEBOUNCE)
    }

    /// Like [`start_watching`], with an explicit debounce window for fast integration tests.
    pub fn start_watching_with_debounce(
        &self,
        workspace: Option<PathBuf>,
        voice: Option<PathBuf>,
        debounce: Duration,
    ) -> Result<u64, StudioError> {
        // Take any previous watcher out of the lock: dropping it joins the
        // watcher thread, whose batch callback needs this same mutex.
        let (previous, generation) = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = guard.watcher.take();
            let generation = guard.manager.next_watch_generation();
            (previous, generation)
        };
        drop(previous);

        if workspace.is_none() && voice.is_none() {
            return Ok(generation);
        }

        let shared = Arc::clone(&self.inner);
        let watcher = WorkspaceWatcher::start_with_debounce(
            workspace,
            voice,
            generation,
            debounce,
            move |batch| {
                let (events, sink) = {
                    let mut guard = shared
                        .0
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let events = guard.manager.apply_watch_batch(batch);
                    (events, Arc::clone(&guard.sink))
                };
                for event in events {
                    sink(event);
                }
            },
        )?;

        let mut guard = self
            .inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.watcher = Some(watcher);
        Ok(generation)
    }

    /// Judge draft text in-process using the service's mtime-keyed `voice-stats.json` cache.
    ///
    /// Isolated on its own `Mutex<StatsCache>` so live judging never blocks
    /// autosave writes or close flushes (`editor/AGENTS.md` lane isolation).
    pub fn judge_text(
        &self,
        project: &Path,
        text: &str,
        section: Option<&str>,
    ) -> Result<StudioJudgeResponse, StudioError> {
        let mut cache = self
            .judge_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        judge_text_with_cache(&mut cache, project, text, section)
    }

    /// Rebuild a voice project's stats and guide in-process, invalidating the cached stats.
    pub fn build_voice(&self, project: &Path) -> Result<BridgeBuildSummary, StudioError> {
        let mut cache = self
            .judge_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        build_voice_with_cache(&mut cache, project)
    }

    /// List mined voice rules and existing writer decisions (`rejected > retired > confirmed`).
    pub fn rules_list(&self, project: &Path) -> Result<RuleSummary, StudioError> {
        rules_list(project)
    }

    /// Apply a voice rule decision (`confirm`, `reject`, `retire`) under the service lock dir.
    pub fn rules_decide(
        &self,
        request: &RulesDecideRequest,
    ) -> Result<Map<String, Value>, StudioError> {
        rules_decide_with_lock_dir(request, &self.lock_dir)
    }

    /// List confirmed, pending, and rejected edit checks (`rejected > confirmed`).
    pub fn checks_list(&self, project: &Path) -> Result<ChecksSummary, StudioError> {
        checks_list(project)
    }

    /// Apply a check decision (`confirm`, `reject`, `add`) under the service lock dir.
    pub fn checks_decide(&self, request: &ChecksDecideRequest) -> Result<Value, StudioError> {
        checks_decide_with_lock_dir(request, &self.lock_dir)
    }

    /// Start an edit session from a draft file.
    pub fn session_start(
        &self,
        request: &SessionStartRequest,
    ) -> Result<Map<String, Value>, StudioError> {
        session_start(request)
    }

    /// Save a working session snapshot (`after.md` and `notes.md`) under the service lock dir.
    pub fn session_snapshot(
        &self,
        request: &SessionSnapshotRequest,
    ) -> Result<Map<String, Value>, StudioError> {
        session_snapshot_with_lock_dir(request, &self.lock_dir)
    }

    /// Finish an edit session, optionally promoting to gold and rebuilding voice stats
    /// (invalidating the service's mtime stats cache).
    pub fn session_finish(
        &self,
        request: &SessionFinishRequest,
    ) -> Result<Map<String, Value>, StudioError> {
        let mut cache = self
            .judge_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        session_finish_with_cache(&mut cache, request, &self.lock_dir)
    }

    /// Promote or demote a learned AI-first edit pair between `edited` and `gold`.
    pub fn promote(&self, request: &PromoteRequest) -> Result<Map<String, Value>, StudioError> {
        promote_with_lock_dir(request, &self.lock_dir)
    }

    /// Save a durable editorial note (`style` -> `STYLE.md`, `audience` -> `AUDIENCE.md`).
    pub fn save_note(
        &self,
        request: &SaveNoteRequest,
    ) -> Result<BridgeNoteSaveResult, StudioError> {
        save_note_with_lock_dir(request, &self.lock_dir)
    }

    /// Run a cancellable workspace folder search on the isolated search lane.
    ///
    /// Starting a new search automatically cancels any previous in-flight search.
    pub fn search_workspace(
        &self,
        request: &FolderSearchRequest,
    ) -> Result<FolderSearchResult, StudioError> {
        let token = self.search_controller.begin(request.request_id);
        let outcome =
            search_workspace_with_cancel(request, token.request_id, || token.is_cancelled());
        self.search_controller.finish(&token);
        outcome
    }

    /// Cancel any in-flight workspace folder search and return the new sequence token.
    pub fn cancel_workspace_search(&self) -> u64 {
        self.search_controller.cancel()
    }

    /// Load persistent editor preferences and workspace history from `editor-state.json`.
    #[must_use]
    pub fn load_editor_state(&self) -> EditorStateStore {
        load_editor_state_from(&self.state_path)
    }

    /// Atomically merge a partial UI preferences patch into `editor-state.json`.
    pub fn update_ui_prefs(&self, patch: &UiPrefsPatch) -> Result<EditorStateStore, StudioError> {
        update_ui_prefs_at(&self.state_path, &self.lock_dir, patch)
    }

    /// Atomically record an opened workspace directory in `editor-state.json`.
    pub fn record_workspace(&self, dir: &Path) -> Result<EditorStateStore, StudioError> {
        record_workspace_at(&self.state_path, &self.lock_dir, dir)
    }

    /// Return `(hits, misses)` for the in-process mtime stats cache.
    #[must_use]
    pub fn judge_cache_stats(&self) -> (u64, u64) {
        let cache = self
            .judge_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (cache.hits(), cache.misses())
    }

    /// Stop any active file watcher.
    pub fn stop_watching(&self) {
        // Join the watcher thread with the state lock released (see `start_watching`).
        let previous = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = guard.watcher.take();
            guard.manager.next_watch_generation();
            previous
        };
        drop(previous);
    }
}

impl Drop for StudioService {
    fn drop(&mut self) {
        let watcher = {
            let mut guard = self
                .inner
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.stopped = true;
            guard.watcher.take()
        };
        self.inner.1.notify_all();
        // Join the watcher thread only after releasing the state lock.
        drop(watcher);
        if let Some(handle) = self.timer_thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
const _: () = {
    fn assert_send_sync_static<T: Send + Sync + 'static>() {}
    let _ = assert_send_sync_static::<StudioService>;
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use tempfile::TempDir;

    #[test]
    fn watcher_restart_and_stop_stay_live_while_batches_are_in_flight() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let sink: EventSink = Arc::new(|_event| {});
        let service = Arc::new(StudioService::start_with_dirs(
            tmp.path().join("recovery"),
            tmp.path().join("locks"),
            sink,
        ));

        // Keep debounced batches arriving so the watcher thread is regularly
        // waiting on the service mutex inside its batch callback.
        let writing = Arc::new(AtomicBool::new(true));
        let writer_root = root.clone();
        let writer_writing = Arc::clone(&writing);
        let writer = thread::spawn(move || {
            let mut index = 0u32;
            while writer_writing.load(Ordering::Relaxed) {
                let path = writer_root.join(format!("draft-{}.md", index % 4));
                let _ = std::fs::write(path, "edit\n");
                index = index.wrapping_add(1);
                thread::sleep(Duration::from_millis(5));
            }
        });

        let (done_tx, done_rx) = mpsc::channel();
        let runner_service = Arc::clone(&service);
        let runner_root = root.clone();
        let runner = thread::spawn(move || {
            for _ in 0..8 {
                let _ = runner_service.start_watching_with_debounce(
                    Some(runner_root.clone()),
                    None,
                    Duration::from_millis(5),
                );
                thread::sleep(Duration::from_millis(20));
                runner_service.stop_watching();
            }
            let _ = done_tx.send(());
        });

        // Dropping the watcher while holding the state mutex deadlocked the
        // join here; fail instead of hanging the test binary forever.
        done_rx
            .recv_timeout(Duration::from_secs(20))
            .expect("start_watching/stop_watching deadlocked with a watcher batch in flight");
        runner.join().unwrap();

        // App quit joins the watcher too; it must not do so under the lock either.
        let watcher_root = root.clone();
        service
            .start_watching_with_debounce(Some(watcher_root), None, Duration::from_millis(5))
            .unwrap();
        thread::sleep(Duration::from_millis(20));
        let (drop_tx, drop_rx) = mpsc::channel();
        let dropper = thread::spawn(move || {
            drop(service);
            let _ = drop_tx.send(());
        });
        drop_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("dropping StudioService deadlocked with a watcher batch in flight");
        dropper.join().unwrap();

        writing.store(false, Ordering::Relaxed);
        writer.join().unwrap();
    }
}
