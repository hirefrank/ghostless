//! Signed Linux tarball self-updater and shared `latest.json` release manifest.
//!
//! Implements the shared `latest.json` format (compatible with Tauri v2's
//! `tauri-plugin-updater` `RemoteReleaseInner::Static`) and standalone Linux
//! home-folder tarball verification using `minisign-verify` with zero `tauri`
//! or `clap` dependencies (`docs/TAURI_PLAN.md` Section 7).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use flate2::read::GzDecoder;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use tar::{Archive, EntryType};
use tempfile::Builder as TempBuilder;
use thiserror::Error;

/// Default URL for the shared macOS + Linux release manifest.
pub const DEFAULT_LATEST_JSON_URL: &str =
    "https://github.com/hirefrank/ghostless/releases/latest/download/latest.json";

/// Platform key for the `linux-x86_64` home-folder tarball in `latest.json`.
pub const LINUX_X86_64_TARBALL_PLATFORM: &str = "linux-x86_64-tarball";

/// Platform key for the `linux-aarch64` home-folder tarball in `latest.json`.
pub const LINUX_AARCH64_TARBALL_PLATFORM: &str = "linux-aarch64-tarball";

/// Embedded minisign/Tauri updater public key (base64-encoded `minisign.pub`).
///
/// PLACEHOLDER: Replace with Frank's real base64-encoded minisign public key
/// (`tauri signer generate`) before enabling production `ghostless update`
/// self-updates. Until replaced, tarball self-updates refuse to run with a
/// clear error message and make zero network requests.
pub const EMBEDDED_UPDATER_PUBLIC_KEY: &str = "PLACEHOLDER_REPLACE_WITH_FRANK_MINISIGN_PUBLIC_KEY";

/// Maximum accepted tarball or binary download size (256 MiB).
pub const MAX_TARBALL_BYTES: usize = 256 * 1024 * 1024;

/// Default HTTP connect timeout in seconds.
pub const DEFAULT_CONNECT_TIMEOUT_SECS: u64 = 15;

/// Default HTTP total transfer timeout in seconds.
pub const DEFAULT_TRANSFER_TIMEOUT_SECS: u64 = 120;

/// Errors returned by the tarball self-updater.
#[derive(Debug, Error)]
pub enum UpdaterError {
    #[error(
        "Updater signing public key is still a PLACEHOLDER; self-update is disabled until a real release signing key is configured. Download the latest release manually from https://github.com/hirefrank/ghostless/releases."
    )]
    PlaceholderPublicKey,

    #[error("Invalid updater public key: {0}")]
    InvalidPublicKey(String),

    #[error("Invalid semantic version {value:?}: {reason}")]
    InvalidVersion { value: String, reason: String },

    #[error("Refusing insecure non-HTTPS URL: {0}")]
    InsecureUrl(String),

    #[error("HTTP request failed for {url}: {message}")]
    Http { url: String, message: String },

    #[error("Invalid latest.json manifest: {0}")]
    InvalidManifest(String),

    #[error("No release artifact found in latest.json for platform(s): {}", tried.join(", "))]
    PlatformNotFound { tried: Vec<String> },

    #[error("Invalid minisign signature encoding: {0}")]
    InvalidSignatureEncoding(String),

    #[error("Minisign signature verification failed: {0}")]
    SignatureVerificationFailed(String),

    #[error("Minisign trusted comment is missing a valid `version:` field: {0}")]
    MissingSignedVersion(String),

    #[error(
        "Signed version mismatch: minisign trusted comment certifies {signed}, but latest.json claims {manifest}"
    )]
    SignedVersionMismatch { signed: String, manifest: String },

    #[error("Invalid release tarball: {0}")]
    InvalidTarball(String),

    #[error("Failed to install updated binary at {path}: {source}")]
    InstallIo {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Per-platform artifact entry inside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasePlatform {
    /// Base64-encoded minisign `.sig` box produced by `tauri signer sign --app-version <ver>`.
    pub signature: String,
    /// HTTPS download URL for the release archive.
    pub url: String,
}

/// Shared release manifest compatible with Tauri v2's `tauri-plugin-updater`
/// (`RemoteReleaseInner::Static`) and Linux `ghostless update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestManifest {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    pub platforms: BTreeMap<String, ReleasePlatform>,
}

impl LatestManifest {
    /// Parse a `latest.json` payload from raw UTF-8 JSON bytes.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, UpdaterError> {
        let manifest: Self = serde_json::from_slice(bytes)
            .map_err(|err| UpdaterError::InvalidManifest(err.to_string()))?;
        if manifest.version.trim().is_empty() {
            return Err(UpdaterError::InvalidManifest(
                "missing non-empty `version` field".to_string(),
            ));
        }
        Ok(manifest)
    }

    /// Serialize to pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, UpdaterError> {
        let mut out = serde_json::to_string_pretty(self)
            .map_err(|err| UpdaterError::InvalidManifest(err.to_string()))?;
        out.push('\n');
        Ok(out)
    }

    /// Select the first matching platform entry in priority order.
    pub fn select_platform<'a>(
        &'a self,
        keys: &[String],
    ) -> Option<(&'a str, &'a ReleasePlatform)> {
        for key in keys {
            if let Some((stored_key, platform)) = self.platforms.get_key_value(key) {
                return Some((stored_key.as_str(), platform));
            }
        }
        None
    }
}

