#!/usr/bin/env python3
"""Check relative file links and Markdown heading anchors in the repository."""

from __future__ import annotations

import html
import os
import re
import subprocess
import unicodedata
from functools import cache
from pathlib import Path
from urllib.parse import unquote, urlsplit

FENCE = re.compile(r"^ {0,3}(?P<marker>`{3,}|~{3,})(?P<info>.*)$")
ATX_HEADING = re.compile(r"^ {0,3}#{1,6}(?:[ \t]+|$)(?P<title>.*)$")
SETEXT_UNDERLINE = re.compile(r"^ {0,3}(?:=+|-+)[ \t]*$")
LABEL = r"(?P<label>(?:\\.|[^\[\]\\\n]|\[[^\[\]\n]*\])*)"
DESTINATION = r"(?P<target><[^>\n]*>|(?:\\.|\([^()\s]*\)|[^()\s\\])*)"
CODE_SPAN = r"(?P<code>`+)(?P<literal>.+?)(?P=code)(?!`)"
INLINE_TOKENS = re.compile(
    rf"{CODE_SPAN}|!?\[{LABEL}\]\([ \t]*{DESTINATION}"
    r"(?:[ \t]+(?:\"[^\"\n]*\"|'[^'\n]*'|\([^()\n]*\)))?[ \t]*\)"
)
REFERENCE_LINK = re.compile(rf"^ {{0,3}}\[{LABEL}\]:[ \t]*{DESTINATION}")
REFERENCE_LABEL = re.compile(rf"!?\[{LABEL}\]\[[^\]\n]*\]")
INLINE_MARKUP = re.compile(
    rf"{CODE_SPAN}"
    r"|(?<!\w)(?P<emphasis>_{1,3})(?=\S)(?P<emphasized>.+?)(?<=\S)(?P=emphasis)(?!\w)"
    r"|</?[A-Za-z][^>]*>"
)


def markdown_files(repository: Path) -> list[Path]:
    names = subprocess.check_output(
        [
            "git",
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            "*.md",
        ],
        cwd=repository,
    )
    paths = {repository / os.fsdecode(name) for name in names.split(b"\0") if name}
    return sorted(path for path in paths if path.is_file())


@cache
def markdown_lines(path: Path) -> list[str]:
    lines = []
    fence = ""
    for line in path.read_text(encoding="utf-8").splitlines():
        match = FENCE.match(line)
        if fence:
            if match:
                marker, info = match.group("marker", "info")
                if (
                    marker[0] == fence[0]
                    and len(marker) >= len(fence)
                    and not info.strip()
                ):
                    fence = ""
            lines.append("")
        elif match and (match["marker"][0] == "~" or "`" not in match["info"]):
            fence = match["marker"]
            lines.append("")
        else:
            lines.append(line)
    return lines


def heading_slug(title: str) -> str:
    title = INLINE_TOKENS.sub(lambda match: match["label"] or match[0], title)
    title = REFERENCE_LABEL.sub(r"\g<label>", title)
    title = INLINE_MARKUP.sub(
        lambda match: match["literal"] or match["emphasized"] or "", title
    )
    title = html.unescape(title).strip().lower()
    return "".join(
        "-" if char == " " else char
        for char in title
        if char in " -_" or char.isalnum() or unicodedata.category(char).startswith("M")
    )


@cache
def heading_anchors(path: Path) -> set[str]:
    anchors: set[str] = set()
    previous = ""
    for line in markdown_lines(path):
        if match := ATX_HEADING.match(line):
            title = re.sub(r"(?:^|[ \t]+)#+[ \t]*$", "", match["title"])
        elif previous and SETEXT_UNDERLINE.fullmatch(line):
            title = previous.strip()
        else:
            previous = line if line.strip() else ""
            continue
        previous = ""
        slug = heading_slug(title)
        anchor = slug
        suffix = 1
        while anchor in anchors:
            anchor = f"{slug}-{suffix}"
            suffix += 1
        anchors.add(anchor)
    return anchors


def check_target(source: Path, target: str) -> str | None:
    target = target.removeprefix("<").removesuffix(">")
    target = re.sub(r"\\([^\w\s])", r"\1", target)
    if not target or target.lower().startswith(("/", "http://", "https://", "mailto:")):
        return None
    parsed = urlsplit(target)
    if parsed.scheme or parsed.netloc:
        return None
    path = source.parent / unquote(parsed.path) if parsed.path else source
    if not path.exists():
        return f"missing link target {target!r}"
    if (
        parsed.fragment
        and path.is_file()
        and path.suffix.lower() == ".md"
        and unquote(parsed.fragment) not in heading_anchors(path.resolve())
    ):
        return f"missing heading anchor {target!r}"
    return None


def main() -> int:
    repository = Path(
        subprocess.check_output(
            ["git", "rev-parse", "--show-toplevel"], text=True
        ).strip()
    )
    files = markdown_files(repository)
    failures = []
    for source in files:
        for number, line in enumerate(markdown_lines(source), 1):
            for match in (
                *INLINE_TOKENS.finditer(line),
                *REFERENCE_LINK.finditer(line),
            ):
                target = match["target"]
                if target and (error := check_target(source, target)):
                    failures.append(
                        f"{source.relative_to(repository)}:{number}: {error}"
                    )

    if failures:
        print("\n".join(failures))
        return 1
    print(
        f"Validated relative links and heading anchors in {len(files)} Markdown files"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
