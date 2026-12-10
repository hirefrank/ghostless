use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use ghostless_core::io::sha256_text;
use ghostless_core::project::init_project;
use ghostless_core::sessions::start_session;
use ghostless_studio::{
    AutosaveManager, ConflictResolution, DocumentRegistration, FILE_AUTOSAVE_DELAY_MS, FlushReason,
    SESSION_AUTOSAVE_DELAY_MS, StudioError, StudioEvent, StudioService, WatchBatch, write_recovery,
};
use tempfile::TempDir;

fn setup_dirs(tmp: &TempDir) -> (PathBuf, PathBuf, PathBuf) {
    let workspace = tmp.path().join("writing");
    let recovery = tmp.path().join("home/recovery");
    let locks = tmp.path().join("home/locks");
    fs::create_dir_all(&workspace).unwrap();
    (workspace.canonicalize().unwrap(), recovery, locks)
}

fn register_workspace_file(
    mgr: &mut AutosaveManager,
    workspace: &Path,
    path: &Path,
    content: &str,
) -> String {
    let doc_id = format!("file:{}", path.display());
    mgr.register_document(DocumentRegistration {
        doc_id: doc_id.clone(),
        path: path.to_path_buf(),
        title: path.file_name().unwrap().to_string_lossy().into_owned(),
        content: content.to_owned(),
        sha256: sha256_text(content),
        read_only: false,
        workspace_root: Some(workspace.to_path_buf()),
        voice_project: None,
        session_id: None,
        notes: None,
        mirror_path: None,
        mirror_expected_sha256: None,
    });
    doc_id
}

#[test]
fn workspace_file_autosave_honors_1500ms_debounce_resets_and_clears_recovery() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("essay.md");
    fs::write(&draft, "Initial draft.\n").unwrap();

    // Seed a stale recovery copy to verify autosave clears it on success.
    write_recovery(&recovery, &locks, &draft, false, "Old recovery\n", None).unwrap();

    let mut mgr = AutosaveManager::new(recovery.clone(), locks);
    let doc_id = register_workspace_file(&mut mgr, &workspace, &draft, "Initial draft.\n");

    let ack1 = mgr
        .document_changed(&doc_id, "First edit.\n".into(), None, 1_000)
        .unwrap();
    assert!(ack1.accepted);
    assert!(ack1.dirty);
    assert_eq!(ack1.autosave_delay_ms, Some(FILE_AUTOSAVE_DELAY_MS));
    assert_eq!(FILE_AUTOSAVE_DELAY_MS, 1_500);
    assert_eq!(mgr.next_deadline_ms(), Some(2_500));

    // Not due yet at 2_499 ms.
    assert!(mgr.poll_due(2_499).is_empty());
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Initial draft.\n");

    // Another keystroke at 2_000 ms resets the 1.5 s timer to 3_500 ms.
    let ack2 = mgr
        .document_changed(&doc_id, "Second edit — café.\n".into(), None, 2_000)
        .unwrap();
    assert_eq!(ack2.generation, 2);
    assert_eq!(mgr.next_deadline_ms(), Some(3_500));
    assert!(mgr.poll_due(3_499).is_empty());

    // Fires at exact deadline 3_500 ms.
    let events = mgr.poll_due(3_500);
    assert_eq!(events.len(), 1);
    match &events[0] {
        StudioEvent::Saved {
            doc_id: saved_id,
            generation,
            sha256,
            ..
        } => {
            assert_eq!(saved_id, &doc_id);
            assert_eq!(*generation, 2);
            assert_eq!(sha256, &sha256_text("Second edit — café.\n"));
        }
        other => panic!("expected Saved event, got {other:?}"),
    }
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Second edit — café.\n");
    assert!(!mgr.get_document(&doc_id).unwrap().is_dirty());
    assert_eq!(mgr.next_deadline_ms(), None);
    assert_eq!(mgr.check_recovery(&draft, false).unwrap(), None);
}

