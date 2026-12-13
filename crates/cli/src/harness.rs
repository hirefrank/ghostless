//! Portable skill installation and maintenance commands (macOS + Linux).
//!
//! Mirrors `lib/ghostless/harness.py` with Windows branches dropped per
//! `docs/TAURI_PLAN.md` Sections 2 & 12.

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{CommandFactory, Parser};
use serde_json::Value;

use ghostless_core::CoreError;
use ghostless_core::io::{atomic_write_json, atomic_write_text, py_repr_str};
use ghostless_core::paths::{
    data_home, expanduser, find_project_with_source, home_dir, resolve_path, suite_root, version,
};
use ghostless_core::updater::{
    CurlHttpClient, DEFAULT_LATEST_JSON_URL, EMBEDDED_UPDATER_PUBLIC_KEY, HttpClient,
    TarballUpdateConfig, UpdateOutcome, UpdaterError, perform_tarball_update,
};

use crate::argparse;
use crate::launch::{
    editor_report, install_scope_line, install_stable_launcher, launcher_status_line,
    remove_owned_launcher, which,
};

/// Skill folders bundled by ghostless.
pub const SKILLS: &[&str] = &["ghostless-draft", "ghostless-edit", "ghostless-learn"];

/// Skill Markdown files embedded directly into the binary via `include_str!`.
///
/// Order matches [`SKILLS`]. Enables standalone `ghostless install-skills`
/// without an on-disk npm package or Git checkout (`docs/TAURI_PLAN.md` §9).
pub const EMBEDDED_SKILLS: &[(&str, &str)] = &[
    (
        "ghostless-draft",
        include_str!("../../../skills/ghostless-draft/SKILL.md"),
    ),
    (
        "ghostless-edit",
        include_str!("../../../skills/ghostless-edit/SKILL.md"),
    ),
    (
        "ghostless-learn",
        include_str!("../../../skills/ghostless-learn/SKILL.md"),
    ),
];

/// Return the embedded `SKILL.md` contents for `name`, if known.
pub fn embedded_skill(name: &str) -> Option<&'static str> {
    EMBEDDED_SKILLS
        .iter()
        .find_map(|&(skill, content)| (skill == name).then_some(content))
}

/// Supported coding-agent harnesses and their skill-directory segments under `$HOME`.
pub const AGENTS: &[(&str, &[&str])] = &[
    ("claude-code", &[".claude", "skills"]),
    ("cursor", &[".cursor", "skills"]),
    ("codex", &[".codex", "skills"]),
    ("opencode", &[".config", "opencode", "skills"]),
    ("pi", &[".pi", "agent", "skills"]),
    ("gemini-cli", &[".gemini", "skills"]),
    ("hermes-agent", &[".hermes", "skills"]),
    ("muse", &[".agents", "skills"]),
    ("agents", &[".agents", "skills"]),
];

/// Marker file written inside copied skill directories.
pub const COPY_MARKER: &str = ".ghostless-installed";

/// Manifest filename recording installed skill paths under `data_home()`.
pub const INSTALLED_MANIFEST: &str = "installed.json";

/// Maintenance commands routed to `harness` before root `clap` dispatch.
pub const MAINTENANCE_COMMANDS: &[&str] = &[
    "install-skills",
    "setup",
    "update",
    "doctor",
    "agents",
    "routing",
    "reset",
    "uninstall",
];

/// Return true when `name` is a maintenance command handled by `harness`.
pub fn is_maintenance_command(name: &str) -> bool {
    MAINTENANCE_COMMANDS.contains(&name)
}

#[derive(Debug, Parser)]
#[command(disable_version_flag = true)]
struct InstallSkillsArgs {
    #[arg(long = "agent", visible_alias = "agents", default_value = "auto")]
    agent: String,
    #[arg(long)]
    force: bool,
    #[arg(long)]
    copy: bool,
    #[arg(long = "no-launcher")]
    no_launcher: bool,
    #[arg(short = 'v', long)]
    verbose: bool,
    #[arg(short = 'y', long)]
    yes: bool,
}

#[derive(Debug, Parser)]
#[command(disable_version_flag = true)]
struct UpdateArgs {
    #[arg(long = "agent", visible_alias = "agents", default_value = "auto")]
    agent: String,
}

#[derive(Debug, Parser)]
#[command(disable_version_flag = true)]
struct ResetArgs {
    #[arg(long = "agent", visible_alias = "agents", default_value = "auto")]
    agent: String,
    #[arg(long)]
    data: bool,
    #[arg(short = 'y', long)]
    yes: bool,
}

/// Abstract subprocess lookup & execution so network/git/npm update paths can be
/// unit-tested offline without touching real package managers or remotes.
pub(crate) trait CommandRunner {
    fn which(&self, name: &str) -> Option<PathBuf>;
    fn run_status(
        &self,
        program: &Path,
        args: &[String],
        extra_env: &[(&str, &str)],
    ) -> Result<i32, CoreError>;
}

struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn which(&self, name: &str) -> Option<PathBuf> {
        which(name)
    }

    fn run_status(
        &self,
        program: &Path,
        args: &[String],
        extra_env: &[(&str, &str)],
    ) -> Result<i32, CoreError> {
        let _ = io::stdout().flush();
        let _ = io::stderr().flush();
        let mut cmd = Command::new(program);
        cmd.args(args);
        for &(k, v) in extra_env {
            cmd.env(k, v);
        }
        let status = cmd.status()?;
        Ok(exit_status_code(status))
    }
}

#[cfg(unix)]
fn exit_status_code(status: std::process::ExitStatus) -> i32 {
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
fn exit_status_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(0)
}

/// The directory `npm i -g` puts the `ghostless` binary in, or `None`.
///
/// Asks `npm` for its prefix, falling back to `NPM_CONFIG_PREFIX`. Nothing is
/// guessed: a missing `npm` or an unreadable prefix means "cannot check".
pub fn npm_global_bin_dir() -> Option<PathBuf> {
    let mut prefix = env::var("NPM_CONFIG_PREFIX").ok().filter(|v| !v.is_empty());
    if let Some(npm) = which("npm")
        && let Ok(output) = Command::new(npm).args(["config", "get", "prefix"]).output()
        && output.status.success()
    {
        let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !value.is_empty() && value != "undefined" {
            prefix = Some(value);
        }
    }
    let prefix = prefix?;
    Some(expanduser(Path::new(&prefix)).join("bin"))
}

/// Warn when the npm global bin dir is not on `PATH`; `None` when it is or unknown.
pub fn npm_bin_path_warning(bin_dir: Option<&Path>) -> Option<String> {
    let owned_dir;
    let dir = match bin_dir {
        Some(p) => p,
        None => {
            owned_dir = npm_global_bin_dir()?;
            &owned_dir
        }
    };
    let entries: HashSet<PathBuf> = env::var_os("PATH")
        .map(|raw| {
            env::split_paths(&raw)
                .filter(|entry| !entry.as_os_str().is_empty())
                .map(|entry| resolve_path(&expanduser(&entry)))
                .collect()
        })
        .unwrap_or_default();
    if entries.contains(&resolve_path(dir)) {
        return None;
    }
    Some(format!(
        "npm global bin dir {} is not on PATH, so `ghostless` will not be found. \
         Add it with: export PATH=\"{}:$PATH\"",
        dir.display(),
        dir.display()
    ))
}

fn print_path_warning(stdout: &mut dyn Write) -> Result<(), CoreError> {
    if let Some(warning) = npm_bin_path_warning(None) {
        writeln!(stdout, "PATH: {warning}")?;
    }
    Ok(())
}

/// Skill directory for a named agent under `$HOME`.
pub fn agent_dir(name: &str) -> Result<PathBuf, CoreError> {
    let Some(&(_, parts)) = AGENTS.iter().find(|&&(agent, _)| agent == name) else {
        return Err(CoreError::project(format!(
            "Unknown agent {}. Run `ghostless agents` for choices.",
            py_repr_str(name)
        )));
    };
    let mut path = home_dir();
    for part in parts {
        path.push(part);
    }
    Ok(path)
}

/// Detect installed agent harnesses under `$HOME` (or `muse` on `PATH`), defaulting to `claude-code`.
pub fn detected_agents() -> Vec<String> {
    let home = home_dir();
    let mut found: Vec<String> = Vec::new();
    for &(name, parts) in AGENTS {
        let mut parent = home.clone();
        for part in &parts[..parts.len() - 1] {
            parent.push(part);
        }
        if parent.is_dir() {
            found.push(name.to_string());
        }
    }
    if !found.iter().any(|n| n == "muse") && which("muse").is_some() {
        found.push("muse".to_string());
    }
    if found.is_empty() {
        vec!["claude-code".to_string()]
    } else {
        found
    }
}

/// Resolve an `--agent` selector (`auto`, `all`, or comma-separated names).
pub fn selected_agents(value: &str) -> Result<Vec<String>, CoreError> {
    if value == "auto" {
        return Ok(detected_agents());
    }
    if value == "all" {
        return Ok(AGENTS.iter().map(|&(name, _)| name.to_string()).collect());
    }
    let mut names: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in value.split(',') {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            names.push(trimmed.to_string());
        }
    }
    if names.is_empty() {
        return Err(CoreError::project("--agent needs at least one agent name."));
    }
    for name in &names {
        agent_dir(name)?;
    }
    Ok(names)
}

fn require_suite_root() -> Result<PathBuf, CoreError> {
    let Some(root) = suite_root() else {
        return Err(CoreError::project(
            "Skill commands need the full npm package or a Git checkout.",
        ));
    };
    if !root.join("skills").is_dir() {
        return Err(CoreError::project(
            "Skill commands need the full npm package or a Git checkout.",
        ));
    }
    Ok(root)
}

/// True when `root` sits inside a one-off `npx` or `pnpm dlx` cache.
pub fn is_ephemeral_package(root: &Path) -> bool {
    let location = root
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    location.contains("/_npx/")
        || location.contains("/pnpm/dlx/")
        || location.contains("/.cache/pnpm/")
        || location.contains("/pnpm-cache/dlx/")
}

/// Normalize a path lexically via absolute path without resolving symlinks
/// (matching Python's `os.path.normcase(os.path.abspath(str(path)))` on POSIX).
pub fn norm_path(path: &Path) -> String {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };
    let mut normalized = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    if normalized.as_os_str().is_empty() {
        return ".".to_string();
    }
    normalized.to_string_lossy().into_owned()
}

type InstalledEntries = BTreeMap<String, BTreeMap<String, String>>;

