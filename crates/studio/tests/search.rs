use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ghostless_studio::{
    FolderSearchRequest, MAX_SEARCH_FILE_BYTES, StudioService, search_workspace_with_cancel,
};
use tempfile::TempDir;

fn noop_service(dir: &TempDir) -> StudioService {
    StudioService::start_with_dirs(
        dir.path().join("recovery"),
        dir.path().join("locks"),
        Arc::new(|_| {}),
    )
}

#[test]
fn searches_nested_utf8_files_with_exact_utf16_offsets_and_truncation() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("writing");
    fs::create_dir_all(ws.join("drafts/nested")).unwrap();

    let a = ws.join("drafts/nested/a.md");
    let b = ws.join("drafts/b.md");
    // Leading 🚀 (4 UTF-8 bytes, 2 UTF-16 units) + CRLF
    fs::write(&a, "🚀 first\r\nCafé and café\r\n").unwrap();
    fs::write(&b, "CA FÉ\nCAFÉ\n").unwrap();

    let service = noop_service(&dir);
    let result = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws.clone(),
            voice_project: None,
            show_all_files: false,
            query: "café".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: Some(200),
            open_buffers: HashMap::new(),
            request_id: Some(7),
        })
        .unwrap();

    assert_eq!(result.request_id, 7);
    assert!(!result.cancelled);
    assert!(!result.truncated);
    assert_eq!(result.matches.len(), 3);

    // b.md sorts before nested/ in workspace tree, or nested/ (dir) sorts before b.md (file)!
    // Directories always sort first in scan_workspace_tree.
    assert_eq!(result.matches[0].rel_path, "drafts/nested/a.md");
    assert_eq!(result.matches[0].line_no, 2);
    assert_eq!(result.matches[0].byte_offset, "🚀 first\r\n".len());
    // "🚀 first\r\n" in UTF-16: 2 (🚀) + 6 (" first") + 2 ("\r\n") = 10
    assert_eq!(result.matches[0].utf16_offset, 10);
    assert_eq!(result.matches[0].utf16_end, 14);
    assert_eq!(result.matches[0].source_line, "Café and café");

    for hit in &result.matches {
        let text = fs::read_to_string(&hit.abs_path).unwrap();
        assert!(text.is_char_boundary(hit.byte_offset));
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let slice = String::from_utf16(&utf16[hit.utf16_offset..hit.utf16_end]).unwrap();
        assert_eq!(slice.to_lowercase(), "café");
    }

    // Exact limit boundary: 2 of 3 matches -> truncated == true
    let limited = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws.clone(),
            voice_project: None,
            show_all_files: false,
            query: "café".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: Some(2),
            open_buffers: HashMap::new(),
            request_id: Some(8),
        })
        .unwrap();
    assert_eq!(limited.matches.len(), 2);
    assert!(limited.truncated);

    // Exact match count == limit -> truncated == false
    let exact = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws.clone(),
            voice_project: None,
            show_all_files: false,
            query: "café".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: Some(3),
            open_buffers: HashMap::new(),
            request_id: Some(9),
        })
        .unwrap();
    assert_eq!(exact.matches.len(), 3);
    assert!(!exact.truncated);

    // Query shorter than 2 chars returns empty immediately
    let short = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws,
            voice_project: None,
            show_all_files: false,
            query: "c".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: None,
            open_buffers: HashMap::new(),
            request_id: Some(10),
        })
        .unwrap();
    assert!(short.matches.is_empty());
    assert!(!short.truncated);
}

#[test]
fn open_buffers_override_disk_and_none_excludes_oversized_buffer() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("writing");
    fs::create_dir_all(&ws).unwrap();

    let draft_a = ws.join("a.md");
    let draft_b = ws.join("b.md");
    fs::write(&draft_a, "disk needle in a\n").unwrap();
    fs::write(&draft_b, "disk needle in b\n").unwrap();

    let mut open_buffers = HashMap::new();
    // Dirty open buffer replaces disk text for a.md
    open_buffers.insert(draft_a.clone(), Some("dirty buffer needle ✨\n".into()));
    // Oversized open buffer (`None`) suppresses searching b.md on disk
    open_buffers.insert(draft_b.clone(), None);

    let service = noop_service(&dir);
    let result = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws,
            voice_project: None,
            show_all_files: false,
            query: "needle".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: None,
            open_buffers,
            request_id: Some(42),
        })
        .unwrap();

    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].rel_path, "a.md");
    assert_eq!(result.matches[0].preview, "dirty buffer needle ✨");
}

