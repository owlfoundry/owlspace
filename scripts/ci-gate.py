#!/usr/bin/env python3
"""Dispatch and verify the component checks for Repository CI."""

import fnmatch
import json
import os
import re
import subprocess
import sys


IMAGE_INPUTS = (
    "Cargo.*", "rust-toolchain.toml", ".cargo/*", "Dockerfile*", ".dockerignore", "LICENSE",
    "crates/owlspace-types/*", "crates/owlspace-client/Cargo.toml", "crates/owlspace-client/src/*",
    "crates/owlspace-cli/Cargo.toml", "crates/owlspace-cli/src/*",
    "crates/owlspace-server/Cargo.toml", "crates/owlspace-server/build.rs",
    "crates/owlspace-server/migrations/*", "crates/owlspace-server/src/*",
    "crates/owlspace-server/web/*", "scripts/docker/*", "deploy/self-host/*",
    ".github/workflows/images.yml", ".github/workflows/image-smoke.yml",
)
SOURCE_IMAGE_INPUTS = ("Dockerfile*", ".dockerignore", "scripts/docker/*")
COMPONENT_INPUTS = {
    # The Rust workflow builds the Gateway artifact used by the Worker checks.
    "rust": (
        "Cargo.*", "rust-toolchain.toml", "rustfmt.toml", "clippy.toml", "deny.toml", ".cargo/*",
        "Makefile", "README.md", "LICENSE*", "crates/*", "deploy/cloudflare/worker/*",
        "scripts/release/*", "scripts/test-postgres.sh", "scripts/ci-rust-*", "scripts/ci-server-test-times.tsv",
        "scripts/test_ci_rust_tests.py", "scripts/snapshot-test-pwa.py", "scripts/test_snapshot_test_pwa.py",
        ".github/workflows/rust.yml", ".github/workflows/worker.yml", ".github/workflows/release.yml",
    ),
    "web": ("crates/owlspace-server/web/*", "crates/owlspace-types/*", "Makefile", ".github/workflows/web.yml"),
    "site": ("site/*", ".github/workflows/site*.yml"),
}
DISPATCH_INPUTS = {".github/workflows/ci.yml", "scripts/ci-gate.py"}


def matches(path, patterns):
    # Patterns intentionally use '*' across directory separators for whole trees.
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


def image_input(path):
    # The server embeds these Markdown assets in the binary. Keep the other
    # image inputs and exclusions in sync with .github/workflows/images.yml.
    return path.startswith("crates/owlspace-server/skills/") or (
        matches(path, IMAGE_INPUTS)
        and not path.endswith(".md")
        and not path.startswith("crates/owlspace-server/web/tests/")
    )


def select_checks(paths, event, run_all=False):
    run_all = run_all or bool(DISPATCH_INPUTS.intersection(paths))
    checks = {job: run_all or any(matches(path, pats) for path in paths) for job, pats in COMPONENT_INPUTS.items()}
    checks["image"] = "none"
    if event == "pull_request":
        if any(matches(path, SOURCE_IMAGE_INPUTS) and image_input(path) for path in paths):
            checks["image"] = "source"
        elif run_all or any(map(image_input, paths)):
            checks["image"] = "prebuilt"
    return checks


def resolve_base(event, base):
    if event == "workflow_dispatch" or (event == "push" and base == "0" * 40):
        return None
    if not re.fullmatch(r"[0-9a-f]{40}", base):
        raise ValueError(f"{event}: expected a base commit SHA, got {base!r}")

    def has_commit():
        return subprocess.run(["git", "cat-file", "-e", f"{base}^{{commit}}"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0

    if has_commit():
        return base
    if event != "push":
        raise ValueError(f"{event}: base commit {base} is missing from the checkout")

    # A force push can move the previous commit outside the fetched branch history.
    fetch = subprocess.run(["git", "fetch", "--no-tags", "--depth=1", "origin", base],
                           capture_output=True, text=True, env={**os.environ, "LC_ALL": "C", "GIT_TERMINAL_PROMPT": "0"})
    if fetch.returncode == 0 and has_commit():
        return base
    if fetch.returncode != 0 and any(message in fetch.stderr for message in (
        f"not our ref {base}", f"unadvertised object {base}", f"couldn't find remote ref {base}",
    )):
        print(f"Push base {base} is unavailable at origin; running all push checks without a Git base", file=sys.stderr)
        return None
    detail = fetch.stderr.strip() if fetch.returncode else "commit missing after successful fetch"
    raise ValueError(f"push: could not fetch base commit {base}: {detail}")


def changed_paths(base):
    # Compare the checked-out PR merge result with its base, or the complete
    # before/after push range. Treat renames as delete+add to cover both surfaces.
    diff = subprocess.check_output(["git", "diff", "--no-renames", "--name-only", "-z", base, "HEAD", "--"])
    return set(os.fsdecode(diff).split("\0")) - {""}


def verify_checks(needs):
    outputs = needs["changes"]["outputs"]
    required = dict.fromkeys(("changes", "hygiene", "workflows"), True)
    required.update({job: {"true": True, "false": False}.get(outputs.get(job)) for job in COMPONENT_INPUTS})
    image_mode = outputs.get("image")
    if image_mode not in {"none", "prebuilt", "source"}:
        required["image"] = None
    else:
        required["image"] = image_mode == "source"
        if image_mode == "prebuilt" and required["rust"] is not None:
            required["rust"] = True

    failed = False
    for job, should_run in required.items():
        result = needs[job]["result"]
        expected = {True: "success", False: "skipped"}.get(should_run)
        print(f"{job}: {result} (expected {expected or 'a valid dispatch decision'})")
        failed |= result != expected
    return int(failed)


def main():
    match sys.argv[1:]:
        case ["base", event, base]:
            print(resolve_base(event, base) or "")
            return 0
        case ["paths", event, base]:
            resolved = resolve_base(event, base)
            paths = changed_paths(resolved) if resolved is not None else set()
            for job, required in select_checks(paths, event, run_all=resolved is None).items():
                value = str(required).lower() if isinstance(required, bool) else required
                print(f"{job}={value}")
            return 0
        case ["verify"]:
            return verify_checks(json.loads(os.environ["CI_NEEDS"]))
        case _:
            sys.exit("usage: ci-gate.py {base|paths} EVENT BASE | verify")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"CI Gate: {error}")