#[test]
fn session_autosave_honors_800ms_timing_and_fails_safe_on_diverged_mirror() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let voice = workspace.join("voice");
    init_project(&voice, false, false).unwrap();

    let linked_draft = workspace.join("draft.md");
    fs::write(&linked_draft, "Original draft text with enough words.\n").unwrap();

    let started = start_session(&voice, &linked_draft, None, "ai-first", &[]).unwrap();
    let session_id = started["id"].as_str().unwrap().to_string();
    let after_path = voice.join("sessions").join(&session_id).join("after.md");
    let notes_path = voice.join("sessions").join(&session_id).join("notes.md");

    let mut mgr = AutosaveManager::new(recovery, locks);
    let doc_id = format!("session:{}::{session_id}", voice.display());
    mgr.register_document(DocumentRegistration {
        doc_id: doc_id.clone(),
        path: after_path.clone(),
        title: "draft.md".into(),
        content: "Original draft text with enough words.\n".into(),
        sha256: sha256_text("Original draft text with enough words.\n"),
        read_only: false,
        workspace_root: Some(workspace.clone()),
        voice_project: Some(voice.clone()),
        session_id: Some(session_id.clone()),
        notes: Some(String::new()),
        mirror_path: Some(linked_draft.clone()),
        mirror_expected_sha256: Some(sha256_text("Original draft text with enough words.\n")),
    });

    let ack = mgr
        .document_changed(
            &doc_id,
            "Sharper opening sentence.\n".into(),
            Some("Cut throat-clearing.".into()),
            500,
        )
        .unwrap();
    assert_eq!(ack.autosave_delay_ms, Some(SESSION_AUTOSAVE_DELAY_MS));
    assert_eq!(SESSION_AUTOSAVE_DELAY_MS, 800);
    assert_eq!(mgr.next_deadline_ms(), Some(1_300));

    assert!(mgr.poll_due(1_299).is_empty());
    let events = mgr.poll_due(1_300);
    assert_eq!(events.len(), 1);
    match &events[0] {
        StudioEvent::Saved {
            mirrored, warning, ..
        } => {
            assert!(*mirrored, "expected linked mirror write to succeed");
            assert_eq!(*warning, None);
        }
        other => panic!("expected Saved event, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(&after_path).unwrap(),
        "Sharper opening sentence.\n"
    );
    assert_eq!(
        fs::read_to_string(&notes_path).unwrap(),
        "Cut throat-clearing."
    );
    assert_eq!(
        fs::read_to_string(&linked_draft).unwrap(),
        "Sharper opening sentence.\n"
    );

    // External tool modifies linked workspace draft; session autosave must NOT
    // overwrite the diverged mirror, falling back safely to the local session copy.
    fs::write(&linked_draft, "External CLI edit.\n").unwrap();
    mgr.document_changed(&doc_id, "Second studio edit.\n".into(), None, 2_000)
        .unwrap();
    let events2 = mgr.poll_due(2_800);
    assert_eq!(events2.len(), 1);
    match &events2[0] {
        StudioEvent::Saved {
            mirrored, warning, ..
        } => {
            assert!(!*mirrored, "diverged mirror must not be overwritten");
            assert!(
                warning
                    .as_deref()
                    .is_some_and(|w| w.contains("changed on disk")),
                "expected mirror skip warning, got {warning:?}"
            );
        }
        other => panic!("expected Saved event, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(&after_path).unwrap(),
        "Second studio edit.\n"
    );
    assert_eq!(
        fs::read_to_string(&linked_draft).unwrap(),
        "External CLI edit.\n"
    );
}

#[test]
fn manual_save_mode_writes_recovery_at_1500ms_and_flushes_on_reenable() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("manual.md");
    fs::write(&draft, "Disk baseline.\n").unwrap();

    let mut mgr = AutosaveManager::new(recovery, locks);
    let doc_id = register_workspace_file(&mut mgr, &workspace, &draft, "Disk baseline.\n");

    mgr.set_autosave_workspace_files(false, 100);
    let ack = mgr
        .document_changed(&doc_id, "Local unsaved edit.\n".into(), None, 1_000)
        .unwrap();
    assert_eq!(ack.autosave_delay_ms, None);
    assert_eq!(ack.recovery_delay_ms, Some(FILE_AUTOSAVE_DELAY_MS));

    assert!(mgr.poll_due(2_499).is_empty());
    let events = mgr.poll_due(2_500);
    assert!(matches!(
        events.as_slice(),
        [StudioEvent::RecoveryWritten { .. }]
    ));
    // Disk file remains untouched; recovery file holds the unsaved edit.
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Disk baseline.\n");
    let rec = mgr
        .check_recovery(&draft, false)
        .unwrap()
        .expect("recovery entry");
    assert_eq!(rec.content, "Local unsaved edit.\n");
    assert!(mgr.get_document(&doc_id).unwrap().is_dirty());

    // Re-enabling workspace autosave immediately flushes to disk and clears recovery.
    let flush_events = mgr.set_autosave_workspace_files(true, 3_000);
    assert!(matches!(
        flush_events.as_slice(),
        [StudioEvent::Saved { .. }]
    ));
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Local unsaved edit.\n");
    assert_eq!(mgr.check_recovery(&draft, false).unwrap(), None);
}

