#!/usr/bin/env python3
"""Function-style unit tests for OwlSpace release version and changelog tooling."""

from __future__ import annotations

import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import generate_changelog as cl
import prepare_release as pr


def _copy_workspace_manifests(destination: Path) -> None:
    repo_root = Path(__file__).resolve().parents[2]
    shutil.copy2(repo_root / "Cargo.lock", destination / "Cargo.lock")
    for rel in pr.CRATE_MANIFESTS.values():
        target = destination / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(repo_root / rel, target)
    for rel in ("deploy/self-host/compose.yaml", "deploy/self-host/compose.split.yaml"):
        target = destination / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(repo_root / rel, target)


def test_validate_release_version() -> None:
    assert pr.validate_release_version("0.1.0") == ("0.1.0", False)
    assert pr.validate_release_version("1.2.3-rc.1") == ("1.2.3-rc.1", True)
    assert pr.validate_release_version("2.0.0-rc.12") == ("2.0.0-rc.12", True)

    for invalid in ("v0.1.0", "0.1.0-dev", "0.1.0-rc.0", "0.1.0-rc.01", "01.0.0", "0.1"):
        try:
            pr.validate_release_version(invalid)
        except pr.PrepareError:
            pass
        else:
            raise AssertionError(f"expected PrepareError for {invalid!r}")


def test_parse_release_ref_branch_and_tag() -> None:
    branch_ref = pr.parse_release_ref("branch", "release/v0.2.0")
    assert branch_ref == pr.ReleaseRef(
        version="0.2.0",
        tag="v0.2.0",
        is_prerelease=False,
        ref_type="branch",
        release_branch="release/v0.2.0",
    )

    rc_tag_ref = pr.parse_release_ref("tag", "v0.2.0-rc.3")
    assert rc_tag_ref == pr.ReleaseRef(
        version="0.2.0-rc.3",
        tag="v0.2.0-rc.3",
        is_prerelease=True,
        ref_type="tag",
        release_branch=None,
    )

    for bad_type, bad_name in (
        ("branch", "main"),
        ("branch", "release/0.2.0"),
        ("tag", "0.2.0"),
        ("tag", "release/v0.2.0"),
    ):
        try:
            pr.parse_release_ref(bad_type, bad_name)
        except pr.PrepareError:
            pass
        else:
            raise AssertionError(f"expected PrepareError for ({bad_type!r}, {bad_name!r})")


def test_apply_release_version_and_render_compose() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        _copy_workspace_manifests(root)
        pr.verify_version_state(root, pr.CARGO_DEV_VERSION)
        pr.apply_release_version(root, "0.1.0-rc.1")
        pr.verify_version_state(root, "0.1.0-rc.1")

        # Re-applying must fail because dev sentinels are already replaced.
        try:
            pr.apply_release_version(root, "0.1.0")
        except pr.PrepareError:
            pass
        else:
            raise AssertionError("expected PrepareError when dev sentinels are absent")

        out_dir = root / "dist-compose"
        rendered = pr.render_pinned_compose(root, "0.1.0-rc.1", out_dir)
        assert len(rendered) == 2
        for path in rendered:
            text = path.read_text(encoding="utf-8")
            assert "ghcr.io/owlfoundry/owlspace:${OWLSPACE_IMAGE_TAG:-0.1.0-rc.1}" in text
            assert "${OWLSPACE_IMAGE_TAG:-latest}" not in text


def test_select_previous_tag_channels() -> None:
    tags = ["v0.1.0", "v0.2.0-rc.1", "v0.2.0-rc.2", "v0.2.0", "v0.3.0-rc.1"]
    assert cl.select_previous_tag("0.1.0", []) is None
    assert cl.select_previous_tag("0.2.0", tags) == "v0.1.0"
    assert cl.select_previous_tag("0.2.0-rc.2", tags) == "v0.2.0-rc.1"
    assert cl.select_previous_tag("0.3.0-rc.1", tags) == "v0.2.0"
    assert cl.select_previous_tag("0.3.0-rc.2", tags) == "v0.3.0-rc.1"


def test_classify_and_render_release_notes() -> None:
    changes = [
        cl.ReleaseChange(
            commit="1111111",
            subject="feat(server)!: require explicit token scope (#21)",
            labels=("breaking-change", "chore"),
            authors=("alice",),
            reviewers=("bob",),
        ),
        cl.ReleaseChange(
            commit="2222222",
            subject="feat(cli): add workspace sync command (#22)",
            labels=("enhancement",),
            authors=("bob",),
        ),
        cl.ReleaseChange(
            commit="3333333",
            subject="perf(server): reuse connection pools (#23)",
            labels=("enhancement",),
            authors=("carol",),
        ),
        cl.ReleaseChange(
            commit="4444444",
            subject="fix(worker): preserve wake header on retries (#24)",
            labels=("bug",),
            authors=("alice",),
        ),
        cl.ReleaseChange(
            commit="5555555",
            subject="chore(repo): bump lint tools (#25)",
            labels=("chore",),
            authors=("dependabot[bot]",),
        ),
        cl.ReleaseChange(
            commit="6666666",
            subject="feat(web): hidden experiment (#26)",
            labels=("enhancement", "skip-changelog"),
            authors=("carol",),
        ),
    ]

    notes = cl.render_release_notes(
        version="0.2.0",
        changes=changes,
        previous_tag="v0.1.0",
        actor="wh1isper",
    )

    assert "Release initiated by @wh1isper." in notes
    assert "## Breaking Changes\n\n- **server**: Require explicit token scope ([#21]" in notes
    assert "(by @alice; reviewed by @bob)" in notes
    assert "## Features\n\n- **cli**: Add workspace sync command ([#22]" in notes
    assert "## Performance\n\n- **server**: Reuse connection pools ([#23]" in notes
    assert "## Bug Fixes\n\n- **worker**: Preserve wake header on retries ([#24]" in notes
    assert "Bump lint tools" not in notes
    assert "Hidden experiment" not in notes
    assert "## Contributors\n\n@alice, @bob, @carol, @wh1isper" in notes
    assert "dependabot" not in notes
    assert "**Full Changelog**: https://github.com/owlfoundry/owlspace/compare/v0.1.0...v0.2.0" in notes


def test_initial_release_notes() -> None:
    notes = cl.render_release_notes(
        version="0.1.0",
        changes=[
            cl.ReleaseChange(
                commit="abcdef123456",
                subject="feat(all): initialize walking skeleton (#11)",
                authors=("wh1isper",),
            )
        ],
        previous_tag=None,
        actor="wh1isper",
    )
    assert "Initial release of OwlSpace." in notes
    assert "- Initialize walking skeleton ([#11]" in notes
    assert "**Full Changelog**: https://github.com/owlfoundry/owlspace/commits/v0.1.0" in notes


def main() -> int:
    tests = (
        test_validate_release_version,
        test_parse_release_ref_branch_and_tag,
        test_apply_release_version_and_render_compose,
        test_select_previous_tag_channels,
        test_classify_and_render_release_notes,
        test_initial_release_notes,
    )
    for test in tests:
        test()
    print(f"passed {len(tests)} release tooling tests")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
