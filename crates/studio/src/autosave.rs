//! Rust-owned autosave state machine, flush-on-focus-loss / close-requested,
//! crash-recovery scheduling, and SHA-256 external-conflict detection.
//!
//! Mirrors `editor/src/state/autosave.rs`, `editor/src/state/watching.rs`, and
//! `editor/AGENTS.md` invariants:
//! - Exact timings: 1.5 s (`FILE_AUTOSAVE_DELAY`) for workspace files and
//!   800 ms (`SESSION_AUTOSAVE_DELAY`) for edit sessions.
//! - Deterministic monotonic clock (`now_ms: u64`) so every timing and race
//!   transition is unit-testable headlessly without sleeps.
//! - Advisory locking (`std::fs::File::lock`) + atomic writes across workspace
//!   files, session snapshots, linked mirrors, and recovery files.
//! - Generation-gated in-flight tracking: edits during an in-flight save queue
//!   a follow-up save; watcher events arriving while a save is in flight are
//!   deferred and then suppressed when their SHA-256 matches the saved bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ghostless_core::io::sha256_text;
use ghostless_core::paths::{expanduser, resolve_path};
use ghostless_core::sessions::snapshot_session;
use serde::{Deserialize, Serialize};

use crate::commands::{SaveFileRequest, save_file_with_lock_dir};
use crate::error::StudioError;
use crate::fs_policy::{is_contained_in, is_protected_voice_path};
use crate::recovery::{
    RecoveryEntry, clear_recovery, default_lock_dir, default_recovery_dir, read_recovery,
    with_path_lock, write_recovery,
};
use crate::watcher::WatchBatch;

/// Debounce delay for workspace file autosave and manual-mode recovery (1.5 s).
pub const FILE_AUTOSAVE_DELAY: Duration = Duration::from_millis(1_500);
/// Debounce delay for edit session autosave (800 ms).
pub const SESSION_AUTOSAVE_DELAY: Duration = Duration::from_millis(800);
/// Workspace file autosave delay in milliseconds.
pub const FILE_AUTOSAVE_DELAY_MS: u64 = 1_500;
/// Edit session autosave delay in milliseconds.
pub const SESSION_AUTOSAVE_DELAY_MS: u64 = 800;

/// Trigger that caused an immediate autosave flush.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlushReason {
    FocusLoss,
    CloseRequested,
    TabSwitch,
    Manual,
}

/// User decision in the External Conflict dialog (`docs/EDITOR.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictResolution {
    KeepMine,
    ReloadFromDisk,
    Compare,
}

/// External on-disk modification detected against a dirty open document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalConflictInfo {
    pub doc_id: String,
    pub path: String,
    pub title: String,
    pub local_content: String,
    pub disk_content: String,
    pub expected_sha256: String,
    pub disk_sha256: String,
}

/// Registration payload sent when a document tab is opened in the Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentRegistration {
    pub doc_id: String,
    pub path: PathBuf,
    pub title: String,
    pub content: String,
    pub sha256: String,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub workspace_root: Option<PathBuf>,
    #[serde(default)]
    pub voice_project: Option<PathBuf>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub mirror_path: Option<PathBuf>,
    #[serde(default)]
    pub mirror_expected_sha256: Option<String>,
}

/// Result returned when updating a tracked document's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChangeAck {
    pub doc_id: String,
    pub accepted: bool,
    pub generation: u64,
    pub dirty: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autosave_delay_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_delay_ms: Option<u64>,
}

/// Result returned after flushing dirty documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlushReport {
    pub reason: FlushReason,
    pub saved_doc_ids: Vec<String>,
    pub recovery_doc_ids: Vec<String>,
    pub failed_doc_ids: Vec<String>,
    pub blocked_close: bool,
    pub events: Vec<StudioEvent>,
}

/// Result returned after resolving an external conflict on a tracked document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictResolveResult {
    pub doc_id: String,
    pub resolution: ConflictResolution,
    pub content: String,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_content: Option<String>,
    pub dirty: bool,
    pub saved: bool,
}

/// Structured backend events emitted to the frontend (`studio:event`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StudioEvent {
    Saved {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
        generation: u64,
        sha256: String,
        #[serde(rename = "bytesWritten")]
        bytes_written: usize,
        mirrored: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    SaveFailed {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
        generation: u64,
        error: StudioError,
    },
    RecoveryWritten {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
        #[serde(rename = "recoveryPath")]
        recovery_path: String,
    },
    RecoveryFailed {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
        message: String,
    },
    ExternalConflict {
        conflict: ExternalConflictInfo,
    },
    ConflictCleared {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
    },
    CleanReload {
        #[serde(rename = "docId")]
        doc_id: String,
        path: String,
        content: String,
        sha256: String,
        #[serde(rename = "previousContent")]
        previous_content: String,
    },
    WorkspaceChanged {
        generation: u64,
        #[serde(rename = "treeChanged")]
        tree_changed: bool,
        #[serde(rename = "voiceDataChanged")]
        voice_data_changed: bool,
    },
}