#[test]
fn flush_on_focus_loss_and_close_requested_protects_dirty_and_conflicted_buffers() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("focus.md");
    fs::write(&draft, "Start.\n").unwrap();

    let mut mgr = AutosaveManager::new(recovery, locks);
    let doc_id = register_workspace_file(&mut mgr, &workspace, &draft, "Start.\n");

    // 1. Focus loss flushes immediately before 1.5 s elapses.
    mgr.document_changed(&doc_id, "Blurred edit.\n".into(), None, 100)
        .unwrap();
    let report = mgr.flush_all(FlushReason::FocusLoss, 200);
    assert_eq!(report.saved_doc_ids, vec![doc_id.clone()]);
    assert!(!report.blocked_close);
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Blurred edit.\n");

    // 2. Clean CloseRequested flushes dirty edit and allows closing.
    mgr.document_changed(&doc_id, "Before close.\n".into(), None, 300)
        .unwrap();
    let close_ok = mgr.flush_all(FlushReason::CloseRequested, 400);
    assert_eq!(close_ok.saved_doc_ids, vec![doc_id.clone()]);
    assert!(!close_ok.blocked_close);
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Before close.\n");

    // 3. Conflicted CloseRequested writes a quit-recovery copy and blocks close!
    mgr.document_changed(&doc_id, "Conflicted unsaved.\n".into(), None, 500)
        .unwrap();
    fs::write(&draft, "External agent wrote here.\n").unwrap();

    let close_blocked = mgr.flush_all(FlushReason::CloseRequested, 600);
    assert!(close_blocked.blocked_close);
    assert!(close_blocked.failed_doc_ids.contains(&doc_id));
    assert!(close_blocked.recovery_doc_ids.contains(&doc_id));
    assert!(
        close_blocked
            .events
            .iter()
            .any(|ev| matches!(ev, StudioEvent::ExternalConflict { .. }))
    );
    assert!(close_blocked.events.iter().any(|ev| matches!(
        ev,
        StudioEvent::SaveFailed {
            error: StudioError::Conflict { .. },
            ..
        }
    )));
    // Original external file was NOT overwritten, and quit recovery preserved local text.
    assert_eq!(
        fs::read_to_string(&draft).unwrap(),
        "External agent wrote here.\n"
    );
    let recovered = mgr
        .check_recovery(&draft, false)
        .unwrap()
        .expect("quit recovery copy must exist");
    assert_eq!(recovered.content, "Conflicted unsaved.\n");
}

