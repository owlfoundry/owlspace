#!/usr/bin/env python3
"""Validate and apply OwlSpace release versions in ephemeral release checkouts."""

from __future__ import annotations

import argparse
import json
import re
import sys
import tarfile
import zipfile
from dataclasses import dataclass
from hashlib import file_digest
from pathlib import Path

CARGO_DEV_VERSION = "0.0.0-dev"
CLI_TARGETS: dict[str, str] = {
    "x86_64-unknown-linux-musl": "tar.gz",
    "aarch64-unknown-linux-musl": "tar.gz",
    "x86_64-apple-darwin": "tar.gz",
    "aarch64-apple-darwin": "tar.gz",
    "x86_64-pc-windows-msvc": "zip",
    "aarch64-pc-windows-msvc": "zip",
}

NUMERIC_ID = r"(?:0|[1-9][0-9]*)"
RC_ID = r"[1-9][0-9]*"
PRERELEASE_ID = rf"(?:{NUMERIC_ID}|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
BUILD_ID = r"[0-9A-Za-z-]+"
SEMVER_RE = re.compile(
    rf"(?P<core>{NUMERIC_ID}\.{NUMERIC_ID}\.{NUMERIC_ID})"
    rf"(?:-{PRERELEASE_ID}(?:\.{PRERELEASE_ID})*)?"
    rf"(?:\+{BUILD_ID}(?:\.{BUILD_ID})*)?"
)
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
    ("crates/owlspace-server/Cargo.toml", "owlspace-client"),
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
    # semver::Version stores each core component as a u64.
    for part in match.group("core").split("."):
        if len(part) > 20 or int(part) >= 2**64:
            raise PrepareError(f"invalid release version {version!r}; a core component exceeds u64")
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


def cli_archive_name(version: str, target: str) -> str:
    validate_release_version(version)
    if target not in CLI_TARGETS:
        raise PrepareError(f"unsupported CLI target: {target}")
    return f"owlspace-{version}-{target}.{CLI_TARGETS[target]}"


def package_cli(root: Path, version: str, target: str, executable: Path, directory: Path) -> Path:
    name = cli_archive_name(version, target)
    extension = CLI_TARGETS[target]
    wrapper = name.removesuffix(f".{extension}")
    license_file = root / "LICENSE-BSD-3-Clause"
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / name
    if extension == "zip":
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            archive.write(executable, arcname=f"{wrapper}/owlspace.exe")
            archive.write(license_file, arcname=f"{wrapper}/LICENSE")
    else:
        # The CLI needs regular ustar members, not platform-specific PAX metadata.
        with tarfile.open(path, "w:gz", format=tarfile.USTAR_FORMAT) as archive:
            archive.add(executable, arcname=f"{wrapper}/owlspace", recursive=False)
            archive.add(license_file, arcname=f"{wrapper}/LICENSE", recursive=False)
    return path


def sha256_file(path: Path) -> str:
    with path.open("rb") as asset:
        return file_digest(asset, "sha256").hexdigest()


def load_upgrade_policy(path: Path) -> dict[str, tuple[bool, str | None]]:
    try:
        policies = json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, UnicodeError) as error:
        raise PrepareError(f"invalid release upgrade policy: {error}") from error
    if not isinstance(policies, dict):
        raise PrepareError("release upgrade policy must be an object keyed by version")
    validated = {}
    for version, policy in policies.items():
        validate_release_version(version)
        if not isinstance(policy, dict) or policy.keys() - {"breaking", "min_auto_upgrade_from"}:
            raise PrepareError(f"invalid upgrade policy for release {version}")
        breaking = policy.get("breaking", False)
        if not isinstance(breaking, bool):
            raise PrepareError(f"invalid breaking gate for release {version}; expected a boolean")
        try:
            minimum = validate_min_auto_upgrade_from(policy.get("min_auto_upgrade_from"))
        except PrepareError as error:
            raise PrepareError(f"invalid upgrade policy for release {version}: {error}") from error
        validated[version] = breaking, minimum
    return validated


