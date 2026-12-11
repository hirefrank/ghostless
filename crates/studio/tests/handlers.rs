//! Integration unit tests for `ghostless-studio` headless IPC handlers using temp dirs.

use std::fs;
use std::path::{Path, PathBuf};

use ghostless_core::io::sha256_text;
use ghostless_core::project::init_project;
use ghostless_core::sessions::{finish_session, start_session};
use ghostless_studio::{
    ChecksDecideRequest, FileKind, NEEDS_BUILD_ERROR, PromoteRequest, RulesDecideRequest,
    SaveFileRequest, SaveNoteRequest, SessionFinishRequest, SessionSnapshotRequest,
    SessionStartRequest, StatsCache, StudioError, StudioJudgeResponse, StudioService,
    WorkspaceTreeNode, apply_revert_hunk, build_voice_with_cache, checks_decide, checks_list,
    compute_diff_hunks, judge_text_with_cache, open_file, ping, promote, resolve_project,
    rules_decide, rules_list, save_file, save_note, scan_workspace, session_finish,
    session_snapshot, session_start, sessions_list,
};
use std::sync::Arc;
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

/// Helper: create a voice project with 3 finished edits that repeatedly cut "delve"
/// so `cut:delve` meets `minimumSupport = 3` and becomes a rule hypothesis.
fn project_with_rule_candidates() -> (FixtureWorkspace, PathBuf, Vec<String>) {
    let ws = FixtureWorkspace::new();
    let voice = ws.root.join("voice");
    init_project(&voice, false, false).unwrap();
    ws.write(
        "voice/corpus/gold/notes/seed.md",
        "I keep sentences short. I write plainly and skip filler.\n",
    );

    let mut learned_slugs = Vec::new();
    for (idx, body) in [
        (1, "We should delve into the first idea right away.\n"),
        (2, "Let us delve into the second point with care.\n"),
        (3, "Now delve into the third part of the essay.\n"),
    ] {
        let draft = ws.write(&format!("drafts/edit-{idx}.md"), body);
        let started = session_start(&SessionStartRequest {
            project: voice.clone(),
            draft,
            section: Some("notes".into()),
            origin: "ai-first".into(),
            sources: Vec::new(),
        })
        .unwrap();
        let session_id = started["id"].as_str().unwrap().to_string();
        let edited = body.replace("delve into", "examine");
        session_snapshot(&SessionSnapshotRequest {
            project: voice.clone(),
            session: session_id.clone(),
            after: edited,
            notes: format!("Cut filler in piece {idx}"),
        })
        .unwrap();
        let finished = session_finish(&SessionFinishRequest {
            project: voice.clone(),
            session: session_id,
            final_path: None,
            rebuild: false,
            promote: false,
            note: None,
            checks: Vec::new(),
        })
        .unwrap();
        let slug = finished["learnedPath"]
            .as_str()
            .unwrap()
            .strip_prefix("gold/")
            .unwrap()
            .to_string();
        learned_slugs.push(slug);
    }

    (ws, voice, learned_slugs)
}

