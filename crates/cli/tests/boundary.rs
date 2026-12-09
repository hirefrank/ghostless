//! Core boundary invariant test: `crates/core` must NEVER depend on `tauri*` or `clap*`.
//! Also verifies CLI exit codes on help and usage errors.

use std::fs;
use std::path::Path;
use std::process::Command;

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
    assert!(String::from_utf8_lossy(&help.stdout).contains("ghostless"));

    let unknown = Command::new(bin).arg("no-such-command").output().unwrap();
    assert_eq!(unknown.status.code(), Some(2));
    assert!(!unknown.stderr.is_empty());

    let missing_arg = Command::new(bin).arg("judge").output().unwrap();
    assert_eq!(missing_arg.status.code(), Some(2));
    assert!(!missing_arg.stderr.is_empty());
}
