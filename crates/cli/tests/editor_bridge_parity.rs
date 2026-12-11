//! Integration parity tests for Milestone 1c-prep:
//! 1. Drives `ghostless bridge` through the exact NDJSON request sequence that
//!    `editor/src/bridge.rs` serializes and compares every reply line
//!    byte-for-byte against the frozen Python oracle (`python3 -m ghostless bridge`).
//! 2. Runs a standalone copy of the compiled `ghostless` binary outside the repo
//!    checkout to verify embedded `skills/*/SKILL.md` installation and reset.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde::Serialize;
use serde_json::{Value, json};
use tempfile::Builder;

/// Exact wire representation of `editor/src/bridge.rs::BridgeOp`.
#[derive(Clone, Debug, Serialize)]
#[serde(
    tag = "method",
    content = "params",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum EditorBridgeOp {
    JudgeText {
        project: PathBuf,
        text: String,
        section: Option<String>,
    },
    Build {
        project: PathBuf,
    },
    SessionsList {
        project: PathBuf,
    },
    SessionStart {
        project: PathBuf,
        draft: PathBuf,
        section: Option<String>,
        origin: String,
        sources: Vec<String>,
    },
    SessionFinish {
        project: PathBuf,
        session: String,
        note: Option<String>,
        checks: Vec<String>,
        rebuild: bool,
        promote: bool,
        #[serde(rename = "final")]
        final_path: Option<PathBuf>,
    },
    RulesList {
        project: PathBuf,
    },
    RulesDecide {
        project: PathBuf,
        action: String,
        rule_id: String,
        section: Option<String>,
        global: bool,
    },
    ChecksList {
        project: PathBuf,
    },
    ChecksDecide {
        project: PathBuf,
        action: String,
        target: String,
        section: Option<String>,
        global: bool,
        text: Option<String>,
    },
    SaveNote {
        project: PathBuf,
        kind: String,
        text: String,
    },
    Promote {
        project: PathBuf,
        slug: String,
        demote: bool,
    },
}

#[derive(Serialize)]
struct EditorRequest<'a> {
    id: u64,
    #[serde(flatten)]
    op: &'a EditorBridgeOp,
}

fn encode_editor_op(id: u64, op: &EditorBridgeOp) -> String {
    serde_json::to_string(&EditorRequest { id, op }).expect("serialize editor bridge op")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root must exist")
}

