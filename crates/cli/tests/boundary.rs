//! Core boundary invariant test: `crates/core` must NEVER depend on `tauri*` or `clap*`.
//! Also verifies CLI exit codes on help and usage errors.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn check_dep_table(prefix: &str, table: &toml::Table, forbidden: &mut Vec<String>) {
    for (dep_name, dep_spec) in table {
        let pkg = dep_spec
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(|v| v.as_str())
            .unwrap_or(dep_name.as_str());
        for name in [dep_name.as_str(), pkg] {
            if name.starts_with("tauri") || name.starts_with("clap") {
                forbidden.push(format!("{prefix}.{dep_name} (package={pkg})"));
            }
        }
    }
}

#[test]
fn core_crate_never_depends_on_tauri_or_clap() {
    let core_manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../core/Cargo.toml")
        .canonicalize()
        .expect("crates/core/Cargo.toml must exist");
    let raw = fs::read_to_string(&core_manifest).expect("read crates/core/Cargo.toml");
    let doc: toml::Table = toml::from_str(&raw).expect("parse crates/core/Cargo.toml as TOML");

    let mut forbidden = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = doc.get(section).and_then(|v| v.as_table()) {
            check_dep_table(section, table, &mut forbidden);
        }
    }
    if let Some(targets) = doc.get("target").and_then(|v| v.as_table()) {
        for (target_cfg, cfg_val) in targets {
            if let Some(cfg_table) = cfg_val.as_table() {
                for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                    if let Some(table) = cfg_table.get(section).and_then(|v| v.as_table()) {
                        check_dep_table(
                            &format!("target.{target_cfg}.{section}"),
                            table,
                            &mut forbidden,
                        );
                    }
                }
            }
        }
    }

    assert!(
        forbidden.is_empty(),
        "ghostless-core must NEVER depend on tauri* or clap*: found {forbidden:?}"
    );
}

#[test]
fn cli_exit_codes_for_help_and_usage_errors() {
    let bin = env!("CARGO_BIN_EXE_ghostless");

    let help = Command::new(bin).arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).starts_with("usage: ghostless [-h] [-V]\n"));

    let unknown = Command::new(bin).arg("no-such-command").output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&unknown.stderr)
            .contains("ghostless: error: argument command: invalid choice: 'no-such-command'")
    );

    let missing_arg = Command::new(bin).arg("judge").output().unwrap();
    assert_eq!(missing_arg.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&missing_arg.stderr),
        "usage: ghostless judge [-h] [--section SECTION] [--project PROJECT] [--json]\n\
         \x20                      draft\n\
         ghostless judge: error: the following arguments are required: draft\n"
    );
}

#[test]
fn cli_argparse_subcommand_help_and_usage_errors_parity() {
    let bin = env!("CARGO_BIN_EXE_ghostless");

    // Subcommand --help parity (representative coverage across positionals, choices,
    // custom metavars, required flags, mutually exclusive groups, and hyphen wrapping).
    let judge_help = Command::new(bin)
        .args(["judge", "--help"])
        .output()
        .unwrap();
    assert_eq!(judge_help.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&judge_help.stdout),
        "usage: ghostless judge [-h] [--section SECTION] [--project PROJECT] [--json]\n\
         \x20                      draft\n\
         \n\
         positional arguments:\n\
         \x20 draft              Draft markdown file\n\
         \n\
         options:\n\
         \x20 -h, --help         show this help message and exit\n\
         \x20 --section SECTION  Use targets for this section\n\
         \x20 --project PROJECT  Voice project directory (default: search from cwd)\n\
         \x20 --json\n"
    );

    let save_help = Command::new(bin).args(["save", "--help"]).output().unwrap();
    assert_eq!(save_help.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&save_help.stdout),
        "usage: ghostless save [-h] (--style STYLE | --audience AUDIENCE)\n\
         \x20                     [--project PROJECT]\n\
         \n\
         options:\n\
         \x20 -h, --help           show this help message and exit\n\
         \x20 --style STYLE        Substantive rule (argument, evidence, structure,\n\
         \x20                      readiness): append to STYLE.md\n\
         \x20 --audience AUDIENCE  Reader note (situation, knowledge, wants, resistance):\n\
         \x20                      append to AUDIENCE.md\n\
         \x20 --project PROJECT    Voice project directory (default: search from cwd)\n"
    );

    let sessions_help = Command::new(bin)
        .args(["sessions", "--help"])
        .output()
        .unwrap();
    assert_eq!(sessions_help.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&sessions_help.stdout),
        "usage: ghostless sessions [-h] [--open ID] [--json] [--project PROJECT]\n\
         \n\
         options:\n\
         \x20 -h, --help         show this help message and exit\n\
         \x20 --open ID          Open this session in the desktop editor\n\
         \x20 --json\n\
         \x20 --project PROJECT  Voice project directory (default: search from cwd)\n"
    );

    let rules_help = Command::new(bin)
        .args(["rules", "--help"])
        .output()
        .unwrap();
    assert_eq!(rules_help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&rules_help.stdout).contains(
        "Rule id, e.g. cut:delve, add:honestly, or struct:cut-\n                        em-dash\n"
    ));

    // Mutually exclusive conflict respects CLI argument order.
    let conflict = Command::new(bin)
        .args(["save", "--style", "a", "--audience", "b"])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&conflict.stderr),
        "usage: ghostless save [-h] (--style STYLE | --audience AUDIENCE)\n\
         \x20                     [--project PROJECT]\n\
         ghostless save: error: argument --audience: not allowed with argument --style\n"
    );

    // Missing required flags on learn.
    let learn_missing = Command::new(bin)
        .args(["learn", "--before", "a.md"])
        .output()
        .unwrap();
    assert_eq!(learn_missing.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&learn_missing.stderr)
            .ends_with("ghostless learn: error: the following arguments are required: --after\n")
    );

    // Invalid choice on positional and option.
    let bad_rule_action = Command::new(bin)
        .args(["rules", "badaction"])
        .output()
        .unwrap();
    assert_eq!(bad_rule_action.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad_rule_action.stderr).ends_with(
        "ghostless rules: error: argument action: invalid choice: 'badaction' \
             (choose from list, confirm, reject, retire)\n"
    ));

    // Invalid int value on eval.
    let bad_int = Command::new(bin)
        .args(["eval", "--holdout", "abc"])
        .output()
        .unwrap();
    assert_eq!(bad_int.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bad_int.stderr)
            .ends_with("ghostless eval: error: argument --holdout: invalid int value: 'abc'\n")
    );

    // Option missing value.
    let missing_val = Command::new(bin)
        .args(["judge", "--section"])
        .output()
        .unwrap();
    assert_eq!(missing_val.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_val.stderr)
            .ends_with("ghostless judge: error: argument --section: expected one argument\n")
    );

    // Unrecognized argument.
    let bogus = Command::new(bin).arg("--bogus").output().unwrap();
    assert_eq!(bogus.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bogus.stderr)
            .ends_with("ghostless: error: unrecognized arguments: --bogus\n")
    );
}

