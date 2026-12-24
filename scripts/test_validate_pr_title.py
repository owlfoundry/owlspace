#!/usr/bin/env python3
"""Function-style tests for scripts/validate-pr-title.py."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import sys

SCRIPT_PATH = Path(__file__).resolve().parent / "validate-pr-title.py"
SPEC = importlib.util.spec_from_file_location("validate_pr_title", SCRIPT_PATH)
assert SPEC is not None and SPEC.loader is not None
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
validate_title = MODULE.validate_title


def assert_raises_value_error(title: str) -> None:
    try:
        validate_title(title)
    except ValueError:
        return
    raise AssertionError(f"expected ValueError for {title!r}, but it passed")


def test_accepts_valid_single_and_multi_scope_titles() -> None:
    valid_titles = [
        "feat(site): add multilingual landing page",
        "fix(server+worker): preserve earlier scheduler alarms",
        "feat(types+cli)!: require explicit workspace scope on card export",
        "chore(repo): add built-in skills and repository checks",
        "refactor(all): align crate workspace versions",
        "ci(site): enforce active preview count guardrail with warnings and cap",
    ]
    for title in valid_titles:
        validate_title(title)


def test_rejects_missing_or_invalid_type_and_scope() -> None:
    assert_raises_value_error("feat: missing scope")
    assert_raises_value_error("update(site): unknown type")
    assert_raises_value_error("feat(unknown): bad scope")
    assert_raises_value_error("feat(site+site): duplicate scope")
    assert_raises_value_error("chore(all+repo): combine all")


def test_rejects_bad_summary_formatting() -> None:
    assert_raises_value_error("feat(site): Capitalized summary")
    assert_raises_value_error("feat(site): trailing period.")
    assert_raises_value_error("feat(site):  double space")
    assert_raises_value_error(" feat(site): leading space")


def main() -> int:
    tests = [
        test_accepts_valid_single_and_multi_scope_titles,
        test_rejects_missing_or_invalid_type_and_scope,
        test_rejects_bad_summary_formatting,
    ]
    for test in tests:
        test()
    print(f"ok: {len(tests)} PR title validator tests passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
