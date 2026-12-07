#!/usr/bin/env python3
"""Function-style tests for scripts/check_migrations.py."""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path
import subprocess
import sys
import tempfile

from check_migrations import MIGRATIONS, check_migrations, migration_versions


def assert_value_error(action: Callable[[], object], expected: str) -> None:
    try:
        action()
    except ValueError as error:
        assert expected in str(error), error
        return
    raise AssertionError(f"expected {expected!r} error")


def test_allows_forward_only_utc_names_and_readme() -> None:
    files = ["20261207113000_core_baseline.sql", "README.md", "20240229123059_valid_leap_day.sql"]
    assert list(migration_versions(files).values()) == [20240229123059, 20261207113000]


def test_rejects_non_migrations_and_invalid_utc_timestamps() -> None:
    for name in ("0001_initial.sql", "notes.txt", "20261207113000_a.down.sql", "20261207113000_Upper.sql", "20261207113000_9.sql"):
        assert_value_error(lambda: migration_versions([name]), "expected")
    for stamp in ("00001207113000", "20230229010101", "20261307113000", "20261200113000",
                  "20261207243000", "20261207116000", "20261207113060"):
        assert_value_error(lambda: migration_versions([f"{stamp}_invalid.sql"]), "invalid UTC")


def test_rejects_duplicate_versions() -> None:
    assert_value_error(
        lambda: migration_versions(["20261207113000_a.sql", "20261207113000_b.sql"]),
        "duplicate migration version",
    )


def test_requires_new_versions_to_follow_the_git_base() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)

        def git(*args: str) -> str:
            return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

        git("init", "--quiet")
        (directory / "20261207113000_core_baseline.sql").touch()
        git("add", "--", str(MIGRATIONS))
        base_tree = git("write-tree")

        (directory / "20261208113000_new.sql").touch()
        assert check_migrations(root, base_tree) == 2
        assert_value_error(lambda: check_migrations(root, "ref-does-not-exist"), "could not read migration history")

        (directory / "20261206113000_stale_branch.sql").touch()
        assert check_migrations(root) == 3
        assert_value_error(lambda: check_migrations(root, base_tree), "must be newer than base version 20261207113000")


def test_rejects_non_file_entries() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        (directory / "20261207113000_not_a_file.sql").mkdir()
        assert_value_error(lambda: check_migrations(root), "expected a regular migration file")


def main() -> int:
    tests = (
        test_allows_forward_only_utc_names_and_readme,
        test_rejects_non_migrations_and_invalid_utc_timestamps,
        test_rejects_duplicate_versions,
        test_requires_new_versions_to_follow_the_git_base,
        test_rejects_non_file_entries,
    )
    for test in tests:
        test()
    print(f"ok: {len(tests)} migration validator tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
