//! Golden parity test runner: verifies the Rust `ghostless` binary matches
//! the frozen Python oracle (`fixtures/golden/*.json`) byte-for-byte for every
//! case listed in `crates/cli/tests/ported.txt`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::Builder;

use ghostless_core::io::utc_today;

const MAX_INLINE_BYTES: usize = 65_536;

#[derive(Debug, Deserialize)]
struct GoldenCase {
    name: String,
    setup: String,
    argv: Vec<String>,
    #[serde(default)]
    stdin: Option<String>,
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    exit_code: i32,
    stdout: String,
    stderr: String,
    #[serde(default)]
    written_files: Vec<WrittenFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct WrittenFile {
    path: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    bytes: Option<usize>,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root must exist")
}

fn load_ported_allowlist() -> BTreeSet<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ported.txt");
    let raw = fs::read_to_string(&path).expect("read crates/cli/tests/ported.txt");
    let mut set = BTreeSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        assert!(
            set.insert(trimmed.to_string()),
            "Duplicate entry in ported.txt: {trimmed}"
        );
    }
    set
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create destination dir");
    for entry in fs::read_dir(src).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let file_type = entry.file_type().expect("file type");
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else if file_type.is_file() {
            fs::copy(entry.path(), target).expect("copy fixture file");
        }
    }
}

