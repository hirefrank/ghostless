//! Parity tests verifying that `ghostless-studio`'s in-process `judge_text` IPC
//! handler produces the exact same JSON numbers and fields as `ghostless judge --json`
//! (and `ghostless bridge`'s `judge_text`) across all `fixtures/sample-voice/drafts/`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use ghostless_studio::{NEEDS_BUILD_ERROR, StudioJudgeResponse, StudioService};
use serde_json::{Value, json};
use tempfile::TempDir;

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create target dir");
    for entry in fs::read_dir(src).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let ty = entry.file_type().expect("file type");
        let dest_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dest_path);
        } else if ty.is_file() {
            fs::copy(entry.path(), &dest_path).expect("copy fixture file");
        }
    }
}

fn sample_voice_fixture() -> (TempDir, PathBuf) {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    let src = repo_root.join("fixtures/sample-voice");
    let tmp = TempDir::new().expect("create tempdir");
    let project_dir = tmp.path().join("sample-voice");
    copy_dir_recursive(&src, &project_dir);
    (tmp, project_dir)
}

fn run_cli_judge_json(project: &Path, draft: &Path, section: Option<&str>) -> (i32, Value) {
    let bin = env!("CARGO_BIN_EXE_ghostless");
    let mut cmd = Command::new(bin);
    cmd.arg("judge")
        .arg(draft)
        .arg("--project")
        .arg(project)
        .arg("--json");
    if let Some(sec) = section {
        cmd.arg("--section").arg(sec);
    }
    let output = cmd.output().expect("run ghostless judge --json");
    let code = output.status.code().unwrap_or(-1);
    assert!(
        code == 0 || code == 1,
        "unexpected exit code {code}: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "invalid JSON from ghostless judge --json ({err}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    });
    (code, parsed)
}

fn run_bridge_judge_json(project: &Path, text: &str, section: Option<&str>) -> Value {
    let bin = env!("CARGO_BIN_EXE_ghostless");
    let mut params = serde_json::Map::new();
    params.insert(
        "project".into(),
        Value::String(project.to_string_lossy().into_owned()),
    );
    params.insert("text".into(), Value::String(text.to_owned()));
    if let Some(sec) = section {
        params.insert("section".into(), Value::String(sec.to_owned()));
    }
    let request = json!({
        "id": 1,
        "method": "judge_text",
        "params": params,
    });
    let mut child = Command::new(bin)
        .arg("bridge")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ghostless bridge");
    writeln!(child.stdin.as_mut().unwrap(), "{request}").expect("write bridge request");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("wait for bridge");
    assert_eq!(output.status.code(), Some(0));
    let line = String::from_utf8(output.stdout).expect("utf8 stdout");
    let resp: Value = serde_json::from_str(line.trim()).expect("parse bridge json");
    assert_eq!(resp["ok"], Value::Bool(true), "bridge error: {resp}");
    resp["result"].clone()
}

#[test]
fn ipc_judge_matches_cli_judge_json_for_sample_voice_drafts() {
    let (tmp, project_dir) = sample_voice_fixture();
    let recovery_dir = tmp.path().join("recovery");
    let lock_dir = tmp.path().join("locks");
    let service = StudioService::start_with_dirs(recovery_dir, lock_dir, Arc::new(|_| {}));

    // Before building, IPC reports needsBuild cleanly.
    let pre_build = service
        .judge_text(&project_dir, "Draft text before build.\n", None)
        .expect("needsBuild should succeed");
    assert!(pre_build.is_needs_build());
    assert_eq!(
        serde_json::to_value(&pre_build).unwrap(),
        json!({
            "needsBuild": true,
            "error": NEEDS_BUILD_ERROR,
        })
    );

    // Build via CLI so voice-stats.json is generated identically to user workflows.
    let build_out = Command::new(env!("CARGO_BIN_EXE_ghostless"))
        .args(["build", "--project"])
        .arg(&project_dir)
        .output()
        .expect("run ghostless build");
    assert_eq!(
        build_out.status.code(),
        Some(0),
        "build failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    // Discover every draft in fixtures/sample-voice/drafts/.
    let mut drafts: Vec<PathBuf> = fs::read_dir(project_dir.join("drafts"))
        .expect("read drafts dir")
        .map(|entry| entry.expect("draft entry").path())
        .filter(|path| path.is_file())
        .collect();
    drafts.sort();
    assert!(
        drafts.len() >= 2,
        "expected ai-ish.md and closer.md in sample-voice/drafts, found {drafts:?}"
    );

    for draft_path in &drafts {
        let draft_text = fs::read_to_string(draft_path).expect("read draft");
        for section in [None, Some("notes"), Some("archive")] {
            let (cli_code, cli_json) = run_cli_judge_json(&project_dir, draft_path, section);
            let ipc_resp = service
                .judge_text(&project_dir, &draft_text, section)
                .expect("in-process judge_text");
            let StudioJudgeResponse::Report(ref full) = ipc_resp else {
                panic!("expected Report after build, got {ipc_resp:?}");
            };

            // Exit code matches report.ok (0 pass, 1 fail).
            assert_eq!(cli_code, if full.report.ok { 0 } else { 1 });

            // Underlying JudgeReport serializes identically to `ghostless judge --json`.
            let report_only_json = serde_json::to_value(&full.report).unwrap();
            assert_eq!(
                report_only_json,
                cli_json,
                "IPC JudgeReport mismatch vs CLI `ghostless judge --json` for {} (section={section:?})",
                draft_path.display()
            );

            // Stripping only the two inspector-enrichment keys from the full IPC payload
            // also equals CLI JSON verbatim.
            let ipc_full_json = serde_json::to_value(&ipc_resp).unwrap();
            let mut stripped = ipc_full_json.as_object().unwrap().clone();
            let available_sections = stripped.remove("availableSections").unwrap();
            let confirmed_checks = stripped.remove("confirmedChecks").unwrap();
            assert_eq!(available_sections, json!(["archive", "notes"]));
            assert_eq!(confirmed_checks, json!([]));
            assert_eq!(
                Value::Object(stripped),
                cli_json,
                "IPC payload (minus UI metadata) mismatch for {} (section={section:?})",
                draft_path.display()
            );

            // Full IPC payload also matches `ghostless bridge`'s `judge_text` verbatim.
            let bridge_json = run_bridge_judge_json(&project_dir, &draft_text, section);
            assert_eq!(
                ipc_full_json,
                bridge_json,
                "IPC payload mismatch vs `ghostless bridge` for {} (section={section:?})",
                draft_path.display()
            );
        }
    }

    // Mtime-keyed StatsCache served the first call as a miss and every subsequent call as a hit.
    let (hits, misses) = service.judge_cache_stats();
    assert_eq!(misses, 1, "expected exactly 1 voice-stats.json disk load");
    assert_eq!(
        hits,
        (drafts.len() * 3 - 1) as u64,
        "expected subsequent judge calls to hit the mtime cache"
    );

    // Extra edge cases: empty draft and draft with placeholders also match CLI judge JSON verbatim.
    for (name, body) in [
        ("empty.md", "   \n"),
        (
            "placeholders.md",
            "I keep this short. [WRITER: add your example here] And it ends cleanly.\n",
        ),
    ] {
        let path = tmp.path().join(name);
        fs::write(&path, body).unwrap();
        let (_, cli_json) = run_cli_judge_json(&project_dir, &path, None);
        let ipc_resp = service.judge_text(&project_dir, body, None).unwrap();
        let report_json = serde_json::to_value(ipc_resp.report().unwrap()).unwrap();
        assert_eq!(report_json, cli_json, "mismatch for {name}");
    }
}