#[test]
fn rules_list_and_decide_enforce_precedence_rejected_over_retired_over_confirmed() {
    let (ws, voice, _slugs) = project_with_rule_candidates();

    let summary = rules_list(&voice).unwrap();
    assert_eq!(summary.minimum_support, 3);
    assert!(
        summary.hypotheses.iter().any(|r| r.id == "cut:delve"),
        "expected cut:delve hypothesis, got {:?}",
        summary.hypotheses
    );

    // Validation errors mirror bridge.rs.
    let both_scope = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "confirm".into(),
        rule_id: "cut:delve".into(),
        section: Some("notes".into()),
        global: true,
    })
    .unwrap_err();
    assert!(matches!(both_scope, StudioError::Project { .. }));

    let scope_on_reject = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "reject".into(),
        rule_id: "cut:delve".into(),
        section: Some("notes".into()),
        global: false,
    })
    .unwrap_err();
    assert!(matches!(scope_on_reject, StudioError::Project { .. }));

    let unknown_action = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "pause".into(),
        rule_id: "cut:delve".into(),
        section: None,
        global: false,
    })
    .unwrap_err();
    assert!(matches!(unknown_action, StudioError::Project { .. }));

    // Confirm with section scope, then switch to global, then retire, then reject.
    let confirmed = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "confirm".into(),
        rule_id: "cut:delve".into(),
        section: Some("notes".into()),
        global: false,
    })
    .unwrap();
    assert_eq!(confirmed["status"], "confirmed");
    assert_eq!(confirmed["scope"], "notes");

    let global_confirmed = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "confirm".into(),
        rule_id: "cut:delve".into(),
        section: None,
        global: true,
    })
    .unwrap();
    assert_eq!(global_confirmed["scope"], serde_json::Value::Null);

    let retired = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "retire".into(),
        rule_id: "cut:delve".into(),
        section: None,
        global: false,
    })
    .unwrap();
    assert_eq!(retired["status"], "retired");
    let after_retire = rules_list(&voice).unwrap();
    assert!(after_retire.confirmed.is_empty());
    assert!(after_retire.retired.iter().any(|r| r.id == "cut:delve"));

    let rejected = rules_decide(&RulesDecideRequest {
        project: voice.clone(),
        action: "reject".into(),
        rule_id: "cut:delve".into(),
        section: None,
        global: false,
    })
    .unwrap();
    assert_eq!(rejected["status"], "rejected");

    // Precedence check: when rules.json contains the same rule ID across multiple
    // buckets, rejected > retired > confirmed MUST hold unconditionally.
    fs::write(
        voice.join("rules.json"),
        serde_json::json!({
            "kind": "ghostless-rules",
            "version": 1,
            "confirmed": {
                "cut:delve": { "at": "2026-12-09T00:00:00Z", "receipts": [], "pieces": [] },
                "add:examine": { "at": "2026-12-09T00:00:00Z", "receipts": [], "pieces": [] }
            },
            "retired": {
                "cut:delve": { "at": "2026-12-09T00:01:00Z" },
                "add:examine": { "at": "2026-12-09T00:01:00Z" }
            },
            "rejected": {
                "cut:delve": { "at": "2026-12-09T00:02:00Z" }
            },
            "scope": {}
        })
        .to_string(),
    )
    .unwrap();

    let resolved = rules_list(&voice).unwrap();
    // cut:delve is in rejected + retired + confirmed -> rejected wins.
    assert!(resolved.rejected.iter().any(|r| r.id == "cut:delve"));
    assert!(!resolved.retired.iter().any(|r| r.id == "cut:delve"));
    assert!(!resolved.confirmed.iter().any(|r| r.id == "cut:delve"));
    assert!(!resolved.hypotheses.iter().any(|r| r.id == "cut:delve"));

    // add:examine is in retired + confirmed -> retired wins.
    assert!(resolved.retired.iter().any(|r| r.id == "add:examine"));
    assert!(!resolved.confirmed.iter().any(|r| r.id == "add:examine"));
    assert!(!resolved.hypotheses.iter().any(|r| r.id == "add:examine"));

    let _ = ws.dir;
}

