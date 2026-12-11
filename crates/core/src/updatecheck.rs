//! Once-a-day release check.
//!
//! Mirrors `lib/ghostless/updatecheck.py`.
//! The request is a GET of the public GitHub releases endpoint. It sends no
//! corpus, draft, or transcript. A failed check never blocks the command.

use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::error::CoreError;
use crate::io::atomic_write_text;
use crate::paths::{data_home, find_project, version};
use crate::project::load_manifest;

/// Fixed public GitHub API endpoint for the latest release.
pub const RELEASE_URL: &str = "https://api.github.com/repos/hirefrank/ghostless/releases/latest";

/// Default cooldown interval between release checks (24 hours).
pub const DEFAULT_INTERVAL_S: u64 = 86_400;

/// Default network timeout in seconds.
pub const DEFAULT_TIMEOUT_S: f64 = 3.0;

/// Abstracted HTTP GET outcome so the network layer can be stubbed cleanly in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpResponse {
    /// HTTP 2xx with response body bytes.
    Ok(Vec<u8>),
    /// HTTP 404 (no published release yet; treated as a successful fetch with no tag).
    NotFound,
    /// Non-2xx/404 status, network failure, or timeout.
    Error,
}

/// Parse a semver-like version string (`v0.1.10`, `0.2.0-rc1`, etc.) into integer components.
pub fn parse_version(value: &str) -> Result<Vec<u64>, CoreError> {
    let trimmed = value.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = without_v
        .split_once('-')
        .map_or(without_v, |(head, _)| head);
    let mut parts: Vec<u64> = Vec::new();
    for part in core.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return Err(CoreError::project(format!("not a version: {value}")));
        }
        let num = part
            .parse::<u64>()
            .map_err(|_| CoreError::project(format!("not a version: {value}")))?;
        parts.push(num);
    }
    if parts.is_empty() {
        return Err(CoreError::project(format!("not a version: {value}")));
    }
    Ok(parts)
}

/// Return true when `remote` is strictly newer than `local`.
pub fn version_gt(remote: &str, local: &str) -> Result<bool, CoreError> {
    let mut left = parse_version(remote)?;
    let mut right = parse_version(local)?;
    let width = left.len().max(right.len());
    left.resize(width, 0);
    right.resize(width, 0);
    Ok(left > right)
}

/// Normalize a version string to dot-separated integers without leading `v` or prerelease suffix.
pub fn normalize_version(value: &str) -> Result<String, CoreError> {
    let numbers = parse_version(value)?;
    Ok(numbers
        .into_iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("."))
}

/// Decide what a run should do. Pure: no clock and no network.
pub fn plan(
    disabled: bool,
    stamp_age_s: Option<f64>,
    interval_s: f64,
    remote: Option<&str>,
    local: &str,
    fetch_ok: bool,
) -> String {
    if disabled {
        return "disabled".to_string();
    }
    if let Some(age) = stamp_age_s
        && age < interval_s
    {
        return "skip".to_string();
    }
    let Some(remote_ver) = remote.filter(|s| !s.is_empty()) else {
        return "current".to_string();
    };
    if !fetch_ok {
        return "current".to_string();
    }
    let Ok(newer) = version_gt(remote_ver, local) else {
        return "current".to_string();
    };
    let Ok(remote_text) = normalize_version(remote_ver) else {
        return "current".to_string();
    };
    if newer {
        format!("update {remote_text}")
    } else {
        "current".to_string()
    }
}

/// Return true when release checks are disabled via env vars, home config, or project manifest.
pub fn updates_disabled(project: Option<&Path>) -> bool {
    if env::var("GHOSTLESS_NO_UPDATE").as_deref() == Ok("1") {
        return true;
    }
    if env::var("GHOSTLESS_UPDATE_CHECK")
        .map(|v| v == "0")
        .unwrap_or(false)
    {
        return true;
    }
    if env::var("GHOSTLESS_JUST_UPDATED").as_deref() == Ok("1") {
        return true;
    }
    if let Some(Value::Object(config)) = read_json(&data_home().join("config.json"))
        && config.get("updateCheck") == Some(&Value::Bool(false))
    {
        return true;
    }
    let Ok(root) = find_project(project) else {
        return false;
    };
    let Ok(manifest) = load_manifest(&root) else {
        return false;
    };
    !manifest.update_check
}

/// Check at most once per interval using the live HTTP fetcher.
pub fn run_once(project: Option<&Path>) -> String {
    run_once_with(project, || fetch_latest_release(DEFAULT_TIMEOUT_S))
}

