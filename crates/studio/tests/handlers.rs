//! Integration unit tests for `ghostless-studio` headless IPC handlers using temp dirs.

use std::fs;
use std::path::{Path, PathBuf};

use ghostless_core::io::sha256_text;
use ghostless_core::project::init_project;
use ghostless_core::sessions::{finish_session, start_session};
use ghostless_studio::{
    FileKind, NEEDS_BUILD_ERROR, SaveFileRequest, StatsCache, StudioError, StudioJudgeResponse,
    WorkspaceTreeNode, build_voice_with_cache, judge_text_with_cache, open_file, ping,
    resolve_project, save_file, scan_workspace, sessions_list,
};
use tempfile::TempDir;

struct FixtureWorkspace {
    dir: TempDir,
    root: PathBuf,
}

impl FixtureWorkspace {
    fn new() -> Self {
        let dir = TempDir::new().expect("create tempdir");
        let root = dir.path().canonicalize().expect("canonicalize tempdir");
        Self { dir, root }
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, text).unwrap();
        path
    }

    fn session(&self, id: &str) {
        self.write(
            &format!("voice/sessions/{id}/session.json"),
            &serde_json::json!({
                "kind": "ghostless-edit-session",
                "version": 1,
                "id": id,
                "createdAt": format!("{}T14:00:00Z", &id[..10]),
                "sourceDraftName": "draft.md",
                "section": "essays",
                "origin": "writer-first",
                "beforeSha256": sha256_text("before\n"),
            })
            .to_string(),
        );
        self.write(&format!("voice/sessions/{id}/before.md"), "before\n");
        self.write(&format!("voice/sessions/{id}/after.md"), "after\n");
        self.write(&format!("voice/sessions/{id}/notes.md"), "");
    }

    /// Mirrors `editor/src/workspace_tree.rs::tests::Workspace::fixture`.
    fn editor_fixture() -> Self {
        let ws = Self::new();
        for path in [
            "seeds/demo/NEXT.md",
            "seeds/demo/questions.md",
            "seeds/demo/piece-10.md",
            "seeds/demo/piece-2.md",
            "voice/STYLE.md",
            "voice/AUDIENCE.md",
            "voice/corpus/gold/a.md",
            "voice/transcripts/a.txt",
            "voice/holdouts/b.markdown",
            "voice/drafts/a.md",
            "voice/gold/a.md",
            "voice/raw/clean.json",
            "voice/raw/transcription.md",
            "voice/voice-guide.md",
            "voice/voice-stats.json",
            "voice/edits-summary.md",
            "voice/corpus/report.tmp",
            "legacy/old.py",
            ".private/secret.txt",
            ".git/config",
        ] {
            ws.write(path, "");
        }
        ws.write(".gitignore", "seeds/**/skip?.md\n");
        ws.write("seeds/demo/skip1.md", "");
        ws.write(
            "voice/.gitignore",
            "/raw/\n/drafts/\n*.tmp\nvoice-stats.json\nedits-summary.*\n",
        );
        ws.write(
            "voice/manifest.json",
            r#"{"kind":"ghostless","name":"Essay Voice"}"#,
        );
        ws.session("2026-11-23");
        fs::create_dir(ws.root.join("seeds/empty")).unwrap();
        fs::create_dir(ws.root.join("drafts")).unwrap();
        ws
    }
}

fn find_node<'a>(nodes: &'a [WorkspaceTreeNode], rel_path: &str) -> Option<&'a WorkspaceTreeNode> {
    for node in nodes {
        if node.rel_path == rel_path {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, rel_path) {
            return Some(found);
        }
    }
    None
}

#[test]
fn ping_returns_core_version() {
    let res = ping();
    assert!(!res.version.is_empty());
}