fn load_installed() -> InstalledEntries {
    let path = data_home().join(INSTALLED_MANIFEST);
    let Ok(raw) = fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    let Ok(Value::Object(data)) = serde_json::from_str::<Value>(&raw) else {
        return BTreeMap::new();
    };
    if data.get("version").and_then(Value::as_i64) != Some(1) {
        return BTreeMap::new();
    }
    let Some(Value::Object(raw_entries)) = data.get("entries") else {
        return BTreeMap::new();
    };
    let mut entries: InstalledEntries = BTreeMap::new();
    for (dest_key, entry_val) in raw_entries {
        if dest_key.is_empty() {
            continue;
        }
        let Some(entry_obj) = entry_val.as_object() else {
            continue;
        };
        let Some(skill) = entry_obj.get("skill").and_then(Value::as_str) else {
            continue;
        };
        let Some(target) = entry_obj.get("target").and_then(Value::as_str) else {
            continue;
        };
        if skill.is_empty() || target.is_empty() {
            continue;
        }
        let mut clean: BTreeMap<String, String> = BTreeMap::new();
        let mut all_strings = true;
        for (k, v) in entry_obj {
            if let Some(s) = v.as_str() {
                clean.insert(k.clone(), s.to_string());
            } else {
                all_strings = false;
                break;
            }
        }
        if !all_strings {
            continue;
        }
        entries.insert(dest_key.clone(), clean);
    }
    entries
}

fn save_installed(entries: &InstalledEntries) -> Result<(), CoreError> {
    let home = data_home();
    let payload = serde_json::json!({
        "version": 1,
        "entries": entries,
    });
    atomic_write_json(&home.join(INSTALLED_MANIFEST), &payload, true, true)
}

fn recorded_suite_root() -> Option<PathBuf> {
    let path = data_home().join("suite-root");
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

fn resolve_strict_false(start: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(start) {
        return canon;
    }
    let mut current = start.to_path_buf();
    for _ in 0..40 {
        match fs::read_link(&current) {
            Ok(target) => {
                current = match current.parent() {
                    Some(parent) => parent.join(target),
                    None => target,
                };
                if let Ok(canon) = fs::canonicalize(&current) {
                    return canon;
                }
            }
            Err(_) => break,
        }
    }
    resolve_path(&current)
}

fn symlink_targets(dest: &Path) -> Result<(String, PathBuf), io::Error> {
    let raw = fs::read_link(dest)?;
    let joined = match dest.parent() {
        Some(parent) => parent.join(&raw),
        None => raw,
    };
    let abs_target = norm_path(&joined);
    let resolved = resolve_strict_false(dest);
    Ok((abs_target, resolved))
}

/// True for a global npm skill directory (`lib/node_modules` or `npm/node_modules`),
/// not a project's local `node_modules` install.
pub fn is_ghostless_package_skill(path_text: &str, skill_name: &str) -> bool {
    let normalized = path_text
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let suffix = format!(
        "/node_modules/ghostless/skills/{}",
        skill_name.to_ascii_lowercase()
    );
    let Some(prefix) = normalized.strip_suffix(&suffix) else {
        return false;
    };
    let parent = prefix.rsplit('/').next().unwrap_or("");
    matches!(parent, "lib" | "npm")
}

fn same_symlink_target(norm_abs: &str, resolved: &Path, candidate: &Path) -> bool {
    if candidate.as_os_str().is_empty() {
        return false;
    }
    if norm_abs == norm_path(candidate) {
        return true;
    }
    resolved == resolve_strict_false(candidate)
}

fn owned(
    dest: &Path,
    src: Option<&Path>,
    skill_name: &str,
    installed: &InstalledEntries,
    recorded_suite: Option<&Path>,
) -> bool {
    if is_symlink(dest) {
        let Ok((abs_target, resolved)) = symlink_targets(dest) else {
            return false;
        };
        if let Some(entry) = installed.get(&norm_path(dest))
            && entry.get("skill").map(String::as_str) == Some(skill_name)
            && let Some(entry_target) = entry.get("target")
            && same_symlink_target(&abs_target, &resolved, Path::new(entry_target))
        {
            return true;
        }
        if let Some(src_path) = src
            && same_symlink_target(&abs_target, &resolved, src_path)
        {
            return true;
        }
        if let Some(suite) = recorded_suite
            && same_symlink_target(
                &abs_target,
                &resolved,
                &suite.join("skills").join(skill_name),
            )
        {
            return true;
        }
        return is_ghostless_package_skill(&abs_target, skill_name)
            || is_ghostless_package_skill(&resolved.to_string_lossy(), skill_name);
    }
    if dest.is_dir() {
        let marker = dest.join(COPY_MARKER);
        if marker.is_file()
            && let Ok(text) = fs::read_to_string(&marker)
        {
            return text.trim() == format!("ghostless:{skill_name}");
        }
    }
    false
}

fn remove_owned_or_forced(dest: &Path) -> Result<(), CoreError> {
    let meta = match fs::symlink_metadata(dest) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    };
    if meta.file_type().is_symlink() || meta.file_type().is_file() {
        fs::remove_file(dest)?;
    } else if meta.file_type().is_dir() {
        fs::remove_dir_all(dest)?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), CoreError> {
    fs::create_dir_all(dst)?;
    let mut entries: Vec<_> = fs::read_dir(src)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if ft.is_symlink() {
            #[cfg(unix)]
            {
                let link_target = fs::read_link(&path)?;
                std::os::unix::fs::symlink(link_target, &target)?;
            }
            #[cfg(not(unix))]
            {
                fs::copy(&path, &target)?;
            }
        } else {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn utc_now_iso_micros() -> String {
    let (secs, micros) = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(dur) => (dur.as_secs() as i64, dur.subsec_micros()),
        Err(err) => (-(err.duration().as_secs() as i64), 0),
    };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    if micros == 0 {
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}+00:00")
    } else {
        format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{micros:06}+00:00")
    }
}

/// Link or copy packaged skills into selected coding-agent harnesses.
///
/// Uses an on-disk suite (`skills/`) when available (preserving checkout/npm
/// symlink & copy behavior), and falls back to the embedded `SKILL.md` assets
/// compiled into the binary for standalone installs.
pub fn install_skills(
    agent: &str,
    force: bool,
    copy: bool,
    no_launcher: bool,
    verbose: bool,
) -> Result<i32, CoreError> {
    install_skills_with_writer(agent, force, copy, no_launcher, verbose, &mut io::stdout())
}

fn install_skills_with_writer(
    agent: &str,
    force: bool,
    copy: bool,
    no_launcher: bool,
    verbose: bool,
    stdout: &mut dyn Write,
) -> Result<i32, CoreError> {
    let disk_root = suite_root().filter(|root| root.join("skills").is_dir());
    install_skills_with_root(
        disk_root.as_deref(),
        agent,
        force,
        copy,
        no_launcher,
        verbose,
        stdout,
    )
}

fn install_skills_with_root(
    disk_root: Option<&Path>,
    agent: &str,
    force: bool,
    copy: bool,
    no_launcher: bool,
    verbose: bool,
    stdout: &mut dyn Write,
) -> Result<i32, CoreError> {
    let transient = disk_root.is_some_and(is_ephemeral_package);
    let custom = env::var("GHOSTLESS_SKILLS_DIR")
        .ok()
        .filter(|v| !v.is_empty());
    let targets: Vec<(String, PathBuf)> = if let Some(custom_dir) = custom {
        vec![("custom".to_string(), expanduser(Path::new(&custom_dir)))]
    } else {
        selected_agents(agent)?
            .into_iter()
            .map(|name| {
                let dir = agent_dir(&name)?;
                Ok((name, dir))
            })
            .collect::<Result<Vec<_>, CoreError>>()?
    };

    let mut installed_entries = load_installed();
    let recorded_suite = recorded_suite_root();
    let mut installed = 0usize;
    let mut skipped: Vec<String> = Vec::new();

    for (label, parent) in &targets {
        fs::create_dir_all(parent)?;
        for &skill in SKILLS {
            let disk_src = disk_root.map(|root| root.join("skills").join(skill));
            if let Some(ref src) = disk_src
                && !src.join("SKILL.md").is_file()
            {
                return Err(CoreError::project(format!(
                    "Missing packaged skill: {}",
                    src.display()
                )));
            }
            let dest = parent.join(skill);
            let present = is_symlink(&dest) || dest.exists();
            let is_owned = if present {
                owned(
                    &dest,
                    disk_src.as_deref(),
                    skill,
                    &installed_entries,
                    recorded_suite.as_deref(),
                )
            } else {
                false
            };
            if present && !is_owned && !force {
                skipped.push(dest.display().to_string());
                writeln!(
                    stdout,
                    "kept {} (not installed by ghostless)",
                    dest.display()
                )?;
                continue;
            }
            if present {
                if !is_owned {
                    writeln!(stdout, "replacing {} (--force)", dest.display())?;
                }
                remove_owned_or_forced(&dest)?;
            }
            let mut record = BTreeMap::new();
            let method = if let Some(ref src) = disk_src {
                let method = if copy || transient {
                    copy_dir_recursive(src, &dest)?;
                    atomic_write_text(&dest.join(COPY_MARKER), &format!("ghostless:{skill}\n"))?;
                    "copied"
                } else {
                    #[cfg(unix)]
                    {
                        std::os::unix::fs::symlink(src, &dest)?;
                    }
                    #[cfg(not(unix))]
                    {
                        copy_dir_recursive(src, &dest)?;
                    }
                    "linked"
                };
                record.insert(
                    "target".to_string(),
                    resolve_path(src).to_string_lossy().into_owned(),
                );
                if let Some(root) = disk_root {
                    record.insert(
                        "suiteRoot".to_string(),
                        resolve_path(root).to_string_lossy().into_owned(),
                    );
                }
                method
            } else {
                let content = embedded_skill(skill).ok_or_else(|| {
                    CoreError::project(format!("Missing embedded skill: {skill}"))
                })?;
                fs::create_dir_all(&dest)?;
                atomic_write_text(&dest.join("SKILL.md"), content)?;
                atomic_write_text(&dest.join(COPY_MARKER), &format!("ghostless:{skill}\n"))?;
                record.insert("target".to_string(), "embedded".to_string());
                "copied"
            };
            record.insert("skill".to_string(), skill.to_string());
            record.insert("method".to_string(), method.to_string());
            installed_entries.insert(norm_path(&dest), record);
            installed += 1;
            if verbose {
                writeln!(stdout, "{method} {}", dest.display())?;
            }
        }
        if verbose {
            writeln!(stdout, "checked {label}: {}", parent.display())?;
        }
    }

    let home = data_home();
    fs::create_dir_all(home.join("logs"))?;
    let config = home.join("config.json");
    if !config.exists() {
        atomic_write_text(&config, "{\"updateCheck\": true}\n")?;
    }
    if let Some(root) = disk_root
        && !transient
    {
        atomic_write_text(&home.join("suite-root"), &format!("{}\n", root.display()))?;
    }
    atomic_write_text(&home.join("version"), &format!("{}\n", version()))?;
    save_installed(&installed_entries)?;
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join("logs").join("setup.log"))?;
    let suite_label = disk_root
        .map(|root| root.display().to_string())
        .unwrap_or_else(|| "embedded".to_string());
    writeln!(
        log,
        "{} install-skills suite={suite_label} installed={installed}",
        utc_now_iso_micros(),
    )?;

    writeln!(
        stdout,
        "ghostless skills installed: {installed}; existing paths kept: {}",
        skipped.len()
    )?;
    print_path_warning(stdout)?;
    let launcher_line = if disk_root.is_some() {
        install_stable_launcher(!no_launcher, transient)?
    } else if no_launcher {
        "launcher skipped (--no-launcher)".to_string()
    } else {
        "launcher skipped (standalone binary)".to_string()
    };
    writeln!(stdout, "{launcher_line}")?;
    Ok(0)
}