/// Check at most once per interval with a caller-supplied fetcher.
/// Returns a plan line and updates `~/.ghostless/last-update-check` on successful fetch.
pub fn run_once_with<F>(project: Option<&Path>, mut fetcher: F) -> String
where
    F: FnMut() -> (bool, Option<String>),
{
    if updates_disabled(project) {
        return "disabled".to_string();
    }
    let home = data_home();
    let stamp_path = home.join("last-update-check");
    let interval = check_interval();
    if let Some(age) = stamp_age(&stamp_path)
        && age < interval
    {
        return "skip".to_string();
    }
    let (fetch_ok, remote) = fetcher();
    let decision = plan(
        false,
        None,
        interval,
        remote.as_deref(),
        &version(),
        fetch_ok,
    );
    // A transient failure must not start the 24h cooldown.
    if fetch_ok {
        write_stamp(&stamp_path);
    }
    decision
}

/// Parse an HTTP response from the GitHub releases endpoint into `(fetch_ok, tag_name)`.
pub fn parse_release_response(response: HttpResponse) -> (bool, Option<String>) {
    match response {
        HttpResponse::NotFound => (true, None),
        HttpResponse::Error => (false, None),
        HttpResponse::Ok(body) => {
            let Ok(text) = std::str::from_utf8(&body) else {
                return (false, None);
            };
            let Ok(Value::Object(payload)) = serde_json::from_str::<Value>(text) else {
                return (false, None);
            };
            match payload.get("tag_name").and_then(Value::as_str) {
                Some(tag) if !tag.trim().is_empty() => (true, Some(tag.trim().to_string())),
                _ => (true, None),
            }
        }
    }
}

/// Fetch the latest GitHub release tag using a custom HTTP transport (used in tests).
pub fn fetch_latest_release_with<F>(transport: F) -> (bool, Option<String>)
where
    F: FnOnce(&str, &[(&str, &str)], f64) -> HttpResponse,
{
    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "ghostless"),
    ];
    let response = transport(RELEASE_URL, &headers, DEFAULT_TIMEOUT_S);
    parse_release_response(response)
}

/// Fetch the latest GitHub release tag over HTTPS via `curl`.
pub fn fetch_latest_release(timeout_s: f64) -> (bool, Option<String>) {
    let headers = [
        ("Accept", "application/vnd.github+json"),
        ("User-Agent", "ghostless"),
    ];
    let response = curl_get(RELEASE_URL, &headers, timeout_s);
    parse_release_response(response)
}

fn curl_get(url: &str, headers: &[(&str, &str)], timeout_s: f64) -> HttpResponse {
    let timeout_str = format!("{timeout_s}");
    let mut cmd = Command::new("curl");
    cmd.args([
        "--silent",
        "--location",
        "--max-time",
        &timeout_str,
        "--connect-timeout",
        &timeout_str,
    ]);
    for (name, value) in headers {
        cmd.arg("-H").arg(format!("{name}: {value}"));
    }
    cmd.args(["-w", "\n%{http_code}", url]);
    let Ok(output) = cmd.output() else {
        return HttpResponse::Error;
    };
    if !output.status.success() {
        return HttpResponse::Error;
    }
    let stdout = output.stdout;
    let Some(split_pos) = stdout.iter().rposition(|&b| b == b'\n') else {
        return HttpResponse::Error;
    };
    let status_bytes = &stdout[split_pos + 1..];
    let Ok(status_str) = std::str::from_utf8(status_bytes) else {
        return HttpResponse::Error;
    };
    let Ok(code) = status_str.trim().parse::<u16>() else {
        return HttpResponse::Error;
    };
    match code {
        200..=299 => HttpResponse::Ok(stdout[..split_pos].to_vec()),
        404 => HttpResponse::NotFound,
        _ => HttpResponse::Error,
    }
}

/// Cooldown interval in seconds from `GHOSTLESS_UPDATE_INTERVAL_SECONDS` or `DEFAULT_INTERVAL_S`.
pub fn check_interval() -> f64 {
    let Ok(raw) = env::var("GHOSTLESS_UPDATE_INTERVAL_SECONDS") else {
        return DEFAULT_INTERVAL_S as f64;
    };
    if raw.is_empty() {
        return DEFAULT_INTERVAL_S as f64;
    }
    match raw.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => value,
        _ => DEFAULT_INTERVAL_S as f64,
    }
}

fn now_unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn stamp_age(path: &Path) -> Option<f64> {
    let raw = fs::read_to_string(path).ok()?;
    let stored: f64 = raw.trim().parse().ok()?;
    if !stored.is_finite() {
        return None;
    }
    Some((now_unix_seconds() - stored).max(0.0))
}

fn write_stamp(path: &Path) {
    let now_int = now_unix_seconds() as u64;
    let _ = atomic_write_text(path, &now_int.to_string());
}

