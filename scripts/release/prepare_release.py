#!/usr/bin/env python3
"""Validate and apply OwlSpace release versions in ephemeral release checkouts."""

from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

CARGO_DEV_VERSION = "0.0.0-dev"

NUMERIC_ID = r"(?:0|[1-9][0-9]*)"
RC_ID = r"[1-9][0-9]*"
RELEASE_VERSION_RE = re.compile(
    rf"^(?P<core>{NUMERIC_ID}\.{NUMERIC_ID}\.{NUMERIC_ID})(?:-rc\.(?P<rc>{RC_ID}))?$"
)

CRATE_MANIFESTS: dict[str, str] = {
    "owlspace-types": "crates/owlspace-types/Cargo.toml",
    "owlspace-client": "crates/owlspace-client/Cargo.toml",
    "owlspace-cli": "crates/owlspace-cli/Cargo.toml",
    "owlspace-server": "crates/owlspace-server/Cargo.toml",
}

INTERNAL_DEPENDENCIES: tuple[tuple[str, str], ...] = (
    ("crates/owlspace-client/Cargo.toml", "owlspace-types"),
    ("crates/owlspace-cli/Cargo.toml", "owlspace-client"),
    ("crates/owlspace-cli/Cargo.toml", "owlspace-types"),
    ("crates/owlspace-server/Cargo.toml", "owlspace-types"),
)


class PrepareError(RuntimeError):
    """Raised when release metadata cannot be validated or updated safely."""


@dataclass(frozen=True)
class ReleaseRef:
    version: str
    tag: str
    is_prerelease: bool
    ref_type: str
    release_branch: str | None


def validate_release_version(version: str) -> tuple[str, bool]:
    match = RELEASE_VERSION_RE.fullmatch(version)
    if match is None:
        raise PrepareError(
            f"invalid release version {version!r}; expected X.Y.Z or X.Y.Z-rc.N (N >= 1)"
        )
    return version, match.group("rc") is not None


def parse_release_ref(ref_type: str, ref_name: str) -> ReleaseRef:
    if ref_type == "branch":
        prefix = "release/v"
        if not ref_name.startswith(prefix):
            raise PrepareError(
                f"release branch must start with {prefix!r}, got {ref_name!r}"
            )
        raw_version = ref_name.removeprefix(prefix)
        version, is_prerelease = validate_release_version(raw_version)
        return ReleaseRef(
            version=version,
            tag=f"v{version}",
            is_prerelease=is_prerelease,
            ref_type="branch",
            release_branch=ref_name,
        )
    if ref_type == "tag":
        prefix = "v"
        if not ref_name.startswith(prefix):
            raise PrepareError(f"release tag must start with {prefix!r}, got {ref_name!r}")
        raw_version = ref_name.removeprefix(prefix)
        version, is_prerelease = validate_release_version(raw_version)
        return ReleaseRef(
            version=version,
            tag=f"v{version}",
            is_prerelease=is_prerelease,
            ref_type="tag",
            release_branch=None,
        )
    raise PrepareError(f"unsupported ref type {ref_type!r}; expected 'branch' or 'tag'")


def _replace_once(path: Path, pattern: str, replacement: str, *, label: str) -> None:
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(pattern, replacement, text, flags=re.MULTILINE)
    if count != 1:
        raise PrepareError(f"expected exactly one {label} in {path}, found {count}")
    path.write_text(updated, encoding="utf-8")


def _read_package_version(path: Path) -> str:
    text = path.read_text(encoding="utf-8")
    match = re.search(
        r"^\[package\]\n(?P<body>.*?)(?=^\[|\Z)",
        text,
        flags=re.MULTILINE | re.DOTALL,
    )
    if match is None:
        raise PrepareError(f"missing [package] section in {path}")
    versions = re.findall(r'^version = "([^"]+)"$', match.group("body"), flags=re.MULTILINE)
    if len(versions) != 1:
        raise PrepareError(
            f"expected exactly one version field in [package] of {path}, found {len(versions)}"
        )
    return versions[0]


def _set_package_version(path: Path, version: str) -> None:
    text = path.read_text(encoding="utf-8")
    match = re.search(
        r"^\[package\]\n(?P<body>.*?)(?=^\[|\Z)",
        text,
        flags=re.MULTILINE | re.DOTALL,
    )
    if match is None:
        raise PrepareError(f"missing [package] section in {path}")
    updated_body, count = re.subn(
        r'^(version = ")[^"]+("$)',
        rf"\g<1>{version}\g<2>",
        match.group("body"),
        flags=re.MULTILINE,
    )
    if count != 1:
        raise PrepareError(
            f"expected exactly one version field in [package] of {path}, found {count}"
        )
    updated = text[: match.start("body")] + updated_body + text[match.end("body") :]
    path.write_text(updated, encoding="utf-8")


def _read_internal_dep_version(path: Path, package: str) -> str:
    matches = re.findall(
        rf'^{re.escape(package)} = \{{ version = "=([^"]+)"[^\n]*$',
        path.read_text(encoding="utf-8"),
        flags=re.MULTILINE,
    )
    if len(matches) != 1:
        raise PrepareError(f"expected exactly one exact {package} dependency in {path}")
    return matches[0]


