//! Suite root, data home, and project location.
//! Mirrors `lib/ghostless/paths.py`.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use crate::error::CoreError;
use crate::io::atomic_write_json;

/// Fallback package version when no `package.json` is found in `suite_root`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Return the user's home directory, checking `HOME` first like Python on POSIX.
pub fn home_dir() -> PathBuf {
    if let Some(home) = env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home);
    }
    if let Some(profile) = env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        return PathBuf::from(profile);
    }
    PathBuf::from(".")
}

/// Expand a leading `~` or `~/...` component using `home_dir()`.
pub fn expanduser(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if text == "~" {
        return home_dir();
    }
    if let Some(rest) = text.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    path.to_path_buf()
}

/// Resolve a path like Python's `Path.resolve()`: canonicalizes the longest
/// existing prefix and lexically normalizes any trailing non-existent segments.
pub fn resolve_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match env::current_dir() {
            Ok(cwd) => cwd.join(path),
            Err(_) => path.to_path_buf(),
        }
    };

    if let Ok(canon) = fs::canonicalize(&abs) {
        return canon;
    }

    // Lexical normalization first so `..` before a missing tail is handled cleanly.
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

    if let Ok(canon) = fs::canonicalize(&normalized) {
        return canon;
    }

    // Walk upward until an existing ancestor can be canonicalized.
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = normalized.as_path();
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            tail.push(name.to_os_string());
        }
        if let Ok(canon) = fs::canonicalize(parent) {
            let mut result = canon;
            for part in tail.into_iter().rev() {
                result.push(part);
            }
            return result;
        }
        cursor = parent;
    }
    normalized
}

fn is_suite(path: &Path) -> bool {
    path.join("package.json").is_file()
        && path.join("bin").join("ghostless").is_file()
        && path.join("skills").is_dir()
}

/// Directory that contains `package.json`, `bin/ghostless`, and `skills/`.
///
/// Walks from `GHOSTLESS_SUITE`, the current executable, and the current
/// working directory so an editable checkout and packaged layout both resolve.
pub fn suite_root() -> Option<PathBuf> {
    if let Ok(env_val) = env::var("GHOSTLESS_SUITE")
        && !env_val.is_empty()
    {
        let candidate = expanduser(Path::new(&env_val));
        if is_suite(&candidate) {
            return Some(resolve_path(&candidate));
        }
    }

    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = env::current_exe() {
        starts.push(resolve_path(&exe));
    }
    if let Ok(cwd) = env::current_dir() {
        starts.push(resolve_path(&cwd));
    }

    let mut seen: HashSet<PathBuf> = HashSet::new();
    for start in starts {
        for ancestor in start.ancestors() {
            let owned = ancestor.to_path_buf();
            if !seen.insert(owned.clone()) {
                continue;
            }
            if is_suite(&owned) {
                return Some(owned);
            }
        }
    }
    None
}

/// Suite data home (`GHOSTLESS_HOME`, or `~/.ghostless`).
pub fn data_home() -> PathBuf {
    if let Ok(override_val) = env::var("GHOSTLESS_HOME")
        && !override_val.is_empty()
    {
        return expanduser(Path::new(&override_val));
    }
    home_dir().join(".ghostless")
}

/// Read version from `suite_root()/package.json` if available, else `VERSION`.
pub fn version() -> String {
    if let Some(root) = suite_root()
        && let Ok(raw) = fs::read_to_string(root.join("package.json"))
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
        && let Some(Value::String(ver)) = map.get("version")
        && !ver.is_empty()
    {
        return ver.clone();
    }
    VERSION.to_string()
}

