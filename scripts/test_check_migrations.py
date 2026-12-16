#!/usr/bin/env python3
"""Function-style tests for scripts/check_migrations.py."""

from __future__ import annotations

from collections.abc import Callable
from datetime import datetime, timedelta
from hashlib import sha256
import json
from pathlib import Path
import shutil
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
        published = "20261205113000_core_baseline.sql"
        (directory / published).touch()
        (directory / BASELINE).write_text(json.dumps({published: sha256(b"").hexdigest()}))
        (directory / "20261207113000_merged.sql").touch()
        git("add", "--", str(MIGRATIONS))
        base_tree = git("write-tree")

        (directory / "20261208113000_new.sql").touch()
        assert check_migrations(root, base_tree) == 3
        assert_value_error(lambda: check_migrations(root, "ref-does-not-exist"), "could not read migration history")

        (directory / "20261206113000_stale_branch.sql").touch()
        assert check_migrations(root) == 4
        assert_value_error(lambda: check_migrations(root, base_tree), "must be newer than base version 20261207113000")


def test_rejects_non_file_entries() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        (directory / "20261207113000_not_a_file.sql").mkdir()
        assert_value_error(lambda: check_migrations(root), "expected a regular migration file")


def test_baseline_manifest_is_required_and_nonempty() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        (directory / "20261207113000_core.sql").touch()
        assert_value_error(lambda: check_migrations(root), "published baseline manifest is required")
        (directory / BASELINE).write_text("{}")
        assert_value_error(lambda: check_migrations(root), "published baseline must not be empty")


def test_published_baseline_allows_newer_files_and_rejects_changes() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        directory.mkdir(parents=True)
        locked = directory / "20261207113000_core.sql"
        locked.write_bytes(b"SELECT 1;\n")
        manifest = directory / BASELINE
        manifest.write_text(json.dumps({locked.name: sha256(locked.read_bytes()).hexdigest()}))
        assert check_migrations(root) == 1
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
        assert_value_error(lambda: check_migrations(root, base_tree), "published baseline manifest is required")


def test_v010_baseline_locks_all_seven_release_migrations() -> None:
    with tempfile.TemporaryDirectory() as path:
        root = Path(path)
        directory = root / MIGRATIONS
        source = Path(__file__).resolve().parents[1] / MIGRATIONS
        shutil.copytree(source, directory)
        manifest = json.loads((directory / BASELINE).read_text(encoding="utf-8"))
        frozen = [f"202612150000{version:02d}" for version in range(1, 8)]
        locked = sorted(name for name in manifest if name.split("_", 1)[0] in frozen)
        assert [name.split("_", 1)[0] for name in locked] == frozen
        count = check_migrations(root)

        for name in locked:
            migration = directory / name
            original = migration.read_bytes()
            migration.write_bytes(original + b"\n-- Unexpected change\n")
            assert_value_error(lambda: check_migrations(root), f"published migration {name!r} changed")
            migration.write_bytes(original)

        inserted = directory / "20261215000000_inserted.sql"
        inserted.touch()
        assert_value_error(lambda: check_migrations(root), "must be newer than base version")
        inserted.unlink()

        last = max(file.name.split("_", 1)[0] for file in directory.glob("*.sql"))
        next_version = datetime.strptime(last, "%Y%m%d%H%M%S") + timedelta(seconds=1)
        (directory / f"{next_version:%Y%m%d%H%M%S}_appended.sql").touch()
        assert check_migrations(root) == count + 1


def main() -> int:
    tests = (
        test_allows_forward_only_utc_names_and_readme,
        test_rejects_non_migrations_and_invalid_utc_timestamps,
        test_rejects_duplicate_versions,
        test_requires_new_versions_to_follow_the_git_base,
        test_rejects_non_file_entries,
        test_baseline_manifest_is_required_and_nonempty,
        test_published_baseline_allows_newer_files_and_rejects_changes,
        test_published_digests_cannot_be_replaced_or_removed_with_the_sql,
        test_v010_baseline_locks_all_seven_release_migrations,
    )
    for test in tests:
        test()
    print(f"ok: {len(tests)} migration validator tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