def _set_internal_dep_version(path: Path, package: str, version: str) -> None:
    _replace_once(
        path,
        rf'({re.escape(package)} = \{{ version = "=)[^"]+("[^\n]*$)',
        rf"\g<1>{version}\g<2>",
        label=f"exact {package} dependency",
    )


def _read_lock_version(path: Path, package: str) -> str:
    matches = re.findall(
        rf'^\[\[package\]\]\nname = "{re.escape(package)}"\nversion = "([^"]+)"$',
        path.read_text(encoding="utf-8"),
        flags=re.MULTILINE,
    )
    if len(matches) != 1:
        raise PrepareError(f"expected exactly one Cargo.lock entry for {package} in {path}")
    return matches[0]


def _set_lock_version(path: Path, package: str, version: str) -> None:
    _replace_once(
        path,
        rf'(\[\[package\]\]\nname = "{re.escape(package)}"\nversion = ")[^"]+("$)',
        rf"\g<1>{version}\g<2>",
        label=f"Cargo.lock entry for {package}",
    )


def verify_version_state(root: Path, expected_version: str) -> None:
    lockfile = root / "Cargo.lock"
    for package, rel_manifest in CRATE_MANIFESTS.items():
        manifest = root / rel_manifest
        actual = _read_package_version(manifest)
        if actual != expected_version:
            raise PrepareError(
                f"{rel_manifest} has version {actual!r}, expected {expected_version!r}"
            )
        locked = _read_lock_version(lockfile, package)
        if locked != expected_version:
            raise PrepareError(
                f"Cargo.lock entry for {package} has version {locked!r}, "
                f"expected {expected_version!r}"
            )
    for rel_manifest, dep in INTERNAL_DEPENDENCIES:
        actual = _read_internal_dep_version(root / rel_manifest, dep)
        if actual != expected_version:
            raise PrepareError(
                f"{rel_manifest} dependency {dep} has version {actual!r}, "
                f"expected {expected_version!r}"
            )


def apply_release_version(root: Path, version: str) -> None:
    validate_release_version(version)
    verify_version_state(root, CARGO_DEV_VERSION)
    lockfile = root / "Cargo.lock"
    for package, rel_manifest in CRATE_MANIFESTS.items():
        _set_package_version(root / rel_manifest, version)
        _set_lock_version(lockfile, package, version)
    for rel_manifest, dep in INTERNAL_DEPENDENCIES:
        _set_internal_dep_version(root / rel_manifest, dep, version)
    verify_version_state(root, version)


def render_pinned_compose(root: Path, version: str, output_dir: Path) -> list[Path]:
    validate_release_version(version)
    output_dir.mkdir(parents=True, exist_ok=True)
    mapping = (
        ("deploy/self-host/compose.yaml", "owlspace-compose.yaml"),
        ("deploy/self-host/compose.split.yaml", "owlspace-compose-split.yaml"),
    )
    written: list[Path] = []
    token = "${OWLSPACE_IMAGE_TAG:-latest}"
    for source_rel, dest_name in mapping:
        source_path = root / source_rel
        content = source_path.read_text(encoding="utf-8")
        if token not in content:
            raise PrepareError(f"expected image tag placeholder {token!r} in {source_path}")
        pinned = content.replace(token, f"${{OWLSPACE_IMAGE_TAG:-{version}}}")
        dest_path = output_dir / dest_name
        dest_path.write_text(pinned, encoding="utf-8")
        written.append(dest_path)
    return written


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Prepare and validate OwlSpace release versions.")
    parser.add_argument("--root", type=Path, default=Path("."), help="Repository root directory")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        "--check-dev",
        action="store_true",
        help="Verify all manifests and Cargo.lock use the 0.0.0-dev sentinel",
    )
    group.add_argument(
        "--parse-ref",
        nargs=2,
        metavar=("REF_TYPE", "REF_NAME"),
        help="Parse a GitHub ref (branch release/v* or tag v*) and print JSON metadata",
    )
    group.add_argument(
        "--apply",
        metavar="VERSION",
        help="Inject a validated release version into manifests and Cargo.lock in-place",
    )
    group.add_argument(
        "--check-version",
        metavar="VERSION",
        help="Verify all manifests and Cargo.lock match the given release version",
    )
    group.add_argument(
        "--render-compose",
        nargs=2,
        metavar=("VERSION", "OUTPUT_DIR"),
        help="Render release-pinned self-host Docker Compose attachments",
    )
    args = parser.parse_args(argv)

    try:
        if args.check_dev:
            verify_version_state(args.root, CARGO_DEV_VERSION)
        elif args.parse_ref is not None:
            ref_type, ref_name = args.parse_ref
            parsed = parse_release_ref(ref_type, ref_name)
            payload = {
                "version": parsed.version,
                "tag": parsed.tag,
                "is_prerelease": parsed.is_prerelease,
                "ref_type": parsed.ref_type,
                "release_branch": parsed.release_branch or "",
            }
            print(json.dumps(payload))
        elif args.apply is not None:
            apply_release_version(args.root, args.apply)
        elif args.check_version is not None:
            validate_release_version(args.check_version)
            verify_version_state(args.root, args.check_version)
        elif args.render_compose is not None:
            version, out_dir = args.render_compose
            render_pinned_compose(args.root, version, Path(out_dir))
    except PrepareError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
