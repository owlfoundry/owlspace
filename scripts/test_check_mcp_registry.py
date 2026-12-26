#!/usr/bin/env python3
"""Exercise the offline release tag check used by the Registry workflow."""

from pathlib import Path
import subprocess
import sys

SCRIPT = Path(__file__).resolve().with_name("check-mcp-registry.py")


def run_check(tag: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), f"--release-tag={tag}"],
        capture_output=True,
        text=True,
        check=False,
    )


def test_accepts_stable_tags() -> None:
    for tag in ("v0.0.1", "v0.10.3", "v1.0.0", "v12.34.56"):
        result = run_check(tag)
        assert result.returncode == 0, (tag, result.stderr)


def test_rejects_zero_and_noncanonical_tags() -> None:
    for tag in ("v0.0.0", "v0.0.0-dev", "v0.0.1-rc.1", "v0.0.01", "0.0.1", "v0.0.1\n", ""):
        result = run_check(tag)
        assert result.returncode == 2, (tag, result.returncode, result.stderr)
        assert "use a stable vX.Y.Z tag other than v0.0.0" in result.stderr


if __name__ == "__main__":
    test_accepts_stable_tags()
    test_rejects_zero_and_noncanonical_tags()
    print("ok: MCP Registry release tag checks passed")
