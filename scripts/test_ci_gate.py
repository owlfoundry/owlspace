#!/usr/bin/env python3
"""Regression tests for CI path dispatch and required job outcomes."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
import tomllib
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().with_name("ci-gate.py")
ci = runpy.run_path(str(SCRIPT))
RUST_FLAGS = ("checks", "pwa", "server", "cli", "worker", "package", "native_platforms", "deny")
OUTER_JOBS = ("changes", "hygiene", "workflows", "rust", "web", "site", "docs", "image")
RUST_JOBS = ("checks", "package", "build-linux", "pg", "cli-linux", "worker", "cli-platforms", "deny", "image")
SERVER_SUITES = ("server-pg-s3", "server-pg-interop", "server-pg", "cli-e2e")
PLATFORM_CODE = re.compile(
    r"\bcfg(?:\s*!|_attr)?\s*\([^\]]*\b(?:unix|windows|target_\w+)\b"
    r"|\b(?:std\s*::\s*os\b|os\s*::|env\s*::\s*consts\b|consts\s*::\s*\{?\s*(?:OS|FAMILY|ARCH)\b)"
)


def dispatch(*jobs, image="none"):
    return {job: job in jobs for job in (*RUST_FLAGS, "web", "site", "docs")} | {"image": image}


def full_dispatch(*, image="none"):
    return dispatch(*(job for job in RUST_FLAGS if job != "pwa"), "web", "site", "docs", image=image)


def test_path_dispatch():
    for paths, jobs, image in (
        (("docs/zh/guide/cli.md", "docs/.vitepress/config.mts",
          ".github/workflows/docs.yml", ".github/workflows/docs-check.yml"), ("docs",), "none"),
        (("spec/guide.md", "deploy/self-host/README.md"), (), "none"),
        (("site/scripts/test-workspace-demo.mjs", ".github/workflows/site-check.yml"), ("site",), "none"),
        (("crates/owlspace-server/web/tests/source.test.mjs", "crates/owlspace-server/web/tests/nested/build.mjs"),
         ("web",), "none"),
        (("crates/owlspace-server/web/src/App.tsx",), ("web", "pwa"), "prebuilt"),
        (("crates/owlspace-server/web/scripts/generate-contracts.mjs",
          "crates/owlspace-server/web/src/generated/browser-api.ts"), ("web", "pwa", "checks"), "prebuilt"),
        (("crates/owlspace-server/web/package.json", "crates/owlspace-server/web/pnpm-lock.yaml"),
         ("web", "pwa", "checks", "package"), "prebuilt"),
        (("deploy/cloudflare/worker/scripts/generate-contracts.mjs", "deploy/cloudflare/worker/src/generated/internal-api.ts",
          "deploy/cloudflare/worker/package.json", "deploy/cloudflare/worker/pnpm-lock.yaml"), ("worker", "checks"), "none"),
        (("crates/owlspace-server/web/vite.config.ts", "crates/owlspace-server/web/public/icons/app.svg"),
         ("web", "pwa", "package"), "prebuilt"),
        (("README.md", "LICENSE-BSD-3-Clause", ".gitignore", "scripts/release/prepare_release.py",
          ".github/workflows/release.yml"), ("package",), "none"),
        (("LICENSE",), ("package",), "prebuilt"),
        (("crates/owlspace-cli/src/shortcuts.rs", "crates/owlspace-client/src/transport.rs"), ("cli", "checks"), "none"),
        (("crates/owlspace-cli/skills/owlspace/SKILL.md",), ("cli", "checks", "package"), "none"),
        (("crates/owlspace-cli/src/state/storage.rs", "crates/owlspace-cli/src/daemon/ipc.rs",
          "crates/owlspace-cli/src/daemon_command/service.rs", "crates/owlspace-cli/src/upgrade/install.rs",
          "crates/owlspace-cli/tests/native_adapters.rs", "crates/owlspace-client/src/new_module.rs",
          "crates/owlspace-cli/src/pages.rs"), ("cli", "checks", "native_platforms"), "none"),
        (("crates/owlspace-client/Cargo.toml",), ("cli", "checks", "native_platforms", "package", "deny"), "none"),
        (("crates/owlspace-cli/tests/fixtures/process.rs",), ("cli", "server", "checks", "worker", "native_platforms"),
         "prebuilt"),
        (("crates/owlspace-server/src/lib.rs", "crates/owlspace-server/migrations/20261207113000_core.sql",
          "crates/owlspace-server/skills/discuss-and-share/SKILL.md", "crates/owlspace-server/build.rs"),
         ("server", "checks", "worker", "package"), "prebuilt"),
        (("crates/owlspace-server/tests/integration/pwa.rs",), ("server", "checks", "worker"), "prebuilt"),
        (("deploy/cloudflare/worker/src/index.ts", ".github/workflows/worker.yml"), ("worker",), "none"),
        (("deny.toml",), ("deny",), "none"),
        (("deploy/self-host/compose.yaml", ".github/workflows/image-smoke.yml"), (), "prebuilt"),
        (("Dockerfile", ".dockerignore", "scripts/docker/smoke-server-image.sh"), (), "source"),
    ):
        for path in paths:
            assert ci["select_checks"]({path}, "pull_request") == dispatch(*jobs, image=image), path
            assert ci["select_checks"]({path}, "push") == dispatch(*jobs), path
    assert ci["select_checks"]({"Dockerfile", "crates/owlspace-server/src/lib.rs"}, "pull_request") == dispatch(
        "server", "checks", "worker", "package", image="source"
    )
    assert ci["select_checks"]({"README.md", "site/index.html"}, "push") == dispatch("package", "site")


def test_unknown_and_workspace_inputs_run_all_checks():
    for path in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml", ".cargo/config.toml", "Makefile",
                 ".github/workflows/ci.yml", ".github/workflows/rust.yml", "scripts/ci-gate.py",
                 "scripts/ci-rust-tests.py", "new/unclassified.input"):
        assert ci["select_checks"]({path}, "pull_request") == full_dispatch(image="prebuilt"), path
        assert ci["select_checks"]({path}, "push") == full_dispatch(), path
    for event in ("schedule", "workflow_dispatch"):
        assert ci["select_checks"]({"site/test.md"}, event) == full_dispatch()


def test_known_surfaces_select_the_union_of_applicable_checks():
    server = "crates/owlspace-server/src/lib.rs"
    web = "crates/owlspace-server/web/src/App.tsx"
    worker = "deploy/cloudflare/worker/src/index.ts"
    types = "crates/owlspace-types/src/lib.rs"
    portable = "crates/owlspace-client/src/auth.rs"
    platform = "crates/owlspace-cli/src/daemon/ipc.rs"
    for paths, jobs in (
        ({web, "docs/index.md"}, ("web", "pwa", "docs")),
        ({server, web}, ("server", "web", "worker", "checks", "package")),
        ({server, worker}, ("server", "worker", "checks", "package")),
        ({server, portable}, ("server", "cli", "worker", "checks", "package")),
        ({web, portable}, ("pwa", "web", "cli", "checks")),
        ({web, platform}, ("pwa", "web", "cli", "checks", "native_platforms")),
        ({web, worker}, ("pwa", "web", "worker")),
        ({types}, ("server", "cli", "web", "worker", "checks", "package")),
        ({types, portable}, ("server", "cli", "web", "worker", "checks", "package")),
        ({types, platform}, ("server", "cli", "web", "worker", "checks", "package", "native_platforms")),
        ({"crates/owlspace-types/Cargo.toml"}, ("server", "cli", "web", "worker", "checks", "package", "deny")),
    ):
        assert ci["select_checks"](paths, "pull_request") == dispatch(*jobs, image="prebuilt"), paths
        assert ci["select_checks"](paths, "push") == dispatch(*jobs), paths


def target_dependencies(manifest):
    return {
        name.replace("-", "_")
        for target in manifest.get("target", {}).values()
        for section in ("dependencies", "build-dependencies", "dev-dependencies")
        for name in target.get(section, {})
    }


def platform_dependency_uses(dependencies):
    if not dependencies:
        return None
    names = "|".join(re.escape(name) for name in sorted(dependencies))
    return re.compile(rf"\b(?:{names})\s*::|\b(?:use|extern\s+crate)\s+[^;]*\b(?:{names})\b")


def test_platform_guard_detects_target_checks_and_dependencies():
    for source in ("#[cfg(unix)]", "#[cfg_attr(target_os = \"macos\", ignore)]", "cfg!(windows)",
                   "cfg!(not(target_arch = \"aarch64\"))", "use std::os::unix::net;",
                   "std::env::consts::OS", "use std::env::consts::{FAMILY, ARCH};"):
        assert PLATFORM_CODE.search(source), source
    assert not PLATFORM_CODE.search("#[cfg(test)]\nuse std::env::var;")
    manifest = tomllib.loads('''
[dependencies]
serde = "1"
[target.'cfg(unix)'.dependencies]
os-wrapper = { package = "rustix", version = "1" }
[target.x86_64-pc-windows-msvc.dev-dependencies]
winapi-util = "0.1"
''')
    assert target_dependencies(manifest) == {"os_wrapper", "winapi_util"}
    dependency_use = platform_dependency_uses(target_dependencies(manifest))
    for source in ("os_wrapper::fs::stat(path)", "use {serde, winapi_util};", "extern crate os_wrapper as os;"):
        assert dependency_use.search(source), source
    assert not dependency_use.search("use serde::Serialize;\nlet os_wrapper = value;")


def test_portable_rust_has_no_platform_branches():
    crates = SCRIPT.parent.parent / "crates"
    types = crates / "owlspace-types"
    assert not target_dependencies(tomllib.loads((types / "Cargo.toml").read_text())), (
        "Shared DTO crate must not declare target-specific dependencies"
    )
    types_sources = sorted(types.rglob("*.rs"))
    assert types_sources, "Expected Rust sources for the shared DTO crate"
    for path in types_sources:
        assert not PLATFORM_CODE.search(path.read_text()), f"Shared DTO crate must stay platform-independent: {path}"

    dependencies = set().union(*(
        target_dependencies(tomllib.loads((crates / crate / "Cargo.toml").read_text()))
        for crate in ("owlspace-cli", "owlspace-client")
    ))
    dependency_use = platform_dependency_uses(dependencies)
    for path in sorted(ci["PORTABLE_RUST"]):
        source = (crates.parent / path).read_text()
        assert not PLATFORM_CODE.search(source) and not (dependency_use and dependency_use.search(source)), (
            f"Platform-specific source must select the native platform matrix: {path}"
        )
        for event in ("pull_request", "push"):
            assert ci["select_checks"]({path}, event) == dispatch("checks", "cli"), path


def test_git_diff_keeps_both_sides_of_cross_component_renames():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git = ["git", "-C", directory, "-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test"]
        old = "crates/owlspace-server/web/tests/foo\nbar"
        new = "crates/owlspace-client/src/foo\nbar"
        for path in (old, new):
            (root / path).parent.mkdir(parents=True, exist_ok=True)
        subprocess.run([*git, "init", "--quiet"], check=True)
        (root / old).write_text("fixture\n")
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "commit", "-qm", "base"], check=True)
        base = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
        subprocess.run([*git, "mv", old, new], check=True)
        subprocess.run([*git, "commit", "-qm", "move"], check=True)
        git_output = subprocess.check_output
        with patch.object(subprocess, "check_output", side_effect=lambda args: git_output(args, cwd=root)):
            paths = ci["changed_paths"](base)
        assert paths == {old, new}
        assert ci["select_checks"](paths, "pull_request") == dispatch("web", "cli", "checks", "native_platforms")


def test_dispatch_uses_git_blob_sizes_for_package_source():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git = ["git", "-C", directory, "-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test"]
        subprocess.run([*git, "init", "--quiet"], check=True)
        subprocess.run([*git, "commit", "--allow-empty", "-qm", "base"], check=True)
        client_source = "crates/owlspace-client/src/asset\nname.dat"
        for path, excess, expected in (
            (client_source, 0, dispatch("checks", "cli", "native_platforms")),
            (client_source, 1, dispatch("checks", "cli", "package", "native_platforms")),
            ("crates/owlspace-server/web/src/large.woff2", 1, dispatch("pwa", "web", "package", image="prebuilt")),
            ("crates/owlspace-server/tests/large.json", 1, dispatch("server", "checks", "worker", image="prebuilt")),
        ):
            base = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
            source = root / path
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_bytes(b"x" * (1024 * 1024 + excess))
            subprocess.run([*git, "add", "--", path], check=True)
            subprocess.run([*git, "commit", "-qm", "source"], check=True)
            # The checkout's working copy need not match the committed input.
            source.write_bytes(b"temporary")
            process = run_gate("paths", "pull_request", base, cwd=root)
            assert read_dispatch(process) == expected, (path, excess)
            assert read_dispatch(run_gate("paths", "pull_request", base, cwd=root, DRAFT_PR="true")) == dispatch()


def test_missing_base_recovers_only_for_push():
    with tempfile.TemporaryDirectory() as directory:
        upstream = Path(directory) / "upstream"
        checkout = Path(directory) / "checkout"
        subprocess.run(["git", "init", "--quiet", upstream], check=True)
        git = ["git", "-C", upstream, "-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test"]
        subprocess.run([*git, "commit", "--allow-empty", "-qm", "base"], check=True)
        base = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
        subprocess.run([*git, "commit", "--allow-empty", "-qm", "head"], check=True)
        subprocess.run(["git", "clone", "--quiet", "--depth=1", upstream.as_uri(), checkout], check=True)

        def run(mode, event, sha):
            return run_gate(mode, event, sha, cwd=checkout)

        pr = run("paths", "pull_request", base)
        assert pr.returncode != 0 and "missing from the checkout" in pr.stderr
        assert run("base", "pull_request", "").returncode != 0
        for invalid in ("", "not-a-commit-sha"):
            rejected = run("paths", "push", invalid)
            assert rejected.returncode != 0 and "expected a base commit SHA" in rejected.stderr, rejected
        fetched = run("base", "push", base)
        assert fetched.returncode == 0 and fetched.stdout.strip() == base, fetched
        assert read_dispatch(run("paths", "push", base)) == dispatch()

        missing = "f" * 40
        fallback = run("paths", "push", missing)
        assert fallback.returncode == 0 and "unavailable at origin" in fallback.stderr, fallback
        assert read_dispatch(fallback) == full_dispatch()
        assert read_dispatch(run("paths", "push", "0" * 40)) == full_dispatch()
        no_base = run("base", "push", missing)
        assert no_base.returncode == 0 and not no_base.stdout.strip(), no_base

        # A transport failure is not evidence that the remote no longer has the commit.
        subprocess.run(["git", "-C", checkout, "remote", "set-url", "origin", str(upstream / "missing")], check=True)
        failed = run("paths", "push", missing)
        assert failed.returncode != 0 and "could not fetch base commit" in failed.stderr, failed


def run_gate(*args, cwd=None, **env):
    return subprocess.run([sys.executable, SCRIPT, *args], capture_output=True, text=True, cwd=cwd,
                          env={**os.environ, "DRAFT_PR": "false", **env})


def read_dispatch(process):
    assert process.returncode == 0, process
    outputs = dict(line.split("=", 1) for line in process.stdout.splitlines())
    return {key: {"true": True, "false": False}.get(value, value) for key, value in outputs.items()}


def needs_results(jobs, passing):
    return {job: {"result": "success" if job in passing else "skipped"} for job in jobs}


def assert_wrong_results_rejected(verify, needs):
    with redirect_stdout(StringIO()):
        assert verify(needs) == 0, needs
        for job, data in needs.items():
            wrong = "skipped" if data["result"] == "success" else "success"
            for outcome in ("failure", "cancelled", wrong, None):
                modified = data | {"result": outcome} if outcome else {k: v for k, v in data.items() if k != "result"}
                assert verify(needs | {job: modified}) == 1, (job, outcome)
        assert verify({job: data for job, data in needs.items() if job != "image"}) == 1
        assert verify(needs | {"unexpected-job": {"result": "failure"}}) == 1


def assert_invalid(verify, diagnostic):
    with redirect_stdout(StringIO()):
        try:
            verify()
        except ValueError as error:
            assert diagnostic in str(error), error
        else:
            raise AssertionError(f"expected invalid input: {diagnostic}")


def outer_needs(outputs, *running):
    needs = needs_results(OUTER_JOBS, ("changes", "hygiene", "workflows", *running))
    needs["changes"]["outputs"] = {name: str(value).lower() for name, value in outputs.items()}
    return needs


def test_draft_pull_request_keeps_required_light_checks():
    outputs = ci["select_checks"]({"Makefile", "site/index.html", "Dockerfile"}, "pull_request", draft=True)
    assert outputs == dispatch()
    needs = outer_needs(outputs)
    assert_wrong_results_rejected(lambda results: ci["verify_checks"](results, draft=True), needs)
    selected = outer_needs(full_dispatch(image="source"), "rust", "image", "web", "site", "docs")
    assert_invalid(lambda: ci["verify_checks"](selected, draft=True), "selected a heavy check")
    for event in ("push", "schedule", "workflow_dispatch"):
        assert ci["select_checks"]({"Makefile"}, event, draft=True) == full_dispatch()


def test_outer_verifier_rejects_bad_dispatch_and_missing_results():
    verify = ci["verify_checks"]
    for outputs, passing in (
        (dispatch(), ()), (dispatch("web"), ("web",)), (dispatch("docs"), ("docs",)), (dispatch(image="source"), ("image",)),
    ):
        assert_wrong_results_rejected(verify, outer_needs(outputs, *passing))

    needs = outer_needs(dispatch())
    assert run_gate("verify", CI_NEEDS=json.dumps(needs)).returncode == 0
    assert run_gate("verify", CI_NEEDS=json.dumps(needs | {"hygiene": {"result": "failure"}})).returncode == 1
    assert run_gate("verify", CI_NEEDS="{").stderr.startswith("CI Gate:")
    outputs = needs["changes"]["outputs"]
    for job in outputs:
        for invalid in (None, "", "invalid", False):
            needs["changes"]["outputs"] = outputs | {job: invalid} if invalid is not None else {
                key: value for key, value in outputs.items() if key != job
            }
            assert_invalid(lambda: verify(needs), f"{job}:")


def test_inner_and_outer_compare_nested_outcomes_and_matrix():
    for outputs, suites, jobs in (
        (dispatch("package"), (), ("package",)),
        (dispatch("deny"), (), ("deny",)),
        (dispatch("worker"), (), ("build-linux", "worker")),
        (dispatch(image="prebuilt"), (), ("build-linux", "image")),
        (dispatch("pwa", "web", image="prebuilt"), ("pwa",), ("build-linux", "pg", "image")),
        (dispatch("checks", "cli"), ("cli-e2e",), ("checks", "build-linux", "pg", "cli-linux")),
        (dispatch("pwa", "web", "checks", "cli", image="prebuilt"), ("cli-e2e", "pwa"),
         ("checks", "build-linux", "pg", "cli-linux", "image")),
        (dispatch("checks", "cli", "native_platforms"), ("cli-e2e",),
         ("checks", "build-linux", "pg", "cli-linux", "cli-platforms")),
        (dispatch("checks", "server", "worker"), SERVER_SUITES, ("checks", "build-linux", "pg", "worker")),
        (full_dispatch(image="prebuilt"), SERVER_SUITES, RUST_JOBS),
    ):
        decisions = {name: outputs[name] for name in RUST_FLAGS} | {"image": outputs["image"] == "prebuilt"}
        inner = needs_results(RUST_JOBS, jobs)
        if suites:
            matrix = {"include": [{"suite": s, "versity": s == "server-pg-s3", "interop": s == "server-pg-interop"}
                                  for s in suites]}
            inner["build-linux"]["outputs"] = {"matrix": json.dumps(matrix)}
        outer = outer_needs(outputs, "rust", *(job for job in ("web", "site", "docs") if outputs[job]))

        def verify_inner(results):
            return ci["verify_rust_checks"](results, decisions)

        def verify_nested(results):
            outer["rust"]["outputs"] = {"observed": json.dumps(results)}
            return ci["verify_checks"](outer)

        for verify in (verify_inner, verify_nested):
            assert_wrong_results_rejected(verify, inner)
            if suites:
                wrong = {"include": [*matrix["include"][:-1], {**matrix["include"][-1], "interop": True}]}
                with redirect_stdout(StringIO()):
                    for invalid in ({}, {"matrix": json.dumps(wrong)}, {"matrix": '{"include":[]}'}):
                        assert verify(inner | {"build-linux": {"result": "success", "outputs": invalid}}) == 1

        with redirect_stdout(StringIO()):
            assert verify_nested(inner) == 0
        assert_wrong_results_rejected(ci["verify_checks"], outer)
        outer["rust"]["outputs"] = {}
        assert_invalid(lambda: ci["verify_checks"](outer), "Missing Rust workflow results")

    env = {name.upper(): str(value).lower() for name, value in decisions.items()}
    with tempfile.TemporaryDirectory() as directory:
        observed = Path(directory) / "output"
        process = run_gate("verify-rust", CI_NEEDS=json.dumps(inner), GITHUB_OUTPUT=str(observed), **env)
        assert process.returncode == 0, process
        assert json.loads(observed.read_text().removeprefix("observed=")) == inner
    failed = run_gate("verify-rust", CI_NEEDS=json.dumps(inner | {"pg": {"result": "failure"}}), **env)
    assert failed.returncode == 1, failed
    invalid = run_gate("verify-rust", CI_NEEDS=json.dumps(inner), **(env | {"SERVER": "0"}))
    assert invalid.returncode == 1 and "CI Gate: SERVER:" in invalid.stderr, invalid


def test_full_check_events_without_a_git_base():
    for event in ("schedule", "workflow_dispatch"):
        base = run_gate("base", event, "")
        assert base.returncode == 0 and not base.stdout.strip(), base
        assert read_dispatch(run_gate("paths", event, "")) == full_dispatch()


if __name__ == "__main__":
    test_path_dispatch()
    test_unknown_and_workspace_inputs_run_all_checks()
    test_known_surfaces_select_the_union_of_applicable_checks()
    test_platform_guard_detects_target_checks_and_dependencies()
    test_portable_rust_has_no_platform_branches()
    test_git_diff_keeps_both_sides_of_cross_component_renames()
    test_dispatch_uses_git_blob_sizes_for_package_source()
    test_missing_base_recovers_only_for_push()
    test_draft_pull_request_keeps_required_light_checks()
    test_outer_verifier_rejects_bad_dispatch_and_missing_results()
    test_inner_and_outer_compare_nested_outcomes_and_matrix()
    test_full_check_events_without_a_git_base()
    print("CI dispatch and required check outcomes passed")