#[test]
fn watcher_defers_in_flight_writes_suppresses_self_hash_and_detects_clean_and_dirty_changes() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("watch.md");
    fs::write(&draft, "Café original.\n").unwrap();

    let mut mgr = AutosaveManager::new(recovery, locks);
    let watch_gen = mgr.next_watch_generation();
    let doc_id = register_workspace_file(&mut mgr, &workspace, &draft, "Café original.\n");

    // Stale generation batches are dropped unconditionally.
    fs::write(&draft, "Should be ignored by stale batch.\n").unwrap();
    let stale_events = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen.wrapping_add(1),
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert!(stale_events.is_empty());

    // Restore original and simulate an in-flight write: watcher defers, then suppresses its own hash.
    fs::write(&draft, "Café original.\n").unwrap();
    mgr.document_changed(&doc_id, "Saved by studio.\n".into(), None, 100)
        .unwrap();
    mgr.begin_in_flight_save(&doc_id);
    let deferred = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert!(deferred.is_empty());

    // Now flush completes the write and drains deferred watch paths without false conflict.
    let flush = mgr.flush_all(FlushReason::Manual, 200);
    assert_eq!(flush.saved_doc_ids, vec![doc_id.clone()]);
    assert!(!flush.events.iter().any(|e| matches!(
        e,
        StudioEvent::ExternalConflict { .. } | StudioEvent::CleanReload { .. }
    )));

    // Clean external edit triggers CleanReload with previous content preserved.
    fs::write(&draft, "External clean update.\n").unwrap();
    let clean_events = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert_eq!(clean_events.len(), 1);
    match &clean_events[0] {
        StudioEvent::CleanReload {
            doc_id: id,
            content,
            previous_content,
            sha256,
            ..
        } => {
            assert_eq!(id, &doc_id);
            assert_eq!(content, "External clean update.\n");
            assert_eq!(previous_content, "Saved by studio.\n");
            assert_eq!(sha256, &sha256_text("External clean update.\n"));
        }
        other => panic!("expected CleanReload, got {other:?}"),
    }

    // Dirty external edit triggers ExternalConflict and blocks autosave.
    mgr.document_changed(&doc_id, "My local edit.\n".into(), None, 1_000)
        .unwrap();
    fs::write(&draft, "First external conflict.\n").unwrap();
    let conflict_events = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert_eq!(conflict_events.len(), 1);
    assert!(matches!(
        &conflict_events[0],
        StudioEvent::ExternalConflict { conflict }
            if conflict.local_content == "My local edit.\n"
                && conflict.disk_content == "First external conflict.\n"
    ));

    // Autosave poll must NOT overwrite the externally changed file while conflicted.
    assert!(mgr.poll_due(5_000).is_empty());
    assert_eq!(
        fs::read_to_string(&draft).unwrap(),
        "First external conflict.\n"
    );

    // Compare returns both sides without dismissing the conflict.
    let (cmp, cmp_events) = mgr
        .resolve_conflict(&doc_id, ConflictResolution::Compare, 5_100)
        .unwrap();
    assert!(cmp_events.is_empty());
    assert_eq!(cmp.local_content.as_deref(), Some("My local edit.\n"));
    assert_eq!(
        cmp.disk_content.as_deref(),
        Some("First external conflict.\n")
    );
    assert!(
        mgr.get_document(&doc_id)
            .unwrap()
            .external_conflict
            .is_some()
    );

    // Keep Mine acknowledges observed hash and saves local version cleanly.
    let (kept, keep_events) = mgr
        .resolve_conflict(&doc_id, ConflictResolution::KeepMine, 5_200)
        .unwrap();
    assert!(kept.saved);
    assert!(!kept.dirty);
    assert_eq!(fs::read_to_string(&draft).unwrap(), "My local edit.\n");
    assert!(
        keep_events
            .iter()
            .any(|e| matches!(e, StudioEvent::ConflictCleared { .. }))
    );
    assert!(
        keep_events
            .iter()
            .any(|e| matches!(e, StudioEvent::Saved { .. }))
    );

    // Trigger a second conflict and resolve via ReloadFromDisk.
    mgr.document_changed(&doc_id, "Discardable edit.\n".into(), None, 6_000)
        .unwrap();
    fs::write(&draft, "Second external version.\n").unwrap();
    let second_conflict = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert!(matches!(
        second_conflict.as_slice(),
        [StudioEvent::ExternalConflict { .. }]
    ));

    let (reloaded, reload_events) = mgr
        .resolve_conflict(&doc_id, ConflictResolution::ReloadFromDisk, 6_100)
        .unwrap();
    assert!(!reloaded.dirty);
    assert_eq!(reloaded.content, "Second external version.\n");
    assert_eq!(reloaded.sha256, sha256_text("Second external version.\n"));
    assert!(matches!(
        reload_events.as_slice(),
        [StudioEvent::ConflictCleared { .. }]
    ));
}

#[test]
fn protected_voice_file_rejects_edits_in_autosave_state() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let voice = workspace.join("voice");
    init_project(&voice, false, false).unwrap();
    let guide = voice.join("voice-guide.md");
    fs::write(&guide, "# Voice Guide\n").unwrap();

    let mut mgr = AutosaveManager::new(recovery, locks);
    let doc_id = register_workspace_file(&mut mgr, &workspace, &guide, "# Voice Guide\n");
    assert!(mgr.get_document(&doc_id).unwrap().read_only);

    let ack = mgr
        .document_changed(&doc_id, "Mutated guide\n".into(), None, 100)
        .unwrap();
    assert!(!ack.accepted);
    assert!(!ack.dirty);
    assert_eq!(mgr.next_deadline_ms(), None);
}