fn read_json(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn env_lock() -> std::sync::MutexGuard<'static, ()> {
        crate::TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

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

    const UPDATE_ENV_KEYS: &[&str] = &[
        "GHOSTLESS_HOME",
        "GHOSTLESS_NO_UPDATE",
        "GHOSTLESS_UPDATE_CHECK",
        "GHOSTLESS_JUST_UPDATED",
        "GHOSTLESS_PROJECT",
        "GHOSTLESS_UPDATE_INTERVAL_SECONDS",
    ];

    #[test]
    fn version_order_and_plan() {
        assert!(version_gt("0.2.0", "0.1.0").unwrap());
        assert!(version_gt("v0.1.10", "0.1.9").unwrap());
        assert!(!version_gt("0.1.0", "0.1.0").unwrap());
        assert!(!version_gt("0.1.0", "0.1.1").unwrap());
        assert!(version_gt("1.0.0-rc1", "0.9.9").unwrap());
        assert_eq!(normalize_version(" v1.2.3-beta ").unwrap(), "1.2.3");

        assert_eq!(
            plan(true, None, 10.0, Some("9.0.0"), "0.1.0", true),
            "disabled"
        );
        assert_eq!(
            plan(false, Some(5.0), 10.0, Some("9.0.0"), "0.1.0", true),
            "skip"
        );
        assert_eq!(
            plan(false, Some(50.0), 10.0, Some("0.2.0"), "0.1.0", true),
            "update 0.2.0"
        );
        assert_eq!(plan(false, None, 10.0, None, "0.1.0", true), "current");
        assert_eq!(plan(false, None, 10.0, None, "0.1.0", false), "current");
        assert_eq!(
            plan(false, None, 10.0, Some("latest"), "0.1.0", true),
            "current"
        );
        assert!(parse_version("v").is_err());
    }

    #[test]
    fn home_config_disables_check_without_network_call() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        fs::write(home.join("config.json"), "{\"updateCheck\": false}\n").unwrap();

        guard.set("GHOSTLESS_HOME", home);
        guard.remove("GHOSTLESS_NO_UPDATE");
        guard.remove("GHOSTLESS_UPDATE_CHECK");
        guard.remove("GHOSTLESS_JUST_UPDATED");
        guard.remove("GHOSTLESS_PROJECT");

        assert!(updates_disabled(None));
        let decision = run_once_with(None, || -> (bool, Option<String>) {
            panic!("release check should not run when disabled")
        });
        assert_eq!(decision, "disabled");
    }

    #[test]
    fn env_switches_skip_network() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();

        let switches = [
            ("GHOSTLESS_NO_UPDATE", "1"),
            ("GHOSTLESS_UPDATE_CHECK", "0"),
            ("GHOSTLESS_JUST_UPDATED", "1"),
        ];

        for &(key, val) in &switches {
            guard.set("GHOSTLESS_HOME", tmp.path());
            for &(other, _) in &switches {
                guard.remove(other);
            }
            guard.set(key, val);
            assert!(updates_disabled(None), "expected disabled for {key}={val}");
            let decision = run_once_with(None, || -> (bool, Option<String>) {
                panic!("disabled check must not fetch for {key}={val}")
            });
            assert_eq!(decision, "disabled");
        }
    }

    #[test]
    fn project_manifest_disables_check_from_unrelated_cwd() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let unrelated_tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let unrelated = unrelated_tmp.path();
        let project = tmp.path().join("voice");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("manifest.json"),
            "{\"kind\": \"ghostless\", \"version\": 1, \"updateCheck\": false}\n",
        )
        .unwrap();

        env::set_current_dir(unrelated).unwrap();
        guard.set("GHOSTLESS_HOME", &home);
        guard.remove("GHOSTLESS_NO_UPDATE");
        guard.remove("GHOSTLESS_UPDATE_CHECK");
        guard.remove("GHOSTLESS_JUST_UPDATED");
        guard.remove("GHOSTLESS_PROJECT");

        assert!(!updates_disabled(None));
        assert!(updates_disabled(Some(&project)));
        let decision = run_once_with(Some(&project), || -> (bool, Option<String>) {
            panic!("network check must not run when project updateCheck is false")
        });
        assert_eq!(decision, "disabled");
    }

    #[test]
    fn missing_project_and_broken_files_do_not_disable() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        let project = tmp.path().join("voice");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(home.join("config.json"), "{").unwrap();
        fs::write(project.join("manifest.json"), "{").unwrap();

        guard.set("GHOSTLESS_HOME", &home);
        guard.remove("GHOSTLESS_NO_UPDATE");
        guard.remove("GHOSTLESS_UPDATE_CHECK");
        guard.remove("GHOSTLESS_JUST_UPDATED");
        guard.remove("GHOSTLESS_PROJECT");

        assert!(!updates_disabled(Some(&project)));
    }

    #[test]
    fn failed_fetch_does_not_start_cooldown() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let unrelated = tmp.path().join("unrelated");
        fs::create_dir_all(&unrelated).unwrap();
        env::set_current_dir(unrelated).unwrap();

        guard.set("GHOSTLESS_HOME", home);
        guard.remove("GHOSTLESS_NO_UPDATE");
        guard.remove("GHOSTLESS_UPDATE_CHECK");
        guard.remove("GHOSTLESS_JUST_UPDATED");
        guard.remove("GHOSTLESS_PROJECT");
        guard.remove("GHOSTLESS_UPDATE_INTERVAL_SECONDS");

        let mut calls = 0usize;
        let first = run_once_with(None, || {
            calls += 1;
            (false, None)
        });
        assert_eq!(first, "current");
        assert_eq!(calls, 1);
        assert!(!home.join("last-update-check").exists());

        let second = run_once_with(None, || {
            calls += 1;
            (true, Some("9.9.9".to_string()))
        });
        assert_eq!(second, "update 9.9.9");
        assert_eq!(calls, 2);
        assert!(home.join("last-update-check").is_file());

        let third = run_once_with(None, || -> (bool, Option<String>) {
            panic!("a fresh stamp should skip the next fetch")
        });
        assert_eq!(third, "skip");
    }

    #[test]
    fn interval_falls_back_on_bad_env_and_honors_number() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);

        guard.remove("GHOSTLESS_UPDATE_INTERVAL_SECONDS");
        assert_eq!(check_interval(), DEFAULT_INTERVAL_S as f64);

        guard.set("GHOSTLESS_UPDATE_INTERVAL_SECONDS", "nope");
        assert_eq!(check_interval(), DEFAULT_INTERVAL_S as f64);

        guard.set("GHOSTLESS_UPDATE_INTERVAL_SECONDS", "-3");
        assert_eq!(check_interval(), DEFAULT_INTERVAL_S as f64);

        guard.set("GHOSTLESS_UPDATE_INTERVAL_SECONDS", "NaN");
        assert_eq!(check_interval(), DEFAULT_INTERVAL_S as f64);

        guard.set("GHOSTLESS_UPDATE_INTERVAL_SECONDS", "12");
        assert_eq!(check_interval(), 12.0);
    }

    #[test]
    fn fetch_latest_release_reads_tag_and_treats_failures_as_misses() {
        let mut seen_url = String::new();
        let mut seen_headers: Vec<(String, String)> = Vec::new();
        let res = fetch_latest_release_with(|url, headers, timeout| {
            seen_url = url.to_string();
            seen_headers = headers
                .iter()
                .map(|&(k, v)| (k.to_string(), v.to_string()))
                .collect();
            assert_eq!(timeout, DEFAULT_TIMEOUT_S);
            HttpResponse::Ok(br#"{"tag_name": " v1.2.3 "}"#.to_vec())
        });
        assert_eq!(res, (true, Some("v1.2.3".to_string())));
        assert_eq!(seen_url, RELEASE_URL);
        assert!(seen_headers.contains(&(
            "Accept".to_string(),
            "application/vnd.github+json".to_string()
        )));
        assert!(seen_headers.contains(&("User-Agent".to_string(), "ghostless".to_string())));

        assert_eq!(
            fetch_latest_release_with(|_, _, _| HttpResponse::Ok(b"[]".to_vec())),
            (false, None)
        );
        assert_eq!(
            fetch_latest_release_with(|_, _, _| HttpResponse::Ok(
                br#"{"tag_name": "  "}"#.to_vec()
            )),
            (true, None)
        );
        assert_eq!(
            fetch_latest_release_with(|_, _, _| HttpResponse::Ok(b"not-json".to_vec())),
            (false, None)
        );
        assert_eq!(
            fetch_latest_release_with(|_, _, _| HttpResponse::NotFound),
            (true, None)
        );
        assert_eq!(
            fetch_latest_release_with(|_, _, _| HttpResponse::Error),
            (false, None)
        );
    }

    #[test]
    fn stamp_write_errors_do_not_fail_check() {
        let _lock = env_lock();
        let guard = EnvGuard::new(UPDATE_ENV_KEYS);
        let tmp = TempDir::new().unwrap();
        let home = tmp.path().join("home");
        fs::write(&home, "not a directory").unwrap();
        let unrelated = tmp.path().join("unrelated");
        fs::create_dir_all(&unrelated).unwrap();
        env::set_current_dir(unrelated).unwrap();

        guard.set("GHOSTLESS_HOME", &home);
        guard.remove("GHOSTLESS_NO_UPDATE");
        guard.remove("GHOSTLESS_UPDATE_CHECK");
        guard.remove("GHOSTLESS_JUST_UPDATED");
        guard.remove("GHOSTLESS_PROJECT");

        let decision = run_once_with(None, || (true, None));
        assert_eq!(decision, "current");
    }
}
