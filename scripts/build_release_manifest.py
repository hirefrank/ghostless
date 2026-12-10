#!/usr/bin/env python3
"""Assemble the shared `latest.json` update manifest for a GitHub Release.

The manifest is consumed by `tauri-plugin-updater` on macOS and by
`ghostless update` on Linux (`docs/TAURI_PLAN.md` Section 7). Signatures are the
base64 minisign boxes written by `tauri build` / `tauri signer sign
--app-version <ver>` as `<asset>.sig`; the signed trusted comment must certify
the same version the manifest announces, so a tampered manifest cannot pair a
new version with an older artifact.

Used by `.github/workflows/release.yml`; also runnable by hand to inspect a
manifest before a release.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import json
import os
import pathlib
import tempfile
from datetime import UTC, datetime
from urllib.parse import quote

UNSIGNED_PLACEHOLDER = "PLACEHOLDER_UNSIGNED"
TRUSTED_COMMENT_PREFIX = "trusted comment:"


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Build the shared latest.json release manifest.")
    parser.add_argument("--version", required=True, help="Release version (no leading v).")
    parser.add_argument("--tag", required=True, help="Git tag the assets are attached to.")
    parser.add_argument("--repo", required=True, help="GitHub repository as owner/name.")
    parser.add_argument(
        "--artifacts-dir",
        required=True,
        help="Directory containing the release assets and their .sig files.",
    )
    parser.add_argument(
        "--platform",
        action="append",
        default=[],
        metavar="KEY:ASSET",
        help="Manifest platform key and asset file name (repeatable).",
    )
    parser.add_argument("--notes", help="Optional release notes stored in the manifest.")
    parser.add_argument(
        "--pub-date",
        help="UTC ISO-8601 timestamp (default: current time).",
    )
    parser.add_argument(
        "--allow-unsigned",
        action="store_true",
        help=(
            "Record PLACEHOLDER_UNSIGNED for assets without a .sig instead of "
            "failing. Used only when signing secrets are absent."
        ),
    )
    parser.add_argument("--out", required=True, help="Manifest output path.")
    return parser.parse_args()


def parse_platform(spec: str) -> tuple[str, str]:
    key, separator, asset = spec.partition(":")
    if not separator or not key or not asset:
        raise SystemExit(f"invalid --platform {spec!r}: expected KEY:ASSET")
    if "/" in asset or "\\" in asset or asset in {".", ".."}:
        raise SystemExit(f"invalid --platform {spec!r}: ASSET must be a file name")
    return key, asset


def read_signed_version(sig_path: pathlib.Path) -> str:
    # Tauri writes a single base64 line, but tolerate wrapped or padded files.
    raw = "".join(sig_path.read_text(encoding="utf-8").split())
    try:
        decoded = base64.b64decode(raw, validate=True).decode("utf-8")
    except (binascii.Error, UnicodeDecodeError) as exc:
        raise SystemExit(f"{sig_path}: not a base64 minisign signature ({exc})") from exc

    trusted = [line for line in decoded.splitlines() if line.startswith(TRUSTED_COMMENT_PREFIX)]
    if len(trusted) != 1:
        raise SystemExit(f"{sig_path}: expected exactly one minisign trusted comment")

    fields: dict[str, str] = {}
    for part in trusted[0][len(TRUSTED_COMMENT_PREFIX) :].strip().split("\t"):
        name, separator, value = part.partition(":")
        if separator:
            fields[name.strip()] = value.strip()

    signed_version = fields.get("version")
    if not signed_version:
        raise SystemExit(
            f"{sig_path}: trusted comment has no version: field (sign with `tauri signer sign --app-version <version>`)"
        )
    return signed_version


def build_manifest(args: argparse.Namespace) -> dict[str, object]:
    artifacts_dir = pathlib.Path(args.artifacts_dir)
    platforms: dict[str, dict[str, str]] = {}

    for spec in args.platform:
        key, asset = parse_platform(spec)
        if key in platforms:
            raise SystemExit(f"duplicate --platform key: {key}")

        artifact = artifacts_dir / asset
        if not artifact.is_file():
            raise SystemExit(f"missing release artifact: {artifact}")

        sig_path = artifact.with_name(f"{artifact.name}.sig")
        if sig_path.is_file():
            signed_version = read_signed_version(sig_path)
            if signed_version != args.version:
                raise SystemExit(
                    f"{sig_path}: signature certifies version {signed_version}, "
                    f"but the manifest announces {args.version}"
                )
            signature = "".join(sig_path.read_text(encoding="utf-8").split())
        elif args.allow_unsigned:
            signature = UNSIGNED_PLACEHOLDER
        else:
            raise SystemExit(
                f"missing signature for {artifact}; pass --allow-unsigned only "
                "when signing secrets are intentionally absent"
            )

        platforms[key] = {
            "signature": signature,
            "url": (
                f"https://github.com/{args.repo}/releases/download/{quote(args.tag, safe='')}/{quote(asset, safe='')}"
            ),
        }

    if not platforms:
        raise SystemExit("no --platform entries were provided")

    manifest: dict[str, object] = {
        "version": args.version,
        "pub_date": args.pub_date or datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": {key: platforms[key] for key in sorted(platforms)},
    }
    if args.notes:
        manifest["notes"] = args.notes
    return manifest


def write_atomic(path: pathlib.Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}-", dir=str(path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(text)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_name, path)
    except BaseException:
        pathlib.Path(tmp_name).unlink(missing_ok=True)
        raise


def main() -> int:
    args = parse_args()
    manifest = build_manifest(args)
    write_atomic(pathlib.Path(args.out), json.dumps(manifest, indent=2) + "\n")
    platforms = ", ".join(key for key, _ in map(parse_platform, args.platform))
    print(f"Wrote {args.out} ({platforms})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
