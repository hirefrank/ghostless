//! Parity tests verifying that `ghostless-studio`'s in-process voice IPC handlers
//! (`rules_list`, `rules_decide`, `checks_list`, `checks_decide`, `session_start`,
//! `session_snapshot`, `session_finish`, `promote`, `save_note`) produce the exact
//! same results and honor the same `rejected > retired > confirmed` precedence as
//! `ghostless bridge`.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use ghostless_core::project::init_project;
use ghostless_studio::{
    ChecksDecideRequest, PromoteRequest, RulesDecideRequest, SaveNoteRequest, SessionFinishRequest,
    SessionSnapshotRequest, SessionStartRequest, StudioService,
};
use serde_json::{Value, json};
use tempfile::TempDir;

fn run_bridge(method: &str, params: Value) -> (bool, Value) {
    let bin = env!("CARGO_BIN_EXE_ghostless");
    let request = json!({
        "id": 1,
        "method": method,
        "params": params,
    });
    let mut child = Command::new(bin)
        .arg("bridge")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ghostless bridge");
    writeln!(child.stdin.as_mut().unwrap(), "{request}").expect("write request");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("wait for bridge");
    assert_eq!(output.status.code(), Some(0));
    let line = String::from_utf8(output.stdout).expect("utf8 stdout");
    let resp: Value = serde_json::from_str(line.trim()).expect("parse bridge json");
    let ok = resp["ok"].as_bool().unwrap_or(false);
    if ok {
        (true, resp["result"].clone())
    } else {
        (false, resp["error"].clone())
    }
}

fn strip_volatile(val: &mut Value) {
    match val {
        Value::Object(map) => {
            for key in [
                "at",
                "confirmedAt",
                "createdAt",
                "generatedAt",
                "finishedAt",
            ] {
                if map.contains_key(key) {
                    map.insert(key.into(), Value::String("<TS>".into()));
                }
            }
            for child in map.values_mut() {
                strip_volatile(child);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                strip_volatile(item);
            }
        }
        _ => {}
    }
}

fn setup_twin_projects() -> (TempDir, PathBuf, PathBuf) {
    let tmp = TempDir::new().expect("tempdir");
    let p_studio = tmp.path().join("studio-voice");
    let p_bridge = tmp.path().join("bridge-voice");
    for project in [&p_studio, &p_bridge] {
        init_project(project, false, false).unwrap();
        let seed_dir = project.join("corpus/gold/notes");
        fs::create_dir_all(&seed_dir).unwrap();
        fs::write(
            seed_dir.join("seed.md"),
            "I keep sentences direct. I skip filler and start on the point.\n",
        )
        .unwrap();
    }
    (tmp, p_studio, p_bridge)
}

