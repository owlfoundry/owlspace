#!/usr/bin/env python3
"""Regression tests for CI path dispatch and required job outcomes."""

from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().with_name("ci-gate.py")
ci = runpy.run_path(str(SCRIPT))


def test_path_dispatch():
    select = ci["select_checks"]
    assert select({"docs/guide.md"}, "pull_request") == dict(rust=False, web=False, site=False, image="none")
    assert select({"site/scripts/sweep-previews.sh"}, "push") == dict(rust=False, web=False, site=True, image="none")
    assert select({"deploy/cloudflare/worker/src/index.ts"}, "pull_request") == dict(rust=True, web=False, site=False, image="none")
    assert select({"crates/owlspace-types/src/lib.rs"}, "pull_request") == dict(rust=True, web=True, site=False, image="prebuilt")
    assert select({"scripts/release/check-server-package.sh"}, "push")["rust"] is True
    assert select({"scripts/ci-server-test-times.tsv"}, "pull_request") == dict(rust=True, web=False, site=False, image="none")
    assert select({".github/workflows/ci.yml"}, "pull_request") == dict(rust=True, web=True, site=True, image="prebuilt")
    assert select(set(), "workflow_dispatch", run_all=True) == dict(rust=True, web=True, site=True, image="none")


def test_image_source_and_packaging_inputs():
    select = ci["select_checks"]
    for path in (
        "crates/owlspace-server/src/lib.rs", "crates/owlspace-server/migrations/20261207113000_core.sql",
        "crates/owlspace-server/skills/discuss-and-share/SKILL.md", "crates/owlspace-server/web/src/main.ts",
        "crates/owlspace-client/src/lib.rs", "deploy/self-host/compose.yaml",
    ):
        assert select({path}, "pull_request")["image"] == "prebuilt", path
        assert select({path}, "push")["image"] == "none", path
    for path in ("Dockerfile", ".dockerignore", "scripts/docker/smoke-server-image.sh"):
        assert select({path, "crates/owlspace-server/src/lib.rs"}, "pull_request")["image"] == "source", path
    for path in (
        "crates/owlspace-server/tests/integration.rs", "crates/owlspace-client/tests/client.rs",
        "crates/owlspace-server/web/tests/dist.audit.mjs", "crates/owlspace-server/web/README.md", "deploy/self-host/README.md",
    ):
        assert select({path}, "pull_request")["image"] == "none", path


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
        (root / "crates").mkdir()
        git("mv", "site/foo\nbar", "crates/foo\nbar")
        git("-c", "user.name=CI fixture", "-c", "user.email=fixture@example.test", "commit", "-qm", "move")
        git_output = subprocess.check_output
        with patch.object(subprocess, "check_output", side_effect=lambda args: git_output(args, cwd=root)):
            assert ci["changed_paths"](base) == {"site/foo\nbar", "crates/foo\nbar"}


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
        assert unchanged.stdout.splitlines() == ["rust=false", "web=false", "site=false", "image=none"]

        missing = "f" * 40
        fallback = run("paths", "push", missing)
        assert fallback.returncode == 0 and "unavailable at origin" in fallback.stderr, fallback
        assert fallback.stdout.splitlines() == ["rust=true", "web=true", "site=true", "image=none"]
        no_base = run("base", "push", missing)
        assert no_base.returncode == 0 and not no_base.stdout.strip(), no_base

        # A transport failure is not evidence that the remote no longer has the commit.
        subprocess.run(["git", "-C", checkout, "remote", "set-url", "origin", str(upstream / "missing")], check=True)
        failed = run("paths", "push", missing)
        assert failed.returncode != 0 and "could not fetch base commit" in failed.stderr, failed


def test_gate_requires_success_only_for_expected_checks():
    verify = ci["verify_checks"]
    needs = {job: {"result": "success"} for job in ("hygiene", "workflows", "changes", "rust")}
    needs.update({job: {"result": "skipped"} for job in ("site", "web", "image")})
    needs["changes"]["outputs"] = dict(rust="false", site="false", web="false", image="prebuilt")
    with redirect_stdout(StringIO()):
        assert verify(needs) == 0  # Deploy-only PR: Rust supplies the prebuilt server.
        for job in ("hygiene", "workflows", "changes", "rust"):
            for outcome in ("failure", "cancelled", "skipped"):
                needs[job]["result"] = outcome
                assert verify(needs) == 1, (job, outcome)
            needs[job]["result"] = "success"
        needs["changes"]["outputs"]["image"] = "source"
        needs["rust"]["result"] = "skipped"
        assert verify(needs) == 1  # Missing source smoke check.
        needs["image"]["result"] = "success"
        assert verify(needs) == 0
        needs["changes"]["outputs"]["image"] = "none"
        assert verify(needs) == 1  # Unrelated job ran instead of being skipped.
        needs["image"]["result"] = "skipped"
        assert verify(needs) == 0  # Docs-only PR: only repository checks are needed.
        del needs["changes"]["outputs"]["web"]
        assert verify(needs) == 1


if __name__ == "__main__":
    test_path_dispatch()
    test_image_source_and_packaging_inputs()
    test_git_diff_keeps_both_sides_of_cross_component_renames()
    test_missing_base_recovers_only_for_push()
    test_gate_requires_success_only_for_expected_checks()
    print("CI dispatch and required check outcomes passed")
