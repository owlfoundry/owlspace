#!/usr/bin/env python3
"""Function-style tests for scripts/check_migrations.py."""

from __future__ import annotations

from collections.abc import Callable
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from check_migrations import BASELINE, MIGRATIONS, check_migrations, migration_versions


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


def test_published_baseline_allows_newer_files_and_rejects_changes() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        locked = directory / "20261207113000_core.sql"
        locked.write_bytes(b"SELECT 1;\n")
        manifest = directory / BASELINE
        manifest.write_text("{}")
        assert check_migrations(root) == 1
        manifest.write_text(json.dumps({locked.name: sha256(locked.read_bytes()).hexdigest()}))
        appended = directory / "20261208113000_appended.sql"
        appended.touch()
        assert check_migrations(root) == 2
        older = directory / "20261206113000_inserted.sql"
        older.touch()
        assert_value_error(lambda: check_migrations(root), "must be newer than base version")
        older.unlink()
        locked.write_bytes(b"SELECT 1;\r\n")
        assert_value_error(lambda: check_migrations(root), "published migration '20261207113000_core.sql' changed")
        locked.unlink()
        assert_value_error(lambda: check_migrations(root), "published migration '20261207113000_core.sql' is missing")
        manifest.write_text(json.dumps({locked.name: "not-a-digest"}))
        assert_value_error(lambda: check_migrations(root), "expected a map of migration filenames")


def test_published_digests_cannot_be_replaced_or_removed_with_the_sql() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        locked = directory / "20261207113000_core.sql"
        locked.write_bytes(b"SELECT 1;\n")
        manifest = directory / BASELINE
        published = {locked.name: sha256(locked.read_bytes()).hexdigest()}
        manifest.write_text(json.dumps(published))

        def git(*args: str) -> str:
            return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

        git("init", "--quiet")
        git("add", "--", str(MIGRATIONS))
        base_tree = git("write-tree")
        appended = directory / "20261208113000_appended.sql"
        appended.touch()
        manifest.write_text(json.dumps({**published, appended.name: sha256(b"").hexdigest()}))
        assert check_migrations(root, base_tree) == 2
        locked.write_bytes(b"SELECT 2;\n")
        manifest.write_text(json.dumps({locked.name: sha256(locked.read_bytes()).hexdigest()}))
        assert_value_error(lambda: check_migrations(root, base_tree), "cannot change or remove the published digest")
        manifest.unlink()
        assert_value_error(lambda: check_migrations(root, base_tree), "cannot change or remove the published digest")


def main() -> int:
    tests = (
        test_allows_forward_only_utc_names_and_readme,
        test_rejects_non_migrations_and_invalid_utc_timestamps,
        test_rejects_duplicate_versions,
        test_requires_new_versions_to_follow_the_git_base,
        test_rejects_non_file_entries,
        test_published_baseline_allows_newer_files_and_rejects_changes,
        test_published_digests_cannot_be_replaced_or_removed_with_the_sql,
    )
    for test in tests:
        test()
    print(f"ok: {len(tests)} migration validator tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