fn find_python_311() -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(explicit) = std::env::var("GHOSTLESS_PYTHON")
        && !explicit.is_empty()
    {
        candidates.push(explicit);
    }
    candidates.push("python3".to_string());
    candidates.push("python".to_string());

    for cand in candidates {
        let ok = Command::new(&cand)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3, 11))"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if ok {
            return Some(cand);
        }
    }
    None
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create dir");
    for entry in fs::read_dir(src).expect("read dir") {
        let entry = entry.expect("dir entry");
        let ft = entry.file_type().expect("file type");
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else if ft.is_file() {
            fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

fn match_iso_timestamp_len(s: &[u8]) -> Option<usize> {
    if s.len() < 20 {
        return None;
    }
    let ok = s[0..4].iter().all(u8::is_ascii_digit)
        && s[4] == b'-'
        && s[5..7].iter().all(u8::is_ascii_digit)
        && s[7] == b'-'
        && s[8..10].iter().all(u8::is_ascii_digit)
        && s[10] == b'T'
        && s[11..13].iter().all(u8::is_ascii_digit)
        && s[13] == b':'
        && s[14..16].iter().all(u8::is_ascii_digit)
        && s[16] == b':'
        && s[17..19].iter().all(u8::is_ascii_digit);
    if !ok {
        return None;
    }
    let mut pos = 19;
    if pos < s.len() && s[pos] == b'.' {
        let start = pos + 1;
        let mut end = start;
        while end < s.len() && s[end].is_ascii_digit() {
            end += 1;
        }
        if end == start {
            return None;
        }
        pos = end;
    }
    if pos < s.len() && s[pos] == b'Z' {
        Some(pos + 1)
    } else if pos + 6 <= s.len() && &s[pos..pos + 6] == b"+00:00" {
        Some(pos + 6)
    } else {
        None
    }
}

fn normalize_line(line: &str, tmp_paths: &[String]) -> String {
    let mut out = line.to_string();
    let mut sorted: Vec<&str> = tmp_paths.iter().map(String::as_str).collect();
    sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
    sorted.dedup();
    for path in sorted {
        if !path.is_empty() {
            out = out.replace(path, "<TMP>");
        }
    }

    let bytes = out.as_bytes();
    let mut cleaned = String::with_capacity(out.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = match_iso_timestamp_len(&bytes[i..]) {
            cleaned.push_str("<TIMESTAMP>");
            i += len;
        } else {
            let ch = out[i..].chars().next().unwrap();
            cleaned.push(ch);
            i += ch.len_utf8();
        }
    }
    cleaned
}

enum CliTarget {
    Rust(String),
    Python { python: String, lib_dir: PathBuf },
}

impl CliTarget {
    fn build_bridge_command(&self, cwd: &Path, home: &Path) -> Command {
        let mut cmd = match self {
            CliTarget::Rust(bin) => {
                let mut c = Command::new(bin);
                c.arg("bridge");
                c
            }
            CliTarget::Python { python, lib_dir } => {
                let mut c = Command::new(python);
                c.args(["-m", "ghostless", "bridge"]);
                c.env("PYTHONPATH", lib_dir);
                c
            }
        };
        cmd.current_dir(cwd)
            .env_remove("GHOSTLESS_PROJECT")
            .env_remove("GHOSTLESS_SUITE")
            .env_remove("GHOSTLESS_LAUNCHER")
            .env_remove("GHOSTLESS_STABLE_LAUNCHER")
            .env_remove("GHOSTLESS_EDITOR")
            .env_remove("GHOSTLESS_SKILLS_DIR")
            .env("GHOSTLESS_NO_UPDATE", "1")
            .env("PYTHONUTF8", "1")
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("GHOSTLESS_HOME", home.join(".ghostless"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

struct LiveBridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl LiveBridge {
    fn spawn(target: &CliTarget, cwd: &Path, home: &Path) -> Self {
        let mut child = target
            .build_bridge_command(cwd, home)
            .spawn()
            .expect("spawn bridge process");
        let stdin = child.stdin.take().expect("bridge stdin");
        let stdout = BufReader::new(child.stdout.take().expect("bridge stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn exchange(&mut self, request_line: &str) -> String {
        self.stdin
            .write_all(request_line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .expect("write NDJSON request");
        let mut reply = String::new();
        let n = self
            .stdout
            .read_line(&mut reply)
            .expect("read NDJSON reply");
        assert!(n > 0, "bridge closed stdout unexpectedly");
        reply
    }

    fn finish(self) {
        drop(self.stdin);
        let output = self.child.wait_with_output().expect("wait bridge exit");
        assert!(
            output.status.success(),
            "bridge exited non-zero ({:?}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "expected empty bridge stderr, got: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

fn run_oneshot_bridge(target: &CliTarget, cwd: &Path, home: &Path, request_line: &str) -> String {
    let mut child = target
        .build_bridge_command(cwd, home)
        .spawn()
        .expect("spawn oneshot bridge");
    {
        let mut stdin = child.stdin.take().expect("oneshot stdin");
        stdin
            .write_all(request_line.as_bytes())
            .and_then(|_| stdin.write_all(b"\n"))
            .expect("write oneshot request");
    }
    let output = child.wait_with_output().expect("wait oneshot bridge");
    assert!(
        output.status.success(),
        "oneshot bridge exited {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "expected empty oneshot stderr, got: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("oneshot UTF-8 stdout")
}

/// Drive the exact NDJSON request sequence that `editor/src/bridge.rs` sends
/// (all 11 `BridgeOp` variants + the 3 CLI-only methods + one-shot `session_finish`
/// + protocol validation error) and return `(label, normalized_ndjson_line)` pairs.
fn run_editor_bridge_sequence(
    target: &CliTarget,
    sample_voice: &Path,
) -> Vec<(&'static str, String)> {
    let tmp = Builder::new()
        .prefix("ghostless-bridge-parity-")
        .tempdir()
        .expect("create tempdir");
    let raw_tmp = tmp.path().to_path_buf();
    let tmp_dir = fs::canonicalize(&raw_tmp).expect("canonicalize tempdir");
    let home = tmp_dir.join("home");
    fs::create_dir_all(&home).expect("create home");

    let workspace = tmp_dir.join("Writing Studio");
    let nested = workspace.join("seeds/demo");
    fs::create_dir_all(&nested).expect("create nested dir");
    let project = workspace.join("voice");
    copy_dir_recursive(sample_voice, &project);

    // Seed a confirmed rule in rules.json (exact structure from editor/src/bridge/hygiene.rs)
    // so rules_list and rules_decide operate on concrete rule state.
    fs::write(
        project.join("rules.json"),
        concat!(
            r#"{"kind":"ghostless-rules","version":1,"#,
            r#""confirmed":{"cut:delve":{"at":"2026-01-02T00:00:00Z","receipts":["gold/first"]}},"#,
            r#""rejected":{},"retired":{},"scope":{"cut:delve":"notes"}}"#
        ),
    )
    .expect("write rules.json");

    let draft = nested.join("draft.md");
    let draft_before = concat!(
        "# The late train\n\n",
        "Level 9: It's not a note, it's a framework. We can delve into what waiting does.\n"
    );
    fs::write(&draft, draft_before).expect("write draft.md");

    let tmp_paths = vec![
        tmp_dir.to_string_lossy().into_owned(),
        raw_tmp.to_string_lossy().into_owned(),
    ];
    let norm = |s: &str| normalize_line(s, &tmp_paths);

    let mut bridge = LiveBridge::spawn(target, &workspace, &home);
    let mut transcript: Vec<(&'static str, String)> = Vec::new();
    let mut next_id = 1u64;
    let send = |bridge: &mut LiveBridge,
                transcript: &mut Vec<(&'static str, String)>,
                label: &'static str,
                req: String|
     -> Value {
        let reply_raw = bridge.exchange(&req);
        let parsed: Value = serde_json::from_str(&reply_raw)
            .unwrap_or_else(|err| panic!("[{label}] invalid JSON reply: {err}\n{reply_raw}"));
        transcript.push((label, norm(&reply_raw)));
        parsed
    };

    // 1. ping
    let ping_req = json!({"id": next_id, "method": "ping", "params": {}}).to_string();
    next_id += 1;
    let r = send(&mut bridge, &mut transcript, "ping", ping_req);
    assert_eq!(r["ok"], true);

    // 2. resolve_project from nested workspace folder
    let resolve_req = json!({
        "id": next_id,
        "method": "resolve_project",
        "params": {"path": nested}
    })
    .to_string();
    next_id += 1;
    let r = send(&mut bridge, &mut transcript, "resolve_project", resolve_req);
    assert_eq!(r["ok"], true);

    // 3. judge_text BEFORE build -> needsBuild: true
    let r = send(
        &mut bridge,
        &mut transcript,
        "judge_text_needs_build",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::JudgeText {
                project: project.clone(),
                text: draft_before.to_string(),
                section: None,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["result"]["needsBuild"], true);

    // 4. build
    let r = send(
        &mut bridge,
        &mut transcript,
        "build",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::Build {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 5. judge_text AFTER build (section: null)
    let r = send(
        &mut bridge,
        &mut transcript,
        "judge_text_all",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::JudgeText {
                project: project.clone(),
                text: draft_before.to_string(),
                section: None,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 6. judge_text with section: "notes"
    let r = send(
        &mut bridge,
        &mut transcript,
        "judge_text_notes",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::JudgeText {
                project: project.clone(),
                text: draft_before.to_string(),
                section: Some("notes".to_string()),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 7. sessions_list (empty)
    let r = send(
        &mut bridge,
        &mut transcript,
        "sessions_list_empty",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SessionsList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["result"], json!([]));

    // 8. session_start
    let r = send(
        &mut bridge,
        &mut transcript,
        "session_start",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SessionStart {
                project: project.clone(),
                draft: draft.clone(),
                section: Some("notes".to_string()),
                origin: "ai-first".to_string(),
                sources: vec!["https://example.org/late-train".to_string()],
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);
    let session_id = r["result"]["id"].as_str().expect("session id").to_string();

    // 9. sessions_list (1 open session)
    let r = send(
        &mut bridge,
        &mut transcript,
        "sessions_list_open",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SessionsList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 10. session_snapshot (UTF-8 after + notes)
    let snap_req = json!({
        "id": next_id,
        "method": "session_snapshot",
        "params": {
            "project": project,
            "session": session_id,
            "after": "# The late train\n\nI made the final train. Café was still open.\n",
            "notes": "Cut the Level 9 opener and filler."
        }
    })
    .to_string();
    next_id += 1;
    let r = send(&mut bridge, &mut transcript, "session_snapshot", snap_req);
    assert_eq!(r["ok"], true);

    // 11. One-shot session_finish (mirrors editor/src/bridge.rs::session_finish on a dedicated process)
    let finish_req = encode_editor_op(
        1,
        &EditorBridgeOp::SessionFinish {
            project: project.clone(),
            session: session_id.clone(),
            note: Some("Tightened opening and kept the café line.".to_string()),
            checks: vec![r#"The opener avoids "Level 9:"."#.to_string()],
            rebuild: true,
            promote: false,
            final_path: None,
        },
    );
    let finish_raw = run_oneshot_bridge(target, &workspace, &home, &finish_req);
    let finish_val: Value = serde_json::from_str(&finish_raw).expect("parse oneshot finish");
    assert_eq!(
        finish_val["ok"], true,
        "session_finish failed: {finish_raw}"
    );
    transcript.push(("session_finish_oneshot", norm(&finish_raw)));

    let learned_path = finish_val["result"]["learnedPath"]
        .as_str()
        .expect("learnedPath")
        .to_string();
    let slug = learned_path
        .strip_prefix("gold/")
        .expect("gold/ prefix")
        .to_string();

    // 12. sessions_list (1 finished session with editRate + learnedPath)
    let r = send(
        &mut bridge,
        &mut transcript,
        "sessions_list_finished",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SessionsList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 13. promote (ai-first edited -> gold)
    let r = send(
        &mut bridge,
        &mut transcript,
        "promote",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::Promote {
                project: project.clone(),
                slug: slug.clone(),
                demote: false,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 14. demote (gold -> edited)
    let r = send(
        &mut bridge,
        &mut transcript,
        "demote",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::Promote {
                project: project.clone(),
                slug: slug.clone(),
                demote: true,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 15. checks_list (has the pending check saved during session_finish)
    let r = send(
        &mut bridge,
        &mut transcript,
        "checks_list_pending",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::ChecksList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);
    let first_check_id = r["result"]["pending"][0]["id"]
        .as_str()
        .expect("pending check id")
        .to_string();

    // 16. checks_decide confirm (global: true, section: null)
    let r = send(
        &mut bridge,
        &mut transcript,
        "checks_decide_confirm",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::ChecksDecide {
                project: project.clone(),
                action: "confirm".to_string(),
                target: first_check_id,
                section: None,
                global: true,
                text: None,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 17. checks_decide add on the learned pair slug
    let r = send(
        &mut bridge,
        &mut transcript,
        "checks_decide_add",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::ChecksDecide {
                project: project.clone(),
                action: "add".to_string(),
                target: slug.clone(),
                section: None,
                global: false,
                text: Some(r#"Keep the word "Café" in the draft."#.to_string()),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);
    let added_check_id = r["result"][0]["id"]
        .as_str()
        .expect("added check id")
        .to_string();

    // 18. checks_decide reject
    let r = send(
        &mut bridge,
        &mut transcript,
        "checks_decide_reject",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::ChecksDecide {
                project: project.clone(),
                action: "reject".to_string(),
                target: added_check_id,
                section: None,
                global: false,
                text: None,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 19. checks_list after confirm + reject
    let r = send(
        &mut bridge,
        &mut transcript,
        "checks_list_final",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::ChecksList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 20. judge_text after confirmed check exists (exercises confirmedChecks payload)
    let r = send(
        &mut bridge,
        &mut transcript,
        "judge_text_with_confirmed_checks",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::JudgeText {
                project: project.clone(),
                text: draft_before.to_string(),
                section: Some("notes".to_string()),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 21. rules_list
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_list_initial",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 22. rules_decide confirm (global: true)
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_decide_confirm_global",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesDecide {
                project: project.clone(),
                action: "confirm".to_string(),
                rule_id: "cut:delve".to_string(),
                section: None,
                global: true,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 23. rules_decide retire
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_decide_retire",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesDecide {
                project: project.clone(),
                action: "retire".to_string(),
                rule_id: "cut:delve".to_string(),
                section: None,
                global: false,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 24. rules_decide reject
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_decide_reject",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesDecide {
                project: project.clone(),
                action: "reject".to_string(),
                rule_id: "cut:delve".to_string(),
                section: None,
                global: false,
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 25. rules_list final
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_list_final",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesList {
                project: project.clone(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 26. save_note (style)
    let r = send(
        &mut bridge,
        &mut transcript,
        "save_note_style",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SaveNote {
                project: project.clone(),
                kind: "style".to_string(),
                text: "Every claim needs a source.".to_string(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 27. save_note (audience)
    let r = send(
        &mut bridge,
        &mut transcript,
        "save_note_audience",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::SaveNote {
                project: project.clone(),
                kind: "audience".to_string(),
                text: "Readers know the domain terms.".to_string(),
            },
        ),
    );
    next_id += 1;
    assert_eq!(r["ok"], true);

    // 28. protocol error: combining global: true and section: Some(...)
    let r = send(
        &mut bridge,
        &mut transcript,
        "rules_decide_global_and_section_error",
        encode_editor_op(
            next_id,
            &EditorBridgeOp::RulesDecide {
                project: project.clone(),
                action: "confirm".to_string(),
                rule_id: "cut:delve".to_string(),
                section: Some("notes".to_string()),
                global: true,
            },
        ),
    );
    assert_eq!(r["ok"], false);

    bridge.finish();
    transcript
}

#[test]
fn editor_bridge_ndjson_sequence_matches_python_byte_for_byte() {
    let root = repo_root();
    let sample_voice = root.join("fixtures/sample-voice");
    let python = find_python_311()
        .expect("Python 3.11+ is required to verify live byte-for-byte bridge parity");

    let rust_target = CliTarget::Rust(env!("CARGO_BIN_EXE_ghostless").to_string());
    let python_target = CliTarget::Python {
        python,
        lib_dir: root.join("lib"),
    };

    let rust_transcript = run_editor_bridge_sequence(&rust_target, &sample_voice);
    let python_transcript = run_editor_bridge_sequence(&python_target, &sample_voice);

    assert_eq!(rust_transcript.len(), python_transcript.len());
    for ((r_label, r_line), (p_label, p_line)) in
        rust_transcript.iter().zip(python_transcript.iter())
    {
        assert_eq!(r_label, p_label);
        assert_eq!(
            r_line, p_line,
            "[{r_label}] Rust bridge NDJSON line diverged from Python oracle"
        );
    }
}

#[test]
fn standalone_binary_install_skills_from_embedded_bytes() {
    let root = repo_root();
    let tmp = Builder::new()
        .prefix("ghostless-standalone-bin-")
        .tempdir()
        .expect("create tempdir");
    let base = fs::canonicalize(tmp.path()).expect("canonicalize tempdir");
    let bin_dir = base.join("bin");
    let home_dir = base.join("home");
    let empty_cwd = base.join("work");
    fs::create_dir_all(&bin_dir).expect("create bin dir");
    fs::create_dir_all(&home_dir).expect("create home dir");
    fs::create_dir_all(&empty_cwd).expect("create cwd");

    let standalone_bin = bin_dir.join(if cfg!(windows) {
        "ghostless.exe"
    } else {
        "ghostless"
    });
    fs::copy(env!("CARGO_BIN_EXE_ghostless"), &standalone_bin)
        .expect("copy ghostless binary outside repo");

    let run = |args: &[&str]| {
        Command::new(&standalone_bin)
            .args(args)
            .current_dir(&empty_cwd)
            .env_remove("GHOSTLESS_SUITE")
            .env_remove("GHOSTLESS_SKILLS_DIR")
            .env_remove("GHOSTLESS_LAUNCHER")
            .env_remove("GHOSTLESS_PROJECT")
            .env("GHOSTLESS_NO_UPDATE", "1")
            .env("HOME", &home_dir)
            .env("USERPROFILE", &home_dir)
            .env("GHOSTLESS_HOME", home_dir.join(".ghostless"))
            .env("PATH", "")
            .stdin(Stdio::null())
            .output()
            .expect("run standalone ghostless")
    };

    let install = run(&["install-skills", "--agent", "cursor"]);
    assert_eq!(
        install.status.code(),
        Some(0),
        "standalone install-skills failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&install.stdout),
        String::from_utf8_lossy(&install.stderr)
    );
    let install_stdout = String::from_utf8_lossy(&install.stdout);
    assert!(install_stdout.contains("ghostless skills installed: 3; existing paths kept: 0"));
    assert!(install_stdout.contains("launcher skipped (standalone binary)"));
    assert!(!home_dir.join(".ghostless/suite-root").exists());

    for skill in ["ghostless-draft", "ghostless-edit", "ghostless-learn"] {
        let installed_md = home_dir.join(".cursor/skills").join(skill).join("SKILL.md");
        let repo_md = root.join("skills").join(skill).join("SKILL.md");
        assert_eq!(
            fs::read(&installed_md).expect("read installed SKILL.md"),
            fs::read(&repo_md).expect("read repo SKILL.md"),
            "standalone embedded {skill}/SKILL.md bytes must match repo file"
        );
        let marker = home_dir
            .join(".cursor/skills")
            .join(skill)
            .join(".ghostless-installed");
        assert_eq!(
            fs::read_to_string(&marker).expect("read marker"),
            format!("ghostless:{skill}\n")
        );
    }

    let reset = run(&["reset", "--agent", "cursor", "--yes"]);
    assert_eq!(
        reset.status.code(),
        Some(0),
        "standalone reset failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&reset.stdout),
        String::from_utf8_lossy(&reset.stderr)
    );
    for skill in ["ghostless-draft", "ghostless-edit", "ghostless-learn"] {
        assert!(!home_dir.join(".cursor/skills").join(skill).exists());
    }
}
