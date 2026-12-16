#!/usr/bin/env python3
"""Validate SQLx Core migration names, append order, and published SHA-256 digests.

The required migrations/baseline-manifest.json maps each published SQL filename
in the locked prefix to its lowercase SHA-256 digest.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterable
from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys

MIGRATIONS = Path("crates/owlspace-server/migrations")
BASELINE = "baseline-manifest.json"
FILENAME = re.compile(r"([0-9]{14})_[a-z][a-z0-9_]*\.sql")


def migration_versions(names: Iterable[str]) -> dict[str, int]:
    versions: dict[str, int] = {}
    previous = 0
    for name in sorted(names):
        if name in {"README.md", BASELINE}:
            continue
        match = FILENAME.fullmatch(name)
        if not match:
            raise ValueError(f"{name!r}: expected YYYYMMDDHHMMSS_<snake_case>.sql")
        stamp = match[1]
        try:
            datetime(
                int(stamp[:4]), int(stamp[4:6]), int(stamp[6:8]),
                int(stamp[8:10]), int(stamp[10:12]), int(stamp[12:]),
                tzinfo=timezone.utc,
            )
        except ValueError as error:
            raise ValueError(f"{name!r}: invalid UTC timestamp ({error})") from error
        version = int(stamp)
        if version <= previous:
            raise ValueError(f"{name!r}: duplicate migration version {version:014d}")
        versions[name] = version
        previous = version
    return versions


def check_append_order(current: dict[str, int], base: dict[str, int]) -> None:
    highest = max(base.values(), default=0)
    for name in sorted(current.keys() - base.keys()):
        if current[name] <= highest:
            raise ValueError(f"new migration {name!r} must be newer than base version {highest:014d}")


def baseline_hashes(data: bytes) -> dict[str, str]:
    hashes = json.loads(data)
    if not isinstance(hashes, dict) or any(
        not FILENAME.fullmatch(name) or not isinstance(digest, str) or not re.fullmatch(r"[a-f0-9]{64}", digest)
        for name, digest in hashes.items()
    ):
        raise ValueError(f"{BASELINE}: expected a map of migration filenames to lowercase SHA-256 digests")
    return hashes


def check_baseline(directory: Path, current: dict[str, int], hashes: dict[str, str]) -> None:
    for name, expected in sorted(hashes.items()):
        if name not in current:
            raise ValueError(f"published migration {name!r} is missing")
        actual = sha256((directory / name).read_bytes()).hexdigest()
        if actual != expected:
            raise ValueError(f"published migration {name!r} changed (SHA-256 {actual}, expected {expected})")
    check_append_order(current, {name: current[name] for name in hashes})


def base_migrations(root: Path, ref: str) -> tuple[dict[str, int], dict[str, str]]:
    def git(*args: str) -> bytes:
        return subprocess.check_output(["git", *args], cwd=root, stderr=subprocess.PIPE)

    try:
        tree = git("rev-parse", "--verify", "--end-of-options", f"{ref}^{{tree}}").decode().strip()
        paths = git("ls-tree", "-z", "--name-only", tree, "--", f"{MIGRATIONS.as_posix()}/")
        names = {Path(path).name for path in paths.decode().split("\0") if path}
        baseline = baseline_hashes(git("show", f"{tree}:{MIGRATIONS / BASELINE}")) if BASELINE in names else {}
    except subprocess.CalledProcessError as error:
        raise ValueError(f"could not read migration history at base ref {ref!r}") from error
    return migration_versions(names), baseline


def check_migrations(root: Path, base_ref: str | None = None) -> int:
    directory = root / MIGRATIONS
    entries = list(directory.iterdir())
    for entry in entries:
        if entry.is_symlink() or not entry.is_file():
            raise ValueError(f"{entry.name!r}: expected a regular migration file")
    current = migration_versions(entry.name for entry in entries)
    manifest = directory / BASELINE
    if not manifest.exists():
        raise ValueError(f"{BASELINE}: the published baseline manifest is required")
    hashes = baseline_hashes(manifest.read_bytes())
    if not hashes:
        raise ValueError(f"{BASELINE}: the published baseline must not be empty")
    if base_ref is not None:
        base_versions, base_hashes = base_migrations(root, base_ref)
        for name, digest in base_hashes.items():
            if hashes.get(name) != digest:
                raise ValueError(f"cannot change or remove the published digest for {name!r} in {BASELINE}")
        check_append_order(current, base_versions)
    check_baseline(directory, current, hashes)
    if not current:
        raise ValueError("Core must include its baseline migration")
    return len(current)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base-ref", help="Git ref whose migration order and published digests must be preserved")
    parser.add_argument("--expect-count", type=int, help="require exactly this many migrations")
    args = parser.parse_args()
    try:
        count = check_migrations(Path(__file__).resolve().parents[1], args.base_ref)
        if args.expect_count is not None and count != args.expect_count:
            raise ValueError(f"expected {args.expect_count} migrations, found {count}")
    except (OSError, ValueError) as error:
        print(f"Core migrations: {error}", file=sys.stderr)
        return 1
    print(f"Core migrations: validated {count} file(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