#[test]
fn resolve_project_walks_ancestors_and_reads_manifest_name() {
    let ws = FixtureWorkspace::editor_fixture();
    let nested = ws.root.join("seeds/demo");

    let resolved = resolve_project(Some(nested.to_str().unwrap())).unwrap();
    assert_eq!(
        resolved.project.as_deref(),
        Some(ws.root.join("voice").to_string_lossy().as_ref())
    );
    assert_eq!(resolved.source.as_deref(), Some("--project"));
    assert_eq!(resolved.name.as_deref(), Some("Essay Voice"));

    let empty = FixtureWorkspace::new();
    let none = resolve_project(Some(empty.root.to_str().unwrap())).unwrap();
    assert_eq!(none.project, None);
    assert_eq!(none.source, None);
    assert_eq!(none.name, None);
}

#[test]
fn scan_workspace_mirrors_editor_workspace_tree_semantics() {
    let ws = FixtureWorkspace::editor_fixture();
    let voice = ws.root.join("voice");

    let tree = scan_workspace(&ws.root, Some(&voice), false).unwrap();
    assert_eq!(tree.root, ws.root.to_string_lossy());
    assert_eq!(
        tree.voice_project.as_deref(),
        Some(voice.to_string_lossy().as_ref())
    );
    assert_eq!(tree.default_expanded, vec!["seeds", "drafts"]);

    for expected in [
        "seeds/demo/NEXT.md",
        "seeds/demo/questions.md",
        "seeds/demo/piece-2.md",
        "seeds/demo/piece-10.md",
        "voice/STYLE.md",
        "voice/AUDIENCE.md",
        "voice/corpus/gold/a.md",
        "voice/transcripts/a.txt",
        "voice/holdouts/b.markdown",
        "voice/drafts/a.md",
        "drafts",
    ] {
        assert!(
            find_node(&tree.nodes, expected).is_some(),
            "missing {expected}"
        );
    }

    let drafts_dir = find_node(&tree.nodes, "drafts").unwrap();
    assert!(drafts_dir.dir);

    // Natural sort inside seeds/demo: piece-2.md before piece-10.md.
    let demo_dir = find_node(&tree.nodes, "seeds/demo").unwrap();
    let child_names: Vec<&str> = demo_dir.children.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        child_names,
        vec!["NEXT.md", "piece-2.md", "piece-10.md", "questions.md"]
    );

    for hidden in [
        ".git",
        ".private",
        "voice/raw",
        "legacy/old.py",
        "voice/sessions",
        "voice/gold",
        "voice/voice-guide.md",
        "voice/edits-summary.md",
        "seeds/demo/skip1.md",
        "seeds/empty",
    ] {
        assert!(
            find_node(&tree.nodes, hidden).is_none(),
            "unexpected {hidden}"
        );
    }

    let style = find_node(&tree.nodes, "voice/STYLE.md").unwrap();
    assert_eq!(style.kind, Some(FileKind::EditorialNote));
    assert!(!style.read_only);

    let corpus = find_node(&tree.nodes, "voice/corpus/gold/a.md").unwrap();
    assert_eq!(corpus.kind, Some(FileKind::Corpus));
    assert!(corpus.read_only);

    let transcript = find_node(&tree.nodes, "voice/transcripts/a.txt").unwrap();
    assert_eq!(transcript.kind, Some(FileKind::Corpus));
    assert!(transcript.read_only);

    let holdout = find_node(&tree.nodes, "voice/holdouts/b.markdown").unwrap();
    assert!(holdout.read_only);

    let draft = find_node(&tree.nodes, "voice/drafts/a.md").unwrap();
    assert_eq!(draft.kind, Some(FileKind::Writing));
    assert!(!draft.read_only);

    // show_all_files = true reveals ignored & non-writing files while still skipping .private / .git
    // and marking immutable voice files read-only.
    let full = scan_workspace(&ws.root, Some(&voice), true).unwrap();
    assert!(find_node(&full.nodes, "legacy/old.py").is_some());
    assert!(find_node(&full.nodes, "voice/raw/clean.json").is_some());
    assert!(find_node(&full.nodes, "seeds/empty").is_some());
    assert!(find_node(&full.nodes, ".private").is_none());
    assert!(find_node(&full.nodes, ".git").is_none());

    for immutable in [
        "voice/sessions/2026-11-23/before.md",
        "voice/sessions/2026-11-23/after.md",
        "voice/sessions/2026-11-23/notes.md",
        "voice/sessions/2026-11-23/session.json",
        "voice/voice-guide.md",
        "voice/voice-stats.json",
        "voice/edits-summary.md",
    ] {
        let entry = find_node(&full.nodes, immutable).expect(immutable);
        assert_eq!(entry.kind, Some(FileKind::ReadOnlyImmutable), "{immutable}");
        assert!(entry.read_only, "{immutable}");
    }
}

