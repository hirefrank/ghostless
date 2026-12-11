//! Crash-recovery shadow files and OS advisory file locking (`File::lock`).
//!
//! Mirrors `editor/src/documents.rs` recovery semantics and Plan Section 6
//! ("Concurrency between CLI and Studio"): advisory locks live under
//! `GHOSTLESS_HOME/locks` (never polluting user workspaces or voice projects),
//! and recovery copies live under `GHOSTLESS_HOME/recovery`.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use ghostless_core::io::{atomic_write_text, sha256_text};
use ghostless_core::paths::{data_home, expanduser, resolve_path};
use serde::{Deserialize, Serialize};

use crate::error::StudioError;

/// Default directory for crash-recovery shadow copies (`~/.ghostless/recovery`).
#[must_use]
pub fn default_recovery_dir() -> PathBuf {
    data_home().join("recovery")
}

/// Default directory for OS advisory lock files (`~/.ghostless/locks`).
#[must_use]
pub fn default_lock_dir() -> PathBuf {
    data_home().join("locks")
}

/// Deterministic advisory lock file path for `target` under `lock_dir`.
///
/// Locking a dedicated file outside the workspace avoids both POSIX `flock`
/// inode replacement races on atomic rename and workspace directory pollution.
#[must_use]
pub fn lock_path_for(lock_dir: &Path, target: &Path) -> PathBuf {
    let resolved = resolve_path(&expanduser(target));
    let key = sha256_text(&resolved.to_string_lossy());
    lock_dir.join(format!("{key}.lock"))
}

/// Acquire an exclusive OS advisory lock (`std::fs::File::lock`) for `target`
/// under `lock_dir` for the duration of `f`.
pub fn with_path_lock<T>(
    lock_dir: &Path,
    target: &Path,
    f: impl FnOnce() -> Result<T, StudioError>,
) -> Result<T, StudioError> {
    fs::create_dir_all(lock_dir)?;
    let lock_path = lock_path_for(lock_dir, target);
    let file: File = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    file.lock()?;
    let result = f();
    let _ = file.unlock();
    result
}

/// Serialized JSON payload for session recovery copies (`editor/src/documents.rs::SessionRecovery`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecovery {
    pub text: String,
    pub notes: String,
}

/// Recovery copy read from disk and surfaced to the Studio frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryEntry {
    pub path: String,
    pub recovery_path: String,
    pub is_session: bool,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub sha256: String,
}

/// Compute the deterministic recovery file path for a workspace file (`.md`)
/// or an edit session's `after.md` (`.json`).
#[must_use]
pub fn recovery_path_for(recovery_dir: &Path, path: &Path, is_session: bool) -> PathBuf {
    let resolved = resolve_path(&expanduser(path));
    let key = sha256_text(&resolved.to_string_lossy());
    let ext = if is_session { "json" } else { "md" };
    recovery_dir.join(format!("{key}.{ext}"))
}

/// Atomically write a crash-recovery shadow file under an advisory lock.
pub fn write_recovery(
    recovery_dir: &Path,
    lock_dir: &Path,
    path: &Path,
    is_session: bool,
    content: &str,
    notes: Option<&str>,
) -> Result<PathBuf, StudioError> {
    let target = recovery_path_for(recovery_dir, path, is_session);
    let payload = if is_session {
        serde_json::to_string(&SessionRecovery {
            text: content.to_owned(),
            notes: notes.unwrap_or_default().to_owned(),
        })
        .map_err(|err| StudioError::io(format!("Cannot serialize session recovery: {err}")))?
    } else {
        content.to_owned()
    };

    with_path_lock(lock_dir, &target, || {
        atomic_write_text(&target, &payload)?;
        Ok(())
    })?;
    Ok(target)
}

/// Read an existing recovery copy for `path`, returning `Ok(None)` when absent.
pub fn read_recovery(
    recovery_dir: &Path,
    path: &Path,
    is_session: bool,
) -> Result<Option<RecoveryEntry>, StudioError> {
    let resolved = resolve_path(&expanduser(path));
    let recovery_path = recovery_path_for(recovery_dir, &resolved, is_session);
    let raw = match fs::read_to_string(&recovery_path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(StudioError::io(format!(
                "Cannot read recovery copy {}: {err}",
                recovery_path.display()
            )));
        }
    };

    if is_session {
        let parsed: SessionRecovery = serde_json::from_str(&raw).map_err(|err| {
            StudioError::io(format!(
                "Invalid session recovery copy {}: {err}",
                recovery_path.display()
            ))
        })?;
        let sha256 = sha256_text(&parsed.text);
        Ok(Some(RecoveryEntry {
            path: resolved.to_string_lossy().into_owned(),
            recovery_path: recovery_path.to_string_lossy().into_owned(),
            is_session: true,
            content: parsed.text,
            notes: Some(parsed.notes),
            sha256,
        }))
    } else {
        let sha256 = sha256_text(&raw);
        Ok(Some(RecoveryEntry {
            path: resolved.to_string_lossy().into_owned(),
            recovery_path: recovery_path.to_string_lossy().into_owned(),
            is_session: false,
            content: raw,
            notes: None,
            sha256,
        }))
    }
}

