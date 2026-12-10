//! Open sanitized preview links in the platform's default handler.
//!
//! The preview keeps live `https:`/`mailto:` anchors and the main window has no
//! navigation guard, so a raw anchor click would navigate the WebView away from
//! the app and destroy the running session. The frontend intercepts those
//! clicks (`app/src/editor/markdown-preview.ts`) and routes them here, matching
//! the Rune oracle's `tx.open_url`.

use std::process::{Command, Stdio};

use crate::error::StudioError;

/// Whether `url` may leave the app.
///
/// Only the schemes the preview sanitizer permits (`ALLOWED_URI_REGEXP` in
/// `app/src/editor/markdown-preview.ts`) are accepted, and the URL must not
/// contain whitespace or control characters that a platform opener could
/// re-split or reinterpret.
pub fn is_external_url(url: &str) -> bool {
    let has_scheme = |scheme: &str| {
        url.len() > scheme.len()
            && url
                .get(..scheme.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
    };
    (has_scheme("https://") || has_scheme("http://") || has_scheme("mailto:"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Open `url` in the user's browser or mail client.
///
/// The opener process is spawned without being waited on, so a slow browser
/// launch never blocks the Tauri command.
pub fn open_external_url(url: &str) -> Result<(), StudioError> {
    if !is_external_url(url) {
        return Err(StudioError::invalid_input(format!(
            "refusing to open non-external URL: {url}"
        )));
    }
    platform_opener(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_child| ())
        .map_err(|err| StudioError::io(format!("no system opener available: {err}")))
}

#[cfg(target_os = "macos")]
fn platform_opener(url: &str) -> Command {
    let mut command = Command::new("open");
    command.arg(url);
    command
}

#[cfg(target_os = "windows")]
fn platform_opener(url: &str) -> Command {
    // `rundll32` takes the URL as an argv entry; unlike `cmd /C start`, it never
    // re-parses it as a shell command line (a `&` in a query string stays data).
    let mut command = Command::new("rundll32.exe");
    command.arg("url.dll,FileProtocolHandler").arg(url);
    command
}

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
fn platform_opener(url: &str) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(url);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_sanitizer_schemes() {
        for url in [
            "https://example.com/a?b=1&c=2",
            "HTTPS://EXAMPLE.COM/",
            "http://example.com",
            "mailto:writer@example.com",
        ] {
            assert!(is_external_url(url), "{url} should be external");
        }
        for url in [
            "",
            "#heading",
            "https://",
            "//example.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://example.com/ then rm -rf /",
            "mailto:a@b.c\nBcc:x@y.z",
            "éééé",
        ] {
            assert!(!is_external_url(url), "{url} must not be external");
        }
    }

    #[test]
    fn refuses_non_external_urls_without_spawning_an_opener() {
        let err = open_external_url("javascript:alert(1)").unwrap_err();
        assert!(matches!(err, StudioError::InvalidInput { .. }));
    }
}
