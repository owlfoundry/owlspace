#!/usr/bin/env python3
"""Validate OwlSpace Conventional Commit PR titles.

Enforces the contract documented in CONTRIBUTING.md#commit-and-squash-titles:
  <type>(<scope>[+<scope>...])[!]: <summary>
"""

from __future__ import annotations

import argparse
import re
import sys

ALLOWED_TYPES = frozenset(
    {
        "feat",
        "fix",
        "docs",
        "refactor",
        "perf",
        "test",
        "build",
        "ci",
        "chore",
        "revert",
        "style",
    }
)

ALLOWED_SCOPES = frozenset(
    {
        "server",
        "cli",
        "types",
        "client",
        "web",
        "site",
        "worker",
        "spec",
        "docs",
        "repo",
        "all",
    }
)

TITLE_RE = re.compile(
    r"^(?P<type>[a-z]+)\((?P<scopes>[a-z]+(?:\+[a-z]+)*)\)(?P<breaking>!)?:\s(?P<summary>.+)$"
)


def validate_title(title: str) -> None:
    stripped = title.strip()
    if stripped != title:
        raise ValueError("title must not have leading or trailing whitespace")
    if "\n" in title or "\r" in title:
        raise ValueError("title must be a single line")

    match = TITLE_RE.match(title)
    if match is None:
        raise ValueError(
            "expected '<type>(<scope>[+<scope>...])[!]: <summary>' "
            f"(types: {', '.join(sorted(ALLOWED_TYPES))}; "
            f"scopes: {', '.join(sorted(ALLOWED_SCOPES))})"
        )

    commit_type = match.group("type")
    if commit_type not in ALLOWED_TYPES:
        raise ValueError(
            f"unknown type '{commit_type}'; allowed: {', '.join(sorted(ALLOWED_TYPES))}"
        )

    scopes = match.group("scopes").split("+")
    if len(set(scopes)) != len(scopes):
        raise ValueError(f"duplicate scope in '{match.group('scopes')}'")
    if "all" in scopes and len(scopes) > 1:
        raise ValueError("scope 'all' cannot be combined with other scopes")

    invalid_scopes = [scope for scope in scopes if scope not in ALLOWED_SCOPES]
    if invalid_scopes:
        raise ValueError(
            f"unknown scope(s) {', '.join(repr(s) for s in invalid_scopes)}; "
            f"allowed: {', '.join(sorted(ALLOWED_SCOPES))}"
        )

    summary = match.group("summary")
    if not summary or summary[0].isspace():
        raise ValueError("summary must start immediately after ': '")
    if not summary[0].islower():
        raise ValueError("summary must start with a lowercase letter")
    if summary.endswith("."):
        raise ValueError("summary must not end with a trailing period")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Validate an OwlSpace PR title.")
    parser.add_argument("title", help="Pull request title to validate")
    args = parser.parse_args(argv)
    try:
        validate_title(args.title)
    except ValueError as error:
        print(f"invalid pull request title: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
