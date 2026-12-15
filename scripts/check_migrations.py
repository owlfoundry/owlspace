#!/usr/bin/env python3
"""Validate SQLx Core migration filenames and optionally check append order against Git."""

from __future__ import annotations

import argparse
from collections.abc import Iterable
from datetime import datetime, timezone
from pathlib import Path
import re
import subprocess
import sys

MIGRATIONS = Path("crates/owlspace-server/migrations")
FILENAME = re.compile(r"([0-9]{14})_[a-z][a-z0-9_]*\.sql")


def migration_versions(names: Iterable[str]) -> dict[str, int]:
    versions: dict[str, int] = {}
    previous = 0
    for name in sorted(names):
        if name == "README.md":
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


def base_migrations(root: Path, ref: str) -> dict[str, int]:
    def git(*args: str) -> bytes:
        return subprocess.check_output(["git", *args], cwd=root, stderr=subprocess.PIPE)

    try:
        tree = git("rev-parse", "--verify", "--end-of-options", f"{ref}^{{tree}}").decode().strip()
        paths = git("ls-tree", "-z", "--name-only", tree, "--", f"{MIGRATIONS.as_posix()}/")
    except subprocess.CalledProcessError as error:
        raise ValueError(f"could not read migration history at base ref {ref!r}") from error
    return migration_versions(Path(path).name for path in paths.decode().split("\0") if path)


def check_migrations(root: Path, base_ref: str | None = None) -> int:
    directory = root / MIGRATIONS
    entries = list(directory.iterdir())
    for entry in entries:
        if entry.is_symlink() or not entry.is_file():
            raise ValueError(f"{entry.name!r}: expected a regular migration file")
    current = migration_versions(entry.name for entry in entries)
    if not current:
        raise ValueError("Core must include its baseline migration")
    if base_ref is not None:
        check_append_order(current, base_migrations(root, base_ref))
    return len(current)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base-ref", help="Git ref whose highest migration must precede every new file")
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
