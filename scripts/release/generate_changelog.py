#!/usr/bin/env python3
"""Generate structured GitHub Release notes from Git history and PR labels."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from collections.abc import Iterable, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any

from prepare_release import RELEASE_VERSION_RE, validate_release_version

SECTION_ORDER: tuple[str, ...] = (
    "Breaking Changes",
    "Features",
    "Bug Fixes",
    "Performance",
    "Documentation",
    "Other Changes",
)

LABEL_PRIORITY: tuple[tuple[str, str], ...] = (
    ("enhancement", "Features"),
    ("bug", "Bug Fixes"),
    ("documentation", "Documentation"),
)

SKIP_LABELS = frozenset({"chore", "skip-changelog"})

TYPE_TO_SECTION: dict[str, str] = {
    "feat": "Features",
    "fix": "Bug Fixes",
    "revert": "Bug Fixes",
    "perf": "Performance",
    "docs": "Documentation",
}

OMITTED_TYPES = frozenset({"chore", "refactor", "test", "ci", "build", "style"})

CONVENTIONAL_RE = re.compile(
    r"^(?P<type>[a-z]+)(?:\((?P<scope>[^\r\n()]+)\))?(?P<breaking>!)?:\s+(?P<summary>\S[^\r\n]*)$"
)
PR_SUFFIX_RE = re.compile(r"\s+\(#(?P<pr>[1-9][0-9]*)\)$")
MERGE_PR_RE = re.compile(r"^Merge pull request #(?P<pr>[1-9][0-9]*)\b")
BREAKING_FOOTER_RE = re.compile(r"(?:^|\n)BREAKING[ -]CHANGE:\s*\S")


class ChangelogError(RuntimeError):
    """Raised when release notes cannot be assembled."""


@dataclass(frozen=True)
class ReleaseChange:
    commit: str
    subject: str
    body: str = ""
    labels: tuple[str, ...] = ()
    pr_title: str | None = None
    authors: tuple[str, ...] = ()
    reviewers: tuple[str, ...] = ()

    @property
    def pull_request(self) -> int | None:
        match = PR_SUFFIX_RE.search(self.subject) or MERGE_PR_RE.match(self.subject)
        return int(match.group("pr")) if match else None


def _unique_logins(logins: Iterable[str]) -> tuple[str, ...]:
    seen: dict[str, str] = {}
    for login in logins:
        cleaned = login.strip().lstrip("@")
        if cleaned:
            seen.setdefault(cleaned.casefold(), cleaned)
    return tuple(sorted(seen.values(), key=str.casefold))


def _version_sort_key(version: str) -> tuple[int, int, int, int, int]:
    match = RELEASE_VERSION_RE.fullmatch(version)
    if match is None:
        raise ChangelogError(f"invalid release version: {version}")
    major, minor, patch = (int(part) for part in match.group("core").split("."))
    rc = match.group("rc")
    if rc is None:
        return (major, minor, patch, 1, 0)
    return (major, minor, patch, 0, int(rc))


def select_previous_tag(
    version: str,
    merged_tags: Sequence[str],
) -> str | None:
    """Select the previous release tag matching the current release channel.

    Stable releases compare against the latest earlier stable release.
    Release candidates compare against an earlier RC for the same core version,
    or otherwise the latest earlier stable release.
    """
    _, is_prerelease = validate_release_version(version)
    target_key = _version_sort_key(version)
    target_core = version.split("-rc.", 1)[0]
    current_tag = f"v{version}"

    candidates: list[tuple[tuple[int, int, int, int, int], str]] = []
    for tag in merged_tags:
        if tag == current_tag or not tag.startswith("v"):
            continue
        candidate_version = tag.removeprefix("v")
        match = RELEASE_VERSION_RE.fullmatch(candidate_version)
        if match is None:
            continue
        key = _version_sort_key(candidate_version)
        if key >= target_key:
            continue
        candidate_is_rc = match.group("rc") is not None
        if not is_prerelease:
            if candidate_is_rc:
                continue
            candidates.append((key, tag))
        else:
            if not candidate_is_rc or match.group("core") == target_core:
                candidates.append((key, tag))

    if not candidates:
        return None
    candidates.sort(key=lambda item: item[0], reverse=True)
    return candidates[0][1]


def _git(*args: str, cwd: Path) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=cwd,
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    if result.returncode != 0:
        raise ChangelogError(result.stderr.strip() or f"git {' '.join(args)} failed")
    return result.stdout


def discover_previous_tag(version: str, reference: str, cwd: Path) -> str | None:
    tags = _git("tag", "--merged", reference, "--list", "v*", cwd=cwd).splitlines()
    return select_previous_tag(version, tags)


def collect_commits(reference: str, previous_tag: str | None, cwd: Path) -> list[ReleaseChange]:
    rev_range = f"{previous_tag}..{reference}" if previous_tag else reference
    raw = _git(
        "log",
        "--first-parent",
        "--format=%H%x00%s%x00%b%x00",
        rev_range,
        cwd=cwd,
    )
    if not raw:
        return []
    parts = raw.split("\0")
    changes: list[ReleaseChange] = []
    for index in range(0, len(parts) - 2, 3):
        commit = parts[index].strip()
        subject = parts[index + 1].strip()
        body = parts[index + 2].strip()
        if commit and subject:
            changes.append(ReleaseChange(commit=commit, subject=subject, body=body))
    return changes


def _gh_json(command: list[str]) -> Any:
    result = subprocess.run(
        command,
        check=True,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=60,
    )
    return json.loads(result.stdout)


def enrich_with_github(changes: Sequence[ReleaseChange], repository: str) -> list[ReleaseChange]:
    cache: dict[int, tuple[str, tuple[str, ...], tuple[str, ...], tuple[str, ...]]] = {}
    enriched: list[ReleaseChange] = []
    for change in changes:
        pr_number = change.pull_request
        if pr_number is None:
            enriched.append(change)
            continue
        if pr_number not in cache:
            try:
                details = _gh_json(
                    [
                        "gh",
                        "pr",
                        "view",
                        str(pr_number),
                        "--repo",
                        repository,
                        "--json",
                        "title,labels,author,reviews",
                    ]
                )
                title = str(details.get("title") or "").strip()
                labels = tuple(
                    str(item["name"])
                    for item in details.get("labels", [])
                    if isinstance(item, dict) and item.get("name")
                )
                author_obj = details.get("author")
                authors = _unique_logins(
                    [author_obj["login"]]
                    if isinstance(author_obj, dict) and author_obj.get("login")
                    else []
                )
                reviewers = _unique_logins(
                    review["author"]["login"]
                    for review in details.get("reviews", [])
                    if isinstance(review, dict)
                    and review.get("state") != "PENDING"
                    and isinstance(review.get("author"), dict)
                    and review["author"].get("login")
                )
                cache[pr_number] = (title, labels, authors, reviewers)
            except (OSError, subprocess.SubprocessError, ValueError, KeyError, TypeError) as err:
                raise ChangelogError(
                    f"failed to load GitHub metadata for PR #{pr_number}: {err}"
                ) from err
        title, labels, authors, reviewers = cache[pr_number]
        enriched.append(
            replace(
                change,
                pr_title=title or None,
                labels=labels,
                authors=authors,
                reviewers=reviewers,
            )
        )
    return enriched


def classify_change(change: ReleaseChange) -> tuple[str | None, str | None, str]:
    """Return (section, scope, clean_summary). section=None means omit from notes."""
    raw_title = (change.pr_title or change.subject).strip()
    raw_title = PR_SUFFIX_RE.sub("", raw_title).strip()
    match = CONVENTIONAL_RE.match(raw_title)

    commit_type = match.group("type") if match else None
    scope = match.group("scope") if match else None
    summary = match.group("summary") if match else raw_title
    summary = summary[0].upper() + summary[1:] if summary else raw_title

    label_set = {label.casefold() for label in change.labels}
    is_breaking = (
        "breaking-change" in label_set
        or bool(match and match.group("breaking"))
        or bool(BREAKING_FOOTER_RE.search(change.body))
    )
    if is_breaking:
        return ("Breaking Changes", scope, summary)

    if label_set.intersection(SKIP_LABELS):
        return (None, scope, summary)

    for label, section in LABEL_PRIORITY:
        if label in label_set:
            if label == "enhancement" and commit_type == "perf":
                return ("Performance", scope, summary)
            return (section, scope, summary)

    if commit_type in TYPE_TO_SECTION:
        return (TYPE_TO_SECTION[commit_type], scope, summary)
    if commit_type in OMITTED_TYPES:
        return (None, scope, summary)

    return ("Other Changes", scope, summary)


def _format_entry(
    change: ReleaseChange,
    scope: str | None,
    summary: str,
    repository_url: str,
) -> str:
    prefix = f"**{scope}**: " if scope and scope != "all" else ""
    line = f"- {prefix}{summary}"
    if change.pull_request is not None:
        line += f" ([#{change.pull_request}]({repository_url}/pull/{change.pull_request}))"
    else:
        short_sha = change.commit[:7]
        line += f" ([`{short_sha}`]({repository_url}/commit/{change.commit}))"
    credits: list[str] = []
    if change.authors:
        credits.append("by " + ", ".join(f"@{login}" for login in change.authors))
    extra_reviewers = [
        login
        for login in change.reviewers
        if login.casefold() not in {author.casefold() for author in change.authors}
    ]
    if extra_reviewers:
        credits.append("reviewed by " + ", ".join(f"@{login}" for login in extra_reviewers))
    if credits:
        line += " (" + "; ".join(credits) + ")"
    return line


def render_release_notes(
    *,
    version: str,
    changes: Sequence[ReleaseChange],
    previous_tag: str | None,
    repository_url: str = "https://github.com/owlfoundry/owlspace",
    actor: str | None = None,
    curated_notes: str | None = None,
) -> str:
    validate_release_version(version)
    tag = f"v{version}"

    grouped: dict[str, list[str]] = defaultdict(list)
    contributor_logins: list[str] = []

    for change in changes:
        section, scope, summary = classify_change(change)
        if section is None:
            continue
        grouped[section].append(_format_entry(change, scope, summary, repository_url))
        contributor_logins.extend(change.authors)
        contributor_logins.extend(change.reviewers)

    blocks: list[str] = []
    cleaned_actor = actor.strip().lstrip("@") if actor else ""
    if cleaned_actor:
        blocks.append(f"Release initiated by @{cleaned_actor}.")
        contributor_logins.append(cleaned_actor)

    if curated_notes and curated_notes.strip():
        blocks.append(curated_notes.strip())
    elif previous_tag is None:
        blocks.append("Initial release of OwlSpace.")

    for section in SECTION_ORDER:
        items = grouped.get(section)
        if items:
            blocks.append(f"## {section}\n\n" + "\n".join(items))

    if not grouped and previous_tag is not None:
        blocks.append("No user-facing changes since the previous release.")

    contributors = _unique_logins(contributor_logins)
    if contributors:
        blocks.append(
            "## Contributors\n\n" + ", ".join(f"@{login}" for login in contributors)
        )

    if previous_tag:
        compare_url = f"{repository_url}/compare/{previous_tag}...{tag}"
    else:
        compare_url = f"{repository_url}/commits/{tag}"
    blocks.append(f"**Full Changelog**: {compare_url}")
    return "\n\n".join(blocks) + "\n"


def _load_curated_notes(root: Path, version: str) -> str | None:
    for candidate in (
        root / ".github/release-notes" / f"v{version}.md",
        root / ".github/release-notes" / f"{version}.md",
    ):
        if candidate.is_file():
            return candidate.read_text(encoding="utf-8")
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate OwlSpace release notes.")
    parser.add_argument("--version", required=True, help="Release SemVer without leading 'v'")
    parser.add_argument("--ref", default="HEAD", help="Git revision to inspect")
    parser.add_argument("--root", type=Path, default=Path("."), help="Repository root directory")
    parser.add_argument(
        "--github-repo",
        default=os.environ.get("GITHUB_REPOSITORY", ""),
        help="GitHub owner/repo for live PR label enrichment (omit with --offline)",
    )
    parser.add_argument(
        "--offline",
        action="store_true",
        help="Skip GitHub API lookups and rely solely on Git commit messages",
    )
    parser.add_argument(
        "--actor",
        default=os.environ.get("GITHUB_ACTOR", ""),
        help="GitHub username that initiated the release",
    )
    parser.add_argument("--output", type=Path, help="Output file path (prints to stdout if omitted)")
    args = parser.parse_args(argv)

    try:
        validate_release_version(args.version)
        prev_tag = discover_previous_tag(args.version, args.ref, args.root)
        commits = collect_commits(args.ref, prev_tag, args.root)
        repo = args.github_repo.strip()
        if repo and not args.offline:
            commits = enrich_with_github(commits, repo)
        repo_url = f"https://github.com/{repo}" if repo else "https://github.com/owlfoundry/owlspace"
        notes = render_release_notes(
            version=args.version,
            changes=commits,
            previous_tag=prev_tag,
            repository_url=repo_url,
            actor=args.actor or None,
            curated_notes=_load_curated_notes(args.root, args.version),
        )
        if args.output is not None:
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_text(notes, encoding="utf-8")
        else:
            sys.stdout.write(notes)
    except ChangelogError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