#[test]
fn bridge_malformed_json_python_error_classes() {
    let bin = env!("CARGO_BIN_EXE_ghostless");
    let cases: &[(&str, &str)] = &[
        ("", "Expecting value: line 2 column 1 (char 1)"),
        ("}", "Expecting value: line 1 column 1 (char 0)"),
        (
            "{not valid json",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (
            "{\"a\" 1}",
            "Expecting ':' delimiter: line 1 column 6 (char 5)",
        ),
        (
            "{\"a\": 1 \"b\": 2}",
            "Expecting ',' delimiter: line 1 column 9 (char 8)",
        ),
        ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
        (
            "\"unterminated",
            "Invalid control character at: line 1 column 14 (char 13)",
        ),
        (
            "\"bad\\xescape\"",
            "Invalid \\escape: line 1 column 5 (char 4)",
        ),
        (
            "\"bad\\u123\"",
            "Invalid \\uXXXX escape: line 1 column 6 (char 5)",
        ),
        (
            "\"ctrl\tchar\"",
            "Invalid control character at: line 1 column 6 (char 5)",
        ),
        ("{} {}", "Extra data: line 1 column 4 (char 3)"),
        ("\"héllo\" bad", "Extra data: line 1 column 9 (char 8)"),
        (
            "\u{feff}{}",
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("NaN", "Invalid JSON constant: NaN"),
        ("Infinity", "Invalid JSON constant: Infinity"),
        ("-Infinity", "Invalid JSON constant: -Infinity"),
    ];

    let mut stdin_buf = String::new();
    for (line, _) in cases {
        stdin_buf.push_str(line);
        stdin_buf.push('\n');
    }
    // Final line without trailing newline exercises EOF inside an unterminated string.
    stdin_buf.push_str("\"unterminated");

    let mut child = Command::new(bin)
        .arg("bridge")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ghostless bridge");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin_buf.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));

    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), cases.len() + 1);
    for ((input, expected_err), actual_line) in cases.iter().zip(&lines[..cases.len()]) {
        let parsed: serde_json::Value = serde_json::from_str(actual_line).unwrap();
        assert_eq!(parsed["id"], serde_json::Value::Null);
        assert_eq!(parsed["ok"], serde_json::Value::Bool(false));
        assert_eq!(
            parsed["error"].as_str(),
            Some(*expected_err),
            "mismatch for input {input:?}"
        );
    }
    let eof_parsed: serde_json::Value = serde_json::from_str(lines[cases.len()]).unwrap();
    assert_eq!(eof_parsed["id"], serde_json::Value::Null);
    assert_eq!(eof_parsed["ok"], serde_json::Value::Bool(false));
    assert_eq!(
        eof_parsed["error"].as_str(),
        Some("Unterminated string starting at: line 1 column 1 (char 0)")
    );
}
