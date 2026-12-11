//! Stable CLI launcher and desktop-editor discovery (macOS + Linux).
//!
//! Mirrors `lib/ghostless/launch.py` with Windows branches dropped per
//! `docs/TAURI_PLAN.md` Section 2 & 12.

use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ghostless_core::CoreError;
use ghostless_core::io::atomic_write_text;
use ghostless_core::paths::{expanduser, home_dir, suite_root};

/// Marker comment identifying a launcher written by ghostless.
pub const LAUNCHER_MARKER: &str = "ghostless launcher";

const VERSION_MARKERS: &[&str] = &[
    "/mise/installs/node/",
    "/versions/node/",
    "/.nvm/",
    "/fnm/",
    "/asdf/",
];

const POSIX_LAUNCHER: &str = r#"#!/bin/sh
# ghostless launcher — resolves the installed suite recorded by install-skills.
set -eu
data="${GHOSTLESS_HOME:-$HOME/.ghostless}"
root=""
if [ -f "$data/suite-root" ]; then
  root=$(sed -n '1s/^[[:space:]]*//;1s/[[:space:]]*$//;1p' "$data/suite-root" 2>/dev/null || true)
fi
export GHOSTLESS_STABLE_LAUNCHER=1
if [ -n "$root" ] && [ -x "$root/bin/ghostless" ]; then
  exec "$root/bin/ghostless" "$@"
fi
if [ -n "$root" ] && [ -f "$root/bin/ghostless.cjs" ] && command -v node >/dev/null 2>&1; then
  exec node "$root/bin/ghostless.cjs" "$@"
fi
if [ -n "$root" ]; then
  printf 'ghostless: installed suite is gone: %s\n' "$root" >&2
  echo "A Node or toolchain upgrade removes a version-scoped npm install." >&2
  echo "Reinstall from the checkout: npm i -g . && ghostless install-skills --force" >&2
  echo "Or, once published: npm i -g ghostless@latest && ghostless install-skills --force" >&2
  exit 1
fi
echo "ghostless: no suite recorded in $data/suite-root" >&2
echo "Reinstall: npm i -g . && ghostless install-skills" >&2
exit 1
"#;

/// True when the suite lives inside a version manager's Node prefix.
pub fn version_scoped_install(root: &Path) -> bool {
    let text = root.to_string_lossy();
    if !text.contains("/node_modules/ghostless") {
        return false;
    }
    VERSION_MARKERS.iter().any(|marker| text.contains(marker))
}

fn path_entries() -> HashSet<PathBuf> {
    let Ok(raw) = env::var("PATH") else {
        return HashSet::new();
    };
    env::split_paths(&raw)
        .filter(|entry| !entry.as_os_str().is_empty())
        .map(|entry| expanduser(&entry))
        .collect()
}

/// A bin directory that does not move when the active Node version does.
pub fn stable_launcher_dir() -> PathBuf {
    let home = home_dir();
    let candidates = [home.join(".local").join("bin"), home.join("bin")];
    let entries = path_entries();
    for candidate in &candidates {
        if entries.contains(candidate) {
            return candidate.clone();
        }
    }
    candidates[0].clone()
}

/// Stable POSIX launcher path (`~/.local/bin/ghostless` or `~/bin/ghostless`).
pub fn stable_launcher_path() -> PathBuf {
    stable_launcher_dir().join("ghostless")
}

fn read_prefix(path: &Path) -> String {
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    text.chars().take(500).collect()
}

/// True when `path` (or the default stable launcher) is a regular non-symlink file we wrote.
pub fn owned_launcher(path: Option<&Path>) -> bool {
    let owned_default;
    let candidate = match path {
        Some(p) => p,
        None => {
            owned_default = stable_launcher_path();
            &owned_default
        }
    };
    let Ok(meta) = fs::symlink_metadata(candidate) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return false;
    }
    read_prefix(candidate).contains(LAUNCHER_MARKER)
}