fn snapshot_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .expect("read dir")
            .map(|e| e.expect("entry"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == ".git" || rel.starts_with(".git/") || rel.contains("/.git/") {
                continue;
            }
            let ft = entry.file_type().expect("file type");
            if ft.is_dir() {
                walk(base, &path, out);
            } else if ft.is_file() {
                out.insert(rel, fs::read(&path).expect("read file"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn substitute(template: &str, mapping: &[(&str, &str)]) -> String {
    let mut result = template.to_string();
    for (k, v) in mapping {
        result = result.replace(k, v);
    }
    result
}

fn replace_iso_timestamps(input: &str) -> String {
    // Replace YYYY-MM-DDTHH:MM:SS[.frac](Z|+00:00) with <TIMESTAMP> without extra regex crates.
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if let Some(len) = match_iso_timestamp_len(&bytes[i..]) {
            out.push_str("<TIMESTAMP>");
            i += len;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn match_iso_timestamp_len(s: &[u8]) -> Option<usize> {
    if s.len() < 20 {
        return None;
    }
    let date_time_ok = s[0..4].iter().all(u8::is_ascii_digit)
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
    if !date_time_ok {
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

fn is_python_version_line(line: &str) -> bool {
    let Some(ver) = line.strip_prefix("Python: ") else {
        return false;
    };
    let mut parts = ver.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(a), Some(b), Some(c), None) => {
            !a.is_empty()
                && a.bytes().all(|x| x.is_ascii_digit())
                && !b.is_empty()
                && b.bytes().all(|x| x.is_ascii_digit())
                && !c.is_empty()
                && c.bytes().all(|x| x.is_ascii_digit())
        }
        _ => false,
    }
}

fn replace_python_version(input: &str) -> String {
    if !input.contains("Python: ") {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    for chunk in input.split_inclusive('\n') {
        let (line, nl) = match chunk.strip_suffix('\n') {
            Some(stripped) => (stripped, "\n"),
            None => (chunk, ""),
        };
        if is_python_version_line(line) {
            out.push_str("Python: <PYTHON>");
        } else {
            out.push_str(line);
        }
        out.push_str(nl);
    }
    out
}

fn normalize(text: &str, tmp_paths: &[String], suite_root: &str, today: &str) -> String {
    let mut out = text.to_string();
    let mut sorted_tmp: Vec<&str> = tmp_paths.iter().map(String::as_str).collect();
    sorted_tmp.sort_by_key(|s| std::cmp::Reverse(s.len()));
    sorted_tmp.dedup();
    for path in sorted_tmp {
        if !path.is_empty() {
            out = out.replace(path, "<TMP>");
        }
    }
    if !suite_root.is_empty() {
        out = out.replace(suite_root, "<SUITE>");
    }
    out = replace_iso_timestamps(&out);
    out = replace_python_version(&out);
    if !today.is_empty() {
        out = out.replace(today, "<TODAY>");
    }
    out
}

fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn write_editor_stub(tmp_dir: &Path) {
    let stub = tmp_dir.join("stub-editor");
    fs::write(
        &stub,
        "#!/bin/sh\n\
         out=\"${GHOSTLESS_STUB_OUT:-$(dirname \"$0\")/editor-argv.txt}\"\n\
         : > \"$out\"\n\
         for arg in \"$@\"; do\n\
         \x20 printf '%s\\n' \"$arg\" >> \"$out\"\n\
         done\n\
         exit \"${GHOSTLESS_STUB_EXIT:-0}\"\n",
    )
    .expect("write stub-editor");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod stub-editor");
    }
}

fn write_python_stub(tmp_dir: &Path) {
    let bin_dir = tmp_dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("create stub bin dir");
    let stub = bin_dir.join("python3");
    fs::write(&stub, "#!/bin/sh\necho \"Python 3.12.0\"\n").expect("write python3 stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod python3 stub");
    }
}

fn write_git_stub(tmp_dir: &Path) {
    let bin_dir = tmp_dir.join("bin");
    fs::create_dir_all(&bin_dir).expect("create stub bin dir");
    let stub = bin_dir.join("git");
    fs::write(
        &stub,
        "#!/bin/sh\n\
         case \"$*\" in\n\
         \x20 *\"diff --cached --quiet\"*) exit \"${GHOSTLESS_STUB_GIT_CACHED:-0}\" ;;\n\
         \x20 *\"diff --quiet\"*) exit \"${GHOSTLESS_STUB_GIT_DIFF:-0}\" ;;\n\
         \x20 *\"pull --ff-only\"*) exit \"${GHOSTLESS_STUB_GIT_PULL:-0}\" ;;\n\
         \x20 *) exit 0 ;;\n\
         esac\n",
    )
    .expect("write git stub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod git stub");
    }
}

fn write_temp_suite(root: &Path, suite_dir: &Path, git_dir: bool) {
    fs::create_dir_all(suite_dir.join("bin")).expect("create temp suite bin");
    fs::write(
        suite_dir.join("package.json"),
        "{\"name\": \"ghostless\", \"version\": \"0.1.0\"}\n",
    )
    .expect("write temp package.json");
    fs::write(suite_dir.join("bin/ghostless"), "#!/bin/sh\n").expect("write temp bin/ghostless");
    copy_dir_recursive(&root.join("skills"), &suite_dir.join("skills"));
    if git_dir {
        fs::create_dir_all(suite_dir.join(".git")).expect("create temp .git");
    }
}

fn run_bin(
    bin: &str,
    argv: &[String],
    cwd: &Path,
    home_dir: &Path,
    extra_env: &BTreeMap<String, String>,
    stdin_text: Option<&str>,
) -> std::process::Output {
    let mut cmd = Command::new(bin);
    cmd.args(argv)
        .current_dir(cwd)
        .env_remove("GHOSTLESS_PROJECT")
        .env_remove("GHOSTLESS_SUITE")
        .env_remove("GHOSTLESS_LAUNCHER")
        .env_remove("GHOSTLESS_STABLE_LAUNCHER")
        .env_remove("GHOSTLESS_EDITOR")
        .env_remove("GHOSTLESS_SKILLS_DIR")
        .env_remove("GHOSTLESS_PYTHON")
        .env_remove("GHOSTLESS_UPDATE_CHECK")
        .env_remove("GHOSTLESS_JUST_UPDATED")
        .env_remove("GHOSTLESS_UPDATE_INTERVAL_SECONDS")
        .env_remove("GHOSTLESS_STUB_OUT")
        .env_remove("GHOSTLESS_STUB_EXIT")
        .env_remove("GHOSTLESS_STUB_GIT_DIFF")
        .env_remove("GHOSTLESS_STUB_GIT_CACHED")
        .env_remove("GHOSTLESS_STUB_GIT_PULL")
        .env_remove("NPM_CONFIG_PREFIX")
        .env("GHOSTLESS_NO_UPDATE", "1")
        .env("PYTHONUTF8", "1")
        .env("HOME", home_dir)
        .env("USERPROFILE", home_dir)
        .env("GHOSTLESS_HOME", home_dir.join(".ghostless"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    for (k, v) in extra_env {
        cmd.env(k, v);
    }

    if stdin_text.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().expect("spawn ghostless binary");
    if let Some(input) = stdin_text {
        let mut stdin = child.stdin.take().expect("stdin pipe");
        stdin
            .write_all(input.as_bytes())
            .expect("write stdin to ghostless");
    }
    child.wait_with_output().expect("wait for ghostless")
}

fn verify_case(case: &GoldenCase, root: &Path, bin: &str) {
    let sample_voice = root.join("fixtures/sample-voice");
    let suite_root_str = root.to_string_lossy().into_owned();
    let today = utc_today();

    let tmp_guard = Builder::new()
        .prefix("ghostless-golden-rs-")
        .tempdir()
        .expect("create tempdir");
    let raw_tmp = tmp_guard.path().to_path_buf();
    let tmp_dir = fs::canonicalize(&raw_tmp).expect("canonicalize tempdir");
    let home_dir = tmp_dir.join("home");
    fs::create_dir_all(&home_dir).expect("create home dir");
    let project_dir = tmp_dir.join("project");
    let empty_dir = tmp_dir.join("empty");

    let cwd = match case.setup.as_str() {
        "empty" => {
            fs::create_dir_all(&empty_dir).expect("create empty dir");
            empty_dir.clone()
        }
        "sample" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            project_dir.clone()
        }
        "sample_built" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            let prep = run_bin(
                bin,
                &["build".to_string()],
                &project_dir,
                &home_dir,
                &BTreeMap::new(),
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup build failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            project_dir.clone()
        }
        "sample_stale" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            let prep = run_bin(
                bin,
                &["build".to_string()],
                &project_dir,
                &home_dir,
                &BTreeMap::new(),
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup build failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            let stats_mtime = fs::metadata(project_dir.join("voice-stats.json"))
                .expect("stats metadata")
                .modified()
                .expect("stats mtime");
            let desk = project_dir.join("corpus/gold/notes/desk.md");
            let mut body = fs::read_to_string(&desk).expect("read desk.md");
            body.push_str("\nI add one fresh line.\n");
            fs::write(&desk, body.as_bytes()).expect("write desk.md");
            let desk_file = fs::OpenOptions::new()
                .write(true)
                .open(&desk)
                .expect("open desk.md for mtime");
            desk_file
                .set_modified(stats_mtime + std::time::Duration::from_secs(10))
                .expect("bump desk.md mtime");
            project_dir.clone()
        }
        "sample_from_empty" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            fs::create_dir_all(&empty_dir).expect("create empty dir");
            empty_dir.clone()
        }
        "sample_with_session" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            let draft = project_dir.join("drafts/ai-ish.md");
            let prep = run_bin(
                bin,
                &[
                    "start".to_string(),
                    draft.to_string_lossy().into_owned(),
                    "--section".to_string(),
                    "notes".to_string(),
                ],
                &project_dir,
                &home_dir,
                &BTreeMap::new(),
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup start failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            project_dir.clone()
        }
        "sample_with_editor_stub" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            write_editor_stub(&tmp_dir);
            project_dir.clone()
        }
        "sample_with_session_and_editor_stub" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            let draft = project_dir.join("drafts/ai-ish.md");
            let prep = run_bin(
                bin,
                &[
                    "start".to_string(),
                    draft.to_string_lossy().into_owned(),
                    "--section".to_string(),
                    "notes".to_string(),
                ],
                &project_dir,
                &home_dir,
                &BTreeMap::new(),
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup start failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            write_editor_stub(&tmp_dir);
            project_dir.clone()
        }
        "empty_with_python_stub" => {
            fs::create_dir_all(&empty_dir).expect("create empty dir");
            write_python_stub(&tmp_dir);
            empty_dir.clone()
        }
        "sample_with_installed_skills" => {
            copy_dir_recursive(&sample_voice, &project_dir);
            write_python_stub(&tmp_dir);
            write_editor_stub(&tmp_dir);
            let mut prep_env = BTreeMap::new();
            prep_env.insert("PATH".to_string(), String::new());
            let prep = run_bin(
                bin,
                &[
                    "install-skills".to_string(),
                    "--agent".to_string(),
                    "claude-code".to_string(),
                ],
                &project_dir,
                &home_dir,
                &prep_env,
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup install-skills failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            project_dir.clone()
        }
        "home_with_installed_skills" => {
            fs::create_dir_all(&empty_dir).expect("create empty dir");
            let mut prep_env = BTreeMap::new();
            prep_env.insert("PATH".to_string(), String::new());
            let prep = run_bin(
                bin,
                &[
                    "install-skills".to_string(),
                    "--agent".to_string(),
                    "cursor".to_string(),
                    "--copy".to_string(),
                ],
                &empty_dir,
                &home_dir,
                &prep_env,
                None,
            );
            assert_eq!(
                prep.status.code(),
                Some(0),
                "setup install-skills failed for {}: {}",
                case.name,
                String::from_utf8_lossy(&prep.stderr)
            );
            empty_dir.clone()
        }
        "temp_git_checkout" => {
            fs::create_dir_all(&empty_dir).expect("create empty dir");
            write_temp_suite(root, &tmp_dir.join("checkout"), true);
            write_temp_suite(root, &tmp_dir.join("plain-suite"), false);
            write_git_stub(&tmp_dir);
            empty_dir.clone()
        }
        other => panic!("Unknown setup '{other}' in golden case '{}'", case.name),
    };

    let project_str = project_dir.to_string_lossy().into_owned();
    let empty_str = empty_dir.to_string_lossy().into_owned();
    let tmp_str = tmp_dir.to_string_lossy().into_owned();
    let home_str = home_dir.to_string_lossy().into_owned();
    let mapping = [
        ("{PROJECT}", project_str.as_str()),
        ("{EMPTY}", empty_str.as_str()),
        ("{TMP}", tmp_str.as_str()),
        ("{HOME}", home_str.as_str()),
        ("{TODAY}", today.as_str()),
    ];

    for (rel_path, content) in &case.files {
        let target = tmp_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create case file parent");
        }
        fs::write(&target, content.as_bytes()).expect("write case file");
    }

    let extra_env: BTreeMap<String, String> = case
        .env
        .iter()
        .map(|(k, v)| (k.clone(), substitute(v, &mapping)))
        .collect();
    let argv: Vec<String> = case
        .argv
        .iter()
        .map(|arg| substitute(arg, &mapping))
        .collect();
    let stdin_text = case.stdin.as_deref().map(|s| substitute(s, &mapping));

    let before = snapshot_tree(&tmp_dir);
    let output = run_bin(
        bin,
        &argv,
        &cwd,
        &home_dir,
        &extra_env,
        stdin_text.as_deref(),
    );
    let after = snapshot_tree(&tmp_dir);

    let tmp_paths = vec![
        tmp_dir.to_string_lossy().into_owned(),
        raw_tmp.to_string_lossy().into_owned(),
    ];
    let norm = |s: &str| normalize(s, &tmp_paths, &suite_root_str, &today);

    let actual_code = output.status.code().expect("process terminated by signal");
    let actual_stdout = norm(&String::from_utf8_lossy(&output.stdout));
    let actual_stderr = norm(&String::from_utf8_lossy(&output.stderr));

    let mut actual_written: Vec<WrittenFile> = Vec::new();
    for (rel, data) in &after {
        if before.get(rel) == Some(data) {
            continue;
        }
        let norm_path = norm(rel);
        if data.len() <= MAX_INLINE_BYTES {
            match std::str::from_utf8(data) {
                Ok(decoded) => actual_written.push(WrittenFile {
                    path: norm_path,
                    content: Some(norm(decoded)),
                    sha256: None,
                    bytes: None,
                }),
                Err(_) => actual_written.push(WrittenFile {
                    path: norm_path,
                    content: None,
                    sha256: Some(sha256_bytes(data)),
                    bytes: Some(data.len()),
                }),
            }
        } else {
            actual_written.push(WrittenFile {
                path: norm_path,
                content: None,
                sha256: Some(sha256_bytes(data)),
                bytes: Some(data.len()),
            });
        }
    }
    actual_written.sort_by(|a, b| a.path.cmp(&b.path));

    assert_eq!(
        actual_code, case.exit_code,
        "[{}] exit code mismatch\nstdout:\n{}\nstderr:\n{}",
        case.name, actual_stdout, actual_stderr
    );
    assert_eq!(
        actual_stdout, case.stdout,
        "[{}] stdout mismatch",
        case.name
    );
    assert_eq!(
        actual_stderr, case.stderr,
        "[{}] stderr mismatch",
        case.name
    );
    assert_eq!(
        actual_written, case.written_files,
        "[{}] written_files mismatch",
        case.name
    );
}

#[test]
fn golden_parity_suite() {
    let root = repo_root();
    let golden_dir = root.join("fixtures/golden");
    let bin = env!("CARGO_BIN_EXE_ghostless");
    let ported = load_ported_allowlist();

    let mut golden_files: Vec<PathBuf> = fs::read_dir(&golden_dir)
        .expect("read fixtures/golden")
        .map(|e| e.expect("golden dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    golden_files.sort();
    assert!(
        !golden_files.is_empty(),
        "No golden fixtures found in {}",
        golden_dir.display()
    );

    let mut seen_names = BTreeSet::new();
    let mut passed = 0usize;
    let mut skipped = 0usize;

    for path in &golden_files {
        let raw = fs::read_to_string(path).expect("read golden json");
        let case: GoldenCase = serde_json::from_str(&raw)
            .unwrap_or_else(|err| panic!("parse {}: {err}", path.display()));
        seen_names.insert(case.name.clone());

        if ported.contains(&case.name) {
            verify_case(&case, &root, bin);
            passed += 1;
        } else {
            skipped += 1;
        }
    }

    let missing_ported: Vec<&String> = ported.difference(&seen_names).collect();
    assert!(
        missing_ported.is_empty(),
        "ported.txt names golden cases that do not exist in fixtures/golden/: {missing_ported:?}"
    );
    assert_eq!(passed, ported.len(), "Every ported case must execute");
    println!("golden: {passed} passed, {skipped} skipped");
}