/// Print the supported harnesses, their skill directories, and detection status.
pub fn list_agents() -> Result<i32, CoreError> {
    list_agents_with_writer(&mut io::stdout())
}

fn list_agents_with_writer(stdout: &mut dyn Write) -> Result<i32, CoreError> {
    let detected: HashSet<String> = detected_agents().into_iter().collect();
    for &(name, _) in AGENTS {
        let dir = agent_dir(name)?;
        let status = if detected.contains(name) {
            "detected"
        } else {
            ""
        };
        writeln!(stdout, "{name}\t{}\t{status}", dir.display())?;
    }
    Ok(0)
}

fn parse_python_version_line(output: &str) -> Option<String> {
    for token in output.split_whitespace() {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts[0].chars().all(|c| c.is_ascii_digit())
            && !parts[0].is_empty()
            && parts[1].chars().all(|c| c.is_ascii_digit())
            && !parts[1].is_empty()
        {
            let micro: String = parts[2]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !micro.is_empty() {
                return Some(format!("{}.{}.{micro}", parts[0], parts[1]));
            }
        }
    }
    None
}

fn detect_python_version() -> String {
    let candidate = env::var_os("GHOSTLESS_PYTHON")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| which("python3"))
        .or_else(|| which("python"));
    if let Some(py) = candidate
        && let Ok(output) = Command::new(py).arg("--version").output()
        && output.status.success()
    {
        let text = if !output.stdout.is_empty() {
            String::from_utf8_lossy(&output.stdout).into_owned()
        } else {
            String::from_utf8_lossy(&output.stderr).into_owned()
        };
        if let Some(ver) = parse_python_version_line(&text) {
            return ver;
        }
    }
    "none".to_string()
}

/// Report runtime, suite, data home, project, launcher, editor, PATH, and installed skills.
pub fn doctor() -> Result<i32, CoreError> {
    doctor_with_writer(suite_root().as_deref(), &mut io::stdout())
}

fn doctor_with_writer(root: Option<&Path>, stdout: &mut dyn Write) -> Result<i32, CoreError> {
    writeln!(stdout, "Python: {}", detect_python_version())?;
    match root {
        Some(path) => writeln!(stdout, "Suite: {}", path.display())?,
        None => {
            writeln!(stdout, "Suite: none")?;
            writeln!(
                stdout,
                "Install: standalone binary (skills require the npm package or a Git checkout)"
            )?;
        }
    }
    writeln!(stdout, "Data: {}", data_home().display())?;
    match find_project_with_source(None) {
        Ok((project, source)) => writeln!(stdout, "Project: {} (via {source})", project.display())?,
        Err(CoreError::Project(msg)) => writeln!(stdout, "Project: none ({msg})")?,
        Err(other) => return Err(other),
    }
    writeln!(stdout, "{}", launcher_status_line())?;
    if let Some(scope) = install_scope_line(root) {
        writeln!(stdout, "{scope}")?;
    }
    writeln!(stdout, "{}", editor_report(root))?;
    print_path_warning(stdout)?;
    if root.is_none() {
        return Ok(0);
    }
    for &(name, _) in AGENTS {
        let parent = agent_dir(name)?;
        if !parent.parent().is_some_and(Path::is_dir) {
            continue;
        }
        let count = SKILLS
            .iter()
            .filter(|&&skill| parent.join(skill).join("SKILL.md").is_file())
            .count();
        writeln!(
            stdout,
            "{name}: {count}/{} skills in {}",
            SKILLS.len(),
            parent.display()
        )?;
    }
    Ok(0)
}

/// Remove ghostless-owned skill links/copies (and optionally launcher + installer data).
pub fn reset(agent: &str, data: bool, yes: bool) -> Result<i32, CoreError> {
    let stdin = io::stdin();
    let is_tty = stdin.is_terminal();
    let mut reader = stdin.lock();
    reset_with_io(agent, data, yes, is_tty, &mut reader, &mut io::stdout())
}

