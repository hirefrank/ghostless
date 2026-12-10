#!/usr/bin/env bash
# Build the Linux home-folder release tarball (binary + skills + LICENSE) and
# optionally emit/merge a shared `latest.json` manifest per docs/TAURI_PLAN.md §7.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
  cat <<'EOF'
Usage: scripts/build_linux_tarball.sh [OPTIONS]

Build a Linux home-folder release archive:
  <out-dir>/ghostless-<version>-<target>.tar.gz
containing:
  ghostless-<version>-<target>/ghostless
  ghostless-<version>-<target>/LICENSE
  ghostless-<version>-<target>/skills/<skill>/SKILL.md

Options:
  --build                 Build ghostless-cmd with cargo before packaging
  --profile PROFILE       Cargo profile: release (default with --build) or debug
  --binary PATH           Explicit path to a built ghostless binary to package
  --version VERSION       Release version (default: from package.json)
  --target TARGET         Linux target: linux-x86_64 (default) or linux-aarch64
  --out-dir DIR           Output directory (default: dist)
  --manifest PATH         Optional path to write or merge a shared latest.json
  --manifest-only         Update --manifest without rebuilding the .tar.gz archive
  --download-url URL      Download URL for --manifest (default: GitHub release URL)
  --signature SIG         Base64-encoded minisign signature for --manifest
  --signature-file PATH   Path to a .sig file (Tauri base64 box or raw minisign box)
  --notes TEXT            Optional release notes for --manifest
  --pub-date ISO          Optional UTC ISO-8601 timestamp for --manifest
  -h, --help              Show this help text
EOF
}

default_version() {
  python3 - "$ROOT/package.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as fh:
    data = json.load(fh)
version = data.get("version")
if not isinstance(version, str) or not version.strip():
    raise SystemExit("package.json missing version")
print(version.strip())
PY
}

detect_host_target() {
  local os_name=""
  case "$(uname -s)" in
    Linux) os_name="linux" ;;
    *)
      echo "build_linux_tarball.sh: --build requires a Linux host (got $(uname -s)); pass --binary instead" >&2
      return 1
      ;;
  esac
  local arch_name=""
  case "$(uname -m)" in
    x86_64|amd64) arch_name="x86_64" ;;
    aarch64|arm64) arch_name="aarch64" ;;
    *)
      echo "build_linux_tarball.sh: unsupported Linux architecture: $(uname -m)" >&2
      return 1
      ;;
  esac
  printf '%s-%s\n' "$os_name" "$arch_name"
}

validate_target() {
  case "$1" in
    linux-x86_64|linux-aarch64) return 0 ;;
    *)
      echo "build_linux_tarball.sh: unsupported target: $1 (expected linux-x86_64 or linux-aarch64)" >&2
      return 2
      ;;
  esac
}