/// Snapshot of a tracked document's current autosave/conflict state (for inspection & tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedDocument {
    pub doc_id: String,
    pub title: String,
    pub path: PathBuf,
    pub workspace_root: Option<PathBuf>,
    pub voice_project: Option<PathBuf>,
    pub session_id: Option<String>,
    pub mirror_path: Option<PathBuf>,
    pub mirror_expected_sha256: Option<String>,
    pub content: String,
    pub notes: String,
    pub read_only: bool,
    pub generation: u64,
    pub saved_generation: u64,
    pub last_disk_sha256: String,
    pub autosave_due_ms: Option<u64>,
    pub recovery_due_ms: Option<u64>,
    pub pending_save: bool,
    pub pending_recovery: bool,
    pub in_flight_generation: Option<u64>,
    pub save_error: Option<String>,
    pub recovery_error: Option<String>,
    pub external_conflict: Option<ExternalConflictInfo>,
    pub external_prev: Option<String>,
}

impl TrackedDocument {
    #[must_use]
    pub fn is_session(&self) -> bool {
        self.voice_project.is_some() && self.session_id.is_some()
    }

    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.generation > self.saved_generation
    }

    #[must_use]
    pub fn can_save(&self) -> bool {
        !self.read_only
    }

    #[must_use]
    pub fn blocks_file_save(&self) -> bool {
        !self.is_session() && self.external_conflict.is_some()
    }

    #[must_use]
    pub fn autosave_delay_ms(&self) -> u64 {
        if self.is_session() {
            SESSION_AUTOSAVE_DELAY_MS
        } else {
            FILE_AUTOSAVE_DELAY_MS
        }
    }

    fn watches_path(&self, candidate: &Path) -> bool {
        self.path == candidate || self.mirror_path.as_deref() == Some(candidate)
    }
}

/// Headless Rust-owned autosave, recovery, and external-conflict engine.
pub struct AutosaveManager {
    documents: BTreeMap<String, TrackedDocument>,
    autosave_workspace_files: bool,
    recovery_dir: PathBuf,
    lock_dir: PathBuf,
    watch_generation: u64,
    deferred_watch_paths: BTreeSet<PathBuf>,
}

impl Default for AutosaveManager {
    fn default() -> Self {
        Self::new(default_recovery_dir(), default_lock_dir())
    }
}

impl AutosaveManager {
    /// Create a new `AutosaveManager` backed by explicit `recovery_dir` and `lock_dir`.
    #[must_use]
    pub fn new(recovery_dir: PathBuf, lock_dir: PathBuf) -> Self {
        Self {
            documents: BTreeMap::new(),
            autosave_workspace_files: true,
            recovery_dir,
            lock_dir,
            watch_generation: 0,
            deferred_watch_paths: BTreeSet::new(),
        }
    }

    #[must_use]
    pub fn recovery_dir(&self) -> &Path {
        &self.recovery_dir
    }

    #[must_use]
    pub fn lock_dir(&self) -> &Path {
        &self.lock_dir
    }

    #[must_use]
    pub fn autosave_workspace_files(&self) -> bool {
        self.autosave_workspace_files
    }

    #[must_use]
    pub fn watch_generation(&self) -> u64 {
        self.watch_generation
    }

    /// Bump the active watch generation and clear deferred paths (called when restarting the watcher).
    pub fn next_watch_generation(&mut self) -> u64 {
        self.watch_generation = self.watch_generation.wrapping_add(1);
        self.deferred_watch_paths.clear();
        self.watch_generation
    }

    #[must_use]
    pub fn get_document(&self, doc_id: &str) -> Option<&TrackedDocument> {
        self.documents.get(doc_id)
    }

    /// Toggle workspace-file autosave (`editor/src/state/autosave.rs::toggle_autosave`).
    ///
    /// Enabling immediately flushes dirty non-blocked workspace files; disabling
    /// cancels pending file autosaves and schedules immediate recovery writes for
    /// dirty workspace files while leaving session autosave active.
    pub fn set_autosave_workspace_files(&mut self, enabled: bool, now_ms: u64) -> Vec<StudioEvent> {
        self.autosave_workspace_files = enabled;
        if enabled {
            for doc in self.documents.values_mut() {
                if !doc.is_session() && doc.can_save() && doc.is_dirty() && !doc.blocks_file_save()
                {
                    doc.pending_save = true;
                    doc.autosave_due_ms = None;
                }
            }
            self.execute_pending_work(now_ms)
        } else {
            for doc in self.documents.values_mut() {
                if doc.is_session() {
                    continue;
                }
                doc.autosave_due_ms = None;
                doc.pending_save = false;
                if doc.can_save() && doc.is_dirty() {
                    doc.recovery_due_ms = Some(now_ms);
                }
            }
            Vec::new()
        }
    }