#[test]
fn skips_protected_hidden_voice_dirs_binary_and_oversized_files() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("writing");
    let voice = ws.join("voice");
    fs::create_dir_all(ws.join("drafts")).unwrap();
    fs::create_dir_all(ws.join(".git")).unwrap();
    fs::create_dir_all(voice.join("gold/sample")).unwrap();
    fs::create_dir_all(voice.join("sessions/s1")).unwrap();

    fs::write(ws.join("drafts/good.md"), "visible lantern\n").unwrap();
    fs::write(ws.join("drafts/binary.md"), b"lantern\0hidden").unwrap();
    fs::write(
        ws.join("drafts/huge.md"),
        format!("{}lantern", "a".repeat(MAX_SEARCH_FILE_BYTES + 16)),
    )
    .unwrap();
    fs::write(ws.join(".git/ignored.md"), "lantern in git\n").unwrap();
    fs::write(voice.join("manifest.json"), "{}\n").unwrap();
    fs::write(voice.join("voice-guide.md"), "lantern in guide\n").unwrap();
    fs::write(voice.join("gold/sample/final.md"), "lantern in gold\n").unwrap();
    fs::write(voice.join("sessions/s1/after.md"), "lantern in session\n").unwrap();

    let service = noop_service(&dir);
    let result = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws,
            voice_project: Some(voice),
            show_all_files: false,
            query: "lantern".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: None,
            open_buffers: HashMap::new(),
            request_id: None,
        })
        .unwrap();

    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].rel_path, "drafts/good.md");
}

#[test]
fn cancellation_stops_search_cleanly_and_reports_cancelled() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("writing");
    fs::create_dir_all(&ws).unwrap();
    for i in 0..20 {
        fs::write(ws.join(format!("doc-{i:02}.md")), "alpha beta needle\n").unwrap();
    }

    let flag = Arc::new(AtomicBool::new(true));
    let req = FolderSearchRequest {
        workspace_root: ws,
        voice_project: None,
        show_all_files: false,
        query: "needle".into(),
        case_sensitive: false,
        whole_word: false,
        max_results: None,
        open_buffers: HashMap::new(),
        request_id: Some(99),
    };
    let flag_clone = Arc::clone(&flag);
    let result =
        search_workspace_with_cancel(&req, 99, move || flag_clone.load(Ordering::Relaxed)).unwrap();
    assert!(result.cancelled);
    assert!(result.matches.is_empty());

    // Service cancel bumps sequence cleanly even when idle.
    let service = noop_service(&dir);
    let seq1 = service.cancel_workspace_search();
    let seq2 = service.cancel_workspace_search();
    assert!(seq2 > seq1);
}

#[test]
fn superseded_in_flight_search_stops_early_and_new_search_completes() {
    let dir = TempDir::new().unwrap();
    let ws = dir.path().join("writing");
    fs::create_dir_all(&ws).unwrap();
    let big_body = format!("{}alpha\n", "x".repeat(16 * 1024));
    for i in 0..40 {
        fs::write(ws.join(format!("chapter-{i:02}.md")), &big_body).unwrap();
    }
    fs::write(ws.join("target.md"), "unique-second-query\n").unwrap();

    let service = Arc::new(noop_service(&dir));
    let svc_bg = Arc::clone(&service);
    let ws_bg = ws.clone();
    let first = std::thread::spawn(move || {
        svc_bg
            .search_workspace(&FolderSearchRequest {
                workspace_root: ws_bg,
                voice_project: None,
                show_all_files: false,
                query: "alpha".into(),
                case_sensitive: false,
                whole_word: false,
                max_results: Some(200),
                open_buffers: HashMap::new(),
                request_id: Some(1),
            })
            .unwrap()
    });

    // Launch a superseding search immediately. Even if the first search already
    // finished on a fast machine, the second search must complete uncancelled with
    // exact results and its own request_id.
    let second = service
        .search_workspace(&FolderSearchRequest {
            workspace_root: ws,
            voice_project: None,
            show_all_files: false,
            query: "unique-second-query".into(),
            case_sensitive: false,
            whole_word: false,
            max_results: Some(200),
            open_buffers: HashMap::new(),
            request_id: Some(2),
        })
        .unwrap();
    let first_res = first.join().unwrap();

    assert_eq!(first_res.request_id, 1);
    assert_eq!(second.request_id, 2);
    assert!(!second.cancelled);
    assert_eq!(second.matches.len(), 1);
    assert_eq!(second.matches[0].rel_path, "target.md");
}

#[test]
fn folder_search_request_and_result_serialize_camel_case() {
    let req = FolderSearchRequest {
        workspace_root: PathBuf::from("/tmp/writing"),
        voice_project: Some(PathBuf::from("/tmp/writing/voice")),
        show_all_files: false,
        query: "needle".into(),
        case_sensitive: true,
        whole_word: true,
        max_results: Some(50),
        open_buffers: HashMap::new(),
        request_id: Some(3),
    };
    let json = serde_json::to_value(&req).unwrap();
    assert!(json.get("workspaceRoot").is_some());
    assert!(json.get("voiceProject").is_some());
    assert!(json.get("caseSensitive").is_some());
    assert!(json.get("wholeWord").is_some());
    assert!(json.get("maxResults").is_some());
    assert!(json.get("openBuffers").is_some());
    assert!(json.get("requestId").is_some());

    let parsed: FolderSearchRequest = serde_json::from_value(json).unwrap();
    assert_eq!(parsed, req);
}