def validate_min_auto_upgrade_from(value: object) -> str | None:
    if value is None:
        return None
    if isinstance(value, str) and (match := SEMVER_RE.fullmatch(value)) is not None:
        if all(len(part) <= 20 and int(part) < 2**64 for part in match.group("core").split(".")):
            return value
    raise PrepareError(f"invalid minimum auto-upgrade SemVer: {value!r}")


def generate_manifest(
    version: str, directory: Path, *, breaking: bool = False, min_auto_upgrade_from: str | None = None,
) -> Path:
    validate_min_auto_upgrade_from(min_auto_upgrade_from)
    targets = []
    for target in CLI_TARGETS:
        name = cli_archive_name(version, target)
        path = directory / name
        if not path.is_file() or path.is_symlink():
            raise PrepareError(f"missing regular CLI archive: {path}")
        targets.append({"target": target, "archive_name": name, "sha256": sha256_file(path)})
    manifest = directory / "release-manifest.json"
    manifest.write_text(
        json.dumps({
            "version": version,
            "breaking": breaking,
            "min_auto_upgrade_from": min_auto_upgrade_from,
            "targets": targets,
        }, indent=2) + "\n",
        encoding="utf-8",
    )
    return manifest


def generate_checksums(directory: Path) -> Path:
    checksums = directory / "SHA256SUMS"
    paths = sorted(path for path in directory.iterdir() if path != checksums)
    lines = []
    for path in paths:
        if not path.is_file() or path.is_symlink():
            continue
        if any(char in path.name for char in "\\\\\r\n"):
            raise PrepareError(f"invalid release asset filename: {path.name!r}")
        lines.append(f"{sha256_file(path)}  {path.name}\n")
    checksums.write_text("".join(lines), encoding="utf-8", newline="\n")
    return checksums


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Prepare and validate OwlSpace release versions.")
    parser.add_argument("--root", type=Path, default=Path("."), help="Repository root directory")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        "--check-dev",
        action="store_true",
        help="Verify the development versions and repository upgrade policy",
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
    group.add_argument(
        "--package-cli",
        nargs=4,
        metavar=("VERSION", "TARGET", "EXECUTABLE", "OUTPUT_DIR"),
        help="Package a built CLI executable and its license",
    )
    group.add_argument(
        "--generate-manifest", nargs=2, metavar=("VERSION", "ASSETS_DIR"),
        help="Write the upgrade manifest from the six CLI archives",
    )
    group.add_argument(
        "--generate-checksums", type=Path, metavar="ASSETS_DIR",
        help="Hash the final release assets (excluding SHA256SUMS itself)",
    )
    parser.add_argument("--breaking", action="store_true", help="Disable unattended upgrade to this release")
    parser.add_argument("--min-auto-upgrade-from", metavar="SEMVER", help="Oldest version eligible for unattended upgrade")
    parser.add_argument("--upgrade-policy", type=Path, help="Read upgrade gates keyed by release version from JSON")
    args = parser.parse_args(argv)
    explicit_gate = args.breaking or args.min_auto_upgrade_from is not None
    if args.generate_manifest is None and (explicit_gate or args.upgrade_policy is not None):
        parser.error("upgrade gates require --generate-manifest")
    if explicit_gate and args.upgrade_policy is not None:
        parser.error("use --upgrade-policy or explicit upgrade gates, not both")

    try:
        if args.check_dev:
            verify_version_state(args.root, CARGO_DEV_VERSION)
            load_upgrade_policy(args.root / "scripts/release/upgrade-policy.json")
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
        elif args.package_cli is not None:
            version, target, executable, out_dir = args.package_cli
            package_cli(args.root, version, target, Path(executable), Path(out_dir))
        elif args.generate_manifest is not None:
            version, assets_dir = args.generate_manifest
            breaking, minimum = args.breaking, args.min_auto_upgrade_from
            if args.upgrade_policy is not None:
                breaking, minimum = load_upgrade_policy(args.upgrade_policy).get(version, (False, None))
            generate_manifest(version, Path(assets_dir), breaking=breaking, min_auto_upgrade_from=minimum)
        elif args.generate_checksums is not None:
            generate_checksums(args.generate_checksums)
    except (OSError, PrepareError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