/// Load `~/.ghostless/config.json` as a JSON object; missing or unreadable means empty.
pub fn load_home_config() -> Map<String, Value> {
    let path = data_home().join("config.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Return `defaultProject` from the home config, or `None` when unset.
pub fn default_project_path() -> Option<PathBuf> {
    let config = load_home_config();
    let value = config.get("defaultProject")?.as_str()?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(expanduser(Path::new(trimmed)))
}

/// Persist `path` as `defaultProject` in `~/.ghostless/config.json`.
///
/// Validates that it is a ghostless project first and preserves every other key.
pub fn set_default_project(path: &Path) -> Result<PathBuf, CoreError> {
    let resolved = resolve_path(&expanduser(path));
    require_project(&resolved)?;
    let home = data_home();
    fs::create_dir_all(&home)?;
    let config_path = home.join("config.json");
    let mut config = load_home_config();
    config.insert(
        "defaultProject".to_string(),
        Value::String(resolved.to_string_lossy().into_owned()),
    );
    atomic_write_json(&config_path, &Value::Object(config), false, false)?;
    Ok(resolved)
}

/// Find a directory whose `manifest.json` has `"kind": "ghostless"`.
pub fn find_project(start: Option<&Path>) -> Result<PathBuf, CoreError> {
    let (path, _source) = find_project_with_source(start)?;
    Ok(path)
}

/// Like `find_project`, plus which source won:
/// `--project`, `GHOSTLESS_PROJECT`, `cwd`, or `defaultProject`.
pub fn find_project_with_source(
    start: Option<&Path>,
) -> Result<(PathBuf, &'static str), CoreError> {
    if let Some(explicit) = start {
        let path = resolve_path(&expanduser(explicit));
        require_project(&path)?;
        return Ok((path, "--project"));
    }

    if let Ok(override_val) = env::var("GHOSTLESS_PROJECT")
        && !override_val.is_empty()
    {
        let path = resolve_path(&expanduser(Path::new(&override_val)));
        require_project(&path)?;
        return Ok((path, "GHOSTLESS_PROJECT"));
    }

    let current = resolve_path(&env::current_dir()?);
    for parent in current.ancestors() {
        let manifest = parent.join("manifest.json");
        if manifest.is_file() && manifest_kind(&manifest).as_deref() == Some("ghostless") {
            return Ok((parent.to_path_buf(), "cwd"));
        }
        let nested = parent.join("voice").join("manifest.json");
        if nested.is_file() && manifest_kind(&nested).as_deref() == Some("ghostless") {
            return Ok((parent.join("voice"), "cwd"));
        }
    }

    if let Some(default) = default_project_path() {
        let path = resolve_path(&default);
        if require_project(&path).is_err() {
            return Err(CoreError::project(format!(
                "Default project is not a ghostless project: {}. Point `ghostless use` at the right directory.",
                path.display()
            )));
        }
        return Ok((path, "defaultProject"));
    }

    Err(CoreError::project(
        "No ghostless project found. Run `ghostless init` in the folder where your writing lives.",
    ))
}

fn require_project(path: &Path) -> Result<(), CoreError> {
    let manifest = path.join("manifest.json");
    if !manifest.is_file() || manifest_kind(&manifest).as_deref() != Some("ghostless") {
        return Err(CoreError::project(format!(
            "Not a ghostless project: {}",
            path.display()
        )));
    }
    Ok(())
}

fn manifest_kind(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let Value::Object(map) = serde_json::from_str::<Value>(&raw).ok()? else {
        return None;
    };
    match map.get("kind") {
        Some(Value::String(kind)) => Some(kind.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tempfile::TempDir;

    // Serialize tests that mutate process-wide env vars / cwd.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn write_manifest(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("manifest.json"),
            "{\n  \"kind\": \"ghostless\",\n  \"version\": 1\n}\n",
        )
        .unwrap();
    }

    #[test]
    fn project_resolution_precedence_matches_python() {
        let _guard = ENV_LOCK.lock().unwrap();
        let orig_cwd = env::current_dir().unwrap();
        let orig_home = env::var_os("GHOSTLESS_HOME");
        let orig_proj = env::var_os("GHOSTLESS_PROJECT");

        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let default_proj = tmp.path().join("default-voice");
        let nearby_proj = tmp.path().join("nearby-voice");
        let empty_dir = tmp.path().join("empty");
        write_manifest(&default_proj);
        write_manifest(&nearby_proj);
        fs::create_dir_all(&empty_dir).unwrap();

        unsafe {
            env::set_var("GHOSTLESS_HOME", &home);
            env::remove_var("GHOSTLESS_PROJECT");
        }
        env::set_current_dir(&empty_dir).unwrap();

        // No project yet.
        let err = find_project_with_source(None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "No ghostless project found. Run `ghostless init` in the folder where your writing lives."
        );

        // Set default project -> resolves via defaultProject.
        let saved = set_default_project(&default_proj).unwrap();
        assert_eq!(saved, resolve_path(&default_proj));
        let (found, source) = find_project_with_source(None).unwrap();
        assert_eq!(
            (found, source),
            (resolve_path(&default_proj), "defaultProject")
        );

        // cwd beats defaultProject.
        env::set_current_dir(&nearby_proj).unwrap();
        let (found, source) = find_project_with_source(None).unwrap();
        assert_eq!((found, source), (resolve_path(&nearby_proj), "cwd"));

        // GHOSTLESS_PROJECT beats cwd.
        unsafe {
            env::set_var("GHOSTLESS_PROJECT", &default_proj);
        }
        let (found, source) = find_project_with_source(None).unwrap();
        assert_eq!(
            (found, source),
            (resolve_path(&default_proj), "GHOSTLESS_PROJECT")
        );

        // Explicit --project beats GHOSTLESS_PROJECT.
        let (found, source) = find_project_with_source(Some(&nearby_proj)).unwrap();
        assert_eq!((found, source), (resolve_path(&nearby_proj), "--project"));

        // Broken defaultProject fails loudly with guidance.
        unsafe {
            env::remove_var("GHOSTLESS_PROJECT");
        }
        fs::remove_file(default_proj.join("manifest.json")).unwrap();
        env::set_current_dir(&empty_dir).unwrap();
        let err = find_project_with_source(None).unwrap_err();
        assert!(
            err.to_string()
                .contains("Default project is not a ghostless project:")
        );
        assert!(err.to_string().contains("ghostless use"));

        // Restore environment.
        env::set_current_dir(orig_cwd).unwrap();
        unsafe {
            match orig_home {
                Some(v) => env::set_var("GHOSTLESS_HOME", v),
                None => env::remove_var("GHOSTLESS_HOME"),
            }
            match orig_proj {
                Some(v) => env::set_var("GHOSTLESS_PROJECT", v),
                None => env::remove_var("GHOSTLESS_PROJECT"),
            }
        }
    }
}
