#!/usr/bin/env bash
# Stage a built ghostless-cmd binary into native/<os>-<arch>/ghostless for npm packaging.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
NATIVE_DIR="$ROOT/native"

usage() {
  cat <<'EOF'
Usage: scripts/stage_native.sh [OPTIONS]

Stage a built ghostless binary into native/<os>-<arch>/ghostless for npm pack
and tests/smoke_package.py.

Options:
  --build             Build ghostless-cmd with cargo before staging
  --profile PROFILE   Cargo profile: release (default with --build) or debug
  --binary PATH       Explicit path to a built ghostless binary to stage
  --target PLATFORM   Target under native/ (linux-x64, linux-arm64, darwin-arm64, darwin-x64)
  --clean             Remove all staged binaries under native/ (keeps native/README.md)
  -h, --help          Show this help text
EOF
}

detect_host_platform() {
  local os_name=""
  case "$(uname -s)" in
    Darwin) os_name="darwin" ;;
    Linux) os_name="linux" ;;
    *)
      echo "stage_native.sh: unsupported OS: $(uname -s)" >&2
      return 1
      ;;
  esac

  local arch_name=""
  case "$(uname -m)" in
    x86_64|amd64) arch_name="x64" ;;
    arm64|aarch64) arch_name="arm64" ;;
    *)
      echo "stage_native.sh: unsupported architecture: $(uname -m)" >&2
      return 1
      ;;
  esac

  printf '%s-%s\n' "$os_name" "$arch_name"
}

validate_platform() {
  case "$1" in
    linux-x64|linux-arm64|darwin-arm64|darwin-x64) return 0 ;;
    *)
      echo "stage_native.sh: unsupported target platform: $1" >&2
      return 2
      ;;
  esac
}

DO_BUILD=0
DO_CLEAN=0
PROFILE=""
BINARY=""
TARGET=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --build)
      DO_BUILD=1
      shift
      ;;
    --clean)
      DO_CLEAN=1
      shift
      ;;
    --profile)
      if [[ $# -lt 2 ]]; then
        echo "stage_native.sh: --profile requires an argument" >&2
        exit 2
      fi
      PROFILE="$2"
      shift 2
      ;;
    --binary)
      if [[ $# -lt 2 ]]; then
        echo "stage_native.sh: --binary requires an argument" >&2
        exit 2
      fi
      BINARY="$2"
      shift 2
      ;;
    --target)
      if [[ $# -lt 2 ]]; then
        echo "stage_native.sh: --target requires an argument" >&2
        exit 2
      fi
      TARGET="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "stage_native.sh: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ "$DO_CLEAN" -eq 1 ]]; then
  if [[ "$DO_BUILD" -eq 1 || -n "$BINARY" || -n "$PROFILE" || -n "$TARGET" ]]; then
    echo "stage_native.sh: --clean cannot be combined with staging options" >&2
    exit 2
  fi
  if [[ -d "$NATIVE_DIR" ]]; then
    find "$NATIVE_DIR" -mindepth 1 -maxdepth 1 ! -name 'README.md' -exec rm -rf {} +
  fi
  echo "Cleaned staged binaries under native/ (kept native/README.md)"
  exit 0
fi

if [[ -n "$PROFILE" && "$PROFILE" != "release" && "$PROFILE" != "debug" ]]; then
  echo "stage_native.sh: --profile must be 'release' or 'debug' (got: $PROFILE)" >&2
  exit 2
fi

if [[ "$DO_BUILD" -eq 1 && -n "$BINARY" ]]; then
  echo "stage_native.sh: --build and --binary cannot be combined" >&2
  exit 2
fi

if [[ -n "$TARGET" ]]; then
  validate_platform "$TARGET"
else
  TARGET="$(detect_host_platform)"
fi

if [[ "$DO_BUILD" -eq 1 ]]; then
  HOST_TARGET="$(detect_host_platform)"
  if [[ "$TARGET" != "$HOST_TARGET" ]]; then
    echo "stage_native.sh: --build only builds for host platform $HOST_TARGET (use --binary for $TARGET)" >&2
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
    echo "stage_native.sh: no built ghostless binary found under target/{release,debug}/ghostless." >&2
    echo "Run 'cargo build --locked --release -p ghostless-cmd' or pass --build." >&2
    exit 1
  fi
fi

if [[ ! -f "$SRC" || ! -s "$SRC" ]]; then
  echo "stage_native.sh: source binary is missing or empty: $SRC" >&2
  exit 1
fi

DEST_DIR="$NATIVE_DIR/$TARGET"
DEST="$DEST_DIR/ghostless"
mkdir -p "$DEST_DIR"
TMP="$(mktemp "$DEST_DIR/.ghostless-stage.XXXXXX")"
trap 'rm -f "$TMP"' EXIT
cp "$SRC" "$TMP"
chmod 0755 "$TMP"
mv -f "$TMP" "$DEST"
trap - EXIT

echo "Staged $SRC -> native/$TARGET/ghostless"
