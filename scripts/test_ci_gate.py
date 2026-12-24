#!/usr/bin/env python3
"""Regression tests for CI path dispatch and required job outcomes."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().with_name("ci-gate.py")
ci = runpy.run_path(str(SCRIPT))


def dispatch(*jobs, image="none"):
    return {job: job in jobs for job in ("rust", "web", "site", "package", "native_platforms", "deny")} | {"image": image}


def full_dispatch(*, image="none"):
    return dispatch("rust", "web", "site", "package", "native_platforms", "deny", image=image)


def test_pr_path_dispatch():
    for paths, expected in (
        (("docs/guide.md", "deploy/self-host/README.md"), dispatch()),
        (("deploy/cloudflare/worker/src/index.ts", "scripts/ci-server-test-times.tsv",
          "crates/owlspace-server/tests/integration.rs"), dispatch("rust")),
        (("crates/owlspace-server/web/eslint.config.js",), dispatch("rust", "web", image="prebuilt")),
        (("crates/owlspace-server/web/tests/dist.audit.mjs", "crates/owlspace-server/web/README.md"),
         dispatch("rust", "web")),
        (("crates/owlspace-cli/src/main.rs", "crates/owlspace-client/src/lib.rs",
          "crates/owlspace-cli/tests/native_adapters.rs", "crates/owlspace-client/tests/client.rs"),
         dispatch("rust", "native_platforms")),
        (("crates/owlspace-cli/skills/owlspace/SKILL.md", "crates/owlspace-cli/README.md",
          "crates/owlspace-client/examples/demo.rs"), dispatch("rust", "package", "native_platforms")),
        (("crates/owlspace-types/tests/contracts.rs", "crates/owlspace-types/tests/fixtures/Cargo.toml"),
         dispatch("rust", "web", image="prebuilt")),
        (("crates/owlspace-types/src/lib.rs",), dispatch("rust", "web", "package", image="prebuilt")),
        (("Cargo.toml", "Cargo.lock", "crates/owlspace-client/Cargo.toml", "crates/owlspace-cli/Cargo.toml"),
         dispatch("rust", "package", "native_platforms", "deny", image="prebuilt")),
        (("crates/owlspace-types/Cargo.toml",), dispatch("rust", "web", "package", "deny", image="prebuilt")),
        (("crates/owlspace-server/Cargo.toml",), dispatch("rust", "package", "deny", image="prebuilt")),
        (("deny.toml",), dispatch("rust", "deny")),
        ((".cargo/config.toml", "rust-toolchain.toml"), dispatch("rust", "package", "native_platforms", image="prebuilt")),
        (("crates/owlspace-server/src/lib.rs", "crates/owlspace-server/src/pwa_integrity.rs",
          "crates/owlspace-server/build.rs",
          "crates/owlspace-server/migrations/20261207113000_core.sql",
          "crates/owlspace-server/skills/discuss-and-share/SKILL.md"), dispatch("rust", "package", image="prebuilt")),
        (("crates/owlspace-server/web/src/main.ts",), dispatch("rust", "web", image="prebuilt")),
        (("crates/owlspace-server/web/package.json", "crates/owlspace-server/web/vite.config.ts",
          "crates/owlspace-server/web/index.html", "crates/owlspace-server/web/tsconfig.json",
          "crates/owlspace-server/web/pnpm-lock.yaml", "crates/owlspace-server/web/pnpm-workspace.yaml",
          "crates/owlspace-server/web/scripts/hash-dist.mjs", "crates/owlspace-server/web/dist/asset.js",
          "crates/owlspace-server/web/public/icons/app.svg"), dispatch("rust", "web", "package", image="prebuilt")),
        (("README.md", "LICENSE-BSD-3-Clause", ".gitignore", "scripts/release/check-server-package.sh",
          ".github/workflows/release.yml"), dispatch("rust", "package")),
        (("crates/owlspace-types/examples/demo.rs", "crates/owlspace-types/docs/data.txt",
          "crates/owlspace-types/src/.gitignore"), dispatch("rust", "web", "package", image="prebuilt")),
        (("Makefile",), dispatch("rust", "web", "package")),
        (("LICENSE",), dispatch("rust", "package", image="prebuilt")),
        (("deploy/self-host/compose.yaml", ".github/workflows/image-smoke.yml"), dispatch(image="prebuilt")),
        ((".github/workflows/rust.yml",), dispatch("rust", "package", "native_platforms", "deny")),
        ((".github/workflows/ci.yml", "scripts/ci-gate.py"), full_dispatch(image="prebuilt")),
    ):
        for path in paths:
            assert ci["select_checks"]({path}, "pull_request") == expected, path

    for path in ("Dockerfile", ".dockerignore", "scripts/docker/smoke-server-image.sh"):
        assert ci["select_checks"]({path, "crates/owlspace-server/src/lib.rs"}, "pull_request") == dispatch(
            "rust", "package", image="source"
        ), path


def test_main_push_path_dispatch():
    for paths, expected in (
        (("docs/guide.md", "deploy/self-host/compose.yaml", "Dockerfile"), dispatch()),
        (("site/scripts/sweep-previews.sh",), dispatch("site")),
        (("deploy/cloudflare/worker/src/index.ts", "scripts/ci-server-test-times.tsv",
          "crates/owlspace-server/tests/integration/files.rs"), dispatch("rust")),
        (("crates/owlspace-server/web/tests/source.test.mjs",), dispatch("rust", "web")),
        (("crates/owlspace-server/src/lib.rs",), dispatch("rust", "package")),
        ((".gitignore",), dispatch("rust", "package")),
        (("crates/owlspace-server/web/src/App.tsx",), dispatch("rust", "web")),
        (("crates/owlspace-types/src/lib.rs",), dispatch("rust", "web", "package")),
        (("crates/owlspace-cli/src/main.rs", "crates/owlspace-client/src/lib.rs",
          "crates/owlspace-cli/tests/native_adapters.rs", "crates/owlspace-client/tests/client.rs"),
         dispatch("rust", "native_platforms")),
        (("deny.toml",), dispatch("rust", "deny")),
        (("crates/owlspace-cli/Cargo.toml", ".github/workflows/rust.yml"),
         dispatch("rust", "package", "native_platforms", "deny")),
        ((".github/workflows/ci.yml", "scripts/ci-gate.py"), full_dispatch()),
    ):
        for path in paths:
            assert ci["select_checks"]({path}, "push") == expected, path


def test_git_diff_keeps_both_sides_of_cross_component_renames():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)

        def git(*args):
            return subprocess.check_output(["git", "-C", directory, *args], text=True).strip()

        git("init", "--quiet")
        (root / "site").mkdir()
        (root / "site/foo\nbar").write_text("fixture\n")
        (root / "deny.toml").write_text("[advisories]\n")
        git("add", ".")
        git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "base")
        base = git("rev-parse", "HEAD")
        (root / "crates/owlspace-cli/skills").mkdir(parents=True)
        git("mv", "site/foo\nbar", "crates/owlspace-cli/skills/foo\nbar")
        git("mv", "deny.toml", "site/old-deny.toml")
        git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "move")
        git_output = subprocess.check_output
        with patch.object(subprocess, "check_output", side_effect=lambda args: git_output(args, cwd=root)):
            paths = ci["changed_paths"](base)
        assert paths == {"site/foo\nbar", "crates/owlspace-cli/skills/foo\nbar", "deny.toml", "site/old-deny.toml"}
        assert ci["select_checks"](paths, "pull_request") == dispatch(
            "rust", "site", "package", "native_platforms", "deny"
        )


def test_dispatch_uses_git_blob_sizes_for_package_source():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        git = ["git", "-C", directory, "-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test"]
        subprocess.run([*git, "init", "--quiet"], check=True)
        subprocess.run([*git, "commit", "--allow-empty", "-qm", "base"], check=True)
        client_source = "crates/owlspace-client/src/asset\nname.dat"
        for path, excess, expected in (
            (client_source, 0, dispatch("rust", "native_platforms")),
            (client_source, 1, dispatch("rust", "package", "native_platforms")),
            ("crates/owlspace-types/tests/large.json", 1, dispatch("rust", "web", "package", image="prebuilt")),
            ("crates/owlspace-server/web/src/large.woff2", 1, dispatch("rust", "web", "package", image="prebuilt")),
            ("crates/owlspace-server/tests/large.json", 1, dispatch("rust")),
        ):
            base = subprocess.check_output([*git, "rev-parse", "HEAD"], text=True).strip()
            source = root / path
            source.parent.mkdir(parents=True, exist_ok=True)
            source.write_bytes(b"x" * (1024 * 1024 + excess))
            subprocess.run([*git, "add", "--", path], check=True)
            subprocess.run([*git, "commit", "-qm", "source"], check=True)
            # The checkout's working copy need not match the committed input.
            source.write_bytes(b"temporary")
            process = subprocess.run([sys.executable, SCRIPT, "paths", "pull_request", base],
                                     cwd=root, capture_output=True, text=True, check=True)
            assert read_dispatch(process) == expected, (path, excess)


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
            return subprocess.run([sys.executable, SCRIPT, mode, event, sha],
                                  cwd=checkout, capture_output=True, text=True)

        # The parent exists remotely but is missing from the shallow checkout.
        pr = run("paths", "pull_request", base)
        assert pr.returncode != 0 and "missing from the checkout" in pr.stderr
        assert run("base", "pull_request", "").returncode != 0
        for invalid in ("", "not-a-commit-sha"):
            rejected = run("paths", "push", invalid)
            assert rejected.returncode != 0 and "expected a base commit SHA" in rejected.stderr, rejected
        fetched = run("base", "push", base)
        assert fetched.returncode == 0 and fetched.stdout.strip() == base, fetched
        unchanged = run("paths", "push", base)
        assert unchanged.returncode == 0, unchanged
        assert read_dispatch(unchanged) == dispatch()

        missing = "f" * 40
        fallback = run("paths", "push", missing)
        assert fallback.returncode == 0 and "unavailable at origin" in fallback.stderr, fallback
        assert read_dispatch(fallback) == full_dispatch()
        zero_base = run("paths", "push", "0" * 40)
        assert zero_base.returncode == 0, zero_base
        assert read_dispatch(zero_base) == read_dispatch(fallback)
        no_base = run("base", "push", missing)
        assert no_base.returncode == 0 and not no_base.stdout.strip(), no_base

        # A transport failure is not evidence that the remote no longer has the commit.
        subprocess.run(["git", "-C", checkout, "remote", "set-url", "origin", str(upstream / "missing")], check=True)
        failed = run("paths", "push", missing)
        assert failed.returncode != 0 and "could not fetch base commit" in failed.stderr, failed


def read_dispatch(process):
    outputs = dict(line.split("=", 1) for line in process.stdout.splitlines())
    return {key: {"true": True, "false": False}.get(value, value) for key, value in outputs.items()}


def needs_results(jobs, passing):
    return {job: {"result": "success" if job in passing else "skipped"} for job in jobs}


def assert_wrong_results_rejected(verify, needs):
    with redirect_stdout(StringIO()):
        assert verify(needs) == 0, needs
        for job, data in needs.items():
            wrong = "skipped" if data["result"] == "success" else "success"
            for outcome in ("failure", "cancelled", wrong):
                assert verify(needs | {job: data | {"result": outcome}}) == 1, (job, outcome)
            if job != "changes":  # Changes also owns the dispatch outputs.
                assert verify(needs | {job: {}}) == 1, (job, "missing result")
        assert verify({job: data for job, data in needs.items() if job != "image"}) == 1
        assert verify(needs | {"unexpected-job": {"result": "failure"}}) == 1


def run_verifier(command, needs, **decisions):
    return subprocess.run([sys.executable, SCRIPT, command], capture_output=True, text=True,
                          env={**os.environ, "CI_NEEDS": json.dumps(needs), **decisions})


def assert_invalid(verify, diagnostic):
    with redirect_stdout(StringIO()):
        try:
            verify()
        except ValueError as error:
            assert diagnostic in str(error), error
        else:
            raise AssertionError(f"expected invalid input: {diagnostic}")


def test_outer_verifier():
    verify = ci["verify_checks"]
    for outputs, passing in (
        (dispatch(), ()),
        (dispatch(image="prebuilt"), ("rust",)),
        (dispatch(image="source"), ("image",)),
        (dispatch("rust"), ("rust",)),
        (dispatch("rust", "deny"), ("rust",)),
        (full_dispatch(image="prebuilt"), ("rust", "web", "site")),
    ):
        needs = needs_results(("changes", "hygiene", "workflows", "rust", "web", "site", "image"),
                              ("changes", "hygiene", "workflows", *passing))
        needs["changes"]["outputs"] = {job: str(value).lower() for job, value in outputs.items()}
        if "rust" in passing:
            deny_result = "success" if outputs["deny"] else "skipped"
            needs["rust"]["outputs"] = {"deny_result": deny_result}
            for wrong in ({}, *({"deny_result": value} for value in ("success", "skipped", "failure", "cancelled")
                                if value != deny_result)):
                rejected = needs | {"rust": {"result": "success", "outputs": wrong}}
                with redirect_stdout(StringIO()) as output:
                    assert verify(rejected) == 1, rejected
                assert "Rust workflow deny:" in output.getvalue(), rejected
        assert_wrong_results_rejected(verify, needs)

    # The raw dispatch outputs must be validated even when GitHub has treated
    # a missing or malformed value as false in a job condition or input.
    needs = needs_results(("changes", "hygiene", "workflows", "rust", "web", "site", "image"),
                          ("changes", "hygiene", "workflows"))
    outputs = {job: str(value).lower() for job, value in dispatch().items()}
    needs["changes"]["outputs"] = outputs
    assert run_verifier("verify", needs).returncode == 0
    assert run_verifier("verify", needs | {"hygiene": {"result": "failure"}}).returncode == 1
    for job in outputs:
        for invalid in (None, "", "invalid", False):
            needs["changes"]["outputs"] = outputs | {job: invalid} if invalid is not None else {
                key: value for key, value in outputs.items() if key != job
            }
            assert_invalid(lambda: verify(needs), f"{job}:")
    for job in ("package", "native_platforms", "deny"):
        # The prebuilt-only Rust call is insufficient for these components.
        needs["changes"]["outputs"] = outputs | {job: "true", "image": "prebuilt"}
        assert_invalid(lambda: verify(needs), "require the full Rust workflow")
    invalid = run_verifier("verify", needs, CI_NEEDS="{")
    assert invalid.returncode == 1 and invalid.stderr.startswith("CI Gate:"), invalid


def test_inner_verifier():
    verify = ci["verify_rust_checks"]
    rust_jobs = ("checks", "rust", "cli-linux", "worker")
    for flags, passing in (
        (("false", "false", "false", "false", "true"), ("image",)),  # Prebuilt-only: keep build-linux.
        (("true", "false", "false", "false", "false"), rust_jobs),  # Worker or Linux test inputs only.
        (("true", "false", "false", "true", "false"), (*rust_jobs, "deny")),  # Deny policy input.
        (("true", "true", "false", "false", "true"), (*rust_jobs, "package", "image")),  # Package input.
        (("true", "false", "true", "false", "false"), (*rust_jobs, "cli-platforms")),  # CLI-only input.
        (("true", "true", "true", "true", "false"), (*rust_jobs, "package", "cli-platforms", "deny")),
    ):
        decisions = dict(zip(("RUN_RUST", "RUN_PACKAGE", "NATIVE_PLATFORMS", "RUN_DENY", "SMOKE_IMAGE"),
                             flags, strict=True))
        needs = needs_results((*rust_jobs, "package", "build-linux", "cli-platforms", "deny", "image"),
                              ("build-linux", *passing))
        assert_wrong_results_rejected(lambda results: verify(results, decisions), needs)
    assert run_verifier("verify-rust", needs, **decisions).returncode == 0
    failed = run_verifier("verify-rust", needs | {"rust": {"result": "failure"}}, **decisions)
    assert failed.returncode == 1, failed
    for job in ("RUN_PACKAGE", "NATIVE_PLATFORMS", "RUN_DENY"):
        flags = dict.fromkeys(decisions, "false") | {job: "true", "SMOKE_IMAGE": "true"}
        assert_invalid(lambda: verify(needs, flags), "require RUN_RUST")

    for job in decisions:
        args = {key: value for key, value in decisions.items() if key != job}
        for invalid in (None, "", "0"):
            flags = args if invalid is None else args | {job: invalid}
            assert_invalid(lambda: verify(needs, flags), f"{job}:")
    invalid = run_verifier("verify-rust", needs, **(decisions | {"RUN_RUST": "0"}))
    assert invalid.returncode == 1 and "CI Gate: RUN_RUST:" in invalid.stderr, invalid


def test_full_dispatch_through_both_verifiers():
    passing = ("changes", "hygiene", "workflows", "rust", "web", "site")
    rust_jobs = ("checks", "package", "build-linux", "rust", "cli-linux", "worker", "cli-platforms", "deny")
    for event in ("schedule", "workflow_dispatch"):
        base = subprocess.run([sys.executable, SCRIPT, "base", event, ""], capture_output=True, text=True)
        assert base.returncode == 0 and not base.stdout.strip(), base
        result = subprocess.run([sys.executable, SCRIPT, "paths", event, ""], capture_output=True, text=True)
        assert result.returncode == 0, result
        outputs = dict(line.split("=", 1) for line in result.stdout.splitlines())
        assert read_dispatch(result) == full_dispatch()
        # Full-check events must select the matrix even without a fallback from Git.
        assert ci["select_checks"]({"Dockerfile"}, event) == read_dispatch(result)

        needs = needs_results((*passing, "image"), passing)
        needs["changes"]["outputs"] = outputs
        needs["rust"]["outputs"] = {"deny_result": "success"}
        assert_wrong_results_rejected(ci["verify_checks"], needs)

        decisions = dict(RUN_RUST=outputs["rust"], RUN_PACKAGE=outputs["package"], RUN_DENY=outputs["deny"],
                         NATIVE_PLATFORMS=outputs["native_platforms"], SMOKE_IMAGE="false")
        needs = needs_results((*rust_jobs, "image"), rust_jobs)
        assert_wrong_results_rejected(lambda results: ci["verify_rust_checks"](results, decisions), needs)


if __name__ == "__main__":
    test_pr_path_dispatch()
    test_main_push_path_dispatch()
    test_git_diff_keeps_both_sides_of_cross_component_renames()
    test_dispatch_uses_git_blob_sizes_for_package_source()
    test_missing_base_recovers_only_for_push()
    test_outer_verifier()
    test_inner_verifier()
    test_full_dispatch_through_both_verifiers()
    print("CI dispatch and required check outcomes passed")
