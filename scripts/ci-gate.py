#!/usr/bin/env python3
"""Dispatch and verify the component checks for Repository CI."""

import fnmatch
import json
import os
import re
import subprocess
import sys


SOURCE_IMAGE_INPUTS = ("Dockerfile*", ".dockerignore", "scripts/docker/*")
PREBUILT_IMAGE_INPUTS = ("LICENSE", "deploy/self-host/*", ".github/workflows/images.yml", ".github/workflows/image-smoke.yml")
COMPONENT_INPUTS = {
    "web": ("crates/owlspace-server/web/*", ".github/workflows/web.yml"),
    "cli": ("crates/owlspace-cli/*", "crates/owlspace-client/*"),
    "server": ("crates/owlspace-server/*",),
    "types": ("crates/owlspace-types/*",),
    "worker": ("deploy/cloudflare/worker/*", ".github/workflows/worker.yml"),
    "docs": ("docs/*", ".github/workflows/docs.yml", ".github/workflows/docs-check.yml"),
    "site": ("site/*", ".github/workflows/site*.yml"),
}
PACKAGE_ONLY_INPUTS = ("README.md", "LICENSE*", ".gitignore", "scripts/release/*", ".github/workflows/release.yml")
CONTRACT_INPUTS = tuple(
    f"{root}/{path}"
    for root in ("crates/owlspace-server/web", "deploy/cloudflare/worker")
    for path in ("scripts/generate-contracts.mjs", "src/generated/*", "package.json", "pnpm-lock.yaml")
)
HYGIENE_INPUTS = (
    "spec/*", "AGENTS.md", "CLAUDE.md", "CODE_OF_CONDUCT.md", "CONTRIBUTING.md", "DESIGN.md", "DEVELOPMENT.md",
    "SECURITY.md", ".agents/*", ".claude/*", ".github/ISSUE_TEMPLATE/*", ".github/assets/*",
    ".github/pull_request_template.md", ".github/CODEOWNERS", ".github/FUNDING.yml",
    ".github/actionlint.yaml", ".github/dependabot.yml", ".github/workflows/pr-*.yml",
    ".editorconfig", ".gitattributes", ".pre-commit-config.yaml", ".rumdl.toml",
    "scripts/check_migrations.py", "scripts/test_check_migrations.py", "scripts/test_ci_gate.py",
    "scripts/validate-pr-title.py", "scripts/test_validate_pr_title.py", "dev/*",
)
# Reviewed portable Rust modules; new files and platform boundaries select the native platform matrix.
PORTABLE_RUST = frozenset(
    f"crates/owlspace-{crate}/src/{module}.rs"
    for crate, modules in (
        ("cli", "collaboration connectors harnesses shortcuts skills"),
        ("client", "auth automation channels collaboration connectors dispatch error fleet kanban pages skills transport ws"),
    )
    for module in modules.split()
)
FULL_CHECK_EVENTS = {"schedule", "workflow_dispatch"}
RUST_INPUTS = ("checks", "pwa", "server", "cli", "worker", "package", "native_platforms", "deny")
SERVER_PG_SUITES = ("server-pg-s3", "server-pg-interop", "server-pg")
PACKAGE_INPUTS = (
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/*",
    *PACKAGE_ONLY_INPUTS,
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


def component(path):
    return next((name for name, patterns in COMPONENT_INPUTS.items() if matches(path, patterns)), None)


def portable_cli_input(path):
    return path in PORTABLE_RUST or matches(path, ("crates/owlspace-cli/skills/*.md",))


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


def large_package_source_changed(paths, head="HEAD"):
    patterns = tuple(f"crates/{crate}/tests/*" for crate in DEFAULT_PACKAGE_CRATES)
    patterns += ("crates/owlspace-cli/src/*", "crates/owlspace-client/src/*", "crates/owlspace-server/web/src/*")
    candidates = {path for path in paths if matches(path, patterns)}
    if not candidates:
        return False
    # Read sizes from the checked-out commit, not the working tree or untracked files.
    entries = subprocess.check_output(["git", "ls-tree", "-rlz", head, "--", "crates"])
    for entry in entries.split(b"\0")[:-1]:
        info, path = entry.split(b"\t", 1)
        _, kind, _, size = info.split()
        if kind == b"blob" and os.fsdecode(path) in candidates and int(size) > LARGE_PACKAGE_SOURCE:
            return True
    return False


def select_checks(paths, event, run_all=False, *, draft=False, large_source_changed=False):
    checks = dict.fromkeys((*RUST_INPUTS, "web", "site", "docs"), False) | {"image": "none"}
    if draft and event == "pull_request":
        return checks

    by_component = {name: set() for name in COMPONENT_INPUTS}
    for path in paths:
        if name := component(path):
            by_component[name].add(path)
        elif path != "deny.toml" and not matches(path, (
            *PACKAGE_ONLY_INPUTS, *HYGIENE_INPUTS, *SOURCE_IMAGE_INPUTS, *PREBUILT_IMAGE_INPUTS,
        )):
            # Includes shared dependencies, CI dispatch/build tooling, and new surfaces.
            run_all = True

    run_all |= event in FULL_CHECK_EVENTS
    types_changed = bool(by_component["types"])
    for job in ("server", "cli", "web"):
        checks[job] = run_all or types_changed or bool(by_component[job])
    # Server test binaries also include this fixture from the CLI crate.
    checks["server"] |= "crates/owlspace-cli/tests/fixtures/process.rs" in paths
    checks["worker"] = checks["server"] or bool(by_component["worker"])
    for job in ("site", "docs"):
        checks[job] = run_all or bool(by_component[job])
    checks["checks"] = checks["server"] or checks["cli"] or any(matches(path, CONTRACT_INPUTS) for path in paths)
    # The Server shards already include the embedded PWA tests.
    checks["pwa"] = not checks["server"] and any(
        not path.startswith("crates/owlspace-server/web/tests/") for path in by_component["web"]
    )
    checks["package"] = run_all or any(map(package_input, paths)) or large_source_changed
    checks["native_platforms"] = run_all or any(not portable_cli_input(path) for path in by_component["cli"])
    checks["deny"] = run_all or "deny.toml" in paths or any(map(crate_manifest, paths))
    if event == "pull_request":
        if any(matches(path, SOURCE_IMAGE_INPUTS) for path in paths):
            checks["image"] = "source"
        elif run_all or checks["pwa"] or checks["server"] or any(
            matches(path, PREBUILT_IMAGE_INPUTS) and not path.endswith(".md") for path in paths
        ):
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


def verify_checks(needs, *, draft=False):
    outputs = needs.get("changes", {}).get("outputs", {})
    required = dict.fromkeys(("changes", "hygiene", "workflows"), True)
    required.update({job: dispatch_flag(outputs, job) for job in ("web", "site", "docs")})
    rust = {name: dispatch_flag(outputs, name) for name in RUST_INPUTS}
    image_mode = outputs.get("image")
    if image_mode not in ("none", "prebuilt", "source"):
        raise ValueError(f"image: expected 'none', 'prebuilt', or 'source', got {image_mode!r}")
    required["image"] = image_mode == "source"
    rust["image"] = image_mode == "prebuilt"
    required["rust"] = any(rust.values())
    if draft:
        print("Draft pull request: heavy checks are skipped until ready for review")
        if any(required[job] for job in ("rust", "web", "site", "docs", "image")):
            raise ValueError("Draft pull request selected a heavy check")

    result = verify_results(needs, required)
    if required["rust"] and not result:
        # Verify actual nested outcomes against the original routing, not the caller's inputs.
        observed = needs["rust"].get("outputs", {}).get("observed")
        if not observed:
            raise ValueError("Missing Rust workflow results")
        return verify_rust_checks(json.loads(observed), rust)
    return result


def verify_rust_checks(needs, decisions):
    suites = ()
    if decisions["server"]:
        suites = (*SERVER_PG_SUITES, "cli-e2e")
    else:
        if decisions["cli"]:
            suites += ("cli-e2e",)
        if decisions["pwa"]:
            suites += ("pwa",)
    required = {job: decisions[job] for job in ("checks", "worker", "package", "deny", "image")}
    required |= {
        "cli-linux": decisions["cli"],
        "cli-platforms": decisions["native_platforms"],
        "pg": bool(suites),
        "build-linux": bool(suites) or decisions["worker"] or decisions["image"],
    }
    result = verify_results(needs, required)
    if result or not suites:
        return result
    matrix = json.loads(needs["build-linux"].get("outputs", {}).get("matrix") or "{}")
    expected = {"include": [
        {"suite": suite, "versity": suite == SERVER_PG_SUITES[0], "interop": suite == SERVER_PG_SUITES[1]}
        for suite in suites
    ]}
    if matrix != expected:
        print(f"PostgreSQL matrix: {matrix} (expected {expected})")
        return 1
    return 0


def main():
    match sys.argv[1:]:
        case ["base", event, base]:
            print(resolve_base(event, base) or "")
            return 0
        case ["paths", event, base]:
            draft = dispatch_flag(os.environ, "DRAFT_PR")
            resolved = resolve_base(event, base)
            paths = changed_paths(resolved) if resolved is not None else set()
            checks = select_checks(paths, event, run_all=resolved is None, draft=draft,
                                   large_source_changed=not draft and large_package_source_changed(paths))
            for job, required in checks.items():
                value = str(required).lower() if isinstance(required, bool) else required
                print(f"{job}={value}")
            return 0
        case ["verify"]:
            return verify_checks(json.loads(os.environ["CI_NEEDS"]), draft=dispatch_flag(os.environ, "DRAFT_PR"))
        case ["verify-rust"]:
            decisions = {name: dispatch_flag(os.environ, name.upper()) for name in (*RUST_INPUTS, "image")}
            needs = json.loads(os.environ["CI_NEEDS"])
            result = verify_rust_checks(needs, decisions)
            if not result and (output := os.environ.get("GITHUB_OUTPUT")):
                with open(output, "a", encoding="utf-8") as stream:
                    print(f"observed={json.dumps(needs, separators=(',', ':'))}", file=stream)
            return result
        case _:
            sys.exit("usage: ci-gate.py {base|paths} EVENT BASE | {verify|verify-rust}")


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"CI Gate: {error}")