#[cfg(unix)]
#[test]
fn scan_workspace_skips_symlinks_and_open_save_reject_external_symlinks() {
    use std::os::unix::fs::symlink;

    let ws = FixtureWorkspace::editor_fixture();
    let outside = FixtureWorkspace::new();
    let outside_file = outside.write("secret.md", "outside\n");
    symlink(&outside.root, ws.root.join("alias")).unwrap();
    symlink(&outside_file, ws.root.join("drafts/leak.md")).unwrap();

    let tree = scan_workspace(&ws.root, None, true).unwrap();
    assert!(find_node(&tree.nodes, "alias").is_none());
    assert!(find_node(&tree.nodes, "drafts/leak.md").is_none());

    let open_err = open_file(&ws.root.join("drafts/leak.md"), Some(&ws.root), None).unwrap_err();
    assert!(matches!(open_err, StudioError::OutsideWorkspace { .. }));

    let save_err = save_file(&SaveFileRequest {
        path: ws.root.join("drafts/leak.md"),
        content: "pwned\n".into(),
        expected_sha256: None,
        workspace_root: Some(ws.root.clone()),
        force: true,
    })
    .unwrap_err();
    assert!(matches!(save_err, StudioError::OutsideWorkspace { .. }));
    assert_eq!(fs::read_to_string(&outside_file).unwrap(), "outside\n");
}

#[test]
fn scan_workspace_rejects_missing_or_non_directory_root() {
    let ws = FixtureWorkspace::new();
    let file = ws.write("draft.md", "hi\n");

    let missing = scan_workspace(&ws.root.join("nope"), None, false).unwrap_err();
    assert!(matches!(missing, StudioError::NotFound { .. }));

    let not_dir = scan_workspace(&file, None, false).unwrap_err();
    assert!(matches!(not_dir, StudioError::InvalidInput { .. }));
}