/// Return the ordered `latest.json` platform lookup keys for a Linux CPU architecture.
///
/// Mirrors `tauri-plugin-updater`'s `{os}-{arch}-{installer}` then `{os}-{arch}` order.
pub fn linux_tarball_platform_keys(arch: &str) -> Vec<String> {
    let normalized = match arch {
        "x86_64" | "amd64" | "x64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        other => other,
    };
    vec![
        format!("linux-{normalized}-tarball"),
        format!("linux-{normalized}"),
    ]
}

/// Strict semantic version (`MAJOR.MINOR.PATCH` with optional `-prerelease`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Vec<PrereleaseId>,
}

/// Dot-separated prerelease identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrereleaseId {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PrereleaseId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)) {
            Ordering::Equal => match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.prerelease.cmp(&other.prerelease),
            },
            non_eq => non_eq,
        }
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.prerelease.is_empty() {
            write!(f, "-")?;
            for (idx, id) in self.prerelease.iter().enumerate() {
                if idx > 0 {
                    write!(f, ".")?;
                }
                match id {
                    PrereleaseId::Numeric(n) => write!(f, "{n}")?,
                    PrereleaseId::AlphaNumeric(s) => write!(f, "{s}")?,
                }
            }
        }
        Ok(())
    }
}

impl SemVer {
    /// Parse a strict `MAJOR.MINOR.PATCH[-prerelease][+build]` string (optional leading `v`/`V`).
    pub fn parse(raw: &str) -> Result<Self, UpdaterError> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        // Strip optional build metadata (+...) after validating non-empty if present.
        let without_build = match stripped.split_once('+') {
            Some((head, build)) => {
                if build.is_empty()
                    || !build
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                {
                    return Err(UpdaterError::InvalidVersion {
                        value: raw.to_string(),
                        reason: "invalid build metadata".to_string(),
                    });
                }
                head
            }
            None => stripped,
        };
        let (core, pre_raw) = match without_build.split_once('-') {
            Some((head, tail)) => (head, Some(tail)),
            None => (without_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.len() != 3 {
            return Err(UpdaterError::InvalidVersion {
                value: raw.to_string(),
                reason: "expected MAJOR.MINOR.PATCH".to_string(),
            });
        }
        let parse_num = |segment: &str| -> Result<u64, UpdaterError> {
            if segment.is_empty()
                || !segment.chars().all(|c| c.is_ascii_digit())
                || (segment.len() > 1 && segment.starts_with('0'))
            {
                return Err(UpdaterError::InvalidVersion {
                    value: raw.to_string(),
                    reason: format!("invalid numeric segment {segment:?}"),
                });
            }
            segment
                .parse::<u64>()
                .map_err(|_| UpdaterError::InvalidVersion {
                    value: raw.to_string(),
                    reason: format!("numeric overflow in {segment:?}"),
                })
        };
        let major = parse_num(parts[0])?;
        let minor = parse_num(parts[1])?;
        let patch = parse_num(parts[2])?;

        let mut prerelease = Vec::new();
        if let Some(pre) = pre_raw {
            if pre.is_empty() {
                return Err(UpdaterError::InvalidVersion {
                    value: raw.to_string(),
                    reason: "empty prerelease suffix".to_string(),
                });
            }
            for ident in pre.split('.') {
                if ident.is_empty() || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return Err(UpdaterError::InvalidVersion {
                        value: raw.to_string(),
                        reason: format!("invalid prerelease identifier {ident:?}"),
                    });
                }
                if ident.chars().all(|c| c.is_ascii_digit()) {
                    if ident.len() > 1 && ident.starts_with('0') {
                        return Err(UpdaterError::InvalidVersion {
                            value: raw.to_string(),
                            reason: format!("leading zero in numeric prerelease {ident:?}"),
                        });
                    }
                    let num = ident
                        .parse::<u64>()
                        .map_err(|_| UpdaterError::InvalidVersion {
                            value: raw.to_string(),
                            reason: format!("numeric overflow in prerelease {ident:?}"),
                        })?;
                    prerelease.push(PrereleaseId::Numeric(num));
                } else {
                    prerelease.push(PrereleaseId::AlphaNumeric(ident.to_string()));
                }
            }
        }

        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }
}

/// Return true when `pubkey` is empty or still a placeholder key.
pub fn is_placeholder_public_key(pubkey: &str) -> bool {
    let trimmed = pubkey.trim();
    trimmed.is_empty()
        || trimmed == EMBEDDED_UPDATER_PUBLIC_KEY
        || trimmed.starts_with("PLACEHOLDER")
}

