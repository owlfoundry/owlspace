#!/usr/bin/env python3
"""Plan exact libtest filters from the Linux artifact and verify observed results."""

from collections import Counter, defaultdict
from contextlib import nullcontext, suppress
import json
import os
from pathlib import Path
import re
import shlex
import signal
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parent.parent
ARTIFACTS = ROOT / "target/ci-rust"
PLANS = ARTIFACTS / "shards.json"
SERVER = "crates/owlspace-server"
MCP = "oauth::mcp::typescript_sdks_interoperate_with_core_and_gateway"
VERSITY = {
    "files::in_flight_s3_copy_rechecks_source_access_and_refunds_candidate",
    "files::s3_space_files_and_verification_scenarios",
    "channels::attachments_http::versity_s3_message_attachment_wiring",
    "kanban::attachments_http::http_s3_comment_upload_download_preview_and_promotion",
}
SHARDS = ("server-pg-s3", "server-pg-interop", "server-pg")
CLI = "cli-e2e"
NATIVE = "native"
PWA = "pwa"
RESULT = re.compile(r"^test (\S+) \.\.\. (ok|FAILED|ignored)(?:,.*)?$", re.MULTILINE)
LIST_TIMEOUT_SECONDS = 30
TEST_TIMEOUT_SECONDS = 300


def run_libtest(command, cwd, timeout, *, merge_stderr=False):
    posix = os.name == "posix"
    # On Windows, closing a pipe can wait for communicate()'s reader thread.
    with (nullcontext(None) if posix else tempfile.TemporaryFile()) as log:
        proc = subprocess.Popen(command, cwd=cwd, text=True, errors="replace",
                                stdout=subprocess.PIPE if log is None else log,
                                stderr=subprocess.STDOUT if merge_stderr else None, start_new_session=posix)
        timed_out = False
        try:
            stdout, _ = proc.communicate(timeout=timeout)
        except subprocess.TimeoutExpired as expired:
            timed_out = True
            if posix:
                with suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
            else:
                proc.kill()
            # An escaped descendant may still hold the pipe; do not wait for EOF.
            if proc.stdout is not None:
                proc.stdout.close()
            with suppress(subprocess.TimeoutExpired):
                proc.wait(timeout=2)
            stdout = (expired.output or b"").decode(errors="replace")
        if log is not None:
            size = os.fstat(log.fileno()).st_size
            log.seek(0)
            stdout = log.read(size).decode(errors="replace").replace("\r\n", "\n").replace("\r", "\n")
        if timed_out:
            if stdout:
                print(stdout, end="", file=sys.stderr, flush=True)
            sys.exit(f"Rust test executable timed out after {timeout}s in {cwd}: {shlex.join(map(str, command))}")
        return subprocess.CompletedProcess(command, proc.returncode, stdout)


def artifact_tests():
    inventory = set()
    manifest = (ARTIFACTS / "tests.tsv").read_text().splitlines()
    for row in manifest:
        directory, target, executable = row.split("\t")
        args = [ROOT / executable, "--list", "--format", "terse"]
        discovered = run_libtest(args, ROOT / directory, LIST_TIMEOUT_SECONDS)
        discovered.check_returncode()
        ignored = run_libtest([*args, "--ignored"], ROOT / directory, LIST_TIMEOUT_SECONDS)
        ignored.check_returncode()
        if any(line.endswith(": test") for line in ignored.stdout.splitlines()):
            raise ValueError(f"Ignored tests need an explicit CI policy: {executable}")
        for line in discovered.stdout.splitlines():
            if line.endswith(": test"):
                test = (directory, target, executable, line.removesuffix(": test"))
                if test in inventory:
                    raise ValueError(f"Duplicate test in artifact inventory: {test}")
                inventory.add(test)
    return inventory


def identity(test):
    directory, target, _, name = test
    return (directory, target, name)


def cost_table():
    lines = (ROOT / "scripts/ci-server-test-times.tsv").read_text().splitlines()
    return dict((name, float(seconds)) for name, seconds in
                (line.split("\t") for line in lines if line and not line.startswith("#")))


def partition(inventory, cost):
    groups = {suite: [] for suite in (*SHARDS, CLI, NATIVE)}
    load = dict.fromkeys(SHARDS, 0.0)
    regular = []

    def add(suite, test):
        groups[suite].append(test)
        if suite in load:
            load[suite] += cost.get(test[3], 0.15)

    for test in sorted(inventory):
        directory, target, _, name = test
        if directory != SERVER:
            add(NATIVE, test)
        elif target == "integration" and name.startswith("cli_e2e::"):
            add(CLI, test)
        elif name in VERSITY:
            add(SHARDS[0], test)
        elif name == MCP or name.startswith("notifications::interop::"):
            add(SHARDS[1], test)
        else:
            regular.append(test)

    for test in sorted(regular, key=lambda test: (-cost.get(test[3], 0.15), test)):
        add(min(load, key=load.__getitem__), test)

    if Counter(test for group in groups.values() for test in group) != Counter(inventory):
        raise ValueError("CI plan must cover every discovered test exactly once")
    if any(not group for group in groups.values()):
        raise ValueError("Every CI suite must contain at least one test")
    if sum(test[3] == MCP for test in groups[SHARDS[1]]) != 1:
        raise ValueError("CI requires exactly one MCP interoperability test")
    if {test[3] for test in groups[SHARDS[0]]} & VERSITY != VERSITY:
        raise ValueError("CI must schedule every real Versity S3 fixture test")
    if len({identity(test) for test in inventory}) != len(inventory):
        raise ValueError("CI test identity is ambiguous")
    return groups, load


