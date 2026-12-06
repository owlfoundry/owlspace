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


def assert_raises_value_error(title: str, expected_fragment: str) -> None:
    try:
        validate_title(title)
    except ValueError as error:
        assert expected_fragment in str(error), (
            f"expected {expected_fragment!r} in error {str(error)!r} for {title!r}"
        )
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
    assert_raises_value_error("feat: missing scope", "expected")
    assert_raises_value_error("update(site): unknown type", "unknown type")
    assert_raises_value_error("feat(unknown): bad scope", "unknown scope")
    assert_raises_value_error("feat(site+site): duplicate scope", "duplicate scope")
    assert_raises_value_error("chore(all+repo): combine all", "scope 'all'")


def test_rejects_bad_summary_formatting() -> None:
    assert_raises_value_error("feat(site): Capitalized summary", "lowercase")
    assert_raises_value_error("feat(site): trailing period.", "trailing period")
    assert_raises_value_error("feat(site):  double space", "start immediately")
    assert_raises_value_error(" feat(site): leading space", "whitespace")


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
