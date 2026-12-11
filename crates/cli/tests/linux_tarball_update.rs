//! End-to-end tests for `scripts/build_linux_tarball.sh`, shared `latest.json`,
//! minisign verification against the test-only keypair, and atomic binary replacement.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use flate2::read::GzDecoder;
use ghostless_core::updater::{
    EMBEDDED_UPDATER_PUBLIC_KEY, HttpClient, LINUX_X86_64_TARBALL_PLATFORM, LatestManifest,
    TarballUpdateConfig, UpdateOutcome, UpdaterError, parse_updater_public_key,
    perform_tarball_update, verify_minisign_artifact,
};
use minisign::{PublicKeyBox, SecretKeyBox};
use tar::Archive;
use tempfile::TempDir;

struct MapHttp {
    entries: HashMap<String, Vec<u8>>,
}

impl HttpClient for MapHttp {
    fn get(&self, url: &str) -> Result<Vec<u8>, UpdaterError> {
        self.entries
            .get(url)
            .cloned()
            .ok_or_else(|| UpdaterError::Http {
                url: url.to_string(),
                message: "404 Not Found".to_string(),
            })
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root must exist")
}

fn load_test_only_keypair() -> (String, minisign::PublicKey, minisign::SecretKey) {
    let dir = repo_root().join("tests/fixtures/minisign-test-only");
    let pub_raw = fs::read_to_string(dir.join("test-only.pub")).expect("read test-only.pub");
    let sec_raw = fs::read_to_string(dir.join("test-only.key")).expect("read test-only.key");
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

#[test]
fn linux_tarball_script_builds_expected_layout_and_updates_end_to_end() {
    let root = repo_root();
    let script = root.join("scripts/build_linux_tarball.sh");
    let tmp = TempDir::new().unwrap();

    // 1. Create a runnable fake v0.2.0 binary and package it with scripts/build_linux_tarball.sh.
    let staged_v2_bin = tmp.path().join("ghostless-v2");
    let v2_script = b"#!/bin/sh\necho 'ghostless 0.2.0-updated'\n";
    fs::write(&staged_v2_bin, v2_script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged_v2_bin, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let out_dir = tmp.path().join("dist");
    let manifest_path = out_dir.join("latest.json");

    // Pre-seed latest.json with a macOS entry to verify merging preserves sibling platforms.
    fs::create_dir_all(&out_dir).unwrap();
    fs::write(
        &manifest_path,
        r#"{
  "version": "0.2.0",
  "platforms": {
    "darwin-aarch64": {
      "signature": "ZGFyd2luLXNpZw==",
      "url": "https://github.com/hirefrank/ghostless/releases/download/v0.2.0/Ghostless_0.2.0_aarch64.app.tar.gz"
    }
  }
}
"#,
    )
    .unwrap();

    // First run without signing secrets -> skips signing cleanly with PLACEHOLDER_UNSIGNED.
    let unsigned_run = Command::new(&script)
        .args([
            "--binary",
            staged_v2_bin.to_str().unwrap(),
            "--version",
            "0.2.0",
            "--target",
            "linux-x86_64",
            "--out-dir",
            out_dir.to_str().unwrap(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--pub-date",
            "2026-12-09T12:00:00Z",
            "--notes",
            "Linux tarball release",
        ])
        .output()
        .expect("run build_linux_tarball.sh");
    assert!(
        unsigned_run.status.success(),
        "build_linux_tarball.sh failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&unsigned_run.stdout),
        String::from_utf8_lossy(&unsigned_run.stderr)
    );
    assert!(
        String::from_utf8_lossy(&unsigned_run.stderr).contains("PLACEHOLDER_UNSIGNED"),
        "expected clean unsigned skip notice on stderr"
    );

    let archive_path = out_dir.join("ghostless-0.2.0-linux-x86_64.tar.gz");
    assert!(
        archive_path.is_file(),
        "expected archive at {archive_path:?}"
    );

    // 2. Inspect exact tarball contents: binary (0755) + LICENSE + all 3 skills.
    let archive_bytes = fs::read(&archive_path).unwrap();
    let mut files: BTreeMap<String, (Vec<u8>, u32)> = BTreeMap::new();
    {
        let mut archive = Archive::new(GzDecoder::new(&archive_bytes[..]));
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let path = entry.path().unwrap().to_string_lossy().into_owned();
            let mode = entry.header().mode().unwrap() & 0o777;
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf).unwrap();
            files.insert(path, (buf, mode));
        }
    }

    let expected_files = [
        "ghostless-0.2.0-linux-x86_64/LICENSE",
        "ghostless-0.2.0-linux-x86_64/ghostless",
        "ghostless-0.2.0-linux-x86_64/skills/ghostless-draft/SKILL.md",
        "ghostless-0.2.0-linux-x86_64/skills/ghostless-edit/SKILL.md",
        "ghostless-0.2.0-linux-x86_64/skills/ghostless-learn/SKILL.md",
    ];
    let actual_keys: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(actual_keys, expected_files);

    let (bin_bytes, bin_mode) = &files["ghostless-0.2.0-linux-x86_64/ghostless"];
    assert_eq!(bin_bytes.as_slice(), v2_script);
    assert_eq!(
        *bin_mode & 0o111,
        0o111,
        "packaged binary must be executable"
    );
    assert_eq!(
        files["ghostless-0.2.0-linux-x86_64/LICENSE"].0,
        fs::read(root.join("LICENSE")).unwrap()
    );
    for skill in ["ghostless-draft", "ghostless-edit", "ghostless-learn"] {
        let key = format!("ghostless-0.2.0-linux-x86_64/skills/{skill}/SKILL.md");
        assert_eq!(
            files[&key].0,
            fs::read(root.join("skills").join(skill).join("SKILL.md")).unwrap(),
            "packaged {skill}/SKILL.md must match repo file byte-for-byte"
        );
    }

    // Verify unsigned manifest preserves darwin-aarch64 and marks linux-x86_64-tarball unsigned.
    let unsigned_manifest =
        LatestManifest::from_json_bytes(&fs::read(&manifest_path).unwrap()).unwrap();
    assert!(unsigned_manifest.platforms.contains_key("darwin-aarch64"));
    assert_eq!(
        unsigned_manifest.platforms[LINUX_X86_64_TARBALL_PLATFORM].signature,
        "PLACEHOLDER_UNSIGNED"
    );

    // 3. Sign the built tarball with the throwaway test-only keypair and update latest.json via --manifest-only --signature-file.
    let (tauri_pubkey, pk, sk) = load_test_only_keypair();
    let trusted_comment =
        "timestamp:1765300000\tfile:ghostless-0.2.0-linux-x86_64.tar.gz\tversion:0.2.0";
    let sig_box = minisign::sign(
        Some(&pk),
        &sk,
        Cursor::new(&archive_bytes),
        Some(trusted_comment),
        Some("signature from TEST-ONLY minisign secret key"),
    )
    .unwrap();
    let sig_file = tmp.path().join("ghostless-0.2.0-linux-x86_64.tar.gz.sig");
    // `tauri signer sign` writes the box base64-encoded on a single line.
    fs::write(
        &sig_file,
        BASE64_STANDARD.encode(sig_box.to_string().as_bytes()),
    )
    .unwrap();

    let tarball_url = "https://github.com/hirefrank/ghostless/releases/download/v0.2.0/ghostless-0.2.0-linux-x86_64.tar.gz";
    let signed_run = Command::new(&script)
        .args([
            "--manifest-only",
            "--version",
            "0.2.0",
            "--target",
            "linux-x86_64",
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--download-url",
            tarball_url,
            "--signature-file",
            sig_file.to_str().unwrap(),
            "--pub-date",
            "2026-12-09T12:00:00Z",
        ])
        .output()
        .expect("run signed manifest update");
    assert!(
        signed_run.status.success(),
        "signed build_linux_tarball.sh failed: {}",
        String::from_utf8_lossy(&signed_run.stderr)
    );
    let final_manifest_bytes = fs::read(&manifest_path).unwrap();
    let final_manifest = LatestManifest::from_json_bytes(&final_manifest_bytes).unwrap();
    assert!(final_manifest.platforms.contains_key("darwin-aarch64"));
    assert_eq!(
        final_manifest.notes.as_deref(),
        Some("Linux tarball release")
    );

    // 4. Simulate an installed ~/.local/bin/ghostless (v0.1.0) and verify:
    //    (a) embedded PLACEHOLDER key refuses cleanly;
    //    (b) test-only key verifies signature, atomically replaces binary, and the new binary runs!
    let installed_bin = tmp.path().join("home/.local/bin/ghostless");
    fs::create_dir_all(installed_bin.parent().unwrap()).unwrap();
    fs::write(&installed_bin, b"#!/bin/sh\necho 'ghostless 0.1.0-old'\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&installed_bin, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let manifest_url =
        "https://github.com/hirefrank/ghostless/releases/latest/download/latest.json";
    let mut responses = HashMap::new();
    responses.insert(manifest_url.to_string(), final_manifest_bytes);
    responses.insert(tarball_url.to_string(), archive_bytes);
    let http = MapHttp { entries: responses };

    // (a) Production placeholder key refuses without touching installed binary.
    let placeholder_err = perform_tarball_update(
        &TarballUpdateConfig {
            current_version: "0.1.0",
            target_binary: &installed_bin,
            arch: "x86_64",
            manifest_url,
            public_key: EMBEDDED_UPDATER_PUBLIC_KEY,
        },
        &http,
    )
    .unwrap_err();
    assert!(matches!(
        placeholder_err,
        UpdaterError::PlaceholderPublicKey
    ));

    // (b) Test-only key completes update and the replaced binary executes.
    let outcome = perform_tarball_update(
        &TarballUpdateConfig {
            current_version: "0.1.0",
            target_binary: &installed_bin,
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
            target_binary: installed_bin.clone(),
        }
    );

    let run_new = Command::new(&installed_bin).output().unwrap();
    assert!(run_new.status.success());
    assert_eq!(
        String::from_utf8(run_new.stdout).unwrap().trim(),
        "ghostless 0.2.0-updated"
    );
}

#[test]
fn signature_file_accepts_raw_minisign_box() {
    let script = repo_root().join("scripts/build_linux_tarball.sh");
    let tmp = TempDir::new().unwrap();
    let (tauri_pubkey, pk, sk) = load_test_only_keypair();
    let verifier_pk = parse_updater_public_key(&tauri_pubkey).unwrap();
    let payload: &[u8] = b"release tarball bytes";
    let sig_box = minisign::sign(
        Some(&pk),
        &sk,
        Cursor::new(payload),
        Some("timestamp:1765300000\tfile:ghostless-0.2.0-linux-x86_64.tar.gz\tversion:0.2.0"),
        Some("signature from TEST-ONLY minisign secret key"),
    )
    .unwrap();
    let raw_sig = tmp.path().join("raw.sig");
    fs::write(&raw_sig, sig_box.to_string()).unwrap();
    let manifest_path = tmp.path().join("latest.json");

    let run = Command::new(&script)
        .args([
            "--manifest-only",
            "--version",
            "0.2.0",
            "--target",
            "linux-x86_64",
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--download-url",
            "https://example.test/ghostless-0.2.0-linux-x86_64.tar.gz",
            "--signature-file",
            raw_sig.to_str().unwrap(),
            "--pub-date",
            "2026-12-09T12:00:00Z",
        ])
        .output()
        .expect("run build_linux_tarball.sh");
    assert!(
        run.status.success(),
        "raw-box manifest update failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    let manifest = LatestManifest::from_json_bytes(&fs::read(&manifest_path).unwrap()).unwrap();
    let signature = &manifest.platforms[LINUX_X86_64_TARBALL_PLATFORM].signature;
    assert_eq!(
        signature,
        &BASE64_STANDARD.encode(sig_box.to_string().as_bytes()),
        "a raw box must be base64-encoded exactly once"
    );
    let verified = verify_minisign_artifact(payload, signature, "0.2.0", &verifier_pk).unwrap();
    assert_eq!(verified.to_string(), "0.2.0");
}

#[test]
fn release_manifest_builder_signature_verifies() {
    let root = repo_root();
    let tmp = TempDir::new().unwrap();
    let (tauri_pubkey, pk, sk) = load_test_only_keypair();
    let verifier_pk = parse_updater_public_key(&tauri_pubkey).unwrap();
    let asset_name = "ghostless-0.2.0-linux-x86_64.tar.gz";
    let payload: &[u8] = b"tarball payload signed for the shared manifest";
    let artifact = tmp.path().join(asset_name);
    fs::write(&artifact, payload).unwrap();

    let sig_box = minisign::sign(
        Some(&pk),
        &sk,
        Cursor::new(payload),
        Some("timestamp:1765300000\tfile:ghostless-0.2.0-linux-x86_64.tar.gz\tversion:0.2.0"),
        Some("signature from TEST-ONLY minisign secret key"),
    )
    .unwrap();
    fs::write(
        tmp.path().join(format!("{asset_name}.sig")),
        BASE64_STANDARD.encode(sig_box.to_string().as_bytes()),
    )
    .unwrap();

    let manifest_path = tmp.path().join("latest.json");
    let run = Command::new("python3")
        .arg(root.join("scripts/build_release_manifest.py"))
        .arg("--version")
        .arg("0.2.0")
        .arg("--tag")
        .arg("v0.2.0")
        .arg("--repo")
        .arg("hirefrank/ghostless")
        .arg("--artifacts-dir")
        .arg(tmp.path())
        .arg("--platform")
        .arg(format!("linux-x86_64-tarball:{asset_name}"))
        .arg("--pub-date")
        .arg("2026-12-09T12:00:00Z")
        .arg("--out")
        .arg(&manifest_path)
        .output()
        .expect("run build_release_manifest.py");
    assert!(
        run.status.success(),
        "build_release_manifest.py failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    let manifest = LatestManifest::from_json_bytes(&fs::read(&manifest_path).unwrap()).unwrap();
    let signature = &manifest.platforms[LINUX_X86_64_TARBALL_PLATFORM].signature;
    let verified =
        verify_minisign_artifact(payload, signature, &manifest.version, &verifier_pk).unwrap();
    assert_eq!(verified.to_string(), "0.2.0");
}
