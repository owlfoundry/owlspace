#!/usr/bin/env python3
"""Regression checks for exact distribution and fail-closed result verification."""

from collections import Counter
from contextlib import redirect_stderr, suppress
from io import StringIO
import os
from pathlib import Path
import runpy
import signal
import subprocess
import sys
import tempfile
import time


ci = runpy.run_path(str(Path(__file__).with_name("ci-rust-tests.py")))


def test_partition():
    fixture = ci["VERSITY"] | {ci["MCP"], "cli_e2e::test", "new::unmeasured"} | {
        f"weighted::{number}" for number in range(12)
    }
    inventory = {(ci["SERVER"], "integration", "integration-bin", name) for name in fixture}
    inventory.add(("crates/owlspace-cli", "cli", "cli-bin", "native_test"))
    notification = "notifications::interop::test"
    inventory.add((ci["SERVER"], "owlspace_server", "lib-bin", notification))
    weights = {"weighted::0": 7.0, "weighted::1": 4.0, "weighted::2": 2.0}
    groups, load = ci["partition"](inventory, weights)
    assert ci["partition"](set(reversed(sorted(inventory))), weights) == (groups, load)
    assert Counter(test for group in groups.values() for test in group) == Counter(inventory)
    assert set(groups) == {row["suite"] for row in ci["matrix"]()["include"]} | {ci["NATIVE"]}
    assert all(groups[suite] for suite in ci["SHARDS"])
    assert max(load.values()) - min(load.values()) <= 3.0
    assert ci["VERSITY"] <= {row[3] for row in groups["server-pg-s3"]}
    assert {ci["MCP"], notification} <= {row[3] for row in groups["server-pg-interop"]}
    assert [row[3] for row in groups[ci["CLI"]]] == ["cli_e2e::test"]


def test_pwa_plan_selects_only_server_unit_and_integration_pwa_tests():
    server = ci["SERVER"]
    unit = (server, "owlspace_server", "lib-bin", "pwa::tests::checks_embedded_hashes")
    integration = (server, "integration", "integration-bin", "pwa::routes_the_embedded_bundle")
    focused = (server, "pwa", "pwa-bin", "pwa::routes_the_embedded_bundle")
    inventory = {unit, integration, focused, (server, "integration", "integration-bin", "cli_e2e::smoke"),
                 ("crates/owlspace-client", "integration", "client-bin", "pwa::unrelated")}
    assert ci["pwa_tests"](inventory, "pwa") == sorted((unit, focused))
    assert ci["pwa_tests"](inventory, "integration") == sorted((unit, integration))
    for target, selected in (("pwa", focused), ("integration", integration)):
        for missing in (unit, selected):
            try:
                ci["pwa_tests"](inventory - {missing}, target)
            except ValueError:
                continue
            raise AssertionError(f"accepted missing PWA target: {missing}")
    assert ci["matrix"]("pwa") == {"include": [{"suite": "pwa", "versity": False, "interop": False}]}
    assert ci["matrix"]("cli-e2e") == {"include": [{"suite": "cli-e2e", "versity": False, "interop": False}]}
    assert [row["suite"] for row in ci["matrix"]("cli-pwa")["include"]] == ["cli-e2e", "pwa"]


def test_missing_or_duplicate_results_fail():
    assert ci["verify"]("test a::b ... ok\ntest x ... ok\n", ["a::b", "x"]) == 2
    for result in (
        "",
        "test a::b ... ignored\ntest x ... ok\n",
        "test a::b ... ok\ntest a::b ... ok\ntest x ... ok\n",
        "test a::b ... ok\ntest unexpected ... ok\n",
    ):
        try:
            ci["verify"](result, ["a::b", "x"])
        except ValueError:
            continue
        raise AssertionError(f"accepted invalid results: {result!r}")


def test_libtest_timeout_keeps_partial_output_and_command():
    stderr = StringIO()
    command = [sys.executable, "-c", "import time; print('partial test output', flush=True); time.sleep(30)", "--list"]
    with redirect_stderr(stderr):
        try:
            ci["run_libtest"](command, Path.cwd(), 1)
        except SystemExit as error:
            assert "timed out after 1s" in str(error)
            assert "--list" in str(error)
            assert "partial test output\n" == stderr.getvalue()
        else:
            raise AssertionError("hung executable did not time out")


def test_libtest_timeout_kills_descendant_holding_output_open():
    if os.name != "posix":
        return
    stderr = StringIO()
    command = [
        sys.executable, "-c",
        "import subprocess, sys; subprocess.Popen([sys.executable, '-c', sys.argv[1]])",
        "import os, time; print(f'descendant:{os.getpid()}', flush=True); time.sleep(20)",
    ]
    started = time.monotonic()
    with redirect_stderr(stderr):
        try:
            ci["run_libtest"](command, Path.cwd(), 1, merge_stderr=True)
        except SystemExit as error:
            assert "timed out after 1s" in str(error)
        else:
            raise AssertionError("the descendant should keep the output pipe open")
    elapsed = time.monotonic() - started
    line = next(line for line in stderr.getvalue().splitlines() if line.startswith("descendant:"))
    pid = int(line.split(":")[1])
    state = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], capture_output=True, text=True).stdout.strip()
    # The OS may not yet have reaped the killed orphan, but it must not be running.
    if state and not state.startswith(("Z", "X")):
        with suppress(ProcessLookupError):
            os.kill(pid, signal.SIGKILL)
        raise AssertionError(f"libtest left descendant {pid} alive (state {state})")
    assert elapsed < 5, f"cleanup took {elapsed:.2f}s for a 1s timeout"


def test_libtest_timeout_does_not_wait_for_detached_descendant():
    if os.name != "posix":
        return
    with tempfile.TemporaryDirectory() as directory:
        pid_file = Path(directory) / "pid"
        command = [
            sys.executable, "-c",
            "from pathlib import Path; import subprocess, sys; "
            "child = subprocess.Popen([sys.executable, '-c', sys.argv[1]], start_new_session=True); "
            "Path(sys.argv[2]).write_text(str(child.pid))",
            "import time; print('detached descendant output', flush=True); time.sleep(15)",
            str(pid_file),
        ]
        stderr = StringIO()
        started = time.monotonic()
        try:
            with redirect_stderr(stderr):
                try:
                    ci["run_libtest"](command, Path.cwd(), 1)
                except SystemExit as error:
                    assert "timed out after 1s" in str(error)
                else:
                    raise AssertionError("the detached descendant should keep the output pipe open")
            elapsed = time.monotonic() - started
            assert "detached descendant output\n" == stderr.getvalue()
            assert elapsed < 5, f"cleanup waited {elapsed:.2f}s for a detached descendant"
        finally:
            if pid_file.exists():
                with suppress(ProcessLookupError):
                    os.kill(int(pid_file.read_text()), signal.SIGKILL)


if __name__ == "__main__":
    test_partition()
    test_pwa_plan_selects_only_server_unit_and_integration_pwa_tests()
    test_missing_or_duplicate_results_fail()
    test_libtest_timeout_keeps_partial_output_and_command()
    test_libtest_timeout_kills_descendant_holding_output_open()
    test_libtest_timeout_does_not_wait_for_detached_descendant()
    print("CI exact shard planner and timeout checks passed")