    /// Register (or re-register) an open document with the autosave manager.
    pub fn register_document(&mut self, reg: DocumentRegistration) {
        let canonical_path = resolve_path(&expanduser(&reg.path));
        let workspace_root = reg.workspace_root.map(|p| resolve_path(&expanduser(&p)));
        let voice_project = reg.voice_project.map(|p| resolve_path(&expanduser(&p)));
        let mirror_path = reg.mirror_path.map(|p| resolve_path(&expanduser(&p)));
        let read_only =
            reg.read_only || (reg.session_id.is_none() && is_protected_voice_path(&canonical_path));

        let sha = if reg.sha256.is_empty() {
            sha256_text(&reg.content)
        } else {
            reg.sha256
        };

        let tracked = TrackedDocument {
            doc_id: reg.doc_id.clone(),
            title: reg.title,
            path: canonical_path,
            workspace_root,
            voice_project,
            session_id: reg.session_id,
            mirror_path,
            mirror_expected_sha256: reg.mirror_expected_sha256,
            content: reg.content,
            notes: reg.notes.unwrap_or_default(),
            read_only,
            generation: 0,
            saved_generation: 0,
            last_disk_sha256: sha,
            autosave_due_ms: None,
            recovery_due_ms: None,
            pending_save: false,
            pending_recovery: false,
            in_flight_generation: None,
            save_error: None,
            recovery_error: None,
            external_conflict: None,
            external_prev: None,
        };
        self.documents.insert(reg.doc_id, tracked);
    }

    /// Remove a closed document from tracking.
    pub fn unregister_document(&mut self, doc_id: &str) -> bool {
        self.documents.remove(doc_id).is_some()
    }

    /// Record an explicit external save (e.g. direct `save_file` call) so the
    /// tracked baseline stays synchronized and self-writes are suppressed.
    pub fn note_external_save(&mut self, doc_id: &str, content: &str, sha256: &str) {
        if let Some(doc) = self.documents.get_mut(doc_id) {
            doc.last_disk_sha256 = sha256.to_owned();
            if doc.content == content {
                doc.saved_generation = doc.generation;
                doc.autosave_due_ms = None;
                doc.recovery_due_ms = None;
                doc.pending_save = false;
                doc.pending_recovery = false;
            }
            doc.save_error = None;
            doc.external_conflict = None;
            let _ = clear_recovery(
                &self.recovery_dir,
                &self.lock_dir,
                &doc.path,
                doc.is_session(),
            );
        }
    }

    /// Record an explicit `save_file` completion by file path so any matching
    /// tracked document updates its SHA-256 baseline and clears recovery state.
    pub fn note_external_save_by_path(&mut self, path: &Path, content: &str, sha256: &str) {
        let resolved = resolve_path(&expanduser(path));
        let ids: Vec<String> = self
            .documents
            .values()
            .filter(|doc| doc.watches_path(&resolved))
            .map(|doc| doc.doc_id.clone())
            .collect();
        for doc_id in ids {
            self.note_external_save(&doc_id, content, sha256);
        }
    }

    /// Mark an in-flight write started for `doc_id` (used to test and enforce
    /// edit-during-save and watcher deferral invariants).
    pub fn begin_in_flight_save(&mut self, doc_id: &str) -> Option<u64> {
        let doc = self.documents.get_mut(doc_id)?;
        doc.in_flight_generation = Some(doc.generation);
        doc.in_flight_generation
    }