fn on_path(directory: &Path) -> bool {
    path_entries().contains(directory)
}

/// Write the stable launcher, or explain why an existing command was kept.
pub fn install_stable_launcher(enabled: bool, transient: bool) -> Result<String, CoreError> {
    install_stable_launcher_in(&stable_launcher_dir(), enabled, transient)
}

fn install_stable_launcher_in(
    directory: &Path,
    enabled: bool,
    transient: bool,
) -> Result<String, CoreError> {
    if !enabled {
        return Ok("launcher skipped (--no-launcher)".to_string());
    }
    if transient {
        return Ok("launcher skipped (one-off package)".to_string());
    }
    let path = directory.join("ghostless");
    if path.exists() && !owned_launcher(Some(&path)) {
        return Ok(format!(
            "kept {} (not a ghostless launcher)",
            path.display()
        ));
    }
    fs::create_dir_all(directory)?;
    atomic_write_text(&path, POSIX_LAUNCHER)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    if on_path(directory) {
        Ok(format!("ghostless → {}", path.display()))
    } else {
        Ok(format!(
            "ghostless → {} (add {} to PATH)",
            path.display(),
            directory.display()
        ))
    }
}

/// Delete the stable launcher when we wrote it. Foreign commands stay.
pub fn remove_owned_launcher() -> Result<Option<PathBuf>, CoreError> {
    remove_owned_launcher_in(&stable_launcher_dir())
}

fn remove_owned_launcher_in(directory: &Path) -> Result<Option<PathBuf>, CoreError> {
    let path = directory.join("ghostless");
    if !owned_launcher(Some(&path)) {
        return Ok(None);
    }
    fs::remove_file(&path)?;
    Ok(Some(path))
}

/// Human-readable launcher status line for `doctor`.
pub fn launcher_status_line() -> String {
    launcher_status_line_in(&stable_launcher_dir())
}

fn launcher_status_line_in(directory: &Path) -> String {
    let path = directory.join("ghostless");
    if owned_launcher(Some(&path)) {
        let via = if env::var("GHOSTLESS_STABLE_LAUNCHER").as_deref() == Ok("1") {
            " (this command)"
        } else {
            ""
        };
        return format!("Launcher: {}{via}", path.display());
    }
    "Launcher: none".to_string()
}

/// Explain a version-scoped npm install, including when doctor runs via the launcher.
pub fn install_scope_line(root: Option<&Path>) -> Option<String> {
    install_scope_line_in(root, &stable_launcher_dir())
}

fn install_scope_line_in(root: Option<&Path>, directory: &Path) -> Option<String> {
    let root_path = root?;
    if !version_scoped_install(root_path) {
        return None;
    }
    if env::var("GHOSTLESS_STABLE_LAUNCHER").as_deref() == Ok("1") {
        return Some(format!(
            "Install: version-scoped ({}). A Node upgrade removes this copy. \
             This doctor run is the stable launcher, which still works after that. \
             Reinstall into the new Node, then run `ghostless install-skills --force`.",
            root_path.display()
        ));
    }
    if owned_launcher(Some(&directory.join("ghostless"))) {
        return Some(format!(
            "Install: version-scoped ({}). A Node upgrade removes this copy. \
             The stable launcher keeps the command; reinstall, then run \
             `ghostless install-skills --force`.",
            root_path.display()
        ));
    }
    Some(format!(
        "Install: version-scoped ({}). A Node upgrade removes this copy. \
         Run `ghostless install-skills` to add a launcher outside the Node version.",
        root_path.display()
    ))
}