/// Decode a Tauri/minisign updater public key, refusing placeholder keys.
///
/// Accepts:
/// 1. Tauri's standard base64-encoded `minisign.pub` box (two lines encoded as base64).
/// 2. Raw multi-line `minisign.pub` box text.
/// 3. Raw single-line minisign base64 public key (`RW...`).
pub fn parse_updater_public_key(pubkey: &str) -> Result<PublicKey, UpdaterError> {
    if is_placeholder_public_key(pubkey) {
        return Err(UpdaterError::PlaceholderPublicKey);
    }
    let trimmed = pubkey.trim();

    if let Ok(decoded_bytes) = BASE64_STANDARD.decode(trimmed)
        && let Ok(decoded_text) = std::str::from_utf8(&decoded_bytes)
        && let Ok(pk) = PublicKey::decode(decoded_text)
    {
        return Ok(pk);
    }

    if trimmed.contains('\n') {
        return PublicKey::decode(trimmed)
            .map_err(|err| UpdaterError::InvalidPublicKey(err.to_string()));
    }

    PublicKey::from_base64(trimmed).map_err(|err| UpdaterError::InvalidPublicKey(err.to_string()))
}

/// Decode a base64-encoded minisign `.sig` box as stored in `latest.json`.
pub fn decode_updater_signature(signature_b64: &str) -> Result<Signature, UpdaterError> {
    let decoded = BASE64_STANDARD
        .decode(signature_b64.trim())
        .map_err(|err| UpdaterError::InvalidSignatureEncoding(err.to_string()))?;
    let sig_text = std::str::from_utf8(&decoded)
        .map_err(|err| UpdaterError::InvalidSignatureEncoding(err.to_string()))?;
    Signature::decode(sig_text)
        .map_err(|err| UpdaterError::InvalidSignatureEncoding(err.to_string()))
}

/// Extract the exact `version:<ver>` value from a minisign trusted comment.
///
/// `tauri signer sign --app-version <ver>` writes tab-separated metadata:
/// `timestamp:<unix>\tfile:<name>\tversion:<ver>`.
pub fn extract_signed_version(trusted_comment: &str) -> Result<String, UpdaterError> {
    let mut found: Option<String> = None;
    for field in trusted_comment.split('\t') {
        let field = field.trim();
        if let Some(ver) = field.strip_prefix("version:") {
            let ver = ver.trim();
            if ver.is_empty() {
                return Err(UpdaterError::MissingSignedVersion(
                    "empty `version:` token".to_string(),
                ));
            }
            if found.is_some() {
                return Err(UpdaterError::MissingSignedVersion(
                    "duplicate `version:` tokens in trusted comment".to_string(),
                ));
            }
            found = Some(ver.to_string());
        }
    }
    found.ok_or_else(|| UpdaterError::MissingSignedVersion(trusted_comment.to_string()))
}

/// Verify `archive_bytes` against `signature_b64` and `public_key`, requiring the
/// signed trusted comment's `version:` field to match `expected_version` exactly.
pub fn verify_minisign_artifact(
    archive_bytes: &[u8],
    signature_b64: &str,
    expected_version: &str,
    public_key: &PublicKey,
) -> Result<SemVer, UpdaterError> {
    let manifest_ver = SemVer::parse(expected_version)?;
    let signature = decode_updater_signature(signature_b64)?;

    // Match `tauri-plugin-updater` (`allow_legacy = true`).
    public_key
        .verify(archive_bytes, &signature, true)
        .map_err(|err| UpdaterError::SignatureVerificationFailed(err.to_string()))?;

    let signed_raw = extract_signed_version(signature.trusted_comment())?;
    let signed_ver = SemVer::parse(&signed_raw)?;
    if signed_ver != manifest_ver {
        return Err(UpdaterError::SignedVersionMismatch {
            signed: signed_ver.to_string(),
            manifest: manifest_ver.to_string(),
        });
    }
    Ok(signed_ver)
}

/// Abstract HTTP GET client so update downloads can be stubbed cleanly in tests.
pub trait HttpClient {
    fn get(&self, url: &str) -> Result<Vec<u8>, UpdaterError>;
}

/// Production HTTPS client backed by `curl` (no TLS crate link dependencies).
#[derive(Debug, Clone)]
pub struct CurlHttpClient {
    pub connect_timeout_secs: u64,
    pub transfer_timeout_secs: u64,
    pub max_bytes: usize,
}

impl Default for CurlHttpClient {
    fn default() -> Self {
        Self {
            connect_timeout_secs: DEFAULT_CONNECT_TIMEOUT_SECS,
            transfer_timeout_secs: DEFAULT_TRANSFER_TIMEOUT_SECS,
            max_bytes: MAX_TARBALL_BYTES,
        }
    }
}

fn require_https_url(url: &str) -> Result<(), UpdaterError> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") || trimmed.len() <= "https://".len() {
        return Err(UpdaterError::InsecureUrl(url.to_string()));
    }
    Ok(())
}

