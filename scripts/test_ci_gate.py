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
    return {job: job in jobs for job in ("rust", "web", "site", "package", "native_platforms")} | {"image": image}


def test_pr_path_dispatch():
    for paths, expected in (
        (("docs/guide.md", "deploy/self-host/README.md"), dispatch()),
        (("deploy/cloudflare/worker/src/index.ts", "scripts/ci-server-test-times.tsv",
          "crates/owlspace-server/tests/integration.rs"), dispatch("rust")),
        (("crates/owlspace-server/web/eslint.config.js",), dispatch("rust", "web", image="prebuilt")),
        (("crates/owlspace-server/web/tests/dist.audit.mjs", "crates/owlspace-server/web/README.md"),
         dispatch("rust", "web")),
        (("crates/owlspace-cli/src/main.rs", "crates/owlspace-client/src/lib.rs", "crates/owlspace-cli/skills/owlspace/SKILL.md",
          "crates/owlspace-cli/tests/native_adapters.rs", "crates/owlspace-client/tests/client.rs"),
         dispatch("rust", "package", "native_platforms")),
        (("crates/owlspace-types/tests/contracts.rs", "crates/owlspace-types/src/lib.rs"),
         dispatch("rust", "web", "package", "native_platforms", image="prebuilt")),
        (("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/owlspace-client/Cargo.toml"),
         dispatch("rust", "package", "native_platforms", image="prebuilt")),
        ((".cargo/config.toml",), dispatch("rust", "package", "native_platforms", image="prebuilt")),
        (("crates/owlspace-server/src/lib.rs", "crates/owlspace-server/build.rs",
          "crates/owlspace-server/migrations/20261207113000_core.sql",
          "crates/owlspace-server/skills/discuss-and-share/SKILL.md"), dispatch("rust", "package", image="prebuilt")),
        (("crates/owlspace-server/web/src/main.ts", "crates/owlspace-server/web/package.json",
          "crates/owlspace-server/web/pnpm-lock.yaml", "crates/owlspace-server/web/scripts/hash-dist.mjs"),
         dispatch("rust", "web", "package", image="prebuilt")),
        (("README.md", "LICENSE-BSD-3-Clause", ".gitignore", "scripts/release/check-server-package.sh",
          ".github/workflows/release.yml"), dispatch("rust", "package")),
        (("Makefile",), dispatch("rust", "web", "package")),
        (("LICENSE",), dispatch("rust", "package", image="prebuilt")),
        (("deploy/self-host/compose.yaml", ".github/workflows/image-smoke.yml"), dispatch(image="prebuilt")),
        ((".github/workflows/rust.yml",), dispatch("rust", "package", "native_platforms")),
        ((".github/workflows/ci.yml", "scripts/ci-gate.py"),
         dispatch("rust", "web", "site", "package", "native_platforms", image="prebuilt")),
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
        (("crates/owlspace-server/src/lib.rs", ".gitignore"), dispatch("rust", "package")),
        (("crates/owlspace-server/web/src/App.tsx",), dispatch("rust", "web", "package")),
        (("crates/owlspace-cli/src/main.rs", ".github/workflows/rust.yml"),
         dispatch("rust", "package", "native_platforms")),
        ((".github/workflows/ci.yml", "scripts/ci-gate.py"),
         dispatch("rust", "web", "site", "package", "native_platforms")),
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
        git("add", ".")
        git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "base")
        base = git("rev-parse", "HEAD")
        (root / "crates/owlspace-cli/src").mkdir(parents=True)
        git("mv", "site/foo\nbar", "crates/owlspace-cli/src/foo\nbar")
        git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "move")
        git_output = subprocess.check_output
        with patch.object(subprocess, "check_output", side_effect=lambda args: git_output(args, cwd=root)):
            paths = ci["changed_paths"](base)
        assert paths == {"site/foo\nbar", "crates/owlspace-cli/src/foo\nbar"}
        assert ci["select_checks"](paths, "pull_request") == dispatch("rust", "site", "package", "native_platforms")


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
        fetched = run("base", "push", base)
        assert fetched.returncode == 0 and fetched.stdout.strip() == base, fetched
        unchanged = run("paths", "push", base)
        assert unchanged.returncode == 0, unchanged
        assert read_dispatch(unchanged) == dispatch()

        missing = "f" * 40
        fallback = run("paths", "push", missing)
        assert fallback.returncode == 0 and "unavailable at origin" in fallback.stderr, fallback
        assert read_dispatch(fallback) == dispatch("rust", "web", "site", "package", "native_platforms")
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