DO_BUILD=0
MANIFEST_ONLY=0
PROFILE=""
BINARY=""
VERSION=""
TARGET="linux-x86_64"
OUT_DIR="$ROOT/dist"
MANIFEST_PATH=""
DOWNLOAD_URL=""
SIGNATURE=""
SIGNATURE_FILE=""
NOTES=""
PUB_DATE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --build)
      DO_BUILD=1
      shift
      ;;
    --profile)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --profile requires an argument" >&2
        exit 2
      fi
      PROFILE="$2"
      shift 2
      ;;
    --binary)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --binary requires an argument" >&2
        exit 2
      fi
      BINARY="$2"
      shift 2
      ;;
    --version)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --version requires an argument" >&2
        exit 2
      fi
      VERSION="$2"
      shift 2
      ;;
    --target)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --target requires an argument" >&2
        exit 2
      fi
      TARGET="$2"
      shift 2
      ;;
    --out-dir)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --out-dir requires an argument" >&2
        exit 2
      fi
      OUT_DIR="$2"
      shift 2
      ;;
    --manifest)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --manifest requires an argument" >&2
        exit 2
      fi
      MANIFEST_PATH="$2"
      shift 2
      ;;
    --manifest-only)
      MANIFEST_ONLY=1
      shift
      ;;
    --download-url)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --download-url requires an argument" >&2
        exit 2
      fi
      DOWNLOAD_URL="$2"
      shift 2
      ;;
    --signature)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --signature requires an argument" >&2
        exit 2
      fi
      SIGNATURE="$2"
      shift 2
      ;;
    --signature-file)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --signature-file requires an argument" >&2
        exit 2
      fi
      SIGNATURE_FILE="$2"
      shift 2
      ;;
    --notes)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --notes requires an argument" >&2
        exit 2
      fi
      NOTES="$2"
      shift 2
      ;;
    --pub-date)
      if [[ $# -lt 2 ]]; then
        echo "build_linux_tarball.sh: --pub-date requires an argument" >&2
        exit 2
      fi
      PUB_DATE="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "build_linux_tarball.sh: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

validate_target "$TARGET"

if [[ -n "$PROFILE" && "$PROFILE" != "release" && "$PROFILE" != "debug" ]]; then
  echo "build_linux_tarball.sh: --profile must be 'release' or 'debug' (got: $PROFILE)" >&2
  exit 2
fi

if [[ "$DO_BUILD" -eq 1 && -n "$BINARY" ]]; then
  echo "build_linux_tarball.sh: --build and --binary cannot be combined" >&2
  exit 2
fi

if [[ -n "$SIGNATURE" && -n "$SIGNATURE_FILE" ]]; then
  echo "build_linux_tarball.sh: --signature and --signature-file cannot be combined" >&2
  exit 2
fi

if [[ "$MANIFEST_ONLY" -eq 1 && -z "$MANIFEST_PATH" ]]; then
  echo "build_linux_tarball.sh: --manifest-only requires --manifest PATH" >&2
  exit 2
fi

if [[ -z "$VERSION" ]]; then
  VERSION="$(default_version)"
fi
VERSION="${VERSION#v}"

TOP_NAME="ghostless-${VERSION}-${TARGET}"
ARCHIVE_NAME="${TOP_NAME}.tar.gz"
ARCHIVE_PATH="${OUT_DIR}/${ARCHIVE_NAME}"

if [[ "$MANIFEST_ONLY" -eq 0 ]]; then
  if [[ "$DO_BUILD" -eq 1 ]]; then
    HOST_TARGET="$(detect_host_target)"
    if [[ "$TARGET" != "$HOST_TARGET" ]]; then
      echo "build_linux_tarball.sh: --build only builds for host target $HOST_TARGET (use --binary for $TARGET)" >&2
      exit 2
    fi
    BUILD_PROFILE="${PROFILE:-release}"
    if [[ "$BUILD_PROFILE" == "release" ]]; then
      cargo build --manifest-path "$ROOT/Cargo.toml" --locked --release -p ghostless-cmd
      SRC="$ROOT/target/release/ghostless"
    else
      cargo build --manifest-path "$ROOT/Cargo.toml" --locked -p ghostless-cmd
      SRC="$ROOT/target/debug/ghostless"
    fi
  elif [[ -n "$BINARY" ]]; then
    SRC="$BINARY"
  else
    SRC=""
    if [[ "$PROFILE" == "release" ]]; then
      if [[ -f "$ROOT/target/release/ghostless" && -x "$ROOT/target/release/ghostless" ]]; then
        SRC="$ROOT/target/release/ghostless"
      fi
    elif [[ "$PROFILE" == "debug" ]]; then
      if [[ -f "$ROOT/target/debug/ghostless" && -x "$ROOT/target/debug/ghostless" ]]; then
        SRC="$ROOT/target/debug/ghostless"
      fi
    else
      if [[ -f "$ROOT/target/release/ghostless" && -x "$ROOT/target/release/ghostless" ]]; then
        SRC="$ROOT/target/release/ghostless"
      elif [[ -f "$ROOT/target/debug/ghostless" && -x "$ROOT/target/debug/ghostless" ]]; then
        SRC="$ROOT/target/debug/ghostless"
      fi
    fi
    if [[ -z "$SRC" ]]; then
      echo "build_linux_tarball.sh: no built ghostless binary found under target/{release,debug}/ghostless." >&2
      echo "Run 'cargo build --locked --release -p ghostless-cmd', pass --build, or pass --binary PATH." >&2
      exit 1
    fi
  fi

  if [[ ! -f "$SRC" || ! -s "$SRC" ]]; then
    echo "build_linux_tarball.sh: source binary is missing or empty: $SRC" >&2
    exit 1
  fi

  if [[ ! -f "$ROOT/LICENSE" ]]; then
    echo "build_linux_tarball.sh: LICENSE file missing at $ROOT/LICENSE" >&2
    exit 1
  fi

  mkdir -p "$OUT_DIR"

  STAGE_DIR="$(mktemp -d)"
  TMP_ARCHIVE=""
  cleanup() {
    rm -rf "$STAGE_DIR"
    if [[ -n "$TMP_ARCHIVE" ]]; then
      rm -f "$TMP_ARCHIVE"
    fi
  }
  trap cleanup EXIT

  BUNDLE_DIR="${STAGE_DIR}/${TOP_NAME}"
  mkdir -p "$BUNDLE_DIR/skills"

  cp "$SRC" "$BUNDLE_DIR/ghostless"
  chmod 0755 "$BUNDLE_DIR/ghostless"

  cp "$ROOT/LICENSE" "$BUNDLE_DIR/LICENSE"
  chmod 0644 "$BUNDLE_DIR/LICENSE"

  for skill in ghostless-draft ghostless-edit ghostless-learn; do
    skill_src="$ROOT/skills/${skill}/SKILL.md"
    if [[ ! -f "$skill_src" ]]; then
      echo "build_linux_tarball.sh: missing skill file: $skill_src" >&2
      exit 1
    fi
    mkdir -p "$BUNDLE_DIR/skills/${skill}"
    cp "$skill_src" "$BUNDLE_DIR/skills/${skill}/SKILL.md"
    chmod 0644 "$BUNDLE_DIR/skills/${skill}/SKILL.md"
  done

  TMP_ARCHIVE="$(mktemp "${OUT_DIR}/.${ARCHIVE_NAME}.XXXXXX")"
  tar -czf "$TMP_ARCHIVE" -C "$STAGE_DIR" "$TOP_NAME"
  mv -f "$TMP_ARCHIVE" "$ARCHIVE_PATH"
  TMP_ARCHIVE=""

  echo "Built Linux tarball: $ARCHIVE_PATH"
fi

if [[ -n "$MANIFEST_PATH" ]]; then
  if [[ -n "$SIGNATURE_FILE" ]]; then
    if [[ ! -f "$SIGNATURE_FILE" ]]; then
      echo "build_linux_tarball.sh: signature file not found: $SIGNATURE_FILE" >&2
      exit 1
    fi
    SIGNATURE="$(python3 - "$SIGNATURE_FILE" <<'PY'
import base64
import pathlib
import sys

# Tauri writes the .sig file as a single base64 line, so use that text as the
# manifest signature unchanged (mirrors scripts/build_release_manifest.py).
# A raw minisign box is accepted too and is base64-encoded exactly once.
raw = pathlib.Path(sys.argv[1]).read_text(encoding="utf-8")
if raw.startswith("untrusted comment:"):
    print(base64.b64encode(raw.encode("utf-8")).decode("ascii"))
else:
    print("".join(raw.split()))
PY
)"
  fi

  if [[ -z "$SIGNATURE" ]]; then
    echo "build_linux_tarball.sh: no signing key/signature supplied — skipping signing cleanly (writing PLACEHOLDER_UNSIGNED)" >&2
    SIGNATURE="PLACEHOLDER_UNSIGNED"
  fi

  if [[ -z "$DOWNLOAD_URL" ]]; then
    DOWNLOAD_URL="https://github.com/hirefrank/ghostless/releases/download/v${VERSION}/${ARCHIVE_NAME}"
  fi

  if [[ -z "$PUB_DATE" ]]; then
    PUB_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  fi

  PLATFORM_KEY="${TARGET}-tarball"
  python3 - "$MANIFEST_PATH" "$VERSION" "$PUB_DATE" "$NOTES" "$PLATFORM_KEY" "$DOWNLOAD_URL" "$SIGNATURE" <<'PY'
import json
import os
import pathlib
import sys
import tempfile

manifest_path = pathlib.Path(sys.argv[1])
version, pub_date, notes, platform_key, download_url, signature = sys.argv[2:8]

manifest_path.parent.mkdir(parents=True, exist_ok=True)
existing = {}
if manifest_path.is_file():
    existing = json.loads(manifest_path.read_text(encoding="utf-8"))
    if not isinstance(existing, dict):
        raise SystemExit(f"Existing manifest is not a JSON object: {manifest_path}")

platforms = existing.get("platforms")
if not isinstance(platforms, dict):
    platforms = {}
platforms[platform_key] = {
    "signature": signature,
    "url": download_url,
}

payload = {
    "version": version,
    "pub_date": pub_date,
    "platforms": dict(sorted(platforms.items())),
}
if notes:
    payload["notes"] = notes
elif isinstance(existing.get("notes"), str) and existing["notes"]:
    payload["notes"] = existing["notes"]

rendered = json.dumps(payload, indent=2) + "\n"
fd, tmp_name = tempfile.mkstemp(prefix=".latest-json-", dir=str(manifest_path.parent))
try:
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(rendered)
        fh.flush()
        os.fsync(fh.fileno())
    os.replace(tmp_name, manifest_path)
except Exception:
    os.unlink(tmp_name)
    raise
PY
  echo "Updated release manifest: $MANIFEST_PATH (platform: $PLATFORM_KEY)"
fi