#[test]
fn studio_voice_ipc_matches_bridge_across_sessions_rules_checks_promote_and_notes() {
    let (tmp, p_studio, p_bridge) = setup_twin_projects();
    let service = StudioService::start_with_dirs(
        tmp.path().join("recovery"),
        tmp.path().join("locks"),
        Arc::new(|_| {}),
    );

    let drafts_dir = tmp.path().join("drafts");
    fs::create_dir_all(&drafts_dir).unwrap();

    // Run 3 identical AI-first edit sessions through StudioService and ghostless bridge
    // so `cut:delve` reaches minimumSupport = 3 in both projects.
    let mut studio_slugs = Vec::new();
    let mut bridge_slugs = Vec::new();
    for (idx, body) in [
        (1, "We should delve into the first problem cleanly.\n"),
        (2, "Let us delve into the second issue today.\n"),
        (3, "Now delve into the third question directly.\n"),
    ] {
        let draft = drafts_dir.join(format!("draft-{idx}.md"));
        fs::write(&draft, body).unwrap();
        let after = body.replace("delve into", "examine");
        let check = if idx == 1 {
            vec!["Cut \"delve into\" from draft openings.".to_string()]
        } else {
            Vec::new()
        };

        // StudioService path
        let s_start = service
            .session_start(&SessionStartRequest {
                project: p_studio.clone(),
                draft: draft.clone(),
                section: Some("notes".into()),
                origin: "ai-first".into(),
                sources: Vec::new(),
            })
            .unwrap();
        let s_id = s_start["id"].as_str().unwrap().to_string();
        service
            .session_snapshot(&SessionSnapshotRequest {
                project: p_studio.clone(),
                session: s_id.clone(),
                after: after.clone(),
                notes: format!("Note {idx}"),
            })
            .unwrap();
        let mut s_fin = Value::Object(
            service
                .session_finish(&SessionFinishRequest {
                    project: p_studio.clone(),
                    session: s_id,
                    final_path: None,
                    rebuild: idx == 3,
                    promote: idx == 1,
                    note: Some(format!("Finished {idx}")),
                    checks: check.clone(),
                })
                .unwrap(),
        );

        // Bridge path
        let (ok, b_start) = run_bridge(
            "session_start",
            json!({
                "project": p_bridge.to_string_lossy(),
                "draft": draft.to_string_lossy(),
                "section": "notes",
                "origin": "ai-first",
            }),
        );
        assert!(ok, "bridge session_start failed: {b_start}");
        let b_id = b_start["id"].as_str().unwrap().to_string();
        let (ok, b_snap) = run_bridge(
            "session_snapshot",
            json!({
                "project": p_bridge.to_string_lossy(),
                "session": b_id,
                "after": after,
                "notes": format!("Note {idx}"),
            }),
        );
        assert!(ok, "bridge session_snapshot failed: {b_snap}");
        let (ok, mut b_fin) = run_bridge(
            "session_finish",
            json!({
                "project": p_bridge.to_string_lossy(),
                "session": b_id,
                "rebuild": idx == 3,
                "promote": idx == 1,
                "note": format!("Finished {idx}"),
                "checks": check,
            }),
        );
        assert!(ok, "bridge session_finish failed: {b_fin}");

        studio_slugs.push(
            s_fin["learnedPath"]
                .as_str()
                .unwrap()
                .strip_prefix("gold/")
                .unwrap()
                .to_string(),
        );
        bridge_slugs.push(
            b_fin["learnedPath"]
                .as_str()
                .unwrap()
                .strip_prefix("gold/")
                .unwrap()
                .to_string(),
        );

        strip_volatile(&mut s_fin);
        strip_volatile(&mut b_fin);
        assert_eq!(s_fin, b_fin, "session_finish parity mismatch on edit {idx}");
    }

    // rules_list parity
    let mut s_rules = serde_json::to_value(service.rules_list(&p_studio).unwrap()).unwrap();
    let (ok, mut b_rules) = run_bridge("rules_list", json!({ "project": p_bridge }));
    assert!(ok);
    strip_volatile(&mut s_rules);
    strip_volatile(&mut b_rules);
    assert_eq!(s_rules, b_rules, "rules_list parity mismatch");

    // rules_decide parity: confirm -> retire -> reject
    for (action, section) in [
        ("confirm", Some("notes")),
        ("retire", None),
        ("reject", None),
    ] {
        let mut s_dec = Value::Object(
            service
                .rules_decide(&RulesDecideRequest {
                    project: p_studio.clone(),
                    action: action.into(),
                    rule_id: "cut:delve".into(),
                    section: section.map(str::to_string),
                    global: false,
                })
                .unwrap(),
        );
        let mut params = json!({
            "project": p_bridge,
            "action": action,
            "ruleId": "cut:delve",
        });
        if let Some(sec) = section {
            params["section"] = Value::String(sec.into());
        }
        let (ok, mut b_dec) = run_bridge("rules_decide", params);
        assert!(ok, "bridge rules_decide({action}) failed: {b_dec}");
        strip_volatile(&mut s_dec);
        strip_volatile(&mut b_dec);
        assert_eq!(s_dec, b_dec, "rules_decide({action}) parity mismatch");
    }

    // checks_list & checks_decide parity
    let mut s_checks = serde_json::to_value(service.checks_list(&p_studio).unwrap()).unwrap();
    let (ok, mut b_checks) = run_bridge("checks_list", json!({ "project": p_bridge }));
    assert!(ok);
    strip_volatile(&mut s_checks);
    strip_volatile(&mut b_checks);
    assert_eq!(s_checks, b_checks, "checks_list parity mismatch");

    let check_id = s_checks["pending"][0]["id"].as_str().unwrap().to_string();
    let mut s_c_conf = service
        .checks_decide(&ChecksDecideRequest {
            project: p_studio.clone(),
            action: "confirm".into(),
            target: check_id.clone(),
            section: Some("notes".into()),
            global: false,
            text: None,
        })
        .unwrap();
    let (ok, mut b_c_conf) = run_bridge(
        "checks_decide",
        json!({
            "project": p_bridge,
            "action": "confirm",
            "target": check_id,
            "section": "notes",
        }),
    );
    assert!(ok);
    strip_volatile(&mut s_c_conf);
    strip_volatile(&mut b_c_conf);
    assert_eq!(s_c_conf, b_c_conf, "checks_decide(confirm) parity mismatch");

    let mut s_c_rej = service
        .checks_decide(&ChecksDecideRequest {
            project: p_studio.clone(),
            action: "reject".into(),
            target: check_id.clone(),
            section: None,
            global: false,
            text: None,
        })
        .unwrap();
    let (ok, mut b_c_rej) = run_bridge(
        "checks_decide",
        json!({
            "project": p_bridge,
            "action": "reject",
            "target": check_id,
        }),
    );
    assert!(ok);
    strip_volatile(&mut s_c_rej);
    strip_volatile(&mut b_c_rej);
    assert_eq!(s_c_rej, b_c_rej, "checks_decide(reject) parity mismatch");

    // promote / demote parity
    let s_promo = Value::Object(
        service
            .promote(&PromoteRequest {
                project: p_studio.clone(),
                slug: studio_slugs[1].clone(),
                demote: false,
            })
            .unwrap(),
    );
    let (ok, b_promo) = run_bridge(
        "promote",
        json!({
            "project": p_bridge,
            "slug": bridge_slugs[1],
            "demote": false,
        }),
    );
    assert!(ok);
    assert_eq!(s_promo, b_promo, "promote parity mismatch");

    // save_note parity
    let s_note = serde_json::to_value(
        service
            .save_note(&SaveNoteRequest {
                project: p_studio.clone(),
                kind: "style".into(),
                text: "Cut filler verbs in openings.".into(),
            })
            .unwrap(),
    )
    .unwrap();
    let (ok, b_note) = run_bridge(
        "save_note",
        json!({
            "project": p_bridge,
            "kind": "style",
            "text": "Cut filler verbs in openings.",
        }),
    );
    assert!(ok);
    assert_eq!(s_note["created"], b_note["created"]);
    assert_eq!(s_note["appended"], b_note["appended"]);
    assert_eq!(
        fs::read_to_string(p_studio.join("STYLE.md")).unwrap(),
        fs::read_to_string(p_bridge.join("STYLE.md")).unwrap()
    );
}