fn reset_with_io(
    agent: &str,
    data: bool,
    yes: bool,
    is_tty: bool,
    stdin_reader: &mut dyn BufRead,
    stdout: &mut dyn Write,
) -> Result<i32, CoreError> {
    let root = suite_root().filter(|r| r.join("skills").is_dir());
    let mut targets: Vec<(String, PathBuf)> = selected_agents(agent)?
        .into_iter()
        .map(|name| {
            let dir = agent_dir(&name)?;
            Ok((name, dir))
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    if let Ok(custom) = env::var("GHOSTLESS_SKILLS_DIR")
        && !custom.is_empty()
    {
        targets = vec![("custom".to_string(), expanduser(Path::new(&custom)))];
    }

    let names_joined = targets
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    writeln!(
        stdout,
        "Remove ghostless skill links/copies from: {names_joined}"
    )?;
    if data {
        writeln!(
            stdout,
            "Also remove installer data: {}",
            data_home().display()
        )?;
    }
    if !yes {
        if !is_tty {
            return Err(CoreError::project("Non-interactive reset requires --yes."));
        }
        write!(stdout, "Continue? [y/N] ")?;
        stdout.flush()?;
        let mut line = String::new();
        let _ = stdin_reader.read_line(&mut line)?;
        let answer = line.trim().to_ascii_lowercase();
        if answer != "y" && answer != "yes" {
            writeln!(stdout, "Aborted.")?;
            return Ok(1);
        }
    }

    let mut installed = load_installed();
    let recorded_suite = recorded_suite_root();
    let mut removed = 0usize;
    for (_, parent) in &targets {
        for &skill in SKILLS {
            let dest = parent.join(skill);
            let disk_src = root.as_ref().map(|r| r.join("skills").join(skill));
            if is_symlink(&dest) || dest.exists() {
                if owned(
                    &dest,
                    disk_src.as_deref(),
                    skill,
                    &installed,
                    recorded_suite.as_deref(),
                ) {
                    remove_owned_or_forced(&dest)?;
                    installed.remove(&norm_path(&dest));
                    writeln!(stdout, "removed {}", dest.display())?;
                    removed += 1;
                } else {
                    writeln!(
                        stdout,
                        "kept {} (not installed by ghostless)",
                        dest.display()
                    )?;
                }
            }
        }
    }

    if data {
        if let Some(removed_launcher) = remove_owned_launcher()? {
            writeln!(stdout, "removed {}", removed_launcher.display())?;
        }
        let home = data_home();
        if home.exists() {
            fs::remove_dir_all(&home)?;
            writeln!(stdout, "removed {}", home.display())?;
        }
    } else if data_home().join(INSTALLED_MANIFEST).is_file() {
        save_installed(&installed)?;
    }

    writeln!(
        stdout,
        "Reset complete ({removed} skill paths removed). The CLI is still installed."
    )?;
    Ok(0)
}

/// Print `docs/AGENTS.md.snippet` verbatim.
pub fn routing() -> Result<i32, CoreError> {
    let root = require_suite_root()?;
    let snippet = fs::read_to_string(root.join("docs").join("AGENTS.md.snippet"))?;
    let mut stdout = io::stdout();
    stdout.write_all(snippet.as_bytes())?;
    Ok(0)
}

fn update_git_checkout(
    root: &Path,
    agent: &str,
    runner: &dyn CommandRunner,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<i32, CoreError> {
    if let Some(git) = runner.which("git") {
        writeln!(stdout, "Updating local checkout at {} …", root.display())?;
        let root_str = root.to_string_lossy().into_owned();
        let diff_code = runner.run_status(
            &git,
            &[
                "-C".to_string(),
                root_str.clone(),
                "diff".to_string(),
                "--quiet".to_string(),
            ],
            &[],
        )?;
        let cached_code = if diff_code == 0 {
            Some(runner.run_status(
                &git,
                &[
                    "-C".to_string(),
                    root_str.clone(),
                    "diff".to_string(),
                    "--cached".to_string(),
                    "--quiet".to_string(),
                ],
                &[],
            )?)
        } else {
            None
        };
        if diff_code == 0 && cached_code == Some(0) {
            let pull_code = runner.run_status(
                &git,
                &[
                    "-C".to_string(),
                    root_str,
                    "pull".to_string(),
                    "--ff-only".to_string(),
                ],
                &[],
            )?;
            if pull_code != 0 {
                writeln!(
                    stderr,
                    "warning: git pull failed — continuing with this tree"
                )?;
            }
        } else {
            writeln!(stderr, "warning: uncommitted changes — skipping git pull")?;
        }
    } else {
        writeln!(stdout, "Relinking skills from {} …", root.display())?;
    }
    install_skills_with_writer(agent, true, false, false, false, stdout)
}

/// Classified install source for a standalone native `ghostless` binary
/// (when no `suite_root()` checkout or npm package is present).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallKind {
    /// Linux home-folder `.tar.gz` install (e.g. `~/.local/bin/ghostless`, `~/bin/ghostless`).
    LinuxTarball { binary_path: PathBuf },
    /// Homebrew Cellar/Caskroom/Linuxbrew install.
    Homebrew,
    /// macOS `Ghostless.app/Contents/MacOS/ghostless` bundle.
    MacOsAppBundle,
    /// System / distro / AUR / Flatpak / Snap / Nix package install.
    SystemPackage,
    /// Cargo-installed binary under `~/.cargo/bin/`.
    CargoInstall,
    /// Any other standalone install that does not support in-place self-update.
    Unsupported,
}

fn normalized_slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Classify a standalone `ghostless` executable path to determine whether
/// `ghostless update` should self-update as a Linux home-folder tarball or
/// print managed-package upgrade guidance.
pub fn classify_install_kind(exe_path: &Path, home: &Path, target_os: &str) -> InstallKind {
    let raw = normalized_slash_path(exe_path);
    let lower = raw.to_ascii_lowercase();

    if lower.contains(".app/contents/macos/") {
        return InstallKind::MacOsAppBundle;
    }

    if raw.starts_with("/opt/homebrew/")
        || raw.starts_with("/usr/local/Cellar/")
        || raw.starts_with("/usr/local/Caskroom/")
        || raw.starts_with("/home/linuxbrew/")
        || lower.contains("/.linuxbrew/")
    {
        return InstallKind::Homebrew;
    }

    if raw.starts_with("/usr/")
        || raw.starts_with("/bin/")
        || raw.starts_with("/sbin/")
        || raw.starts_with("/opt/")
        || raw.starts_with("/snap/")
        || raw.starts_with("/var/lib/flatpak/")
        || raw.starts_with("/nix/")
    {
        return InstallKind::SystemPackage;
    }

    let cargo_bin = home.join(".cargo").join("bin");
    if exe_path.starts_with(&cargo_bin) || lower.contains("/.cargo/bin/") {
        return InstallKind::CargoInstall;
    }

    if target_os == "linux" && exe_path.starts_with(home) {
        let managed_user_dirs = [
            "/node_modules/",
            "/.npm/",
            "/.nvm/",
            "/.pnpm/",
            "/.cache/pnpm/",
            "/mise/installs/node/",
            "/fnm/",
            "/asdf/",
        ];
        if !managed_user_dirs
            .iter()
            .any(|marker| lower.contains(marker))
        {
            return InstallKind::LinuxTarball {
                binary_path: exe_path.to_path_buf(),
            };
        }
    }

    InstallKind::Unsupported
}

pub(crate) struct UpdateContext<'a> {
    pub suite_root: Option<&'a Path>,
    pub current_exe: Option<&'a Path>,
    pub home_dir: &'a Path,
    pub target_os: &'a str,
    pub target_arch: &'a str,
    pub current_version: &'a str,
    pub manifest_url: &'a str,
    pub public_key: &'a str,
}

/// Update a Linux tarball install, npm global install, or Git checkout, then refresh skills.
pub fn update(agent: &str) -> Result<i32, CoreError> {
    let root = suite_root();
    let exe = env::current_exe().ok().map(|p| resolve_path(&p));
    let home = resolve_path(&home_dir());
    let ver = version();
    let ctx = UpdateContext {
        suite_root: root.as_deref(),
        current_exe: exe.as_deref(),
        home_dir: &home,
        target_os: env::consts::OS,
        target_arch: env::consts::ARCH,
        current_version: &ver,
        manifest_url: DEFAULT_LATEST_JSON_URL,
        public_key: EMBEDDED_UPDATER_PUBLIC_KEY,
    };
    let http = CurlHttpClient::default();
    update_with_context(
        agent,
        &ctx,
        &SystemRunner,
        &http,
        &mut io::stdout(),
        &mut io::stderr(),
    )
}

fn update_suite_install(
    root: &Path,
    agent: &str,
    runner: &dyn CommandRunner,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<i32, CoreError> {
    if is_ephemeral_package(root) {
        writeln!(
            stdout,
            "This is a one-off npm/pnpm copy. Run `npx --yes ghostless@latest \
             install-skills --force` to refresh the installed skills."
        )?;
        return Ok(1);
    }
    let in_node_modules = root
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase()
        .contains("/node_modules/ghostless");
    if root.join(".git").is_dir() && !in_node_modules {
        return update_git_checkout(root, agent, runner, stdout, stderr);
    }
    if env::var("GHOSTLESS_LAUNCHER").as_deref() != Ok("npm") {
        writeln!(
            stdout,
            "This CLI was not launched from npm. Upgrade it with its package manager, \
             then run `ghostless install-skills --force`."
        )?;
        return Ok(1);
    }
    if !in_node_modules {
        writeln!(
            stdout,
            "This is a checkout. Update its Git branch, then run `ghostless install-skills --force`."
        )?;
        return Ok(1);
    }
    let Some(npm) = runner.which("npm") else {
        return Err(CoreError::project(
            "npm is needed to update this installation.",
        ));
    };
    let npm_code = runner.run_status(
        &npm,
        &[
            "install".to_string(),
            "-g".to_string(),
            "ghostless@latest".to_string(),
        ],
        &[],
    )?;
    if npm_code != 0 {
        return Ok(npm_code);
    }
    if let Some(installed) = runner.which("ghostless") {
        let relink_code = runner.run_status(
            &installed,
            &[
                "install-skills".to_string(),
                "--force".to_string(),
                "--agent".to_string(),
                agent.to_string(),
            ],
            &[("GHOSTLESS_JUST_UPDATED", "1")],
        )?;
        return Ok(relink_code);
    }
    install_skills_with_writer(agent, true, false, false, false, stdout)
}

pub(crate) fn update_with_context(
    agent: &str,
    ctx: &UpdateContext<'_>,
    runner: &dyn CommandRunner,
    http: &dyn HttpClient,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<i32, CoreError> {
    if let Some(root) = ctx.suite_root
        && root.join("skills").is_dir()
    {
        return update_suite_install(root, agent, runner, stdout, stderr);
    }

    let Some(exe) = ctx.current_exe else {
        writeln!(
            stdout,
            "Unable to locate the running ghostless binary. Upgrade it with its package manager, \
             then run `ghostless install-skills --force`."
        )?;
        return Ok(1);
    };

    match classify_install_kind(exe, ctx.home_dir, ctx.target_os) {
        InstallKind::LinuxTarball { binary_path } => {
            let config = TarballUpdateConfig {
                current_version: ctx.current_version,
                target_binary: &binary_path,
                arch: ctx.target_arch,
                manifest_url: ctx.manifest_url,
                public_key: ctx.public_key,
            };
            match perform_tarball_update(&config, http) {
                Ok(UpdateOutcome::UpToDate {
                    current_version, ..
                }) => {
                    writeln!(
                        stdout,
                        "ghostless is already up to date ({current_version})."
                    )?;
                    Ok(0)
                }
                Ok(UpdateOutcome::Updated {
                    from_version,
                    to_version,
                    target_binary,
                }) => {
                    writeln!(
                        stdout,
                        "Updated ghostless {from_version} -> {to_version} at {}",
                        target_binary.display()
                    )?;
                    let relink_code = runner.run_status(
                        &target_binary,
                        &[
                            "install-skills".to_string(),
                            "--force".to_string(),
                            "--agent".to_string(),
                            agent.to_string(),
                        ],
                        &[("GHOSTLESS_JUST_UPDATED", "1")],
                    )?;
                    Ok(relink_code)
                }
                Err(UpdaterError::PlaceholderPublicKey) => {
                    writeln!(
                        stderr,
                        "ghostless update: {}",
                        UpdaterError::PlaceholderPublicKey
                    )?;
                    Ok(1)
                }
                Err(err) => Err(CoreError::project(err.to_string())),
            }
        }
        InstallKind::Homebrew => {
            writeln!(
                stdout,
                "This CLI is managed by Homebrew. Upgrade it with `brew upgrade ghostless`, \
                 then run `ghostless install-skills --force`."
            )?;
            Ok(1)
        }
        InstallKind::MacOsAppBundle => {
            writeln!(
                stdout,
                "This CLI is part of Ghostless.app. Update through the Ghostless app \
                 (or Homebrew if installed via brew), then run `ghostless install-skills --force`."
            )?;
            Ok(1)
        }
        InstallKind::SystemPackage => {
            writeln!(
                stdout,
                "This CLI is managed by a system package manager. Upgrade it with your package \
                 manager, then run `ghostless install-skills --force`."
            )?;
            Ok(1)
        }
        InstallKind::CargoInstall => {
            writeln!(
                stdout,
                "This CLI was installed via Cargo. Upgrade it with your package manager or \
                 `cargo`, then run `ghostless install-skills --force`."
            )?;
            Ok(1)
        }
        InstallKind::Unsupported => {
            writeln!(
                stdout,
                "This CLI was not installed from a self-updating Linux tarball or npm. \
                 Upgrade it with its package manager, then run `ghostless install-skills --force`."
            )?;
            Ok(1)
        }
    }
}

#[cfg(test)]
fn update_with_runner(
    agent: &str,
    runner: &dyn CommandRunner,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<i32, CoreError> {
    let root = require_suite_root()?;
    update_suite_install(&root, agent, runner, stdout, stderr)
}

fn parse_maintenance_args<T: Parser + CommandFactory>(
    prog: &'static str,
    extra: &[OsString],
) -> Result<T, i32> {
    let cmd = T::command().name(prog);
    let mut argv: Vec<OsString> = Vec::with_capacity(1 + extra.len());
    argv.push(OsString::from(prog));
    argv.extend(extra.iter().cloned());
    match cmd.clone().try_get_matches_from(&argv) {
        Ok(matches) => T::from_arg_matches(&matches)
            .map_err(|err| argparse::handle_clap_error(&cmd, &err, &argv)),
        Err(err) => Err(argparse::handle_clap_error(&cmd, &err, &argv)),
    }
}

/// Dispatch a maintenance command (`argv[0]` is the command name, e.g. `"doctor"`).
pub fn dispatch(argv: &[OsString]) -> Result<i32, CoreError> {
    let Some((first, extra)) = argv.split_first() else {
        return Err(CoreError::project("Unknown maintenance command: "));
    };
    let command = first.to_string_lossy();
    match command.as_ref() {
        "install-skills" | "setup" => {
            let prog = if command == "setup" {
                "ghostless setup"
            } else {
                "ghostless install-skills"
            };
            let args = match parse_maintenance_args::<InstallSkillsArgs>(prog, extra) {
                Ok(parsed) => parsed,
                Err(code) => return Ok(code),
            };
            let _ = args.yes;
            install_skills(
                &args.agent,
                args.force,
                args.copy,
                args.no_launcher,
                args.verbose,
            )
        }
        "agents" => list_agents(),
        "doctor" => doctor(),
        "routing" => routing(),
        "update" => {
            let args = match parse_maintenance_args::<UpdateArgs>("ghostless update", extra) {
                Ok(parsed) => parsed,
                Err(code) => return Ok(code),
            };
            update(&args.agent)
        }
        "reset" | "uninstall" => {
            let prog = if command == "uninstall" {
                "ghostless uninstall"
            } else {
                "ghostless reset"
            };
            let args = match parse_maintenance_args::<ResetArgs>(prog, extra) {
                Ok(parsed) => parsed,
                Err(code) => return Ok(code),
            };
            reset(&args.agent, args.data || command == "uninstall", args.yes)
        }
        other => Err(CoreError::project(format!(
            "Unknown maintenance command: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Cursor;
    use tempfile::TempDir;

    struct EnvGuard {
        saved: Vec<(&'static str, Option<OsString>)>,
        orig_cwd: PathBuf,
    }

    impl EnvGuard {
        fn new(keys: &[&'static str]) -> Self {
            let saved = keys.iter().map(|&k| (k, env::var_os(k))).collect();
            let orig_cwd = env::current_dir().unwrap();
            Self { saved, orig_cwd }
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
            let _ = env::set_current_dir(&self.orig_cwd);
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

    const HARNESS_ENV_KEYS: &[&str] = &[
        "HOME",
        "USERPROFILE",
        "GHOSTLESS_HOME",
        "GHOSTLESS_SUITE",
        "GHOSTLESS_SKILLS_DIR",
        "GHOSTLESS_LAUNCHER",
        "GHOSTLESS_STABLE_LAUNCHER",
        "GHOSTLESS_EDITOR",
        "GHOSTLESS_NO_UPDATE",
        "GHOSTLESS_UPDATE_CHECK",
        "GHOSTLESS_JUST_UPDATED",
        "GHOSTLESS_PROJECT",
        "GHOSTLESS_PYTHON",
        "NPM_CONFIG_PREFIX",
        "PATH",
    ];

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn clear_harness_env(guard: &EnvGuard) {
        for &key in HARNESS_ENV_KEYS {
            if key != "HOME" && key != "PATH" {
                guard.remove(key);
            }
        }
        guard.set("GHOSTLESS_NO_UPDATE", "1");
        guard.set("PATH", "");
    }

    fn make_suite(root: &Path, git_dir: bool) -> PathBuf {
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(
            root.join("package.json"),
            "{\"name\": \"ghostless\", \"version\": \"0.1.0\"}\n",
        )
        .unwrap();
        fs::write(root.join("bin/ghostless"), "#!/bin/sh\n").unwrap();
        for &skill in SKILLS {
            let dir = root.join("skills").join(skill);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("SKILL.md"), format!("# {skill}\n")).unwrap();
        }
        if git_dir {
            fs::create_dir_all(root.join(".git")).unwrap();
        }
        root.to_path_buf()
    }

    type RecordedCall = (PathBuf, Vec<String>, Vec<(String, String)>);

    struct StubRunner {
        bins: HashMap<String, PathBuf>,
        codes: RefCell<Vec<i32>>,
        calls: RefCell<Vec<RecordedCall>>,
    }

    impl StubRunner {
        fn new(bins: &[(&str, &str)], codes: Vec<i32>) -> Self {
            Self {
                bins: bins
                    .iter()
                    .map(|&(k, v)| (k.to_string(), PathBuf::from(v)))
                    .collect(),
                codes: RefCell::new(codes),
                calls: RefCell::new(Vec::new()),
            }
        }

        fn recorded_calls(&self) -> Vec<RecordedCall> {
            self.calls.borrow().clone()
        }
    }

    impl CommandRunner for StubRunner {
        fn which(&self, name: &str) -> Option<PathBuf> {
            self.bins.get(name).cloned()
        }

        fn run_status(
            &self,
            program: &Path,
            args: &[String],
            extra_env: &[(&str, &str)],
        ) -> Result<i32, CoreError> {
            self.calls.borrow_mut().push((
                program.to_path_buf(),
                args.to_vec(),
                extra_env
                    .iter()
                    .map(|&(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ));
            let mut codes = self.codes.borrow_mut();
            if codes.is_empty() {
                Ok(0)
            } else {
                Ok(codes.remove(0))
            }
        }
    }

    #[test]
    fn agent_directories_and_selection_match_python() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        guard.set("HOME", tmp.path());

        assert_eq!(AGENTS.len(), 9);
        assert_eq!(
            agent_dir("claude-code").unwrap(),
            tmp.path().join(".claude/skills")
        );
        assert_eq!(
            agent_dir("opencode").unwrap(),
            tmp.path().join(".config/opencode/skills")
        );
        assert_eq!(
            agent_dir("pi").unwrap(),
            tmp.path().join(".pi/agent/skills")
        );
        assert_eq!(
            agent_dir("muse").unwrap(),
            tmp.path().join(".agents/skills")
        );
        assert_eq!(
            agent_dir("agents").unwrap(),
            tmp.path().join(".agents/skills")
        );

        let err = agent_dir("bogus").unwrap_err();
        assert_eq!(
            err.to_string(),
            "Unknown agent 'bogus'. Run `ghostless agents` for choices."
        );

        assert_eq!(selected_agents("auto").unwrap(), vec!["claude-code"]);
        assert_eq!(selected_agents("all").unwrap().len(), 9);
        assert_eq!(
            selected_agents(" cursor , codex , cursor ").unwrap(),
            vec!["cursor", "codex"]
        );
        let empty_err = selected_agents(" , ").unwrap_err();
        assert_eq!(
            empty_err.to_string(),
            "--agent needs at least one agent name."
        );
    }

    #[test]
    fn ephemeral_package_and_global_skill_detection() {
        assert!(is_ephemeral_package(Path::new(
            "/home/u/.npm/_npx/abc/node_modules/ghostless"
        )));
        assert!(is_ephemeral_package(Path::new(
            "/home/u/.cache/pnpm/dlx/abc/node_modules/ghostless"
        )));
        assert!(is_ephemeral_package(Path::new(
            "/home/u/pnpm/dlx/abc/node_modules/ghostless"
        )));
        assert!(is_ephemeral_package(Path::new(
            "/home/u/pnpm-cache/dlx/abc/node_modules/ghostless"
        )));
        assert!(!is_ephemeral_package(Path::new(
            "/home/u/.local/share/mise/installs/node/22/lib/node_modules/ghostless"
        )));

        assert!(is_ghostless_package_skill(
            "/home/u/.nvm/versions/node/v24.22.2/lib/node_modules/ghostless/skills/ghostless-draft",
            "ghostless-draft"
        ));
        assert!(is_ghostless_package_skill(
            r"C:\Users\me\AppData\Roaming\npm\node_modules\GHOSTLESS\skills\ghostless-edit",
            "ghostless-edit"
        ));
        assert!(!is_ghostless_package_skill(
            "/home/u/proj/node_modules/ghostless/skills/ghostless-draft",
            "ghostless-draft"
        ));
        assert!(!is_ghostless_package_skill(
            "/home/u/lib/node_modules/ghostless/skills/ghostless-edit",
            "ghostless-draft"
        ));
        assert!(!is_ghostless_package_skill(
            "/home/u/lib/node_modules/other-pkg/skills/ghostless-draft",
            "ghostless-draft"
        ));
    }

    #[test]
    fn load_installed_handles_missing_corrupt_and_malformed_entries() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let data = tmp.path().join("data");
        guard.set("GHOSTLESS_HOME", &data);

        assert!(load_installed().is_empty());

        fs::create_dir_all(&data).unwrap();
        let manifest = data.join(INSTALLED_MANIFEST);
        fs::write(&manifest, "{not json").unwrap();
        assert!(load_installed().is_empty());

        fs::write(&manifest, r#"{"version": 2, "entries": {}}"#).unwrap();
        assert!(load_installed().is_empty());

        fs::write(
            &manifest,
            serde_json::json!({
                "version": 1,
                "entries": {
                    "": {"skill": "ghostless-draft", "target": "/a"},
                    "bad-type": "not-a-dict",
                    "bad-skill": {"skill": 123, "target": "/a"},
                    "missing-target": {"skill": "ghostless-draft"},
                    "bad-method": {"skill": "ghostless-draft", "target": "/a", "method": 99},
                    "/valid/dest": {
                        "skill": "ghostless-draft",
                        "target": "/valid/src",
                        "suiteRoot": "/valid",
                        "method": "linked"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let loaded = load_installed();
        assert_eq!(loaded.len(), 1);
        let entry = loaded.get("/valid/dest").unwrap();
        assert_eq!(
            entry.get("skill").map(String::as_str),
            Some("ghostless-draft")
        );
        assert_eq!(entry.get("target").map(String::as_str), Some("/valid/src"));
        assert_eq!(entry.get("method").map(String::as_str), Some("linked"));
    }

    #[test]
    fn npm_global_bin_dir_and_path_warning() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let prefix = tmp.path().join("prefix");
        let expected = prefix.join("bin");
        let fakebin = tmp.path().join("fakebin");
        fs::create_dir_all(&fakebin).unwrap();
        let npm = fakebin.join("npm");
        fs::write(&npm, format!("#!/bin/sh\necho {}\n", prefix.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&npm, fs::Permissions::from_mode(0o755)).unwrap();
        }

        // Missing npm and unset NPM_CONFIG_PREFIX -> None.
        assert_eq!(npm_global_bin_dir(), None);
        assert_eq!(npm_bin_path_warning(None), None);

        // Stub npm reports prefix whose bin dir is NOT on PATH -> warning.
        guard.set("PATH", &fakebin);
        assert_eq!(npm_global_bin_dir(), Some(expected.clone()));
        let warning = npm_bin_path_warning(None).unwrap();
        assert!(warning.contains(&expected.display().to_string()));
        assert!(warning.contains("export PATH=\""));

        // Once expected bin dir IS on PATH -> no warning.
        let joined_path = env::join_paths([fakebin.as_path(), expected.as_path()]).unwrap();
        guard.set("PATH", joined_path);
        assert_eq!(npm_bin_path_warning(None), None);
    }

    #[test]
    fn install_copy_foreign_preservation_and_reset_updates_manifest() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let suite = make_suite(&tmp.path().join("suite"), false);
        let skills_dir = tmp.path().join("custom-skills");
        let foreign = skills_dir.join("ghostless-draft");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join("SKILL.md"), "foreign").unwrap();

        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_SUITE", &suite);
        guard.set("GHOSTLESS_SKILLS_DIR", &skills_dir);

        let mut out = Vec::new();
        assert_eq!(
            install_skills_with_writer("auto", false, true, true, false, &mut out).unwrap(),
            0
        );
        let stdout = String::from_utf8(out).unwrap();
        assert!(stdout.contains("kept "));
        assert!(stdout.contains("ghostless skills installed: 2; existing paths kept: 1"));
        assert!(stdout.contains("launcher skipped (--no-launcher)"));
        assert_eq!(
            fs::read_to_string(foreign.join("SKILL.md")).unwrap(),
            "foreign"
        );
        assert_eq!(
            fs::read_to_string(skills_dir.join("ghostless-edit").join(COPY_MARKER))
                .unwrap()
                .trim(),
            "ghostless:ghostless-edit"
        );

        let manifest: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".ghostless").join(INSTALLED_MANIFEST)).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["version"], 1);
        assert_eq!(manifest["entries"].as_object().unwrap().len(), 2);

        // Reset removes owned copies and leaves the foreign directory intact.
        let mut reset_out = Vec::new();
        let mut empty_in = Cursor::new(Vec::<u8>::new());
        assert_eq!(
            reset_with_io("auto", false, true, false, &mut empty_in, &mut reset_out).unwrap(),
            0
        );
        let reset_text = String::from_utf8(reset_out).unwrap();
        assert!(reset_text.contains("Reset complete (2 skill paths removed)."));
        assert!(foreign.join("SKILL.md").is_file());
        assert!(!skills_dir.join("ghostless-edit").exists());
        assert!(!skills_dir.join("ghostless-learn").exists());

        let after_manifest: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".ghostless").join(INSTALLED_MANIFEST)).unwrap(),
        )
        .unwrap();
        assert!(after_manifest["entries"].as_object().unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_ownership_handles_moved_deleted_legacy_repointed_and_local_links() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let base = tmp.path();
        let home = base.join("home");
        fs::create_dir_all(home.join(".claude")).unwrap();
        let old_suite = make_suite(
            &base.join("nvm/versions/node/v24.22.2/lib/node_modules/ghostless"),
            false,
        );
        let new_suite = make_suite(
            &base.join("nvm/versions/node/v24.22.3/lib/node_modules/ghostless"),
            false,
        );

        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_SUITE", &old_suite);

        // Install from old package root, then delete old root (dangling symlinks).
        let mut buf = Vec::new();
        assert_eq!(
            install_skills_with_writer("auto", false, false, false, false, &mut buf).unwrap(),
            0
        );
        fs::remove_dir_all(&old_suite).unwrap();
        let skills_dir = home.join(".claude/skills");
        assert!(is_symlink(&skills_dir.join("ghostless-draft")));
        assert!(!skills_dir.join("ghostless-draft").exists());

        // Relink from new package root without --force succeeds for all 3.
        guard.set("GHOSTLESS_SUITE", &new_suite);
        buf.clear();
        assert_eq!(
            install_skills_with_writer("auto", false, false, false, false, &mut buf).unwrap(),
            0
        );
        let relink_out = String::from_utf8(buf).unwrap();
        assert!(relink_out.contains("ghostless skills installed: 3; existing paths kept: 0"));
        assert!(!relink_out.contains("not installed by ghostless"));

        // Repoint one link to a project-local node_modules skill -> must be kept!
        let local_suite = make_suite(&base.join("proj/node_modules/ghostless"), false);
        let local_skill = local_suite.join("skills/ghostless-draft");
        fs::remove_file(skills_dir.join("ghostless-draft")).unwrap();
        std::os::unix::fs::symlink(&local_skill, skills_dir.join("ghostless-draft")).unwrap();

        let mut keep_buf = Vec::new();
        assert_eq!(
            install_skills_with_writer("auto", false, false, false, false, &mut keep_buf).unwrap(),
            0
        );
        let keep_out = String::from_utf8(keep_buf).unwrap();
        assert!(keep_out.contains("ghostless skills installed: 2; existing paths kept: 1"));
        assert_eq!(
            fs::canonicalize(skills_dir.join("ghostless-draft")).unwrap(),
            fs::canonicalize(&local_skill).unwrap()
        );

        // --force replaces the foreign link.
        let mut force_buf = Vec::new();
        assert_eq!(
            install_skills_with_writer("auto", true, false, false, false, &mut force_buf).unwrap(),
            0
        );
        let force_out = String::from_utf8(force_buf).unwrap();
        assert!(force_out.contains("replacing "));
        assert!(force_out.contains("(--force)"));
        assert!(force_out.contains("ghostless skills installed: 3; existing paths kept: 0"));

        // Legacy pre-manifest global node_modules links (without ~/.ghostless) are still owned.
        fs::remove_dir_all(home.join(".ghostless")).unwrap();
        let mut reset_buf = Vec::new();
        let mut empty_in = Cursor::new(Vec::<u8>::new());
        assert_eq!(
            reset_with_io("auto", false, true, false, &mut empty_in, &mut reset_buf).unwrap(),
            0
        );
        let reset_text = String::from_utf8(reset_buf).unwrap();
        assert!(reset_text.contains("Reset complete (3 skill paths removed)."));
    }

    #[test]
    fn reset_non_tty_requires_yes_and_tty_confirmation_works() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let suite = make_suite(&tmp.path().join("suite"), false);

        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_SUITE", &suite);

        let mut install_out = Vec::new();
        install_skills_with_writer("cursor", false, true, false, false, &mut install_out).unwrap();

        // Non-TTY without --yes -> CoreError::Project (exit 2 at CLI boundary).
        let mut out = Vec::new();
        let mut empty_in = Cursor::new(Vec::<u8>::new());
        let err =
            reset_with_io("cursor", false, false, false, &mut empty_in, &mut out).unwrap_err();
        assert_eq!(err.to_string(), "Non-interactive reset requires --yes.");
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Remove ghostless skill links/copies from: cursor")
        );

        // TTY with "n" -> Aborted., exit 1, nothing deleted.
        let mut abort_out = Vec::new();
        let mut no_in = Cursor::new(b"n\n".to_vec());
        assert_eq!(
            reset_with_io("cursor", true, false, true, &mut no_in, &mut abort_out).unwrap(),
            1
        );
        let abort_text = String::from_utf8(abort_out).unwrap();
        assert!(abort_text.contains("Continue? [y/N] "));
        assert!(abort_text.contains("Aborted."));
        assert!(home.join(".cursor/skills/ghostless-draft").exists());
        assert!(home.join(".ghostless").exists());

        // TTY with "YES" and data=true (uninstall) -> removes skills, launcher, and data_home.
        let mut yes_out = Vec::new();
        let mut yes_in = Cursor::new(b"YES\n".to_vec());
        assert_eq!(
            reset_with_io("cursor", true, false, true, &mut yes_in, &mut yes_out).unwrap(),
            0
        );
        let yes_text = String::from_utf8(yes_out).unwrap();
        assert!(yes_text.contains("Reset complete (3 skill paths removed)."));
        assert!(!home.join(".cursor/skills/ghostless-draft").exists());
        assert!(!home.join(".local/bin/ghostless").exists());
        assert!(!home.join(".ghostless").exists());
    }

    #[test]
    fn doctor_without_suite_root_reports_standalone_install() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let empty = tmp.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        env::set_current_dir(&empty).unwrap();
        guard.set("HOME", tmp.path());
        guard.set("GHOSTLESS_HOME", tmp.path().join("data"));

        let mut out = Vec::new();
        assert_eq!(doctor_with_writer(None, &mut out).unwrap(), 0);
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Suite: none"));
        assert!(text.contains("Install: standalone binary"));
        assert!(text.contains("Launcher: none"));
        assert!(text.contains("editor: not in this install"));
    }

    #[test]
    fn update_npm_global_paths_with_stubbed_runner() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let suite = make_suite(&tmp.path().join("lib/node_modules/ghostless"), false);
        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_SUITE", &suite);
        guard.set("GHOSTLESS_LAUNCHER", "npm");

        // 1. Happy path: npm install -g ghostless@latest, then ghostless install-skills --force --agent cursor.
        let runner = StubRunner::new(
            &[
                ("npm", "/usr/local/bin/npm"),
                ("ghostless", "/usr/local/bin/ghostless"),
            ],
            vec![0, 0],
        );
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(
            update_with_runner("cursor", &runner, &mut out, &mut err).unwrap(),
            0
        );
        let calls = runner.recorded_calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, PathBuf::from("/usr/local/bin/npm"));
        assert_eq!(calls[0].1, vec!["install", "-g", "ghostless@latest"]);
        assert_eq!(calls[1].0, PathBuf::from("/usr/local/bin/ghostless"));
        assert_eq!(
            calls[1].1,
            vec!["install-skills", "--force", "--agent", "cursor"]
        );
        assert_eq!(
            calls[1].2,
            vec![("GHOSTLESS_JUST_UPDATED".to_string(), "1".to_string())]
        );

        // 2. Stops immediately if npm install fails.
        let fail_runner = StubRunner::new(
            &[
                ("npm", "/usr/local/bin/npm"),
                ("ghostless", "/usr/local/bin/ghostless"),
            ],
            vec![1],
        );
        assert_eq!(
            update_with_runner("auto", &fail_runner, &mut out, &mut err).unwrap(),
            1
        );
        assert_eq!(fail_runner.recorded_calls().len(), 1);

        // 3. Falls back to in-process install_skills when newly installed ghostless isn't on PATH.
        let fallback_runner = StubRunner::new(&[("npm", "/usr/local/bin/npm")], vec![0]);
        out.clear();
        assert_eq!(
            update_with_runner("cursor", &fallback_runner, &mut out, &mut err).unwrap(),
            0
        );
        assert_eq!(fallback_runner.recorded_calls().len(), 1);
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("ghostless skills installed: 3")
        );

        // 4. Missing npm errors cleanly.
        let missing_npm = StubRunner::new(&[], vec![]);
        let missing_err =
            update_with_runner("auto", &missing_npm, &mut Vec::new(), &mut Vec::new()).unwrap_err();
        assert_eq!(
            missing_err.to_string(),
            "npm is needed to update this installation."
        );
    }

    #[test]
    fn update_git_checkout_and_error_paths_with_stubbed_runner() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let checkout = make_suite(&tmp.path().join("checkout"), true);
        let resolved_checkout = resolve_path(&checkout).to_string_lossy().into_owned();

        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_SUITE", &checkout);

        // Clean checkout -> diff --quiet, diff --cached --quiet, pull --ff-only, then relink.
        let clean_runner = StubRunner::new(&[("git", "/usr/bin/git")], vec![0, 0, 0]);
        let mut out = Vec::new();
        let mut err = Vec::new();
        assert_eq!(
            update_with_runner("cursor", &clean_runner, &mut out, &mut err).unwrap(),
            0
        );
        let calls = clean_runner.recorded_calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(
            calls[0].1,
            vec!["-C", &resolved_checkout, "diff", "--quiet"]
        );
        assert_eq!(
            calls[1].1,
            vec!["-C", &resolved_checkout, "diff", "--cached", "--quiet"]
        );
        assert_eq!(
            calls[2].1,
            vec!["-C", &resolved_checkout, "pull", "--ff-only"]
        );
        assert!(err.is_empty());
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("ghostless skills installed: 3")
        );

        // Dirty unstaged & dirty staged -> warn and skip pull.
        for diff_codes in [vec![1], vec![0, 1]] {
            let dirty_runner = StubRunner::new(&[("git", "/usr/bin/git")], diff_codes);
            let mut d_out = Vec::new();
            let mut d_err = Vec::new();
            assert_eq!(
                update_with_runner("cursor", &dirty_runner, &mut d_out, &mut d_err).unwrap(),
                0
            );
            assert!(
                !dirty_runner
                    .recorded_calls()
                    .iter()
                    .any(|(_, args, _)| args.iter().any(|a| a == "pull"))
            );
            assert!(
                String::from_utf8(d_err)
                    .unwrap()
                    .contains("uncommitted changes")
            );
        }

        // Pull failure -> warn and still relink.
        let pull_fail_runner = StubRunner::new(&[("git", "/usr/bin/git")], vec![0, 0, 1]);
        let mut pf_out = Vec::new();
        let mut pf_err = Vec::new();
        assert_eq!(
            update_with_runner("cursor", &pull_fail_runner, &mut pf_out, &mut pf_err).unwrap(),
            0
        );
        assert!(
            String::from_utf8(pf_err)
                .unwrap()
                .contains("git pull failed")
        );
        assert!(
            String::from_utf8(pf_out)
                .unwrap()
                .contains("ghostless skills installed: 3")
        );

        // Ephemeral package -> exit 1 with guidance.
        let eph = make_suite(&tmp.path().join("_npx/abc/node_modules/ghostless"), false);
        guard.set("GHOSTLESS_SUITE", &eph);
        let mut eph_out = Vec::new();
        assert_eq!(
            update_with_runner(
                "auto",
                &StubRunner::new(&[], vec![]),
                &mut eph_out,
                &mut Vec::new()
            )
            .unwrap(),
            1
        );
        assert!(
            String::from_utf8(eph_out)
                .unwrap()
                .contains("one-off npm/pnpm copy")
        );

        // Plain suite without .git and not launched from npm -> exit 1.
        let plain = make_suite(&tmp.path().join("plain"), false);
        guard.set("GHOSTLESS_SUITE", &plain);
        guard.remove("GHOSTLESS_LAUNCHER");
        let mut plain_out = Vec::new();
        assert_eq!(
            update_with_runner(
                "auto",
                &StubRunner::new(&[], vec![]),
                &mut plain_out,
                &mut Vec::new()
            )
            .unwrap(),
            1
        );
        assert!(
            String::from_utf8(plain_out)
                .unwrap()
                .contains("not launched from npm")
        );

        // Plain suite without .git with GHOSTLESS_LAUNCHER=npm -> exit 1 checkout message.
        guard.set("GHOSTLESS_LAUNCHER", "npm");
        let mut np_out = Vec::new();
        assert_eq!(
            update_with_runner(
                "auto",
                &StubRunner::new(&[], vec![]),
                &mut np_out,
                &mut Vec::new()
            )
            .unwrap(),
            1
        );
        assert!(
            String::from_utf8(np_out)
                .unwrap()
                .contains("This is a checkout.")
        );
    }

    #[test]
    fn maintenance_update_check_uses_stubbed_http_and_skips_update_command() {
        use ghostless_core::updatecheck::{HttpResponse, fetch_latest_release_with, run_once_with};

        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        fs::create_dir_all(&home).unwrap();
        env::set_current_dir(&home).unwrap();

        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));
        guard.set("GHOSTLESS_LAUNCHER", "npm");
        guard.remove("GHOSTLESS_NO_UPDATE");

        // Stubbed HTTP returning newer tag triggers stderr notice for non-update maintenance commands.
        let mut stderr = Vec::new();
        crate::maybe_check_for_update_with(
            None,
            |project| {
                run_once_with(project, || {
                    fetch_latest_release_with(|_, _, _| {
                        HttpResponse::Ok(br#"{"tag_name": "v9.9.9"}"#.to_vec())
                    })
                })
            },
            &mut stderr,
        );
        assert_eq!(
            String::from_utf8(stderr).unwrap(),
            "ghostless: 9.9.9 is available. Run 'ghostless update' to install it.\n"
        );
        assert!(home.join(".ghostless/last-update-check").is_file());

        // `update` is recognized as a maintenance command and excluded from the pre-dispatch update check.
        assert!(is_maintenance_command("update"));
        assert!(is_maintenance_command("doctor"));
        assert!(!is_maintenance_command("build"));
    }

    #[test]
    fn parse_python_version_handles_standard_and_malformed_lines() {
        assert_eq!(
            parse_python_version_line("Python 3.12.3\n"),
            Some("3.12.3".to_string())
        );
        assert_eq!(
            parse_python_version_line("Python 3.13.0rc1\n"),
            Some("3.13.0".to_string())
        );
        assert_eq!(parse_python_version_line("not a version"), None);
    }

    #[test]
    fn embedded_skills_match_repo_files_byte_for_byte() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let skills_root = repo_root.join("skills");

        let mut on_disk: Vec<String> = fs::read_dir(&skills_root)
            .expect("read repo skills/")
            .map(|entry| entry.expect("skills entry"))
            .filter(|entry| entry.file_type().expect("file type").is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        on_disk.sort();

        let embedded_names: Vec<&str> = EMBEDDED_SKILLS.iter().map(|&(name, _)| name).collect();
        assert_eq!(embedded_names, SKILLS);
        assert_eq!(
            embedded_names,
            on_disk.iter().map(String::as_str).collect::<Vec<_>>(),
            "EMBEDDED_SKILLS must match every skill directory in skills/"
        );

        for &(name, embedded_content) in EMBEDDED_SKILLS {
            assert_eq!(embedded_skill(name), Some(embedded_content));
            let disk_bytes = fs::read(skills_root.join(name).join("SKILL.md"))
                .unwrap_or_else(|err| panic!("read skills/{name}/SKILL.md: {err}"));
            assert_eq!(
                embedded_content.as_bytes(),
                disk_bytes.as_slice(),
                "embedded bytes diverged from skills/{name}/SKILL.md"
            );
        }
        assert_eq!(embedded_skill("no-such-skill"), None);
    }

    #[test]
    fn install_skills_embedded_fallback_writes_matching_bytes_and_resets() {
        let _lock = env_lock();
        let guard = EnvGuard::new(HARNESS_ENV_KEYS);
        clear_harness_env(&guard);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let empty = tmp.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        env::set_current_dir(&empty).unwrap();
        guard.set("HOME", &home);
        guard.set("GHOSTLESS_HOME", home.join(".ghostless"));

        // Pre-seed a foreign skill directory to confirm preservation without --force.
        let cursor_skills = home.join(".cursor/skills");
        let foreign = cursor_skills.join("ghostless-draft");
        fs::create_dir_all(&foreign).unwrap();
        fs::write(foreign.join("SKILL.md"), "user custom skill\n").unwrap();

        let mut out = Vec::new();
        assert_eq!(
            install_skills_with_root(None, "cursor", false, false, false, true, &mut out).unwrap(),
            0
        );
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("kept "));
        assert!(text.contains("ghostless skills installed: 2; existing paths kept: 1"));
        assert!(text.contains("launcher skipped (standalone binary)"));
        assert!(!home.join(".ghostless/suite-root").exists());

        // Foreign skill preserved; other two match embedded/disk bytes identically.
        assert_eq!(
            fs::read_to_string(foreign.join("SKILL.md")).unwrap(),
            "user custom skill\n"
        );
        let repo_skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills");
        for &skill in &["ghostless-edit", "ghostless-learn"] {
            let dest = cursor_skills.join(skill);
            assert!(
                !is_symlink(&dest),
                "embedded install must copy, not symlink"
            );
            assert_eq!(
                fs::read(dest.join("SKILL.md")).unwrap(),
                fs::read(repo_skills.join(skill).join("SKILL.md")).unwrap(),
                "installed {skill}/SKILL.md bytes must match repo file"
            );
            assert_eq!(
                fs::read_to_string(dest.join(COPY_MARKER)).unwrap(),
                format!("ghostless:{skill}\n")
            );
        }

        // Re-running with --force replaces the foreign directory and updates owned copies.
        let mut force_out = Vec::new();
        assert_eq!(
            install_skills_with_root(None, "cursor", true, false, true, false, &mut force_out)
                .unwrap(),
            0
        );
        let force_text = String::from_utf8(force_out).unwrap();
        assert!(force_text.contains("replacing "));
        assert!(force_text.contains("ghostless skills installed: 3; existing paths kept: 0"));
        assert!(force_text.contains("launcher skipped (--no-launcher)"));
        assert_eq!(
            fs::read(foreign.join("SKILL.md")).unwrap(),
            fs::read(repo_skills.join("ghostless-draft/SKILL.md")).unwrap()
        );

        let manifest: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".ghostless").join(INSTALLED_MANIFEST)).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["entries"].as_object().unwrap().len(), 3);
        for entry in manifest["entries"].as_object().unwrap().values() {
            assert_eq!(entry["method"], "copied");
            assert_eq!(entry["target"], "embedded");
        }

        // Reset removes all 3 embedded-installed skills without needing a suite_root.
        let mut reset_out = Vec::new();
        let mut empty_in = Cursor::new(Vec::<u8>::new());
        assert_eq!(
            reset_with_io("cursor", false, true, false, &mut empty_in, &mut reset_out).unwrap(),
            0
        );
        let reset_text = String::from_utf8(reset_out).unwrap();
        assert!(reset_text.contains("Reset complete (3 skill paths removed)."));
        for &skill in SKILLS {
            assert!(!cursor_skills.join(skill).exists());
        }
    }

    struct StubHttp {
        responses: HashMap<String, Result<Vec<u8>, String>>,
        requested: RefCell<Vec<String>>,
    }

    impl StubHttp {
        fn new(entries: Vec<(&str, Result<Vec<u8>, &str>)>) -> Self {
            Self {
                responses: entries
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.map_err(str::to_string)))
                    .collect(),
                requested: RefCell::new(Vec::new()),
            }
        }

        fn requested_urls(&self) -> Vec<String> {
            self.requested.borrow().clone()
        }
    }

    impl HttpClient for StubHttp {
        fn get(&self, url: &str) -> Result<Vec<u8>, UpdaterError> {
            self.requested.borrow_mut().push(url.to_string());
            match self.responses.get(url) {
                Some(Ok(bytes)) => Ok(bytes.clone()),
                Some(Err(msg)) => Err(UpdaterError::Http {
                    url: url.to_string(),
                    message: msg.clone(),
                }),
                None => Err(UpdaterError::Http {
                    url: url.to_string(),
                    message: "404 Not Found".to_string(),
                }),
            }
        }
    }

    fn load_test_only_minisign_fixture() -> (String, minisign::PublicKey, minisign::SecretKey) {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
        use minisign::{PublicKeyBox, SecretKeyBox};

        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minisign-test-only");
        let pub_raw = fs::read_to_string(dir.join("test-only.pub")).unwrap();
        let sec_raw = fs::read_to_string(dir.join("test-only.key")).unwrap();
        let pk = PublicKeyBox::from_string(&pub_raw)
            .unwrap()
            .into_public_key()
            .unwrap();
        let sk = SecretKeyBox::from_string(&sec_raw)
            .unwrap()
            .into_unencrypted_secret_key()
            .unwrap();
        let tauri_pubkey_b64 = BASE64_STANDARD.encode(pub_raw.as_bytes());
        (tauri_pubkey_b64, pk, sk)
    }

    fn build_signed_test_tarball(
        pk: &minisign::PublicKey,
        sk: &minisign::SecretKey,
        version_str: &str,
        binary_bytes: &[u8],
    ) -> (Vec<u8>, String) {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
        use flate2::Compression;
        use flate2::write::GzEncoder;

        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let top = format!("ghostless-{version_str}-linux-x86_64");
        let mut bin_hdr = tar::Header::new_gnu();
        bin_hdr.set_size(binary_bytes.len() as u64);
        bin_hdr.set_mode(0o755);
        bin_hdr.set_cksum();
        builder
            .append_data(&mut bin_hdr, format!("{top}/ghostless"), binary_bytes)
            .unwrap();
        let lic = b"MIT License\n";
        let mut lic_hdr = tar::Header::new_gnu();
        lic_hdr.set_size(lic.len() as u64);
        lic_hdr.set_mode(0o644);
        lic_hdr.set_cksum();
        builder
            .append_data(&mut lic_hdr, format!("{top}/LICENSE"), &lic[..])
            .unwrap();
        let archive = builder.into_inner().unwrap().finish().unwrap();

        let trusted = format!(
            "timestamp:1765300000\tfile:ghostless-{version_str}-linux-x86_64.tar.gz\tversion:{version_str}"
        );
        let sig_box = minisign::sign(
            Some(pk),
            sk,
            Cursor::new(&archive),
            Some(&trusted),
            Some("signature from TEST-ONLY minisign secret key"),
        )
        .unwrap();
        let sig_b64 = BASE64_STANDARD.encode(sig_box.to_string().as_bytes());
        (archive, sig_b64)
    }

    #[test]
    fn classify_install_kind_distinguishes_linux_tarball_and_managed_packages() {
        let home = Path::new("/home/frank");

        assert_eq!(
            classify_install_kind(Path::new("/home/frank/.local/bin/ghostless"), home, "linux"),
            InstallKind::LinuxTarball {
                binary_path: PathBuf::from("/home/frank/.local/bin/ghostless"),
            }
        );
        assert_eq!(
            classify_install_kind(Path::new("/home/frank/bin/ghostless"), home, "linux"),
            InstallKind::LinuxTarball {
                binary_path: PathBuf::from("/home/frank/bin/ghostless"),
            }
        );
        assert_eq!(
            classify_install_kind(Path::new("/usr/bin/ghostless"), home, "linux"),
            InstallKind::SystemPackage
        );
        assert_eq!(
            classify_install_kind(
                Path::new("/home/linuxbrew/.linuxbrew/Cellar/ghostless/0.1.0/bin/ghostless"),
                home,
                "linux"
            ),
            InstallKind::Homebrew
        );
        assert_eq!(
            classify_install_kind(
                Path::new("/opt/homebrew/Cellar/ghostless/0.1.0/bin/ghostless"),
                Path::new("/Users/frank"),
                "macos"
            ),
            InstallKind::Homebrew
        );
        assert_eq!(
            classify_install_kind(
                Path::new("/Applications/Ghostless.app/Contents/MacOS/ghostless"),
                Path::new("/Users/frank"),
                "macos"
            ),
            InstallKind::MacOsAppBundle
        );
        assert_eq!(
            classify_install_kind(Path::new("/home/frank/.cargo/bin/ghostless"), home, "linux"),
            InstallKind::CargoInstall
        );
        assert_eq!(
            classify_install_kind(
                Path::new("/Users/frank/.local/bin/ghostless"),
                Path::new("/Users/frank"),
                "macos"
            ),
            InstallKind::Unsupported
        );
    }

    #[test]
    fn update_tarball_refuses_placeholder_key_with_clear_message_and_no_http() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let bin = home.join(".local/bin/ghostless");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"old-binary").unwrap();

        let ctx = UpdateContext {
            suite_root: None,
            current_exe: Some(&bin),
            home_dir: home,
            target_os: "linux",
            target_arch: "x86_64",
            current_version: "0.1.0",
            manifest_url: DEFAULT_LATEST_JSON_URL,
            public_key: EMBEDDED_UPDATER_PUBLIC_KEY,
        };
        let runner = StubRunner::new(&[], vec![]);
        let http = StubHttp::new(vec![]);
        let mut out = Vec::new();
        let mut err = Vec::new();

        let code = update_with_context("auto", &ctx, &runner, &http, &mut out, &mut err).unwrap();
        assert_eq!(code, 1);
        let stderr = String::from_utf8(err).unwrap();
        assert!(stderr.contains("PLACEHOLDER"));
        assert!(http.requested_urls().is_empty());
        assert!(runner.recorded_calls().is_empty());
        assert_eq!(fs::read(&bin).unwrap(), b"old-binary");
    }

    #[test]
    fn update_tarball_install_verifies_replaces_and_refreshes_skills() {
        use ghostless_core::updater::{
            LINUX_X86_64_TARBALL_PLATFORM, LatestManifest, ReleasePlatform,
        };

        let (tauri_pubkey, pk, sk) = load_test_only_minisign_fixture();
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let bin = home.join(".local/bin/ghostless");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, b"#!/bin/sh\necho old\n").unwrap();

        let new_bin = b"#!/bin/sh\necho updated-0.2.0\n";
        let (archive, sig_b64) = build_signed_test_tarball(&pk, &sk, "0.2.0", new_bin);

        let manifest_url = "https://releases.example.test/latest.json";
        let tarball_url =
            "https://releases.example.test/v0.2.0/ghostless-0.2.0-linux-x86_64.tar.gz";
        let mut platforms = BTreeMap::new();
        platforms.insert(
            LINUX_X86_64_TARBALL_PLATFORM.to_string(),
            ReleasePlatform {
                signature: sig_b64,
                url: tarball_url.to_string(),
            },
        );
        let manifest = LatestManifest {
            version: "0.2.0".to_string(),
            notes: Some("Tarball update".to_string()),
            pub_date: Some("2026-12-09T00:00:00Z".to_string()),
            platforms,
        };
        let manifest_bytes = manifest.to_json_pretty().unwrap().into_bytes();

        let ctx = UpdateContext {
            suite_root: None,
            current_exe: Some(&bin),
            home_dir: home,
            target_os: "linux",
            target_arch: "x86_64",
            current_version: "0.1.0",
            manifest_url,
            public_key: &tauri_pubkey,
        };
        let runner = StubRunner::new(&[], vec![0]);
        let http = StubHttp::new(vec![
            (manifest_url, Ok(manifest_bytes.clone())),
            (tarball_url, Ok(archive)),
        ]);
        let mut out = Vec::new();
        let mut err = Vec::new();

        let code = update_with_context("cursor", &ctx, &runner, &http, &mut out, &mut err).unwrap();
        assert_eq!(code, 0);
        assert!(err.is_empty());
        let stdout = String::from_utf8(out).unwrap();
        assert!(stdout.contains("Updated ghostless 0.1.0 -> 0.2.0"));
        assert_eq!(fs::read(&bin).unwrap(), new_bin);
        assert_eq!(http.requested_urls(), vec![manifest_url, tarball_url]);

        let calls = runner.recorded_calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, bin);
        assert_eq!(
            calls[0].1,
            vec!["install-skills", "--force", "--agent", "cursor"]
        );
        assert_eq!(
            calls[0].2,
            vec![("GHOSTLESS_JUST_UPDATED".to_string(), "1".to_string())]
        );

        // Already up-to-date skips tarball download and skill refresh.
        let up_to_date_ctx = UpdateContext {
            current_version: "0.2.0",
            ..ctx
        };
        let runner2 = StubRunner::new(&[], vec![]);
        let http2 = StubHttp::new(vec![(manifest_url, Ok(manifest_bytes))]);
        let mut out2 = Vec::new();
        let mut err2 = Vec::new();
        assert_eq!(
            update_with_context(
                "cursor",
                &up_to_date_ctx,
                &runner2,
                &http2,
                &mut out2,
                &mut err2
            )
            .unwrap(),
            0
        );
        assert!(
            String::from_utf8(out2)
                .unwrap()
                .contains("already up to date (0.2.0)")
        );
        assert_eq!(http2.requested_urls(), vec![manifest_url]);
        assert!(runner2.recorded_calls().is_empty());
    }

    #[test]
    fn update_managed_package_installs_keep_guidance_without_http() {
        let cases = [
            (
                Path::new("/opt/homebrew/Cellar/ghostless/0.1.0/bin/ghostless"),
                Path::new("/Users/frank"),
                "macos",
                "brew upgrade ghostless",
            ),
            (
                Path::new("/Applications/Ghostless.app/Contents/MacOS/ghostless"),
                Path::new("/Users/frank"),
                "macos",
                "Ghostless.app",
            ),
            (
                Path::new("/usr/bin/ghostless"),
                Path::new("/home/frank"),
                "linux",
                "system package manager",
            ),
            (
                Path::new("/home/frank/.cargo/bin/ghostless"),
                Path::new("/home/frank"),
                "linux",
                "Cargo",
            ),
        ];

        for (exe, home, os, expected) in cases {
            let ctx = UpdateContext {
                suite_root: None,
                current_exe: Some(exe),
                home_dir: home,
                target_os: os,
                target_arch: "x86_64",
                current_version: "0.1.0",
                manifest_url: DEFAULT_LATEST_JSON_URL,
                public_key: EMBEDDED_UPDATER_PUBLIC_KEY,
            };
            let runner = StubRunner::new(&[], vec![]);
            let http = StubHttp::new(vec![]);
            let mut out = Vec::new();
            let mut err = Vec::new();

            let code =
                update_with_context("auto", &ctx, &runner, &http, &mut out, &mut err).unwrap();
            assert_eq!(code, 1, "expected exit 1 for {}", exe.display());
            let stdout = String::from_utf8(out).unwrap();
            assert!(
                stdout.contains(expected),
                "expected {expected:?} in guidance for {}: got {stdout:?}",
                exe.display()
            );
            assert!(stdout.contains("ghostless install-skills --force"));
            assert!(http.requested_urls().is_empty());
            assert!(runner.recorded_calls().is_empty());
        }
    }
}
