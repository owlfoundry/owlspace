#!/usr/bin/env python3
"""Dispatch and verify the component checks for Repository CI."""

import fnmatch
import json
import os
import re
import subprocess
import sys


# PR smoke tests follow the server build. CLI and client manifests are needed
# to load the workspace; their sources are outside the server's build graph.
PR_IMAGE_INPUTS = (
    "Cargo.*", "rust-toolchain.toml", ".cargo/*", "Dockerfile*", ".dockerignore", "LICENSE",
    "crates/owlspace-types/*", "crates/owlspace-client/Cargo.toml", "crates/owlspace-cli/Cargo.toml",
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
FULL_CHECK_EVENTS = {"schedule", "workflow_dispatch"}
NATIVE_PLATFORM_INPUTS = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/*",
    "crates/owlspace-client/*", "crates/owlspace-cli/*", ".github/workflows/rust.yml",
)
DENY_INPUTS = ("Cargo.toml", "Cargo.lock", "deny.toml", ".github/workflows/rust.yml")
PACKAGE_INPUTS = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/*",
    "README.md", "LICENSE*", ".gitignore", "Makefile", "scripts/release/*",
    ".github/workflows/release.yml", ".github/workflows/rust.yml",
    # The registry-layout build compiles both crates and catches omitted source includes.
    "crates/owlspace-types/src/*", "crates/owlspace-server/src/*", "crates/owlspace-server/build.rs",
    "crates/owlspace-server/migrations/*", "crates/owlspace-server/skills/*", "crates/owlspace-cli/skills/*",
    "crates/owlspace-server/web/dist/*", "crates/owlspace-server/web/public/*",
    "crates/owlspace-server/web/index.html", "crates/owlspace-server/web/vite.config.ts",
    "crates/owlspace-server/web/tsconfig.json", "crates/owlspace-server/web/scripts/hash-dist.mjs",
    "crates/owlspace-server/web/package.json", "crates/owlspace-server/web/pnpm-lock.yaml",
    "crates/owlspace-server/web/pnpm-workspace.yaml",
)
DEFAULT_PACKAGE_CRATES = {"owlspace-types", "owlspace-client", "owlspace-cli"}
LARGE_PACKAGE_SOURCE = 1024 * 1024  # Match the repository's 1 MiB file budget.


def matches(path, patterns):
    # Patterns intentionally use '*' across directory separators for whole trees.
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


def image_input(path):
    # The server embeds these Markdown assets in the binary.
    return path.startswith("crates/owlspace-server/skills/") or (
        matches(path, PR_IMAGE_INPUTS)
        and not path.endswith(".md")
        and not path.startswith("crates/owlspace-server/web/tests/")
    )


def crate_manifest(path):
    parts = path.split("/")
    return len(parts) == 3 and parts[0] == "crates" and parts[2] == "Cargo.toml"


def package_input(path):
    if crate_manifest(path) or matches(path, PACKAGE_INPUTS):
        return True
    if path.startswith("crates/") and path.endswith("/.gitignore"):
        return True
    # Cargo's default package lists include files added outside src/ and tests/.
    parts = path.split("/", 3)
    return (len(parts) >= 3 and parts[0] == "crates" and parts[1] in DEFAULT_PACKAGE_CRATES
            and parts[2] not in ("src", "tests"))


def large_package_source_changed(paths):
    patterns = tuple(f"crates/{crate}/tests/*" for crate in DEFAULT_PACKAGE_CRATES)
    patterns += ("crates/owlspace-cli/src/*", "crates/owlspace-client/src/*", "crates/owlspace-server/web/src/*")
    candidates = {path for path in paths if matches(path, patterns)}
    if not candidates:
        return False
    # Read sizes from the checked-out commit, not the working tree or untracked files.
    entries = subprocess.check_output(["git", "ls-tree", "-rlz", "HEAD", "--", "crates"])
    for entry in entries.split(b"\0")[:-1]:
        info, path = entry.split(b"\t", 1)
        _, kind, _, size = info.split()
        if kind == b"blob" and os.fsdecode(path) in candidates and int(size) > LARGE_PACKAGE_SOURCE:
            return True
    return False


def select_checks(paths, event, run_all=False, *, large_source_changed=False):
    run_all = run_all or event in FULL_CHECK_EVENTS or not DISPATCH_INPUTS.isdisjoint(paths)
    checks = {job: run_all or any(matches(path, pats) for path in paths) for job, pats in COMPONENT_INPUTS.items()}
    # These decisions are inputs to the reusable Rust workflow.
    checks["package"] = run_all or any(map(package_input, paths)) or large_source_changed
    checks["native_platforms"] = run_all or any(matches(path, NATIVE_PLATFORM_INPUTS) for path in paths)
    checks["deny"] = run_all or any(crate_manifest(path) or matches(path, DENY_INPUTS) for path in paths)
    checks["rust"] |= checks["package"] or checks["native_platforms"] or checks["deny"]
    checks["image"] = "none"
    if event == "pull_request":
        if any(matches(path, SOURCE_IMAGE_INPUTS) and image_input(path) for path in paths):
            checks["image"] = "source"
        elif run_all or any(map(image_input, paths)):
            checks["image"] = "prebuilt"
    return checks


def resolve_base(event, base):
    if event in FULL_CHECK_EVENTS or (event == "push" and base == "0" * 40):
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


def dispatch_flag(decisions, name):
    value = decisions.get(name)
    if value not in ("true", "false"):
        raise ValueError(f"{name}: expected 'true' or 'false', got {value!r}")
    return value == "true"


def verify_results(needs, required):
    failed = False
    for job, should_run in required.items():
        result = needs.get(job, {}).get("result")
        expected = "success" if should_run else "skipped"
        print(f"{job}: {result} (expected {expected})")
        failed |= result != expected
    if unexpected := needs.keys() - required.keys():
        print(f"Unexpected check results: {', '.join(sorted(unexpected))}")
        failed = True
    return int(failed)


def verify_checks(needs):
    outputs = needs.get("changes", {}).get("outputs", {})
    required = dict.fromkeys(("changes", "hygiene", "workflows"), True)
    required.update({job: dispatch_flag(outputs, job) for job in COMPONENT_INPUTS})
    package = dispatch_flag(outputs, "package")
    native_platforms = dispatch_flag(outputs, "native_platforms")
    deny = dispatch_flag(outputs, "deny")
    if (package or native_platforms or deny) and not required["rust"]:
        raise ValueError("package, native_platforms, and deny require the full Rust workflow")

    image_mode = outputs.get("image")
    if image_mode not in ("none", "prebuilt", "source"):
        raise ValueError(f"image: expected 'none', 'prebuilt', or 'source', got {image_mode!r}")
    required["image"] = image_mode == "source"
    required["rust"] |= image_mode == "prebuilt"
    result = verify_results(needs, required)
    if required["rust"] and result == 0:
        # Compare the job outcome against the original decision, even if the caller
        # passed the wrong reusable-workflow input and its internal gate succeeded.
        actual_deny = needs["rust"].get("outputs", {}).get("deny_result")
        expected_deny = "success" if deny else "skipped"
        print(f"Rust workflow deny: {actual_deny} (expected {expected_deny})")
        return int(actual_deny != expected_deny)
    return result


def verify_rust_checks(needs, decisions):
    run_rust = dispatch_flag(decisions, "RUN_RUST")
    required = dict.fromkeys(("checks", "rust", "cli-linux", "worker"), run_rust)
    required["build-linux"] = True
    required["package"] = dispatch_flag(decisions, "RUN_PACKAGE")
    required["cli-platforms"] = dispatch_flag(decisions, "NATIVE_PLATFORMS")
    required["deny"] = dispatch_flag(decisions, "RUN_DENY")
    required["image"] = dispatch_flag(decisions, "SMOKE_IMAGE")
    if (required["package"] or required["cli-platforms"] or required["deny"]) and not run_rust:
        raise ValueError("RUN_PACKAGE, NATIVE_PLATFORMS, and RUN_DENY require RUN_RUST")
    return verify_results(needs, required)


def main():
    match sys.argv[1:]:
        case ["base", event, base]:
            print(resolve_base(event, base) or "")
            return 0
        case ["paths", event, base]:
            resolved = resolve_base(event, base)
            paths = changed_paths(resolved) if resolved is not None else set()
            checks = select_checks(paths, event, run_all=resolved is None,
                                   large_source_changed=large_package_source_changed(paths))
            for job, required in checks.items():
                value = str(required).lower() if isinstance(required, bool) else required
                print(f"{job}={value}")
            return 0
        case ["verify"]:
            return verify_checks(json.loads(os.environ["CI_NEEDS"]))
        case ["verify-rust"]:
            return verify_rust_checks(json.loads(os.environ["CI_NEEDS"]), os.environ)
        case _:
            sys.exit("usage: ci-gate.py {base|paths} EVENT BASE | {verify|verify-rust}")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"CI Gate: {error}")