impl HttpClient for CurlHttpClient {
    fn get(&self, url: &str) -> Result<Vec<u8>, UpdaterError> {
        require_https_url(url)?;
        let connect_timeout = self.connect_timeout_secs.to_string();
        let transfer_timeout = self.transfer_timeout_secs.to_string();
        let max_filesize = self.max_bytes.to_string();
        let user_agent = format!("ghostless/{}", crate::paths::VERSION);

        let output = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                &connect_timeout,
                "--max-time",
                &transfer_timeout,
                "--max-filesize",
                &max_filesize,
                "-H",
                &format!("User-Agent: {user_agent}"),
                url,
            ])
            .output()
            .map_err(|err| UpdaterError::Http {
                url: url.to_string(),
                message: format!("failed to run curl: {err}"),
            })?;

        if !output.status.success() {
            let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(UpdaterError::Http {
                url: url.to_string(),
                message: if detail.is_empty() {
                    format!("curl exited with status {}", output.status)
                } else {
                    detail
                },
            });
        }
        if output.stdout.len() > self.max_bytes {
            return Err(UpdaterError::Http {
                url: url.to_string(),
                message: format!(
                    "response exceeded maximum allowed size ({} bytes)",
                    self.max_bytes
                ),
            });
        }
        Ok(output.stdout)
    }
}

fn is_ghostless_binary_path(path: &Path) -> Result<bool, UpdaterError> {
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(UpdaterError::InvalidTarball(format!(
                    "unsafe archive path: {}",
                    path.display()
                )));
            }
        }
    }
    let matches = matches!(
        parts
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice(),
        ["ghostless"] | [_, "ghostless"] | [_, "bin", "ghostless"]
    );
    Ok(matches)
}

/// Decompress and extract the `ghostless` executable from a verified `.tar.gz` archive.
///
/// Rejects path traversal (`..` / absolute paths), non-regular binary entries
/// (symlinks/hardlinks), duplicate binaries, and empty archives.
pub fn extract_binary_from_tarball(archive_bytes: &[u8]) -> Result<Vec<u8>, UpdaterError> {
    if archive_bytes.is_empty() {
        return Err(UpdaterError::InvalidTarball("archive is empty".to_string()));
    }
    let decoder = GzDecoder::new(archive_bytes);
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|err| UpdaterError::InvalidTarball(format!("failed to read tar stream: {err}")))?;

    let mut extracted: Option<Vec<u8>> = None;
    for entry_res in entries {
        let mut entry = entry_res.map_err(|err| {
            UpdaterError::InvalidTarball(format!("corrupt tar entry header: {err}"))
        })?;
        let path = entry
            .path()
            .map_err(|err| UpdaterError::InvalidTarball(format!("invalid entry path: {err}")))?
            .into_owned();

        if !is_ghostless_binary_path(&path)? {
            continue;
        }
        if entry.header().entry_type() != EntryType::Regular {
            return Err(UpdaterError::InvalidTarball(format!(
                "binary entry {} must be a regular file",
                path.display()
            )));
        }
        if extracted.is_some() {
            return Err(UpdaterError::InvalidTarball(
                "archive contains multiple `ghostless` binaries".to_string(),
            ));
        }

        let mut buf = Vec::new();
        let mut limited = (&mut entry).take((MAX_TARBALL_BYTES as u64) + 1);
        limited.read_to_end(&mut buf).map_err(|err| {
            UpdaterError::InvalidTarball(format!("failed to read binary {}: {err}", path.display()))
        })?;
        if buf.is_empty() {
            return Err(UpdaterError::InvalidTarball(format!(
                "binary entry {} is empty",
                path.display()
            )));
        }
        if buf.len() > MAX_TARBALL_BYTES {
            return Err(UpdaterError::InvalidTarball(format!(
                "binary entry {} exceeds maximum allowed size",
                path.display()
            )));
        }
        extracted = Some(buf);
    }

    extracted.ok_or_else(|| {
        UpdaterError::InvalidTarball("archive does not contain a `ghostless` binary".to_string())
    })
}

/// Atomically replace `target_bin` with `new_binary` via a sibling temp file + `rename(2)`.
///
/// Guarantees that `target_bin` is NEVER deleted before the new binary is fully
/// written, fsynced, marked executable (`0755`), and atomically renamed into place.
pub fn atomic_replace_binary(target_bin: &Path, new_binary: &[u8]) -> Result<(), UpdaterError> {
    if new_binary.is_empty() {
        return Err(UpdaterError::InvalidTarball(
            "refusing to install an empty binary".to_string(),
        ));
    }
    if target_bin.is_dir() {
        return Err(UpdaterError::InstallIo {
            path: target_bin.to_path_buf(),
            source: std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "target binary path is a directory",
            ),
        });
    }
    let parent = target_bin
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| UpdaterError::InstallIo {
        path: parent.to_path_buf(),
        source,
    })?;

    let mut temp = TempBuilder::new()
        .prefix(".ghostless-update-")
        .tempfile_in(parent)
        .map_err(|source| UpdaterError::InstallIo {
            path: parent.to_path_buf(),
            source,
        })?;

    temp.write_all(new_binary)
        .and_then(|()| temp.flush())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|source| UpdaterError::InstallIo {
            path: target_bin.to_path_buf(),
            source,
        })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .map_err(|source| UpdaterError::InstallIo {
                path: target_bin.to_path_buf(),
                source,
            })?;
    }

    // Atomic POSIX rename(2) over `target_bin` without deleting `target_bin` first.
    temp.persist(target_bin).map_err(|persist_err| {
        let _ = persist_err.file.close();
        UpdaterError::InstallIo {
            path: target_bin.to_path_buf(),
            source: persist_err.error,
        }
    })?;

    if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    Ok(())
}