def pwa_tests(inventory, integration_target):
    targets = {"owlspace_server", integration_target}
    tests = sorted(test for test in inventory if test[0] == SERVER and test[1] in targets and test[3].startswith("pwa::"))
    if {test[1] for test in tests} != targets:
        raise ValueError("PWA validation requires both server unit and integration tests")
    return tests


def matrix(mode="server"):
    suites = {"server": (*SHARDS, CLI), CLI: (CLI,), PWA: (PWA,), "cli-pwa": (CLI, PWA)}[mode]
    return {"include": [
        {"suite": suite, "versity": suite == SHARDS[0], "interop": suite == SHARDS[1]}
        for suite in suites
    ]}


def plan(mode):
    inventory = artifact_tests()
    if mode == PWA:
        suites, estimates = {PWA: pwa_tests(inventory, PWA)}, {}
    else:
        cost = cost_table()
        focused = pwa_tests(inventory, "integration") if mode == "cli-pwa" else []
        suites, estimates = partition(inventory.difference(focused), cost)
        if focused:
            suites[PWA] = focused
        integration = {name for directory, target, _, name in inventory
                       if directory == SERVER and target == "integration"}
        server_tests = {name for directory, _, _, name in inventory if directory == SERVER}
        print(f"Server integration timings: {len(integration & cost.keys())}/{len(integration)} measured; "
              f"{len(cost.keys() - server_tests)} stale weights")
    PLANS.write_text(json.dumps(suites))
    for suite, tests in suites.items():
        workload = f"; measured-weight sum {estimates[suite]:.1f}s" if suite in estimates else ""
        print(f"{suite}: {len(tests)} tests{workload}")
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as stream:
            print(f"matrix={json.dumps(matrix(mode), separators=(',', ':'))}", file=stream)


def verify(result, expected):
    observed = Counter(name for name, status in RESULT.findall(result) if status == "ok")
    if observed != Counter(expected):
        missing = Counter(expected) - observed
        unexpected = observed - Counter(expected)
        raise ValueError(f"Test result mismatch: missing={dict(missing)}, unexpected={dict(unexpected)}")
    return len(observed)


def run(suite):
    suites = json.loads(PLANS.read_text())
    planned = [tuple(test) for group in suites.values() for test in group]
    inventory = artifact_tests()
    if suites.keys() == {PWA}:
        inventory = pwa_tests(inventory, PWA)
    if Counter(planned) != Counter(inventory):
        raise ValueError("CI plan does not exactly match the restored test artifact")
    selected = suites[suite]
    if not selected:
        raise ValueError(f"No tests planned for {suite}")
    if suite != NATIVE and not os.environ.get("OWLSPACE_TEST_POSTGRES_URL"):
        raise ValueError(f"{suite} requires OWLSPACE_TEST_POSTGRES_URL")
    if suite == CLI and not Path(os.environ.get("OWLSPACE_CLI_BIN", "")).is_file():
        raise ValueError("CLI end-to-end tests require the compiled OWLSPACE_CLI_BIN")
    os.environ["OWLSPACE_NATIVE_FIXTURE_BIN"] = str(ARTIFACTS / "native-fixture")
    by_executable = defaultdict(list)
    for directory, _, executable, name in selected:
        by_executable[(directory, executable)].append(name)
    count = 0
    for (directory, executable), names in by_executable.items():
        command = [ROOT / executable, "--exact", "--format", "pretty", *sorted(names)]
        result = run_libtest(command, ROOT / directory, TEST_TIMEOUT_SECONDS, merge_stderr=True)
        print(result.stdout, end="", flush=True)
        result.check_returncode()
        count += verify(result.stdout, names)
    if count != len(selected):
        raise ValueError(f"{suite}: executed {count}, planned {len(selected)}")
    print(f"{suite}: verified {count}/{len(selected)} exact test results; {len(planned)} total scheduled")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["plan", ("server" | "cli-e2e" | "pwa" | "cli-pwa") as mode]:
            plan(mode)
        case ["run", suite]:
            run(suite)
        case _:
            sys.exit("usage: ci-rust-tests.py plan {server|cli-e2e|pwa|cli-pwa} | run SUITE")
