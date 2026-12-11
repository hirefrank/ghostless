//! Isolated OS filesystem watcher with 250 ms event debouncing.
//!
//! Mirrors `editor/src/watcher.rs` and `editor/AGENTS.md` ("Background worker
//! isolation, cancellation, and generation-gated replies"): runs on its own
//! dedicated thread, ignores VCS/build/temp noise, stamps every batch with a
//! monotonically increasing `generation`, and shuts down cleanly on `Drop`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use ghostless_core::paths::{expanduser, resolve_path};
use notify::{Event, EventKind, RecursiveMode, Watcher as _, event::ModifyKind};
use serde::{Deserialize, Serialize};

use crate::error::StudioError;

/// Default debounce window matching `editor/src/watcher.rs` (250 ms).
pub const WATCH_DEBOUNCE: Duration = Duration::from_millis(250);

/// Debounced batch of relevant filesystem changes for a workspace / voice project.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchBatch {
    pub generation: u64,
    pub tree_changed: bool,
    pub modified_files: BTreeSet<PathBuf>,
    pub voice_data_changed: bool,
}

enum WatchMessage {
    Event(notify::Result<Event>),
    Stop,
}

/// Handle to a running recursive `notify` watcher thread.
pub struct WorkspaceWatcher {
    stop: mpsc::Sender<WatchMessage>,
    thread: Option<thread::JoinHandle<()>>,
}

impl WorkspaceWatcher {
    /// Start watching `workspace` and/or `voice` recursively using the default
    /// 250 ms debounce window and delivering batches to `on_batch`.
    pub fn start(
        workspace: Option<PathBuf>,
        voice: Option<PathBuf>,
        generation: u64,
        on_batch: impl Fn(WatchBatch) + Send + Sync + 'static,
    ) -> Result<Self, StudioError> {
        Self::start_with_debounce(workspace, voice, generation, WATCH_DEBOUNCE, on_batch)
    }

    /// Start watching with an explicit debounce duration (useful in deterministic tests).
    pub fn start_with_debounce(
        workspace: Option<PathBuf>,
        voice: Option<PathBuf>,
        generation: u64,
        debounce: Duration,
        on_batch: impl Fn(WatchBatch) + Send + Sync + 'static,
    ) -> Result<Self, StudioError> {
        let workspace = workspace.map(|p| resolve_path(&expanduser(&p)));
        let voice = voice.map(|p| resolve_path(&expanduser(&p)));

        let (events_tx, events_rx) = mpsc::channel();
        let stop = events_tx.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), StudioError>>();

        let thread = thread::Builder::new()
            .name("ghostless-watcher".into())
            .spawn(move || {
                let mut backend = match notify::recommended_watcher(move |event| {
                    let _ = events_tx.send(WatchMessage::Event(event));
                }) {
                    Ok(watcher) => watcher,
                    Err(error) => {
                        let _ = ready_tx.send(Err(StudioError::io(format!(
                            "Cannot initialize file watcher: {error}"
                        ))));
                        return;
                    }
                };

                let roots = workspace.iter().chain(voice.iter().filter(|path| {
                    !workspace
                        .as_ref()
                        .is_some_and(|root| path.starts_with(root))
                }));

                let mut registered = false;
                let mut last_error: Option<notify::Error> = None;
                for root in roots {
                    match backend.watch(root, RecursiveMode::Recursive) {
                        Ok(()) => registered = true,
                        Err(error) => last_error = Some(error),
                    }
                }

                if !registered {
                    let message = match last_error {
                        Some(err) => format!("Cannot watch workspace: {err}"),
                        None => "No workspace or voice project paths to watch".into(),
                    };
                    let _ = ready_tx.send(Err(StudioError::io(message)));
                    return;
                }

                let _ = ready_tx.send(Ok(()));

                // Emit an initial sync batch after registration so writes during
                // setup are still observed (mirrors `editor/src/watcher.rs`).
                on_batch(WatchBatch {
                    generation,
                    tree_changed: workspace.is_some(),
                    voice_data_changed: voice.is_some(),
                    ..Default::default()
                });

                let mut batch = WatchBatch {
                    generation,
                    ..Default::default()
                };
                let mut deadline: Option<Instant> = None;

                loop {
                    let message = if let Some(due) = deadline {
                        events_rx.recv_timeout(due.saturating_duration_since(Instant::now()))
                    } else {
                        events_rx
                            .recv()
                            .map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                    };

                    match message {
                        Ok(WatchMessage::Event(Ok(event))) => {
                            if merge_event(
                                &mut batch,
                                event,
                                workspace.as_deref(),
                                voice.as_deref(),
                            ) {
                                deadline.get_or_insert_with(|| Instant::now() + debounce);
                            }
                        }
                        Ok(WatchMessage::Event(Err(_))) => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Ok(WatchMessage::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    if deadline.is_some_and(|due| Instant::now() >= due) {
                        deadline = None;
                        let ready = std::mem::replace(
                            &mut batch,
                            WatchBatch {
                                generation,
                                ..Default::default()
                            },
                        );
                        on_batch(ready);
                    }
                }
            })
            .map_err(|err| StudioError::io(format!("Cannot spawn file watcher thread: {err}")))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(StudioError::io(
                    "File watcher terminated unexpectedly during startup",
                ))
            }
        }
    }
}

