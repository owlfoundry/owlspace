#!/usr/bin/env python3
"""Regression checks for exact distribution and fail-closed result verification."""

from collections import Counter
import runpy
from pathlib import Path


ci = runpy.run_path(str(Path(__file__).with_name("ci-rust-tests.py")))


def test_partition():
    fixture = ci["VERSITY"] | {ci["MCP"], "cli_e2e::test", "new::unmeasured"} | {
        f"weighted::{number}" for number in range(12)
    }
    inventory = {(ci["SERVER"], "integration", "integration-bin", name) for name in fixture}
    inventory.add(("crates/owlspace-cli", "cli", "cli-bin", "native_test"))
    weights = {"weighted::0": 7.0, "weighted::1": 4.0, "weighted::2": 2.0}
    groups, load = ci["partition"](inventory, weights)
    assert ci["partition"](set(reversed(sorted(inventory))), weights) == (groups, load)
    assert Counter(test for group in groups.values() for test in group) == Counter(inventory)
    assert set(groups) == {row["suite"] for row in ci["matrix"]()["include"]} | {ci["NATIVE"]}
    assert all(name in groups for name in ci["SHARDS"])
    assert [row[3] for row in groups[ci["CLI"]]] == ["cli_e2e::test"]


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


if __name__ == "__main__":
    test_partition()
    test_missing_or_duplicate_results_fail()
    print("CI exact shard planner checks passed")