#[test]
fn checks_list_decide_and_rejected_check_precedence() {
    let (ws, voice, slugs) = project_with_rule_candidates();
    let slug = &slugs[0];

    // Path traversal slug must be rejected.
    let bad_slug = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "add".into(),
        target: "../escape".into(),
        section: None,
        global: false,
        text: Some("Avoid saying \"delve into\".".into()),
    })
    .unwrap_err();
    assert!(matches!(bad_slug, StudioError::Project { .. }));

    // Add a pending check to the first learned pair.
    let check_text = "Never use \"delve into\" in the opening.";
    let added = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "add".into(),
        target: slug.clone(),
        section: None,
        global: false,
        text: Some(check_text.into()),
    })
    .unwrap();
    let check_id = added[0]["id"].as_str().unwrap().to_string();

    let listed = checks_list(&voice).unwrap();
    assert_eq!(listed.pending.len(), 1);
    assert_eq!(listed.pending[0]["id"].as_str(), Some(check_id.as_str()));

    // Confirm with section scope, then switch to global, then reject.
    let confirmed = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "confirm".into(),
        target: check_id.clone(),
        section: Some("notes".into()),
        global: false,
        text: None,
    })
    .unwrap();
    assert_eq!(confirmed["status"], "confirmed");
    assert_eq!(confirmed["section"], "notes");

    let cleared = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "confirm".into(),
        target: check_id.clone(),
        section: None,
        global: true,
        text: None,
    })
    .unwrap();
    assert_eq!(cleared["section"], serde_json::Value::Null);

    let rejected = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "reject".into(),
        target: check_id.clone(),
        section: None,
        global: false,
        text: None,
    })
    .unwrap();
    assert_eq!(rejected["status"], "rejected");

    // Once rejected, re-adding the same check in a later edit MUST be refused.
    let revive_err = checks_decide(&ChecksDecideRequest {
        project: voice.clone(),
        action: "add".into(),
        target: slugs[1].clone(),
        section: None,
        global: false,
        text: Some(check_text.into()),
    })
    .unwrap_err();
    assert!(
        revive_err.to_string().contains("stays rejected"),
        "expected rejected-stays-rejected error, got {revive_err}"
    );

    // Even if checks.json contains the check in both confirmed and rejected,
    // rejected wins over confirmed.
    fs::write(
        voice.join("checks.json"),
        serde_json::json!({
            "kind": "ghostless-checks",
            "version": 1,
            "confirmed": {
                &check_id: {
                    "at": "2026-12-09T00:00:00Z",
                    "text": check_text,
                    "span": "delve into",
                    "polarity": "forbid",
                    "pair": slug,
                    "section": null
                }
            },
            "rejected": {
                &check_id: {
                    "at": "2026-12-09T00:01:00Z",
                    "text": check_text,
                    "span": "delve into",
                    "polarity": "forbid",
                    "pair": slug,
                    "section": null
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let summary = checks_list(&voice).unwrap();
    assert!(summary.confirmed.is_empty());
    assert!(summary.pending.is_empty());
    assert_eq!(summary.rejected.len(), 1);
    assert_eq!(summary.rejected[0]["id"].as_str(), Some(check_id.as_str()));

    let _ = ws.dir;
}

#[test]
fn session_finish_promote_save_note_and_receipt_invariants() {
    let ws = FixtureWorkspace::new();
    let voice = ws.root.join("voice");
    init_project(&voice, false, false).unwrap();
    ws.write(
        "voice/corpus/gold/notes/seed.md",
        "I keep the sentences short. I write plainly and skip filler.\n",
    );

    let service = StudioService::start_with_dirs(
        ws.root.join("recovery"),
        ws.root.join("locks"),
        Arc::new(|_| {}),
    );
    service.build_voice(&voice).unwrap();

    // Warm judge cache (1 miss).
    let _ = service.judge_text(&voice, "Plain draft.", None).unwrap();
    assert_eq!(service.judge_cache_stats(), (0, 1));

    // Start, snapshot, and finish an AI-first session with check + promote + rebuild.
    let draft = ws.write(
        "drafts/opener.md",
        "We should delve into the seamless tapestry of ideas.\n",
    );
    let started = service
        .session_start(&SessionStartRequest {
            project: voice.clone(),
            draft,
            section: Some("notes".into()),
            origin: "ai-first".into(),
            sources: vec!["notes.md".into()],
        })
        .unwrap();
    let session_id = started["id"].as_str().unwrap().to_string();

    service
        .session_snapshot(&SessionSnapshotRequest {
            project: voice.clone(),
            session: session_id.clone(),
            after: "Start with the concrete idea directly.\n".into(),
            notes: "Cut throat-clearing".into(),
        })
        .unwrap();

    let finished = service
        .session_finish(&SessionFinishRequest {
            project: voice.clone(),
            session: session_id.clone(),
            final_path: None,
            rebuild: true,
            promote: true,
            note: Some("Tightened opening line".into()),
            checks: vec!["Cut \"seamless tapestry\" from openings.".into()],
        })
        .unwrap();
    assert_eq!(finished["rebuilt"], serde_json::Value::Bool(true));
    assert_eq!(finished["promotion"]["tier"], "gold");
    let slug = finished["learnedPath"]
        .as_str()
        .unwrap()
        .strip_prefix("gold/")
        .unwrap()
        .to_string();

    // Rebuilding inside session_finish invalidated the stats cache, so the next judge
    // reloads voice-stats.json from disk (misses == 2).
    let _ = service.judge_text(&voice, "Plain draft.", None).unwrap();
    assert_eq!(service.judge_cache_stats().1, 2);

    // Re-finishing with the same final is idempotent (returns receipt); finishing
    // with a different final MUST fail without mutating the receipt.
    let idempotent = service
        .session_finish(&SessionFinishRequest {
            project: voice.clone(),
            session: session_id.clone(),
            final_path: None,
            rebuild: false,
            promote: false,
            note: None,
            checks: Vec::new(),
        })
        .unwrap();
    assert_eq!(idempotent["sessionId"], finished["sessionId"]);
    assert_eq!(idempotent["finalSha256"], finished["finalSha256"]);

    let different_final = ws.write("drafts/different.md", "A completely different ending.\n");
    let different_err = service
        .session_finish(&SessionFinishRequest {
            project: voice.clone(),
            session: session_id.clone(),
            final_path: Some(different_final),
            rebuild: false,
            promote: false,
            note: None,
            checks: Vec::new(),
        })
        .unwrap_err();
    assert!(
        different_err.to_string().contains("already finished"),
        "expected already-finished error, got {different_err}"
    );

    // Tampering with before.md fails beforeSha256 validation.
    fs::write(
        voice.join("sessions").join(&session_id).join("before.md"),
        "tampered baseline\n",
    )
    .unwrap();
    let baseline_err = service
        .session_finish(&SessionFinishRequest {
            project: voice.clone(),
            session: session_id,
            final_path: None,
            rebuild: false,
            promote: false,
            note: None,
            checks: Vec::new(),
        })
        .unwrap_err();
    assert!(
        baseline_err.to_string().contains("immutable baseline"),
        "expected immutable baseline error, got {baseline_err}"
    );

    // Demote back to edited, then promote to gold again via standalone promote IPC.
    let demoted = service
        .promote(&PromoteRequest {
            project: voice.clone(),
            slug: slug.clone(),
            demote: true,
        })
        .unwrap();
    assert_eq!(demoted["tier"], "edited");

    let promoted = service
        .promote(&PromoteRequest {
            project: voice.clone(),
            slug,
            demote: false,
        })
        .unwrap();
    assert_eq!(promoted["tier"], "gold");

    // Save durable style & audience notes (create then append).
    let style_created = service
        .save_note(&SaveNoteRequest {
            project: voice.clone(),
            kind: "style".into(),
            text: "Lead with the concrete example.".into(),
        })
        .unwrap();
    assert!(style_created.created);
    assert!(style_created.path.ends_with("STYLE.md"));

    let style_appended = save_note(&SaveNoteRequest {
        project: voice.clone(),
        kind: "style".into(),
        text: "Skip throat-clearing intros.".into(),
    })
    .unwrap();
    assert!(!style_appended.created);
    assert!(style_appended.appended);

    let audience = service
        .save_note(&SaveNoteRequest {
            project: voice.clone(),
            kind: "audience".into(),
            text: "Readers want direct tradeoffs, not hype.".into(),
        })
        .unwrap();
    assert!(audience.path.ends_with("AUDIENCE.md"));

    let bad_kind = service
        .save_note(&SaveNoteRequest {
            project: voice.clone(),
            kind: "unknown".into(),
            text: "Ignored".into(),
        })
        .unwrap_err();
    assert!(matches!(bad_kind, StudioError::Project { .. }));

    // Standalone promote helper also works.
    let bad_slug = promote(&PromoteRequest {
        project: voice,
        slug: "does-not-exist".into(),
        demote: false,
    })
    .unwrap_err();
    assert!(matches!(bad_slug, StudioError::Project { .. }));

    let _ = ws.dir;
}

#[test]
fn diff_hunks_and_revert_hunk_round_trip_json() {
    let before = "Café — alpha.\n\nMiddle line ✨.\n\nOmega line.\n";
    let after = "Café — alpha edited.\n\nMiddle line 🌟 updated.\n\nOmega edited.\n";

    let diff = compute_diff_hunks(before, after);
    assert_eq!(diff.hunks.len(), 3);
    assert_eq!(diff.before_words, 6);
    assert_eq!(diff.after_words, 8);
    assert_eq!(diff.word_delta, 2);

    // Verify camelCase IPC serialization matches `app/src/ipc.ts`.
    let diff_json = serde_json::to_value(&diff).unwrap();
    assert_eq!(diff_json["beforeWords"], 6);
    assert_eq!(diff_json["afterWords"], 8);
    assert_eq!(diff_json["wordDelta"], 2);
    let mid = &diff_json["hunks"][1];
    assert_eq!(mid["index"], 1);
    assert!(mid["beforeStartUtf16"].as_u64().is_some());
    assert!(mid["afterEndUtf16"].as_u64().is_some());
    assert_eq!(mid["removedPreview"], "Middle line ✨.");
    assert_eq!(mid["addedPreview"], "Middle line 🌟 updated.");

    // Reverting middle hunk leaves first and third hunks untouched.
    let reverted = apply_revert_hunk(before, after, 1).unwrap();
    assert!(reverted.reverted);
    assert_eq!(
        reverted.content,
        "Café — alpha edited.\n\nMiddle line ✨.\n\nOmega edited.\n"
    );
    assert_eq!(reverted.hunks.len(), 2);

    let rev_json = serde_json::to_value(&reverted).unwrap();
    assert_eq!(rev_json["reverted"], true);
    assert_eq!(rev_json["hunks"].as_array().unwrap().len(), 2);

    // Out-of-bounds hunk index fails with typed invalidInput error.
    let err = apply_revert_hunk(before, after, 99).unwrap_err();
    let err_json = serde_json::to_value(&err).unwrap();
    assert_eq!(err_json["code"], "invalidInput");
}

#[test]
fn studio_service_persists_rune_compatible_editor_state_and_serializes_concurrent_updates() {
    use ghostless_studio::{FontChoice, MeasurePreset, ThemeMode, UiPrefsPatch};
    use std::sync::{Arc, Barrier};
    use std::thread;

    let tmp = TempDir::new().unwrap();
    let recovery_dir = tmp.path().join("recovery");
    let lock_dir = tmp.path().join("locks");
    let state_path = tmp.path().join("editor-state.json");
    let ws_a = tmp.path().join("writing-a");
    let ws_b = tmp.path().join("writing-b");
    fs::create_dir_all(&ws_a).unwrap();
    fs::create_dir_all(&ws_b).unwrap();

    // Seed with a Rune-formatted editor-state.json file containing session links and open files.
    fs::write(
        &state_path,
        serde_json::to_string_pretty(&serde_json::json!({
            "recent_workspaces": [ws_a.to_string_lossy()],
            "last_workspace": ws_a.to_string_lossy(),
            "last_open_files": {
                ws_a.to_string_lossy().to_string(): ["drafts/intro.md"]
            },
            "session_links": {
                "/v::2026-12-09-s": {
                    "workspace_file": ws_a.join("drafts/intro.md").to_string_lossy(),
                    "last_synced_sha256": "abc123"
                }
            },
            "ui": {
                "sidebar_open": true,
                "sidebar_width": 250.0,
                "inspector_open": true,
                "inspector_width": 310.0,
                "autosave_workspace_files": true,
                "theme": "paper",
                "font_family": "serif",
                "font_size": 18.0,
                "measure": "wide",
                "show_all_files": false,
                "voice_lens": true,
                "spellcheck": false
            }
        }))
        .unwrap()
            + "\n",
    )
    .unwrap();

    let service = Arc::new(StudioService::start_with_paths(
        recovery_dir,
        lock_dir,
        state_path.clone(),
        Arc::new(|_| {}),
    ));

    let loaded = service.load_editor_state();
    assert_eq!(loaded.ui.theme, ThemeMode::Paper);
    assert_eq!(loaded.ui.font_family, FontChoice::Serif);
    assert_eq!(loaded.ui.font_size, 18.0);
    assert_eq!(loaded.ui.measure, MeasurePreset::Wide);
    assert!(loaded.ui.voice_lens);

    // Concurrent UI preference updates on distinct fields must not clobber each other.
    let barrier = Arc::new(Barrier::new(3));
    let s1 = Arc::clone(&service);
    let b1 = Arc::clone(&barrier);
    let t1 = thread::spawn(move || {
        b1.wait();
        s1.update_ui_prefs(&UiPrefsPatch {
            theme: Some(ThemeMode::Dark),
            ..UiPrefsPatch::default()
        })
        .unwrap();
    });

    let s2 = Arc::clone(&service);
    let b2 = Arc::clone(&barrier);
    let t2 = thread::spawn(move || {
        b2.wait();
        s2.update_ui_prefs(&UiPrefsPatch {
            font_family: Some(FontChoice::Mono),
            spellcheck: Some(true),
            ..UiPrefsPatch::default()
        })
        .unwrap();
    });

    let s3 = Arc::clone(&service);
    let b3 = Arc::clone(&barrier);
    let ws_b_clone = ws_b.clone();
    let t3 = thread::spawn(move || {
        b3.wait();
        s3.record_workspace(&ws_b_clone).unwrap();
    });

    t1.join().unwrap();
    t2.join().unwrap();
    t3.join().unwrap();

    let final_state = service.load_editor_state();
    assert_eq!(final_state.ui.theme, ThemeMode::Dark);
    assert_eq!(final_state.ui.font_family, FontChoice::Mono);
    assert!(final_state.ui.spellcheck);
    assert_eq!(final_state.ui.measure, MeasurePreset::Wide);
    assert_eq!(
        final_state.last_workspace,
        Some(ws_b.canonicalize().unwrap())
    );
    assert_eq!(
        final_state.session_links["/v::2026-12-09-s"].last_synced_sha256,
        "abc123"
    );
    assert_eq!(
        final_state.last_open_files[ws_a.to_string_lossy().as_ref()],
        vec!["drafts/intro.md".to_string()]
    );
}