impl Drop for WorkspaceWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(WatchMessage::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Returns `true` when `path` is VCS/build/editor/atomic-write noise that must
/// not trigger reloads or sidebar rescans.
#[must_use]
pub fn is_noise(path: &Path) -> bool {
    path.iter().any(|segment| {
        let name = segment.to_string_lossy();
        matches!(name.as_ref(), ".git" | "target" | "node_modules")
            || name.starts_with(".ghostless-tmp-")
            || [".swp", ".tmp", "~", ".lock"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            || is_atomic_sibling_temp(&name)
    })
}

/// Matches sibling temp files created by `ghostless_core::io::atomic_write_text`
/// (e.g. `.draft.md.aBcDeF` from `tempfile::Builder::new().prefix(".<name>.")`).
fn is_atomic_sibling_temp(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.') else {
        return false;
    };
    let Some((stem, suffix)) = rest.rsplit_once('.') else {
        return false;
    };
    suffix.len() == 6
        && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
        && [".md", ".markdown", ".txt", ".json"]
            .iter()
            .any(|ext| stem.ends_with(ext))
}

/// Returns `true` when a voice-project-relative path belongs to tracked voice data.
#[must_use]
pub fn is_voice_data(path: &Path) -> bool {
    let Some(first) = path.iter().next().and_then(|name| name.to_str()) else {
        return true;
    };
    matches!(
        first,
        "manifest.json"
            | "voice-guide.md"
            | "voice-stats.json"
            | "edits-summary.json"
            | "rules.json"
            | "checks.json"
            | "STYLE.md"
            | "AUDIENCE.md"
            | "sessions"
            | "corpus"
            | "transcripts"
            | "gold"
    )
}

/// Merge a raw `notify::Event` into `batch`, returning `true` when any relevant
/// workspace or voice-project change was recorded.
pub fn merge_event(
    batch: &mut WatchBatch,
    event: Event,
    workspace: Option<&Path>,
    voice: Option<&Path>,
) -> bool {
    if event.kind.is_access() {
        return false;
    }
    if event.need_rescan() {
        batch.tree_changed |= workspace.is_some();
        batch.voice_data_changed |= voice.is_some();
    }
    let structural = event.kind.is_create()
        || event.kind.is_remove()
        || matches!(
            event.kind,
            EventKind::Any | EventKind::Modify(ModifyKind::Name(_))
        );
    let mut relevant = event.need_rescan();
    for path in event.paths {
        let resolved = path.canonicalize().unwrap_or_else(|_| resolve_path(&path));
        let workspace_path = workspace.and_then(|root| resolved.strip_prefix(root).ok());
        let voice_path = voice.and_then(|root| resolved.strip_prefix(root).ok());
        if workspace_path.or(voice_path).is_none_or(is_noise) {
            continue;
        }
        batch.tree_changed |= structural && workspace_path.is_some();
        batch.voice_data_changed |= voice_path.is_some_and(is_voice_data);
        if !resolved.is_dir() {
            batch.modified_files.insert(resolved);
        }
        relevant = true;
    }
    relevant
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn noise_filter_ignores_temp_lock_vcs_and_atomic_siblings() {
        for noisy in [
            ".git/HEAD",
            "node_modules/pkg/index.js",
            "target/debug/bin",
            "drafts/.ghostless-tmp-1234",
            "drafts/essay.md.swp",
            "drafts/essay.tmp",
            "drafts/essay.md~",
            "drafts/essay.lock",
            "drafts/.essay.md.a1B2c3",
            "voice/.rules.json.Xy90Za",
        ] {
            assert!(is_noise(Path::new(noisy)), "expected noise: {noisy}");
        }

        for real in [
            "drafts/essay.md",
            "voice/rules.json",
            "voice/STYLE.md",
            "notes/.hidden-notes.md",
        ] {
            assert!(!is_noise(Path::new(real)), "expected relevant: {real}");
        }
    }

    #[test]
    fn watcher_emits_debounced_creation_and_ignores_temp_files() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let (tx, rx) = mpsc::channel();

        let _watcher = WorkspaceWatcher::start_with_debounce(
            Some(root.clone()),
            None,
            9,
            Duration::from_millis(80),
            move |batch| {
                let _ = tx.send(batch);
            },
        )
        .unwrap();

        let wait = Duration::from_secs(5);
        // Initial sync batch on registration.
        let initial = rx.recv_timeout(wait).unwrap();
        assert_eq!(initial.generation, 9);
        assert!(initial.tree_changed);
        assert!(!initial.voice_data_changed);

        let file = root.join("added.md");
        fs::write(root.join("scratch.tmp"), "temporary").unwrap();
        fs::write(root.join(".added.md.aBc123"), "atomic temp").unwrap();
        fs::write(&file, "Café\n").unwrap();

        let batch = rx.recv_timeout(wait).unwrap();
        assert_eq!(batch.generation, 9);
        assert!(batch.tree_changed);
        assert_eq!(batch.modified_files, BTreeSet::from([file]));
        assert!(!batch.voice_data_changed);
    }

    #[test]
    fn watcher_flags_voice_data_changes_inside_attached_project() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let voice = root.join("voice");
        fs::create_dir_all(&voice).unwrap();
        fs::write(voice.join("manifest.json"), r#"{"kind":"ghostless"}"#).unwrap();

        let (tx, rx) = mpsc::channel();
        let _watcher = WorkspaceWatcher::start_with_debounce(
            Some(root.clone()),
            Some(voice.clone()),
            3,
            Duration::from_millis(80),
            move |batch| {
                let _ = tx.send(batch);
            },
        )
        .unwrap();

        let wait = Duration::from_secs(5);
        let initial = rx.recv_timeout(wait).unwrap();
        assert_eq!(initial.generation, 3);
        assert!(initial.tree_changed);
        assert!(initial.voice_data_changed);

        let rules = voice.join("rules.json");
        fs::write(&rules, "{}\n").unwrap();

        let batch = rx.recv_timeout(wait).unwrap();
        assert_eq!(batch.generation, 3);
        assert!(batch.voice_data_changed);
        assert!(batch.modified_files.contains(&rules));
    }
}
