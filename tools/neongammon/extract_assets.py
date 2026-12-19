#!/usr/bin/env python3
"""Verify the pinned NeonGammon release wheel SHA-256 and extract its assets."""

from __future__ import annotations

import argparse
import hashlib
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

ASSET_PREFIX = "neongammon/_assets/"
DEFAULT_MANIFEST = Path(__file__).resolve().parent / "wheel-macos-arm64.sha256"


def parse_manifest(manifest_path: Path) -> tuple[str, str]:
    entries: list[tuple[str, str]] = []
    for raw in manifest_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) != 2 or len(parts[0]) != 64:
            raise ValueError(f"Invalid manifest entry in {manifest_path}: {raw!r}")
        entries.append((parts[0].lower(), parts[1]))
    if len(entries) != 1:
        raise ValueError(f"Expected exactly 1 wheel entry in {manifest_path}, found {len(entries)}")
    return entries[0]


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def extract_assets(manifest_path: Path, wheel_path: Path, output_dir: Path) -> int:
    expected_sha, expected_name = parse_manifest(manifest_path)
    if wheel_path.name != expected_name:
        raise ValueError(
            f"Expected wheel {expected_name}, got {wheel_path.name}"
        )
    if not wheel_path.is_file():
        raise FileNotFoundError(f"Wheel not found: {wheel_path}")
    actual_sha = sha256_file(wheel_path)
    if actual_sha != expected_sha:
        raise ValueError(
            f"SHA-256 mismatch for {wheel_path.name}: expected {expected_sha}, got {actual_sha}"
        )

    output_dir.parent.mkdir(parents=True, exist_ok=True)
    staging = Path(tempfile.mkdtemp(prefix=".neongammon-assets-", dir=output_dir.parent))
    extracted = 0
    try:
        with zipfile.ZipFile(wheel_path, "r") as zf:
            for info in zf.infolist():
                if info.is_dir() or not info.filename.startswith(ASSET_PREFIX):
                    continue
                rel = Path(info.filename[len(ASSET_PREFIX):])
                if rel.is_absolute() or ".." in rel.parts or not rel.parts:
                    raise ValueError(f"Unsafe archive path in wheel: {info.filename!r}")
                # Reject symlinks encoded in Unix zip mode bits.
                if ((info.external_attr >> 16) & 0o170000) == 0o120000:
                    raise ValueError(f"Refusing symlink entry in wheel: {info.filename!r}")
                dest = staging / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                with zf.open(info, "r") as src, dest.open("wb") as dst:
                    shutil.copyfileobj(src, dst)
                extracted += 1
        if extracted == 0:
            raise ValueError(f"Wheel {wheel_path.name} contained no files under {ASSET_PREFIX}")
        shutil.copy2(manifest_path, staging / "verified-manifest")
        if output_dir.exists():
            shutil.rmtree(output_dir)
        staging.rename(output_dir)
        return extracted
    except BaseException:
        shutil.rmtree(staging, ignore_errors=True)
        raise


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify the pinned NeonGammon wheel SHA-256 and extract neongammon/_assets/*."
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        default=DEFAULT_MANIFEST,
        help="Path to wheel-macos-arm64.sha256",
    )
    parser.add_argument(
        "--wheel",
        type=Path,
        required=True,
        help="Path to the downloaded NeonGammon .whl file",
    )
    parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="Destination directory for extracted assets (e.g. local-data/neongammon-6.0.0/assets)",
    )
    args = parser.parse_args(argv)
    try:
        count = extract_assets(args.manifest, args.wheel, args.output)
    except Exception as exc:  # noqa: BLE001
        print(f"Error: {exc}", file=sys.stderr)
        return 1
    print(f"Extracted {count} verified NeonGammon asset files to {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