/// Where the desktop editor is, or the command that builds it.
pub fn editor_report(root: Option<&Path>) -> String {
    if let Ok(override_val) = env::var("GHOSTLESS_EDITOR")
        && !override_val.is_empty()
    {
        let path = expanduser(Path::new(&override_val));
        if path.is_file() {
            return format!("editor: {}", path.display());
        }
        return format!(
            "editor: GHOSTLESS_EDITOR does not exist: {}",
            path.display()
        );
    }
    if let Some(binary) = find_editor_binary(root, false) {
        return format!("editor: {}", binary.display());
    }
    if let Some(root_path) = root
        && root_path.join("editor").join("Cargo.toml").is_file()
    {
        return "editor: not built (cargo build --release --manifest-path editor/Cargo.toml)"
            .to_string();
    }
    "editor: not in this install (clone the repo; see docs/EDITOR.md)".to_string()
}

/// Locate the desktop editor executable (`GHOSTLESS_EDITOR`, checkout release build, or `PATH`).
pub fn find_editor_binary(root: Option<&Path>, honor_override: bool) -> Option<PathBuf> {
    if honor_override
        && let Ok(override_val) = env::var("GHOSTLESS_EDITOR")
        && !override_val.is_empty()
    {
        let path = expanduser(Path::new(&override_val));
        return if path.is_file() { Some(path) } else { None };
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(root_path) = root {
        candidates.push(
            root_path
                .join("editor")
                .join("target")
                .join("release")
                .join("ghostless-editor"),
        );
    }
    if let Some(found) = which("ghostless-editor") {
        candidates.push(found);
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Locate an executable on `PATH` (POSIX semantics matching `shutil.which`).
pub fn which(name: &str) -> Option<PathBuf> {
    let path_var = match env::var_os("PATH") {
        Some(val) if val.is_empty() => return None,
        Some(val) => val,
        None => OsString::from("/bin:/usr/bin"),
    };
    for dir in env::split_paths(&path_var) {
        let candidate = if dir.as_os_str().is_empty() {
            PathBuf::from(name)
        } else {
            dir.join(name)
        };
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Build the argument vector for launching the desktop editor.
pub fn build_editor_args(
    project: &Path,
    draft: Option<&Path>,
    session: Option<&str>,
    link_draft: Option<&Path>,
) -> Result<Vec<OsString>, CoreError> {
    let mut args: Vec<OsString> = vec![OsString::from("--project"), project.as_os_str().to_owned()];
    if let Some(session_id) = session {
        args.push(OsString::from("--session"));
        args.push(OsString::from(session_id));
        if let Some(linked) = link_draft {
            args.push(OsString::from("--link-draft"));
            args.push(linked.as_os_str().to_owned());
        }
    } else if let Some(draft_path) = draft {
        args.push(OsString::from("--draft"));
        args.push(draft_path.as_os_str().to_owned());
        if let Some(linked) = link_draft {
            args.push(OsString::from("--link-draft"));
            args.push(linked.as_os_str().to_owned());
        }
    } else {
        return Err(CoreError::project(
            "Open the editor with a draft or a session id.",
        ));
    }
    Ok(args)
}

#[cfg(unix)]
fn status_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        code
    } else if let Some(sig) = status.signal() {
        -sig
    } else {
        0
    }
}

#[cfg(not(unix))]
fn status_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(0)
}

/// Open the desktop editor on a project. Returns the editor's exit code.
pub fn launch_editor(
    project: &Path,
    draft: Option<&Path>,
    session: Option<&str>,
    link_draft: Option<&Path>,
) -> Result<i32, CoreError> {
    let root = suite_root();
    let Some(binary) = find_editor_binary(root.as_deref(), true) else {
        eprintln!("{}", editor_report(root.as_deref()));
        return Ok(2);
    };
    let args = build_editor_args(project, draft, session, link_draft)?;
    let status = Command::new(&binary).args(&args).status()?;
    Ok(status_code(status))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvGuard {
        fn new(keys: &[&'static str]) -> Self {
            let saved = keys.iter().map(|&k| (k, env::var_os(k))).collect();
            Self { saved }
        }

        fn set(&self, key: &str, value: impl AsRef<std::ffi::OsStr>) {
            unsafe {
                env::set_var(key, value);
            }
        }

        fn remove(&self, key: &str) {
            unsafe {
                env::remove_var(key);
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, value) in &self.saved {
                unsafe {
                    match value {
                        Some(v) => env::set_var(key, v),
                        None => env::remove_var(key),
                    }
                }
            }
        }
    }

    const LAUNCH_ENV_KEYS: &[&str] = &[
        "GHOSTLESS_EDITOR",
        "GHOSTLESS_STABLE_LAUNCHER",
        "GHOSTLESS_SUITE",
        "PATH",
        "HOME",
    ];

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn version_scoped_install_requires_version_manager_marker() {
        let scoped = Path::new("/home/frank/.nvm/versions/node/20/lib/node_modules/ghostless");
        let plain = Path::new("/usr/lib/node_modules/ghostless");
        assert!(version_scoped_install(scoped));
        assert!(!version_scoped_install(plain));
        assert!(!version_scoped_install(Path::new("/tmp/ghostless")));
    }

    #[test]
    fn unreadable_prefix_is_not_owned() {
        let tmp = TempDir::new().unwrap();
        assert_eq!(read_prefix(tmp.path()), "");
        assert!(!owned_launcher(Some(tmp.path())));
    }

    #[test]
    fn install_skip_keep_write_and_remove() {
        let _lock = env_lock();
        let guard = EnvGuard::new(LAUNCH_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();

        assert_eq!(
            install_stable_launcher_in(dir, false, false).unwrap(),
            "launcher skipped (--no-launcher)"
        );
        assert_eq!(
            install_stable_launcher_in(dir, true, true).unwrap(),
            "launcher skipped (one-off package)"
        );

        let foreign = dir.join("ghostless");
        fs::write(&foreign, "echo other\n").unwrap();
        assert_eq!(
            install_stable_launcher_in(dir, true, false).unwrap(),
            format!("kept {} (not a ghostless launcher)", foreign.display())
        );
        fs::remove_file(&foreign).unwrap();

        guard.set("PATH", "/usr/bin");
        guard.remove("GHOSTLESS_STABLE_LAUNCHER");
        let installed = install_stable_launcher_in(dir, true, false).unwrap();
        assert!(installed.contains(&foreign.display().to_string()));
        assert!(installed.contains("add"));
        assert!(owned_launcher(Some(&foreign)));
        assert_eq!(
            launcher_status_line_in(dir),
            format!("Launcher: {}", foreign.display())
        );

        guard.set("GHOSTLESS_STABLE_LAUNCHER", "1");
        guard.set("PATH", dir);
        assert!(launcher_status_line_in(dir).contains("this command"));
        let on_path_msg = install_stable_launcher_in(dir, true, false).unwrap();
        assert!(!on_path_msg.contains("add"));

        let removed = remove_owned_launcher_in(dir).unwrap();
        assert_eq!(removed, Some(foreign.clone()));
        assert!(!foreign.exists());
        assert_eq!(remove_owned_launcher_in(dir).unwrap(), None);
        assert_eq!(launcher_status_line_in(dir), "Launcher: none");
    }

    #[test]
    fn install_scope_mentions_stable_launcher() {
        let _lock = env_lock();
        let guard = EnvGuard::new(LAUNCH_ENV_KEYS);
        let scoped = Path::new("/home/frank/.nvm/versions/node/20/lib/node_modules/ghostless");
        assert!(install_scope_line(None).is_none());
        assert!(install_scope_line(Some(Path::new("/tmp/voice"))).is_none());

        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        guard.remove("GHOSTLESS_STABLE_LAUNCHER");
        assert!(
            install_scope_line_in(Some(scoped), dir)
                .unwrap()
                .contains("install-skills")
        );

        install_stable_launcher_in(dir, true, false).unwrap();
        assert!(
            install_scope_line_in(Some(scoped), dir)
                .unwrap()
                .contains("stable launcher keeps")
        );

        guard.set("GHOSTLESS_STABLE_LAUNCHER", "1");
        assert!(
            install_scope_line_in(Some(scoped), dir)
                .unwrap()
                .contains("This doctor run is the stable launcher")
        );
    }

    #[test]
    fn editor_report_and_binary_discovery() {
        let _lock = env_lock();
        let guard = EnvGuard::new(LAUNCH_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        let missing = root.join("missing-editor");

        guard.set("PATH", "");
        guard.set("GHOSTLESS_EDITOR", &missing);
        assert!(editor_report(Some(root)).contains("does not exist"));
        assert!(find_editor_binary(Some(root), true).is_none());

        // Checkout release binary discovery.
        let binary = root.join("editor/target/release/ghostless-editor");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, "").unwrap();
        guard.remove("GHOSTLESS_EDITOR");
        assert_eq!(find_editor_binary(Some(root), false), Some(binary.clone()));
        assert!(editor_report(Some(root)).contains(&binary.display().to_string()));

        // Missing release binary with Cargo.toml -> "not built".
        let cargo = root.join("editor/Cargo.toml");
        fs::write(&cargo, "[package]\n").unwrap();
        fs::remove_file(&binary).unwrap();
        assert!(editor_report(Some(root)).contains("not built"));
        assert!(editor_report(None).contains("not in this install"));

        // PATH discovery when executable bit is set.
        let bin_dir = root.join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let on_path_bin = bin_dir.join("ghostless-editor");
        fs::write(&on_path_bin, "#!/bin/sh\nexit 0\n").unwrap();
        guard.set("PATH", &bin_dir);
        // Non-executable file on PATH is ignored.
        assert!(find_editor_binary(None, false).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&on_path_bin, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(find_editor_binary(None, false), Some(on_path_bin.clone()));
        assert!(editor_report(None).contains(&on_path_bin.display().to_string()));
    }

    #[test]
    fn launch_editor_builds_commands_and_executes_stub() {
        let _lock = env_lock();
        let guard = EnvGuard::new(LAUNCH_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let project = tmp.path().join("voice");
        fs::create_dir_all(&project).unwrap();
        let out_file = tmp.path().join("argv.txt");
        let stub = tmp.path().join("stub-editor");
        fs::write(
            &stub,
            format!(
                "#!/bin/sh\n: > \"{}\"\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> \"{}\"; done\nexit 0\n",
                out_file.display(),
                out_file.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        }

        guard.set("GHOSTLESS_EDITOR", &stub);
        let draft = project.join("draft.md");
        let linked = project.join("linked.md");

        assert_eq!(
            launch_editor(&project, Some(&draft), None, Some(&linked)).unwrap(),
            0
        );
        let recorded = fs::read_to_string(&out_file).unwrap();
        assert_eq!(
            recorded.lines().collect::<Vec<_>>(),
            vec![
                "--project",
                project.to_str().unwrap(),
                "--draft",
                draft.to_str().unwrap(),
                "--link-draft",
                linked.to_str().unwrap(),
            ]
        );

        assert_eq!(
            launch_editor(&project, None, Some("2026-01-02-notes"), Some(&linked)).unwrap(),
            0
        );
        let recorded = fs::read_to_string(&out_file).unwrap();
        assert_eq!(
            recorded.lines().collect::<Vec<_>>(),
            vec![
                "--project",
                project.to_str().unwrap(),
                "--session",
                "2026-01-02-notes",
                "--link-draft",
                linked.to_str().unwrap(),
            ]
        );

        // Missing both draft and session is a ProjectError.
        let err = launch_editor(&project, None, None, None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Open the editor with a draft or a session id."
        );

        // Missing editor returns exit code 2.
        guard.set("GHOSTLESS_EDITOR", tmp.path().join("no-such-editor"));
        assert_eq!(
            launch_editor(&project, Some(&draft), None, None).unwrap(),
            2
        );
    }
}