#[test]
fn studio_service_live_watcher_emits_external_conflict_and_resolves_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("live.md");
    fs::write(&draft, "Live initial.\n").unwrap();

    let (tx, rx) = mpsc::channel::<StudioEvent>();
    let service = StudioService::start_with_dirs(
        recovery,
        locks,
        Arc::new(move |event| {
            let _ = tx.send(event);
        }),
    );

    let watch_gen = service
        .start_watching_with_debounce(Some(workspace.clone()), None, Duration::from_millis(80))
        .unwrap();
    let wait = Duration::from_secs(5);
    // Drain initial WorkspaceChanged sync batch.
    let initial = rx.recv_timeout(wait).unwrap();
    assert!(matches!(
        initial,
        StudioEvent::WorkspaceChanged {
            generation,
            tree_changed: true,
            ..
        } if generation == watch_gen
    ));

    let doc_id = format!("file:{}", draft.display());
    service.register_document(DocumentRegistration {
        doc_id: doc_id.clone(),
        path: draft.clone(),
        title: "live.md".into(),
        content: "Live initial.\n".into(),
        sha256: sha256_text("Live initial.\n"),
        read_only: false,
        workspace_root: Some(workspace.clone()),
        voice_project: None,
        session_id: None,
        notes: None,
        mirror_path: None,
        mirror_expected_sha256: None,
    });

    // Make local dirty edit, then modify file externally on disk.
    service
        .document_changed(&doc_id, "Studio draft.\n".into(), None)
        .unwrap();
    fs::write(&draft, "CLI edit on disk.\n").unwrap();

    // Receive live ExternalConflict from the background notify watcher thread.
    let mut saw_conflict = None;
    for _ in 0..8 {
        match rx.recv_timeout(wait) {
            Ok(StudioEvent::ExternalConflict { conflict }) => {
                saw_conflict = Some(conflict);
                break;
            }
            Ok(_) => continue,
            Err(err) => panic!("timed out waiting for ExternalConflict: {err}"),
        }
    }
    let conflict = saw_conflict.expect("must receive live ExternalConflict");
    assert_eq!(conflict.local_content, "Studio draft.\n");
    assert_eq!(conflict.disk_content, "CLI edit on disk.\n");

    // Resolve via Keep Mine and confirm disk is updated.
    let res = service
        .resolve_external_conflict(&doc_id, ConflictResolution::KeepMine)
        .unwrap();
    assert!(res.saved);
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Studio draft.\n");

    service.stop_watching();
}

#[test]
fn watcher_cleared_conflict_consumes_the_stale_recovery_deadline() {
    let tmp = TempDir::new().unwrap();
    let (workspace, recovery, locks) = setup_dirs(&tmp);
    let draft = workspace.join("essay.md");
    fs::write(&draft, "Baseline.\n").unwrap();

    let mut mgr = AutosaveManager::new(recovery, locks);
    let doc_id = register_workspace_file(&mut mgr, &workspace, &draft, "Baseline.\n");
    let watch_gen = mgr.next_watch_generation();

    // A dirty edit arms the 1.5 s file autosave.
    mgr.document_changed(&doc_id, "Local edit.\n".into(), None, 1_000)
        .unwrap();
    assert_eq!(mgr.next_deadline_ms(), Some(2_500));

    // An external write marks the document conflicted and cancels the file save.
    fs::write(&draft, "Disk edit.\n").unwrap();
    let conflict_events = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert!(matches!(
        conflict_events.as_slice(),
        [StudioEvent::ExternalConflict { .. }]
    ));

    // Editing a conflict-blocked document arms a recovery copy instead.
    let acked = mgr
        .document_changed(&doc_id, "Local edit 2.\n".into(), None, 2_000)
        .unwrap();
    assert_eq!(acked.recovery_delay_ms, Some(FILE_AUTOSAVE_DELAY_MS));
    assert_eq!(mgr.next_deadline_ms(), Some(3_500));

    // Restoring the expected disk content clears the conflict through the watcher,
    // which leaves the dirty document unblocked with only the recovery deadline armed.
    fs::write(&draft, "Baseline.\n").unwrap();
    let cleared_events = mgr.apply_watch_batch(WatchBatch {
        generation: watch_gen,
        modified_files: BTreeSet::from([draft.clone()]),
        ..Default::default()
    });
    assert!(matches!(
        cleared_events.as_slice(),
        [StudioEvent::ConflictCleared { .. }]
    ));

    // Polling the elapsed deadline must consume it (otherwise the autosave timer
    // loop re-polls the same deadline forever) and still write the recovery copy.
    let poll_events = mgr.poll_due(4_000);
    assert!(matches!(
        poll_events.as_slice(),
        [StudioEvent::RecoveryWritten { .. }]
    ));
    assert_eq!(mgr.next_deadline_ms(), None);
    assert!(mgr.check_recovery(&draft, false).unwrap().is_some());
}