#[test]
fn open_file_and_save_file_enforce_sha256_conflict_and_protection() {
    let ws = FixtureWorkspace::editor_fixture();
    let voice = ws.root.join("voice");
    let draft = ws.write("drafts/essay.md", "雪 café 🖋️\n");

    // Open returns UTF-8 content, SHA-256, rel_path, and writable classification.
    let opened = open_file(&draft, Some(&ws.root), Some(&voice)).unwrap();
    assert_eq!(opened.content, "雪 café 🖋️\n");
    assert_eq!(opened.sha256, sha256_text("雪 café 🖋️\n"));
    assert_eq!(opened.rel_path.as_deref(), Some("drafts/essay.md"));
    assert_eq!(opened.name, "essay.md");
    assert_eq!(opened.kind, FileKind::Writing);
    assert!(!opened.read_only);

    // Save with matching expected_sha256 writes atomically and returns updated hash.
    let saved = save_file(&SaveFileRequest {
        path: draft.clone(),
        content: "Updated draft.\n".into(),
        expected_sha256: Some(opened.sha256.clone()),
        workspace_root: Some(ws.root.clone()),
        force: false,
    })
    .unwrap();
    assert_eq!(saved.sha256, sha256_text("Updated draft.\n"));
    assert_eq!(saved.bytes_written, "Updated draft.\n".len());
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Updated draft.\n");

    // Simulate external disk edit: saving with stale hash must return Conflict without mutating disk.
    fs::write(&draft, "External edit!\n").unwrap();
    let conflict = save_file(&SaveFileRequest {
        path: draft.clone(),
        content: "My conflicting edit.\n".into(),
        expected_sha256: Some(saved.sha256.clone()),
        workspace_root: Some(ws.root.clone()),
        force: false,
    })
    .unwrap_err();
    assert_eq!(
        conflict,
        StudioError::Conflict {
            message: format!(
                "File changed on disk since it was last loaded: {}",
                draft.display()
            ),
            expected_sha256: saved.sha256.clone(),
            actual_sha256: sha256_text("External edit!\n"),
        }
    );
    assert_eq!(fs::read_to_string(&draft).unwrap(), "External edit!\n");

    // Force save ("Keep Mine") overwrites despite SHA mismatch.
    let forced = save_file(&SaveFileRequest {
        path: draft.clone(),
        content: "Keep mine.\n".into(),
        expected_sha256: Some(saved.sha256),
        workspace_root: Some(ws.root.clone()),
        force: true,
    })
    .unwrap();
    assert_eq!(forced.sha256, sha256_text("Keep mine.\n"));
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Keep mine.\n");

    // Protected voice files open read-only and refuse save even with force: true.
    for rel in [
        "voice/voice-guide.md",
        "voice/manifest.json",
        "voice/corpus/gold/a.md",
        "voice/sessions/2026-11-23/before.md",
        "voice/sessions/2026-11-23/after.md",
    ] {
        let protected = ws.root.join(rel);
        let opened_ro = open_file(&protected, Some(&ws.root), Some(&voice)).unwrap();
        assert!(opened_ro.read_only, "expected read_only for {rel}");

        let err = save_file(&SaveFileRequest {
            path: protected,
            content: "tamper\n".into(),
            expected_sha256: None,
            workspace_root: Some(ws.root.clone()),
            force: true,
        })
        .unwrap_err();
        assert!(
            matches!(err, StudioError::ProtectedPath { .. }),
            "expected ProtectedPath for {rel}, got {err:?}"
        );
    }

    // Lexical traversal outside workspace is rejected.
    let escape = ws.root.join("../outside.md");
    let err = save_file(&SaveFileRequest {
        path: escape,
        content: "escape\n".into(),
        expected_sha256: None,
        workspace_root: Some(ws.root.clone()),
        force: true,
    })
    .unwrap_err();
    assert!(matches!(err, StudioError::OutsideWorkspace { .. }));
    let _ = ws.dir;
}

#[test]
fn sessions_list_reads_ghostless_core_sessions_and_sorts_editing_first() {
    let ws = FixtureWorkspace::new();
    let voice = ws.root.join("voice");
    init_project(&voice, false, false).unwrap();

    let draft_a = ws.write(
        "drafts/first.md",
        "We should delve into the intricate tapestry.\n",
    );
    let draft_b = ws.write("drafts/second.md", "Short opener. Second sentence here.\n");

    let s1 = start_session(&voice, &draft_a, Some("essays"), "ai-first", &[]).unwrap();
    let s1_id = s1["id"].as_str().unwrap().to_string();

    // Modify s1 after.md and finish it so it produces a receipt with editRate & learnedPath.
    let s1_after = voice.join("sessions").join(&s1_id).join("after.md");
    fs::write(&s1_after, "Here is the direct plan.\n").unwrap();
    finish_session(&voice, None, Some(&s1_id), None, &[]).unwrap();

    let s2 = start_session(&voice, &draft_b, Some("notes"), "writer-first", &[]).unwrap();
    let s2_id = s2["id"].as_str().unwrap().to_string();

    let listed = sessions_list(&voice).unwrap();
    assert_eq!(listed.len(), 2);

    // Active editing session comes before finished session.
    assert_eq!(listed[0].id, s2_id);
    assert_eq!(listed[0].status, "editing");
    assert_eq!(listed[0].source_draft_name.as_deref(), Some("second.md"));
    assert_eq!(listed[0].section.as_deref(), Some("notes"));
    assert_eq!(listed[0].origin.as_deref(), Some("writer-first"));
    assert_eq!(listed[0].edit_rate, None);
    assert!(Path::new(&listed[0].after_path).is_file());
    assert!(Path::new(&listed[0].before_path).is_file());

    assert_eq!(listed[1].id, s1_id);
    assert_eq!(listed[1].status, "finished");
    assert_eq!(listed[1].source_draft_name.as_deref(), Some("first.md"));
    assert_eq!(listed[1].section.as_deref(), Some("essays"));
    assert_eq!(listed[1].origin.as_deref(), Some("ai-first"));
    assert!(listed[1].edit_rate.is_some());
    assert!(listed[1].learned_path.is_some());

    // Non-project directory returns StudioError::Project.
    let not_a_project = ws.root.join("drafts");
    let err = sessions_list(&not_a_project).unwrap_err();
    assert!(matches!(err, StudioError::Project { .. }));
}

