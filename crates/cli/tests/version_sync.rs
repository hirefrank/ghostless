//! The release version must match across every published manifest.
//!
//! Replaces `tests/test_project.py` from the retired Python engine: `npm test`
//! only checks launcher syntax, so this Rust test keeps a stale version in
//! `package.json`, `Cargo.toml`, `src-tauri/tauri.conf.json`, or a skill from
//! passing CI.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;
use toml::Table;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/cli has a workspace root two levels up")
        .to_path_buf()
}

fn read_json(path: &Path) -> Json {
    let raw =
        fs::read_to_string(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|err| panic!("parse {} as JSON: {err}", path.display()))
}

fn json_version(path: &Path) -> String {
    read_json(path)
        .get("version")
        .and_then(Json::as_str)
        .unwrap_or_else(|| panic!("{} has no top-level string version", path.display()))
        .to_string()
}

fn skill_version(path: &Path) -> Option<String> {
    let text =
        fs::read_to_string(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    let mut in_metadata = false;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if trimmed == "---" {
            if in_metadata {
                break;
            }
            continue;
        }
        if trimmed == "metadata:" {
            in_metadata = true;
            continue;
        }
        if !in_metadata {
            continue;
        }
        if !(line.starts_with(' ') || line.starts_with('\t')) {
            in_metadata = false;
            continue;
        }
        if let Some(value) = line.trim().strip_prefix("version:") {
            return Some(
                value
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_string(),
            );
        }
    }
    None
}

#[test]
fn version_matches_package_cargo_tauri_and_skills() {
    let root = repo_root();

    let package = json_version(&root.join("package.json"));
    let cargo_raw = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let cargo: Table = toml::from_str(&cargo_raw).expect("parse Cargo.toml as TOML");
    let workspace = cargo["workspace"]["package"]["version"]
        .as_str()
        .expect("Cargo.toml [workspace.package].version");
    assert_eq!(package, workspace, "package.json and Cargo.toml versions");

    let tauri = json_version(&root.join("src-tauri").join("tauri.conf.json"));
    assert_eq!(
        package, tauri,
        "package.json and src-tauri/tauri.conf.json versions"
    );

    let mut skills = 0;
    for entry in fs::read_dir(root.join("skills")).expect("read skills/") {
        let dir = entry.expect("skills/ entry").path();
        let skill = dir.join("SKILL.md");
        if !skill.is_file() {
            continue;
        }
        let version = skill_version(&skill)
            .unwrap_or_else(|| panic!("{} has no metadata.version", skill.display()));
        assert_eq!(
            package,
            version,
            "package.json and {} metadata.version",
            skill.display()
        );
        skills += 1;
    }
    assert!(skills > 0, "expected at least one skills/*/SKILL.md");
}