/// Configuration for a Linux tarball self-update run.
#[derive(Debug, Clone)]
pub struct TarballUpdateConfig<'a> {
    pub current_version: &'a str,
    pub target_binary: &'a Path,
    pub arch: &'a str,
    pub manifest_url: &'a str,
    pub public_key: &'a str,
}

/// Outcome of a Linux tarball self-update check/install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// Local version is already greater than or equal to the published manifest version.
    UpToDate {
        current_version: String,
        latest_version: String,
    },
    /// Verified tarball was downloaded and atomically renamed into place.
    Updated {
        from_version: String,
        to_version: String,
        target_binary: PathBuf,
    },
}

/// Execute the full signed Linux tarball self-update flow.
///
/// Order of operations:
/// 1. Validate embedded/provided public key (refuses placeholder before any network call).
/// 2. Fetch and parse shared `latest.json`.
/// 3. Compare semver; stop without downloading if already up to date (never downgrades).
/// 4. Resolve Linux tarball platform entry (`linux-<arch>-tarball`, then `linux-<arch>`).
/// 5. Download tarball over HTTPS via `http`.
/// 6. Verify minisign signature + trusted comment `version:` match via `minisign-verify`.
/// 7. Extract the `ghostless` binary from the verified tarball in memory.
/// 8. Atomically replace `config.target_binary` via sibling temp file + `rename(2)`.
pub fn perform_tarball_update(
    config: &TarballUpdateConfig<'_>,
    http: &dyn HttpClient,
) -> Result<UpdateOutcome, UpdaterError> {
    let public_key = parse_updater_public_key(config.public_key)?;
    let current_ver = SemVer::parse(config.current_version)?;

    require_https_url(config.manifest_url)?;
    let manifest_bytes = http.get(config.manifest_url)?;
    let manifest = LatestManifest::from_json_bytes(&manifest_bytes)?;
    let remote_ver = SemVer::parse(&manifest.version)?;

    if remote_ver <= current_ver {
        return Ok(UpdateOutcome::UpToDate {
            current_version: current_ver.to_string(),
            latest_version: remote_ver.to_string(),
        });
    }

    let keys = linux_tarball_platform_keys(config.arch);
    let Some((_platform_key, platform)) = manifest.select_platform(&keys) else {
        return Err(UpdaterError::PlatformNotFound { tried: keys });
    };

    require_https_url(&platform.url)?;
    let archive_bytes = http.get(&platform.url)?;

    let verified_ver = verify_minisign_artifact(
        &archive_bytes,
        &platform.signature,
        &manifest.version,
        &public_key,
    )?;

    let binary_bytes = extract_binary_from_tarball(&archive_bytes)?;
    atomic_replace_binary(config.target_binary, &binary_bytes)?;

    Ok(UpdateOutcome::Updated {
        from_version: current_ver.to_string(),
        to_version: verified_ver.to_string(),
        target_binary: config.target_binary.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use minisign::{KeyPair, PublicKeyBox, SecretKeyBox};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io::Cursor;
    use tempfile::TempDir;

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

    fn test_fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/minisign-test-only")
    }

    fn load_test_only_keypair() -> (String, minisign::PublicKey, minisign::SecretKey) {
        let dir = test_fixture_dir();
        let pub_raw =
            fs::read_to_string(dir.join("test-only.pub")).expect("read test-only.pub fixture");
        let sec_raw =
            fs::read_to_string(dir.join("test-only.key")).expect("read test-only.key fixture");
        let pk = PublicKeyBox::from_string(&pub_raw)
            .expect("parse test-only public key box")
            .into_public_key()
            .expect("into public key");
        let sk = SecretKeyBox::from_string(&sec_raw)
            .expect("parse test-only secret key box")
            .into_unencrypted_secret_key()
            .expect("into unencrypted secret key");
        let tauri_pubkey_b64 = BASE64_STANDARD.encode(pub_raw.as_bytes());
        (tauri_pubkey_b64, pk, sk)
    }

    fn sign_for_tauri(
        pk: &minisign::PublicKey,
        sk: &minisign::SecretKey,
        data: &[u8],
        trusted_comment: &str,
    ) -> String {
        let sig_box = minisign::sign(
            Some(pk),
            sk,
            Cursor::new(data),
            Some(trusted_comment),
            Some("signature from TEST-ONLY minisign secret key"),
        )
        .expect("minisign sign");
        BASE64_STANDARD.encode(sig_box.to_string().as_bytes())
    }

    fn build_tar_gz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        for &(path, bytes, mode) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            builder.append_data(&mut header, path, bytes).unwrap();
        }
        let encoder = builder.into_inner().unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn embedded_public_key_is_placeholder_and_refuses_before_network() {
        assert!(is_placeholder_public_key(EMBEDDED_UPDATER_PUBLIC_KEY));
        assert!(is_placeholder_public_key(""));
        assert!(is_placeholder_public_key("PLACEHOLDER_ANYTHING"));

        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("ghostless");
        fs::write(&target, b"old-binary").unwrap();

        let http = StubHttp::new(vec![]);
        let err = perform_tarball_update(
            &TarballUpdateConfig {
                current_version: "0.1.0",
                target_binary: &target,
                arch: "x86_64",
                manifest_url: DEFAULT_LATEST_JSON_URL,
                public_key: EMBEDDED_UPDATER_PUBLIC_KEY,
            },
            &http,
        )
        .unwrap_err();

        assert!(matches!(err, UpdaterError::PlaceholderPublicKey));
        assert!(err.to_string().contains("PLACEHOLDER"));
        assert!(
            http.requested_urls().is_empty(),
            "placeholder key must refuse before making any HTTP call"
        );
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");
    }

    #[test]
    fn semver_ordering_and_validation() {
        assert!(SemVer::parse("0.2.0").unwrap() > SemVer::parse("0.1.9").unwrap());
        assert!(SemVer::parse("v0.2.0").unwrap() == SemVer::parse("0.2.0").unwrap());
        assert!(SemVer::parse("0.2.0-rc.1").unwrap() < SemVer::parse("0.2.0").unwrap());
        assert!(SemVer::parse("0.2.0-rc.2").unwrap() < SemVer::parse("0.2.0-rc.10").unwrap());
        assert!(SemVer::parse("0.2.0-alpha").unwrap() < SemVer::parse("0.2.0-beta").unwrap());
        assert!(SemVer::parse("0.2").is_err());
        assert!(SemVer::parse("01.2.3").is_err());
        assert!(SemVer::parse("0.2.0-").is_err());
        assert!(SemVer::parse("not-a-version").is_err());
    }

    #[test]
    fn latest_json_shared_format_round_trips_macos_and_linux_platforms() {
        let raw = r#"{
  "version": "0.2.0",
  "notes": "Release 0.2.0",
  "pub_date": "2026-12-09T12:00:00Z",
  "platforms": {
    "darwin-aarch64": {
      "signature": "ZGFyd2luLWFhcmNoNjQtc2ln",
      "url": "https://github.com/hirefrank/ghostless/releases/download/v0.2.0/Ghostless_0.2.0_aarch64.app.tar.gz"
    },
    "linux-x86_64-tarball": {
      "signature": "bGludXgteDg2XzY0LXNpZw==",
      "url": "https://github.com/hirefrank/ghostless/releases/download/v0.2.0/ghostless-0.2.0-linux-x86_64.tar.gz"
    }
  }
}"#;
        let manifest = LatestManifest::from_json_bytes(raw.as_bytes()).unwrap();
        assert_eq!(manifest.version, "0.2.0");
        assert_eq!(manifest.notes.as_deref(), Some("Release 0.2.0"));
        assert_eq!(manifest.pub_date.as_deref(), Some("2026-12-09T12:00:00Z"));
        let keys = linux_tarball_platform_keys("x86_64");
        let (selected_key, plat) = manifest.select_platform(&keys).unwrap();
        assert_eq!(selected_key, LINUX_X86_64_TARBALL_PLATFORM);
        assert!(plat.url.ends_with("ghostless-0.2.0-linux-x86_64.tar.gz"));

        let reencoded = manifest.to_json_pretty().unwrap();
        let reparsed = LatestManifest::from_json_bytes(reencoded.as_bytes()).unwrap();
        assert_eq!(reparsed, manifest);
    }

    #[test]
    fn tarball_update_verifies_minisign_and_atomically_replaces_binary() {
        let (tauri_pubkey, pk, sk) = load_test_only_keypair();
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("ghostless");
        fs::write(&target, b"#!/bin/sh\necho old\n").unwrap();

        let new_bin = b"#!/bin/sh\necho new-0.2.0\n";
        let archive = build_tar_gz(&[
            ("ghostless-0.2.0-linux-x86_64/ghostless", new_bin, 0o755),
            (
                "ghostless-0.2.0-linux-x86_64/LICENSE",
                b"MIT License\n",
                0o644,
            ),
            (
                "ghostless-0.2.0-linux-x86_64/skills/ghostless-draft/SKILL.md",
                b"# draft\n",
                0o644,
            ),
        ]);
        let sig_b64 = sign_for_tauri(
            &pk,
            &sk,
            &archive,
            "timestamp:1765300000\tfile:ghostless-0.2.0-linux-x86_64.tar.gz\tversion:0.2.0",
        );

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
            notes: Some("New release".to_string()),
            pub_date: Some("2026-12-09T00:00:00Z".to_string()),
            platforms,
        };
        let manifest_bytes = manifest.to_json_pretty().unwrap().into_bytes();

        let http = StubHttp::new(vec![
            (manifest_url, Ok(manifest_bytes)),
            (tarball_url, Ok(archive)),
        ]);

        let outcome = perform_tarball_update(
            &TarballUpdateConfig {
                current_version: "0.1.0",
                target_binary: &target,
                arch: "x86_64",
                manifest_url,
                public_key: &tauri_pubkey,
            },
            &http,
        )
        .unwrap();

        assert_eq!(
            outcome,
            UpdateOutcome::Updated {
                from_version: "0.1.0".to_string(),
                to_version: "0.2.0".to_string(),
                target_binary: target.clone(),
            }
        );
        assert_eq!(http.requested_urls(), vec![manifest_url, tarball_url]);
        assert_eq!(fs::read(&target).unwrap(), new_bin);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }

        // No temporary staging files left behind in target directory.
        let siblings: Vec<String> = fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(siblings, vec!["ghostless"]);
    }

    #[test]
    fn up_to_date_and_downgrade_skip_tarball_download() {
        let (tauri_pubkey, _pk, _sk) = load_test_only_keypair();
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("ghostless");
        fs::write(&target, b"current-bin").unwrap();

        let manifest_url = "https://releases.example.test/latest.json";
        for (current, remote) in [("0.2.0", "0.2.0"), ("0.3.0", "0.2.0")] {
            let manifest = LatestManifest {
                version: remote.to_string(),
                notes: None,
                pub_date: None,
                platforms: BTreeMap::new(),
            };
            let http = StubHttp::new(vec![(
                manifest_url,
                Ok(manifest.to_json_pretty().unwrap().into_bytes()),
            )]);

            let outcome = perform_tarball_update(
                &TarballUpdateConfig {
                    current_version: current,
                    target_binary: &target,
                    arch: "x86_64",
                    manifest_url,
                    public_key: &tauri_pubkey,
                },
                &http,
            )
            .unwrap();

            assert_eq!(
                outcome,
                UpdateOutcome::UpToDate {
                    current_version: current.to_string(),
                    latest_version: remote.to_string(),
                }
            );
            assert_eq!(http.requested_urls(), vec![manifest_url]);
            assert_eq!(fs::read(&target).unwrap(), b"current-bin");
        }
    }

    #[test]
    fn signature_verification_rejects_tampering_wrong_key_and_version_mismatch() {
        let (tauri_pubkey, pk, sk) = load_test_only_keypair();
        let verifier_pk = parse_updater_public_key(&tauri_pubkey).unwrap();

        let archive = build_tar_gz(&[("ghostless-0.2.0-linux-x86_64/ghostless", b"good", 0o755)]);
        let valid_sig = sign_for_tauri(
            &pk,
            &sk,
            &archive,
            "timestamp:1765300000\tfile:ghostless.tar.gz\tversion:0.2.0",
        );

        // Happy path.
        assert_eq!(
            verify_minisign_artifact(&archive, &valid_sig, "0.2.0", &verifier_pk).unwrap(),
            SemVer::parse("0.2.0").unwrap()
        );

        // Tampered archive bytes -> rejected.
        let mut tampered = archive.clone();
        tampered[0] ^= 0xff;
        assert!(matches!(
            verify_minisign_artifact(&tampered, &valid_sig, "0.2.0", &verifier_pk),
            Err(UpdaterError::SignatureVerificationFailed(_))
        ));

        // Wrong signing keypair -> rejected.
        let wrong_kp = KeyPair::generate_unencrypted_keypair().unwrap();
        let wrong_key_sig = sign_for_tauri(
            &wrong_kp.pk,
            &wrong_kp.sk,
            &archive,
            "timestamp:1765300000\tfile:ghostless.tar.gz\tversion:0.2.0",
        );
        assert!(matches!(
            verify_minisign_artifact(&archive, &wrong_key_sig, "0.2.0", &verifier_pk),
            Err(UpdaterError::SignatureVerificationFailed(_))
        ));

        // Signed version != manifest version (downgrade / swap attack) -> rejected.
        let mismatched_sig = sign_for_tauri(
            &pk,
            &sk,
            &archive,
            "timestamp:1765300000\tfile:ghostless.tar.gz\tversion:0.1.9",
        );
        assert!(matches!(
            verify_minisign_artifact(&archive, &mismatched_sig, "0.2.0", &verifier_pk),
            Err(UpdaterError::SignedVersionMismatch { .. })
        ));

        // Missing `version:` in trusted comment -> rejected.
        let no_version_sig = sign_for_tauri(
            &pk,
            &sk,
            &archive,
            "timestamp:1765300000\tfile:ghostless.tar.gz",
        );
        assert!(matches!(
            verify_minisign_artifact(&archive, &no_version_sig, "0.2.0", &verifier_pk),
            Err(UpdaterError::MissingSignedVersion(_))
        ));
    }

    #[test]
    fn verification_failure_leaves_existing_binary_untouched() {
        let (tauri_pubkey, pk, sk) = load_test_only_keypair();
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("ghostless");
        fs::write(&target, b"existing-good-binary").unwrap();

        let archive = build_tar_gz(&[("ghostless", b"malicious", 0o755)]);
        let bad_sig = sign_for_tauri(
            &pk,
            &sk,
            b"different-bytes",
            "timestamp:1765300000\tfile:ghostless.tar.gz\tversion:0.2.0",
        );

        let manifest_url = "https://releases.example.test/latest.json";
        let tarball_url = "https://releases.example.test/v0.2.0/ghostless.tar.gz";
        let mut platforms = BTreeMap::new();
        platforms.insert(
            LINUX_X86_64_TARBALL_PLATFORM.to_string(),
            ReleasePlatform {
                signature: bad_sig,
                url: tarball_url.to_string(),
            },
        );
        let manifest = LatestManifest {
            version: "0.2.0".to_string(),
            notes: None,
            pub_date: None,
            platforms,
        };
        let http = StubHttp::new(vec![
            (
                manifest_url,
                Ok(manifest.to_json_pretty().unwrap().into_bytes()),
            ),
            (tarball_url, Ok(archive)),
        ]);

        let err = perform_tarball_update(
            &TarballUpdateConfig {
                current_version: "0.1.0",
                target_binary: &target,
                arch: "x86_64",
                manifest_url,
                public_key: &tauri_pubkey,
            },
            &http,
        )
        .unwrap_err();
        assert!(matches!(err, UpdaterError::SignatureVerificationFailed(_)));
        assert_eq!(fs::read(&target).unwrap(), b"existing-good-binary");
    }

    #[test]
    fn tarball_extractor_rejects_traversal_symlinks_missing_and_duplicates() {
        // Missing binary.
        let no_bin = build_tar_gz(&[("ghostless-0.2.0/LICENSE", b"MIT", 0o644)]);
        assert!(matches!(
            extract_binary_from_tarball(&no_bin),
            Err(UpdaterError::InvalidTarball(_))
        ));

        // Duplicate binaries.
        let dup_bin = build_tar_gz(&[
            ("ghostless-0.2.0/ghostless", b"bin1", 0o755),
            ("ghostless-0.2.0/bin/ghostless", b"bin2", 0o755),
        ]);
        assert!(matches!(
            extract_binary_from_tarball(&dup_bin),
            Err(UpdaterError::InvalidTarball(_))
        ));

        // Symlink pretending to be binary.
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_cksum();
        builder
            .append_link(&mut header, "ghostless-0.2.0/ghostless", "/etc/passwd")
            .unwrap();
        let symlink_tar = builder.into_inner().unwrap().finish().unwrap();
        assert!(matches!(
            extract_binary_from_tarball(&symlink_tar),
            Err(UpdaterError::InvalidTarball(_))
        ));

        // Path traversal guard.
        assert!(matches!(
            is_ghostless_binary_path(Path::new("../ghostless")),
            Err(UpdaterError::InvalidTarball(_))
        ));
        assert!(matches!(
            is_ghostless_binary_path(Path::new("/usr/bin/ghostless")),
            Err(UpdaterError::InvalidTarball(_))
        ));
    }

    #[test]
    fn atomic_replace_failure_leaves_target_intact_and_cleans_up_temp() {
        let tmp = TempDir::new().unwrap();
        let target_as_dir = tmp.path().join("ghostless");
        fs::create_dir(&target_as_dir).unwrap();

        let err = atomic_replace_binary(&target_as_dir, b"new-bytes").unwrap_err();
        assert!(matches!(err, UpdaterError::InstallIo { .. }));
        assert!(target_as_dir.is_dir());

        let entries: Vec<String> = fs::read_dir(tmp.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["ghostless"]);
    }

    #[test]
    fn insecure_http_urls_are_refused() {
        let (tauri_pubkey, _pk, _sk) = load_test_only_keypair();
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("ghostless");
        fs::write(&target, b"old").unwrap();

        let http = StubHttp::new(vec![]);
        let err = perform_tarball_update(
            &TarballUpdateConfig {
                current_version: "0.1.0",
                target_binary: &target,
                arch: "x86_64",
                manifest_url: "http://insecure.example.test/latest.json",
                public_key: &tauri_pubkey,
            },
            &http,
        )
        .unwrap_err();
        assert!(matches!(err, UpdaterError::InsecureUrl(_)));
        assert!(http.requested_urls().is_empty());
    }
}