    /// Record a document edit and schedule autosave (800 ms for sessions,
    /// 1500 ms for workspace files) or recovery (1500 ms in manual-save or
    /// conflict-blocked mode).
    pub fn document_changed(
        &mut self,
        doc_id: &str,
        content: String,
        notes: Option<String>,
        now_ms: u64,
    ) -> Result<DocumentChangeAck, StudioError> {
        let Some(doc) = self.documents.get_mut(doc_id) else {
            return Err(StudioError::not_found(format!(
                "Document not registered: {doc_id}"
            )));
        };

        if !doc.can_save() {
            return Ok(DocumentChangeAck {
                doc_id: doc.doc_id.clone(),
                accepted: false,
                generation: doc.generation,
                dirty: doc.is_dirty(),
                autosave_delay_ms: None,
                recovery_delay_ms: None,
            });
        }

        doc.content = content;
        if let Some(next_notes) = notes {
            doc.notes = next_notes;
        }
        doc.generation += 1;
        doc.save_error = None;

        let delay_ms = doc.autosave_delay_ms();
        let mut scheduled_autosave = None;
        let mut scheduled_recovery = None;

        if doc.is_session() || self.autosave_workspace_files {
            if doc.blocks_file_save() {
                doc.autosave_due_ms = None;
                doc.pending_save = false;
                doc.recovery_due_ms = Some(now_ms.saturating_add(FILE_AUTOSAVE_DELAY_MS));
                scheduled_recovery = Some(FILE_AUTOSAVE_DELAY_MS);
            } else if doc.in_flight_generation.is_some() {
                doc.pending_save = true;
                doc.autosave_due_ms = None;
            } else {
                doc.autosave_due_ms = Some(now_ms.saturating_add(delay_ms));
                scheduled_autosave = Some(delay_ms);
            }
        } else {
            doc.autosave_due_ms = None;
            doc.recovery_due_ms = Some(now_ms.saturating_add(FILE_AUTOSAVE_DELAY_MS));
            scheduled_recovery = Some(FILE_AUTOSAVE_DELAY_MS);
        }

        Ok(DocumentChangeAck {
            doc_id: doc.doc_id.clone(),
            accepted: true,
            generation: doc.generation,
            dirty: doc.is_dirty(),
            autosave_delay_ms: scheduled_autosave,
            recovery_delay_ms: scheduled_recovery,
        })
    }