def test_outer_verifier():
    for outputs, passing in (
        (dispatch(), ()),
        (dispatch(image="prebuilt"), ("rust",)),
        (dispatch(image="source"), ("image",)),
        (dispatch("rust", "web", "site", "package", "native_platforms", image="prebuilt"), ("rust", "web", "site")),
    ):
        needs = needs_results(("changes", "hygiene", "workflows", "rust", "web", "site", "image"),
                              ("changes", "hygiene", "workflows", *passing))
        needs["changes"]["outputs"] = {job: str(value).lower() for job, value in outputs.items()}
        assert_wrong_results_rejected(ci["verify_checks"], needs)

    # The raw dispatch outputs must be validated even when GitHub has treated
    # a missing or malformed value as false in a job condition or input.
    needs = needs_results(("changes", "hygiene", "workflows", "rust", "web", "site", "image"),
                          ("changes", "hygiene", "workflows"))
    outputs = {job: str(value).lower() for job, value in dispatch().items()}
    needs["changes"]["outputs"] = outputs
    for job in outputs:
        for invalid in (None, "", "invalid", False):
            needs["changes"]["outputs"] = outputs | {job: invalid} if invalid is not None else {
                key: value for key, value in outputs.items() if key != job
            }
            result = run_verifier("verify", needs)
            assert result.returncode == 1 and f"CI Gate: {job}:" in result.stderr, (job, invalid, result)
    for job in ("package", "native_platforms"):
        needs["changes"]["outputs"] = outputs | {job: "true"}
        result = run_verifier("verify", needs)
        assert result.returncode == 1 and "require the full Rust workflow" in result.stderr, result


def test_inner_verifier():
    rust_jobs = ("checks", "rust", "cli-linux", "worker", "deny")
    for flags, passing in (
        (("false", "false", "false", "true"), ("image",)),  # Prebuilt-only: keep build-linux.
        (("true", "false", "false", "false"), rust_jobs),  # Worker or Linux test inputs only.
        (("true", "true", "false", "true"), (*rust_jobs, "package", "image")),  # Server build input.
        (("true", "true", "true", "false"), (*rust_jobs, "package", "cli-platforms")),  # Full Rust CI.
    ):
        decisions = dict(zip(("RUN_RUST", "RUN_PACKAGE", "NATIVE_PLATFORMS", "SMOKE_IMAGE"), flags, strict=True))
        needs = needs_results((*rust_jobs, "package", "build-linux", "cli-platforms", "image"), ("build-linux", *passing))
        assert_wrong_results_rejected(lambda results: ci["verify_rust_checks"](results, decisions), needs)
    assert run_verifier("verify-rust", needs, **decisions).returncode == 0

    with patch.dict(os.environ):
        for job in decisions:
            os.environ.pop(job, None)
            args = {key: value for key, value in decisions.items() if key != job}
            for invalid in (None, "", "0"):
                if invalid is not None:
                    args[job] = invalid
                result = run_verifier("verify-rust", needs, **args)
                assert result.returncode == 1 and f"CI Gate: {job}:" in result.stderr, (job, invalid, result)


def test_full_dispatch_through_both_verifiers():
    passing = ("changes", "hygiene", "workflows", "rust", "web", "site")
    rust_jobs = ("checks", "package", "build-linux", "rust", "cli-linux", "worker", "cli-platforms", "deny")
    for event in ("schedule", "workflow_dispatch"):
        base = subprocess.run([sys.executable, SCRIPT, "base", event, ""], capture_output=True, text=True)
        assert base.returncode == 0 and not base.stdout.strip(), base
        result = subprocess.run([sys.executable, SCRIPT, "paths", event, ""], capture_output=True, text=True)
        assert result.returncode == 0, result
        outputs = dict(line.split("=", 1) for line in result.stdout.splitlines())
        assert read_dispatch(result) == dispatch("rust", "web", "site", "package", "native_platforms")
        # Full-check events must select the matrix even without a fallback from Git.
        assert ci["select_checks"]({"Dockerfile"}, event) == read_dispatch(result)

        needs = needs_results((*passing, "image"), passing)
        needs["changes"]["outputs"] = outputs
        assert_wrong_results_rejected(ci["verify_checks"], needs)

        decisions = dict(RUN_RUST=outputs["rust"], RUN_PACKAGE=outputs["package"],
                         NATIVE_PLATFORMS=outputs["native_platforms"], SMOKE_IMAGE="false")
        needs = needs_results((*rust_jobs, "image"), rust_jobs)
        assert_wrong_results_rejected(lambda results: ci["verify_rust_checks"](results, decisions), needs)


if __name__ == "__main__":
    test_pr_path_dispatch()
    test_main_push_path_dispatch()
    test_git_diff_keeps_both_sides_of_cross_component_renames()
    test_missing_base_recovers_only_for_push()
    test_outer_verifier()
    test_inner_verifier()
    test_full_dispatch_through_both_verifiers()
    print("CI dispatch and required check outcomes passed")