/// Remove a recovery copy if it exists. Returns `true` when a file was deleted.
pub fn clear_recovery(
    recovery_dir: &Path,
    lock_dir: &Path,
    path: &Path,
    is_session: bool,
) -> Result<bool, StudioError> {
    let target = recovery_path_for(recovery_dir, path, is_session);
    with_path_lock(lock_dir, &target, || match fs::remove_file(&target) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(StudioError::io(format!(
            "Cannot remove recovery copy {}: {err}",
            target.display()
        ))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;
    use tempfile::TempDir;

    #[test]
    fn workspace_and_session_recovery_round_trip_and_clear() {
        let tmp = TempDir::new().unwrap();
        let recovery_dir = tmp.path().join("recovery");
        let lock_dir = tmp.path().join("locks");
        let draft = tmp.path().join("draft.md");
        fs::write(&draft, "Original\n").unwrap();

        assert_eq!(read_recovery(&recovery_dir, &draft, false).unwrap(), None);

        let written = write_recovery(
            &recovery_dir,
            &lock_dir,
            &draft,
            false,
            "Unsaved café prose\n",
            None,
        )
        .unwrap();
        assert!(written.is_file());
        assert_eq!(written.extension().and_then(|e| e.to_str()), Some("md"));

        let loaded = read_recovery(&recovery_dir, &draft, false)
            .unwrap()
            .expect("recovery entry");
        assert!(!loaded.is_session);
        assert_eq!(loaded.content, "Unsaved café prose\n");
        assert_eq!(loaded.notes, None);
        assert_eq!(loaded.sha256, sha256_text("Unsaved café prose\n"));

        assert!(clear_recovery(&recovery_dir, &lock_dir, &draft, false).unwrap());
        assert!(!clear_recovery(&recovery_dir, &lock_dir, &draft, false).unwrap());
        assert_eq!(read_recovery(&recovery_dir, &draft, false).unwrap(), None);

        // Session recovery stores JSON `{ text, notes }` under `.json`.
        let session_after = tmp.path().join("sessions/2026-12-09/after.md");
        fs::create_dir_all(session_after.parent().unwrap()).unwrap();
        fs::write(&session_after, "Before\n").unwrap();

        let session_file = write_recovery(
            &recovery_dir,
            &lock_dir,
            &session_after,
            true,
            "Edited session text\n",
            Some("Tightened opening."),
        )
        .unwrap();
        assert_eq!(
            session_file.extension().and_then(|e| e.to_str()),
            Some("json")
        );

        let session_loaded = read_recovery(&recovery_dir, &session_after, true)
            .unwrap()
            .expect("session recovery entry");
        assert!(session_loaded.is_session);
        assert_eq!(session_loaded.content, "Edited session text\n");
        assert_eq!(session_loaded.notes.as_deref(), Some("Tightened opening."));

        assert!(clear_recovery(&recovery_dir, &lock_dir, &session_after, true).unwrap());
        assert_eq!(
            read_recovery(&recovery_dir, &session_after, true).unwrap(),
            None
        );
    }

    #[test]
    fn with_path_lock_serializes_concurrent_read_modify_write_cycles() {
        let tmp = TempDir::new().unwrap();
        let lock_dir = tmp.path().join("locks");
        let counter_file = tmp.path().join("counter.txt");
        fs::write(&counter_file, "0").unwrap();

        let threads = 6usize;
        let increments_per_thread = 15usize;
        let barrier = Arc::new(Barrier::new(threads));

        let mut handles = Vec::new();
        for _ in 0..threads {
            let lock_dir = lock_dir.clone();
            let counter_file = counter_file.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                barrier.wait();
                for _ in 0..increments_per_thread {
                    with_path_lock(&lock_dir, &counter_file, || {
                        let current: usize = fs::read_to_string(&counter_file)?
                            .trim()
                            .parse()
                            .unwrap_or(0);
                        atomic_write_text(&counter_file, &(current + 1).to_string())?;
                        Ok(())
                    })
                    .unwrap();
                }
            }));
        }

        for handle in handles {
            handle.join().unwrap();
        }

        let final_count: usize = fs::read_to_string(&counter_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(final_count, threads * increments_per_thread);
    }
}