    /// Earliest upcoming autosave or recovery deadline (in monotonic ms), if any.
    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let mut earliest: Option<u64> = None;
        for doc in self.documents.values() {
            if !doc.can_save() || !doc.is_dirty() {
                continue;
            }
            if !doc.blocks_file_save()
                && (doc.is_session() || self.autosave_workspace_files)
                && let Some(due) = doc.autosave_due_ms
            {
                earliest = Some(earliest.map_or(due, |e| e.min(due)));
            }
            if let Some(due) = doc.recovery_due_ms {
                earliest = Some(earliest.map_or(due, |e| e.min(due)));
            }
        }
        earliest
    }

    /// Execute any autosave or recovery writes whose deadlines have elapsed at `now_ms`.
    ///
    /// Both deadlines are polled independently so every deadline that
    /// [`Self::next_deadline_ms`] reports is always consumed: an `else if` here
    /// would leave a stale recovery deadline armed forever and spin the timer loop.
    pub fn poll_due(&mut self, now_ms: u64) -> Vec<StudioEvent> {
        let autosave_files = self.autosave_workspace_files;
        for doc in self.documents.values_mut() {
            if !doc.can_save() || !doc.is_dirty() {
                continue;
            }
            if (doc.is_session() || autosave_files)
                && !doc.blocks_file_save()
                && let Some(due) = doc.autosave_due_ms
                && now_ms >= due
            {
                doc.pending_save = true;
                doc.autosave_due_ms = None;
            }
            if let Some(due) = doc.recovery_due_ms
                && now_ms >= due
            {
                doc.pending_recovery = true;
                doc.recovery_due_ms = None;
            }
        }
        self.execute_pending_work(now_ms)
    }

    /// Flush all dirty documents immediately (on focus loss, tab switch, close request, or manual save).
    ///
    /// Mirrors `editor/src/state/autosave.rs::{flush_autosave_buffers, drain_autosave_work,
    /// on_application_quit, write_quit_recovery}`:
    /// - Sessions and autosave-enabled non-conflicted files are saved atomically under `File::lock`.
    /// - Manual-save files and conflict-blocked dirty files receive recovery copies.
    /// - On `FlushReason::CloseRequested`, any document that remains dirty after flushing
    ///   (due to conflict or write error) gets a quit-recovery copy and sets `blocked_close = true`
    ///   so unsaved work is never silently discarded.
    pub fn flush_all(&mut self, reason: FlushReason, now_ms: u64) -> FlushReport {
        let autosave_files = self.autosave_workspace_files;
        for doc in self.documents.values_mut() {
            if !doc.can_save() || !doc.is_dirty() {
                continue;
            }
            if doc.is_session() || (autosave_files && !doc.blocks_file_save()) {
                doc.pending_save = true;
                doc.autosave_due_ms = None;
            } else {
                doc.pending_recovery = true;
                doc.recovery_due_ms = None;
            }
        }

        let mut events = self.execute_pending_work(now_ms);
        let mut saved_doc_ids = Vec::new();
        let mut recovery_doc_ids = Vec::new();
        let mut failed_doc_ids = Vec::new();

        for event in &events {
            match event {
                StudioEvent::Saved { doc_id, .. } => saved_doc_ids.push(doc_id.clone()),
                StudioEvent::RecoveryWritten { doc_id, .. } => {
                    recovery_doc_ids.push(doc_id.clone())
                }
                StudioEvent::SaveFailed { doc_id, .. }
                | StudioEvent::RecoveryFailed { doc_id, .. } => {
                    failed_doc_ids.push(doc_id.clone());
                }
                _ => {}
            }
        }

        let mut blocked_close = false;
        if reason == FlushReason::CloseRequested {
            // Check if any editable doc is still dirty (conflict-blocked, manual-save unsaved,
            // or save error) and ensure a quit-recovery copy is safely written for every one.
            let still_dirty: Vec<String> = self
                .documents
                .values()
                .filter(|doc| {
                    doc.save_error.is_some()
                        || (doc.is_dirty() && (doc.blocks_file_save() || !autosave_files))
                })
                .map(|doc| doc.doc_id.clone())
                .collect();

            if !still_dirty.is_empty() {
                blocked_close = true;
                for doc_id in still_dirty {
                    if !recovery_doc_ids.contains(&doc_id)
                        && let Some(ev) = self.write_recovery_for(&doc_id)
                    {
                        match &ev {
                            StudioEvent::RecoveryWritten { doc_id, .. } => {
                                recovery_doc_ids.push(doc_id.clone());
                            }
                            StudioEvent::RecoveryFailed { doc_id, .. } => {
                                failed_doc_ids.push(doc_id.clone());
                            }
                            _ => {}
                        }
                        events.push(ev);
                    }
                    if self
                        .documents
                        .get(&doc_id)
                        .is_some_and(|d| d.save_error.is_some() || d.blocks_file_save())
                        && !failed_doc_ids.contains(&doc_id)
                    {
                        failed_doc_ids.push(doc_id);
                    }
                }
            }
        }

        FlushReport {
            reason,
            saved_doc_ids,
            recovery_doc_ids,
            failed_doc_ids,
            blocked_close,
            events,
        }
    }

    /// Observe a debounced batch from `WorkspaceWatcher`, performing generation
    /// gating, in-flight write deferral, self-write SHA-256 suppression, clean
    /// reload, and dirty external-conflict detection (`editor/src/state/watching.rs`).
    pub fn apply_watch_batch(&mut self, batch: WatchBatch) -> Vec<StudioEvent> {
        if batch.generation != self.watch_generation {
            return Vec::new();
        }

        let mut events = Vec::new();
        if batch.tree_changed || batch.voice_data_changed {
            events.push(StudioEvent::WorkspaceChanged {
                generation: batch.generation,
                tree_changed: batch.tree_changed,
                voice_data_changed: batch.voice_data_changed,
            });
        }

        for path in batch.modified_files {
            let resolved = path.canonicalize().unwrap_or_else(|_| resolve_path(&path));
            let in_flight = self
                .documents
                .values()
                .any(|doc| doc.in_flight_generation.is_some() && doc.watches_path(&resolved));
            if in_flight {
                self.deferred_watch_paths.insert(resolved);
                continue;
            }
            events.extend(self.observe_disk_path(&resolved));
        }

        events
    }

    /// Process any watcher paths that were deferred while a save was in flight.
    pub fn drain_deferred_watch_paths(&mut self) -> Vec<StudioEvent> {
        let mut events = Vec::new();
        let pending: Vec<PathBuf> = self.deferred_watch_paths.iter().cloned().collect();
        self.deferred_watch_paths.clear();

        for path in pending {
            let still_busy = self
                .documents
                .values()
                .any(|doc| doc.in_flight_generation.is_some() && doc.watches_path(&path));
            if still_busy {
                self.deferred_watch_paths.insert(path);
                continue;
            }
            events.extend(self.observe_disk_path(&path));
        }
        events
    }

    /// Check whether a recovery copy exists for `path`.
    pub fn check_recovery(
        &self,
        path: &Path,
        is_session: bool,
    ) -> Result<Option<RecoveryEntry>, StudioError> {
        read_recovery(&self.recovery_dir, path, is_session)
    }

    /// Delete any recovery copy for `path`.
    pub fn clear_recovery(&self, path: &Path, is_session: bool) -> Result<bool, StudioError> {
        clear_recovery(&self.recovery_dir, &self.lock_dir, path, is_session)
    }

    /// Resolve an active external conflict (`KeepMine`, `ReloadFromDisk`, or `Compare`).
    pub fn resolve_conflict(
        &mut self,
        doc_id: &str,
        resolution: ConflictResolution,
        now_ms: u64,
    ) -> Result<(ConflictResolveResult, Vec<StudioEvent>), StudioError> {
        let Some(doc) = self.documents.get(doc_id) else {
            return Err(StudioError::not_found(format!(
                "Document not registered: {doc_id}"
            )));
        };
        let Some(conflict) = doc.external_conflict.clone() else {
            return Err(StudioError::invalid_input(format!(
                "No active external conflict for {doc_id}"
            )));
        };

        match resolution {
            ConflictResolution::Compare => Ok((
                ConflictResolveResult {
                    doc_id: doc.doc_id.clone(),
                    resolution,
                    content: doc.content.clone(),
                    sha256: doc.last_disk_sha256.clone(),
                    local_content: Some(doc.content.clone()),
                    disk_content: Some(conflict.disk_content),
                    dirty: doc.is_dirty(),
                    saved: false,
                },
                Vec::new(),
            )),
            ConflictResolution::KeepMine => {
                let doc = self.documents.get_mut(doc_id).unwrap();
                if !doc.is_dirty() {
                    doc.generation += 1;
                }
                doc.external_conflict = None;
                doc.save_error = None;
                doc.last_disk_sha256 = conflict.disk_sha256.clone();
                if doc.mirror_path.as_deref() == Some(Path::new(&conflict.path)) {
                    doc.mirror_expected_sha256 = Some(conflict.disk_sha256.clone());
                }
                let path_str = doc.path.to_string_lossy().into_owned();
                let mut events = vec![StudioEvent::ConflictCleared {
                    doc_id: doc.doc_id.clone(),
                    path: path_str,
                }];

                // Immediately attempt to save the user's kept version against the
                // acknowledged disk hash; if another external edit raced in between,
                // conflict detection catches it cleanly without overwriting.
                let mut saved = false;
                if doc.can_save() {
                    doc.pending_save = true;
                    doc.autosave_due_ms = None;
                    let save_events = self.execute_pending_work(now_ms);
                    saved = save_events.iter().any(
                        |ev| matches!(ev, StudioEvent::Saved { doc_id: id, .. } if id == doc_id),
                    );
                    events.extend(save_events);
                }

                let doc = self.documents.get(doc_id).unwrap();
                Ok((
                    ConflictResolveResult {
                        doc_id: doc.doc_id.clone(),
                        resolution,
                        content: doc.content.clone(),
                        sha256: doc.last_disk_sha256.clone(),
                        local_content: None,
                        disk_content: None,
                        dirty: doc.is_dirty(),
                        saved,
                    },
                    events,
                ))
            }
            ConflictResolution::ReloadFromDisk => {
                let doc = self.documents.get_mut(doc_id).unwrap();
                doc.external_prev = Some(std::mem::replace(
                    &mut doc.content,
                    conflict.disk_content.clone(),
                ));
                doc.external_conflict = None;
                doc.save_error = None;
                doc.generation += 1;
                doc.saved_generation = doc.generation;
                doc.autosave_due_ms = None;
                doc.recovery_due_ms = None;
                doc.pending_save = false;
                doc.pending_recovery = false;
                doc.last_disk_sha256 = conflict.disk_sha256.clone();
                if doc.mirror_path.as_deref() == Some(Path::new(&conflict.path)) {
                    doc.mirror_expected_sha256 = Some(conflict.disk_sha256.clone());
                }
                let doc_path = doc.path.clone();
                let is_session = doc.is_session();
                let content = doc.content.clone();
                let sha256 = doc.last_disk_sha256.clone();
                let _ = clear_recovery(&self.recovery_dir, &self.lock_dir, &doc_path, is_session);

                let events = vec![StudioEvent::ConflictCleared {
                    doc_id: doc_id.to_owned(),
                    path: doc_path.to_string_lossy().into_owned(),
                }];

                Ok((
                    ConflictResolveResult {
                        doc_id: doc_id.to_owned(),
                        resolution,
                        content,
                        sha256,
                        local_content: None,
                        disk_content: None,
                        dirty: false,
                        saved: false,
                    },
                    events,
                ))
            }
        }
    }

    /// Finish an explicit in-flight save test or execute all queued saves/recoveries.
    fn execute_pending_work(&mut self, now_ms: u64) -> Vec<StudioEvent> {
        let mut events = Vec::new();
        let ids: Vec<String> = self.documents.keys().cloned().collect();

        for doc_id in ids {
            let needs_save = self
                .documents
                .get(&doc_id)
                .is_some_and(|d| d.pending_save && d.can_save() && !d.blocks_file_save());
            if needs_save {
                events.extend(self.execute_save_for(&doc_id, now_ms));
                continue;
            }
            let needs_recovery = self
                .documents
                .get(&doc_id)
                .is_some_and(|d| d.pending_recovery && d.can_save() && d.is_dirty());
            if needs_recovery && let Some(ev) = self.write_recovery_for(&doc_id) {
                events.push(ev);
            }
        }

        events.extend(self.drain_deferred_watch_paths());
        events
    }

    fn execute_save_for(&mut self, doc_id: &str, now_ms: u64) -> Vec<StudioEvent> {
        let Some(doc) = self.documents.get_mut(doc_id) else {
            return Vec::new();
        };
        doc.pending_save = false;
        doc.autosave_due_ms = None;
        doc.recovery_due_ms = None;
        doc.pending_recovery = false;

        let target_gen = doc.generation;
        doc.in_flight_generation = Some(target_gen);

        let is_session = doc.is_session();
        let path = doc.path.clone();
        let title = doc.title.clone();
        let content = doc.content.clone();
        let notes = doc.notes.clone();
        let expected_sha = doc.last_disk_sha256.clone();
        let workspace_root = doc.workspace_root.clone();
        let voice_project = doc.voice_project.clone();
        let session_id = doc.session_id.clone();
        let mirror_path = doc.mirror_path.clone();
        let mirror_expected_sha = doc.mirror_expected_sha256.clone();

        let outcome = if is_session {
            self.write_session_locked(
                voice_project.as_deref().unwrap(),
                session_id.as_deref().unwrap(),
                &path,
                &content,
                &notes,
                mirror_path.as_deref(),
                mirror_expected_sha.as_deref(),
                workspace_root.as_deref(),
            )
        } else {
            save_file_with_lock_dir(
                &SaveFileRequest {
                    path: path.clone(),
                    content: content.clone(),
                    expected_sha256: Some(expected_sha.clone()),
                    workspace_root,
                    force: false,
                },
                &self.lock_dir,
            )
            .map(|resp| (resp.sha256, resp.bytes_written, false, None))
        };

        let mut events = Vec::new();
        let Some(doc) = self.documents.get_mut(doc_id) else {
            return events;
        };
        doc.in_flight_generation = None;

        match outcome {
            Ok((sha256, bytes_written, mirrored, warning)) => {
                if target_gen >= doc.saved_generation {
                    doc.saved_generation = target_gen;
                    doc.last_disk_sha256 = sha256.clone();
                    if mirrored {
                        doc.mirror_expected_sha256 = Some(sha256.clone());
                    }
                    doc.save_error = None;
                    doc.external_conflict = None;
                    let _ = clear_recovery(&self.recovery_dir, &self.lock_dir, &path, is_session);
                }
                events.push(StudioEvent::Saved {
                    doc_id: doc_id.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    generation: target_gen,
                    sha256,
                    bytes_written,
                    mirrored,
                    warning,
                });
            }
            Err(error) => {
                doc.save_error = Some(error.to_string());
                if let StudioError::Conflict {
                    expected_sha256,
                    actual_sha256,
                    ..
                } = &error
                {
                    let disk_content = fs::read_to_string(&path).unwrap_or_default();
                    let conflict = ExternalConflictInfo {
                        doc_id: doc_id.to_owned(),
                        path: path.to_string_lossy().into_owned(),
                        title,
                        local_content: content,
                        disk_content,
                        expected_sha256: expected_sha256.clone(),
                        disk_sha256: actual_sha256.clone(),
                    };
                    doc.external_conflict = Some(conflict.clone());
                    doc.recovery_due_ms = Some(now_ms.saturating_add(FILE_AUTOSAVE_DELAY_MS));
                    events.push(StudioEvent::ExternalConflict { conflict });
                }
                events.push(StudioEvent::SaveFailed {
                    doc_id: doc_id.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    generation: target_gen,
                    error,
                });
            }
        }

        events
    }

    #[allow(clippy::too_many_arguments)]
    fn write_session_locked(
        &self,
        project: &Path,
        session_id: &str,
        after_path: &Path,
        after: &str,
        notes: &str,
        mirror_path: Option<&Path>,
        mirror_expected_sha: Option<&str>,
        workspace_root: Option<&Path>,
    ) -> Result<(String, usize, bool, Option<String>), StudioError> {
        let session_dir = after_path.parent().unwrap_or(project);
        with_path_lock(&self.lock_dir, session_dir, || {
            snapshot_session(project, session_id, after, notes)?;
            Ok(())
        })?;

        let sha256 = sha256_text(after);
        let bytes_written = after.len();

        // Fail-safe mirror write (`editor/AGENTS.md`): never silently overwrite a
        // diverged or out-of-workspace mirror; fall back to local session copy.
        let (mirrored, warning) = if let Some(mirror) = mirror_path {
            if let Some(root) = workspace_root
                && !is_contained_in(root, mirror)
            {
                (
                    false,
                    Some("Linked draft is outside the workspace; saved session copy only.".into()),
                )
            } else if is_protected_voice_path(mirror) {
                (
                    false,
                    Some("Linked draft is protected; saved session copy only.".into()),
                )
            } else if let Some(expected) = mirror_expected_sha.filter(|s| !s.is_empty()) {
                match save_file_with_lock_dir(
                    &SaveFileRequest {
                        path: mirror.to_path_buf(),
                        content: after.to_owned(),
                        expected_sha256: Some(expected.to_owned()),
                        workspace_root: workspace_root.map(Path::to_path_buf),
                        force: false,
                    },
                    &self.lock_dir,
                ) {
                    Ok(_) => (true, None),
                    Err(StudioError::Conflict { .. }) => (
                        false,
                        Some("Linked draft changed on disk; saved session copy only.".into()),
                    ),
                    Err(err) => (
                        false,
                        Some(format!(
                            "Could not mirror to linked draft ({err}); saved session copy only."
                        )),
                    ),
                }
            } else {
                (
                    false,
                    Some(
                        "Linked draft has no known sync baseline; saved session copy only.".into(),
                    ),
                )
            }
        } else {
            (false, None)
        };

        Ok((sha256, bytes_written, mirrored, warning))
    }

    fn write_recovery_for(&mut self, doc_id: &str) -> Option<StudioEvent> {
        let doc = self.documents.get_mut(doc_id)?;
        doc.pending_recovery = false;
        doc.recovery_due_ms = None;

        let path = doc.path.clone();
        let is_session = doc.is_session();
        let content = doc.content.clone();
        let notes = doc.notes.clone();

        match write_recovery(
            &self.recovery_dir,
            &self.lock_dir,
            &path,
            is_session,
            &content,
            is_session.then_some(notes.as_str()),
        ) {
            Ok(recovery_path) => {
                doc.recovery_error = None;
                Some(StudioEvent::RecoveryWritten {
                    doc_id: doc_id.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    recovery_path: recovery_path.to_string_lossy().into_owned(),
                })
            }
            Err(err) => {
                let message = err.to_string();
                doc.recovery_error = Some(message.clone());
                Some(StudioEvent::RecoveryFailed {
                    doc_id: doc_id.to_owned(),
                    path: path.to_string_lossy().into_owned(),
                    message,
                })
            }
        }
    }

    fn observe_disk_path(&mut self, path: &Path) -> Vec<StudioEvent> {
        let watching_ids: Vec<String> = self
            .documents
            .values()
            .filter(|doc| doc.watches_path(path))
            .map(|doc| doc.doc_id.clone())
            .collect();
        if watching_ids.is_empty() {
            return Vec::new();
        }

        let Ok(disk_text) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let disk_sha256 = sha256_text(&disk_text);
        let path_str = path.to_string_lossy().into_owned();

        let mut events = Vec::new();
        for doc_id in watching_ids {
            let Some(doc) = self.documents.get_mut(&doc_id) else {
                continue;
            };
            let is_mirror = doc.mirror_path.as_deref() == Some(path);
            let same = doc.last_disk_sha256 == disk_sha256
                || (is_mirror
                    && doc
                        .mirror_expected_sha256
                        .as_deref()
                        .is_some_and(|sha| sha == disk_sha256));

            if same {
                if doc
                    .external_conflict
                    .as_ref()
                    .is_some_and(|c| c.path == path_str)
                {
                    doc.external_conflict = None;
                    doc.save_error = None;
                    events.push(StudioEvent::ConflictCleared {
                        doc_id: doc.doc_id.clone(),
                        path: path_str.clone(),
                    });
                }
                continue;
            }

            if doc
                .external_conflict
                .as_ref()
                .is_some_and(|c| c.path == path_str && c.disk_sha256 == disk_sha256)
            {
                continue;
            }

            if doc.is_dirty() {
                let conflict = ExternalConflictInfo {
                    doc_id: doc.doc_id.clone(),
                    path: path_str.clone(),
                    title: doc.title.clone(),
                    local_content: doc.content.clone(),
                    disk_content: disk_text.clone(),
                    expected_sha256: doc.last_disk_sha256.clone(),
                    disk_sha256: disk_sha256.clone(),
                };
                doc.external_conflict = Some(conflict.clone());
                if !doc.is_session() {
                    doc.pending_save = false;
                    doc.autosave_due_ms = None;
                }
                events.push(StudioEvent::ExternalConflict { conflict });
            } else {
                let previous_content = std::mem::replace(&mut doc.content, disk_text.clone());
                doc.external_prev = Some(previous_content.clone());
                doc.external_conflict = None;
                doc.save_error = None;
                doc.generation += 1;
                doc.saved_generation = doc.generation;
                doc.last_disk_sha256 = disk_sha256.clone();
                if is_mirror {
                    doc.mirror_expected_sha256 = Some(disk_sha256.clone());
                }
                let doc_path = doc.path.clone();
                let is_session = doc.is_session();
                let _ = clear_recovery(&self.recovery_dir, &self.lock_dir, &doc_path, is_session);
                events.push(StudioEvent::CleanReload {
                    doc_id: doc.doc_id.clone(),
                    path: path_str.clone(),
                    content: disk_text.clone(),
                    sha256: disk_sha256.clone(),
                    previous_content,
                });
            }
        }
        events
    }
}
