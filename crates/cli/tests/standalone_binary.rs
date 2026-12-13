//! Integration test: a standalone copy of the compiled `ghostless` binary, run
//! outside the repo checkout, installs its embedded `skills/*/SKILL.md` files
//! and resets them without a checkout or launcher.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::Builder;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root must exist")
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