#[test]
fn judge_text_and_build_voice_use_mtime_cache_and_report_needs_build_and_stale() {
    let ws = FixtureWorkspace::new();
    let voice = ws.root.join("voice");
    init_project(&voice, false, false).unwrap();
    ws.write(
        "voice/corpus/gold/notes/one.md",
        "I keep the sentences short. I don't dress them up. And I leave room for the point.\n",
    );

    let mut cache = StatsCache::new();

    // Before building, returns NeedsBuild without erroring.
    let missing = judge_text_with_cache(&mut cache, &voice, "Short draft.", None).unwrap();
    assert!(missing.is_needs_build());
    assert_eq!(
        serde_json::to_value(&missing).unwrap(),
        serde_json::json!({
            "needsBuild": true,
            "error": NEEDS_BUILD_ERROR,
        })
    );
    assert_eq!((cache.hits(), cache.misses()), (0, 0));

    // In-process build produces voice-stats.json and invalidates cache.
    let built = build_voice_with_cache(&mut cache, &voice).unwrap();
    assert_eq!(built.gold_pieces, 1);

    // First judge loads stats (1 miss); second judge with same mtime hits cache.
    let first = judge_text_with_cache(
        &mut cache,
        &voice,
        "We should delve into this seamless tapestry.",
        None,
    )
    .unwrap();
    let StudioJudgeResponse::Report(ref r1) = first else {
        panic!("expected Report after build");
    };
    assert!(r1.report.banned.iter().any(|b| b.tell == "delve"));
    assert_eq!(r1.available_sections, vec!["notes".to_string()]);
    assert_eq!(r1.report.stale, Some(false));
    assert_eq!((cache.hits(), cache.misses()), (0, 1));

    let second = judge_text_with_cache(
        &mut cache,
        &voice,
        "I keep it plain and short. I stop early.",
        Some("notes"),
    )
    .unwrap();
    let StudioJudgeResponse::Report(ref r2) = second else {
        panic!("expected Report on second judge");
    };
    assert_eq!(r2.report.section, "notes");
    assert_eq!((cache.hits(), cache.misses()), (1, 1));

    // Adding a new corpus file marks the report stale.
    ws.write(
        "voice/corpus/gold/notes/two.md",
        "A second note that makes voice-stats.json stale.\n",
    );
    let stale_resp = judge_text_with_cache(&mut cache, &voice, "Short draft.", None).unwrap();
    let StudioJudgeResponse::Report(ref r3) = stale_resp else {
        panic!("expected Report while stale");
    };
    assert_eq!(r3.report.stale, Some(true));

    // Rebuilding clears the cache entry and resolves staleness.
    let rebuilt = build_voice_with_cache(&mut cache, &voice).unwrap();
    assert_eq!(rebuilt.gold_pieces, 2);
    let fresh = judge_text_with_cache(&mut cache, &voice, "Short draft.", None).unwrap();
    let StudioJudgeResponse::Report(ref r4) = fresh else {
        panic!("expected Report after rebuild");
    };
    assert_eq!(r4.report.stale, Some(false));
    assert_eq!(cache.misses(), 2);

    // Unknown section returns StudioError::Project.
    let bad_sec = judge_text_with_cache(&mut cache, &voice, "Short draft.", Some("unknown"));
    assert!(matches!(bad_sec, Err(StudioError::Project { .. })));

    let _ = ws.dir;
}
