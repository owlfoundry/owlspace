#!/usr/bin/env python3
"""Exercise exact PWA snapshot comparison and mtime retention."""

from pathlib import Path
import runpy
from tempfile import TemporaryDirectory


snapshot = runpy.run_path(str(Path(__file__).with_name("snapshot-test-pwa.py")))["snapshot"]


def test_unchanged_tree_keeps_mtime_and_changed_bytes_replace_it():
    with TemporaryDirectory() as temporary:
        source = Path(temporary) / "source"
        dest = Path(temporary) / "snapshot"
        source.mkdir()
        (source / "SHA256SUMS").write_text("manifest\n")
        asset = source / "asset"
        asset.write_bytes(b"first")
        assert snapshot(source, dest)
        previous = (dest / "asset").stat().st_mtime_ns
        asset.write_bytes(b"first")
        assert not snapshot(source, dest)
        assert (dest / "asset").stat().st_mtime_ns == previous
        asset.write_bytes(b"other")
        assert snapshot(source, dest)
        assert (dest / "asset").read_bytes() == b"other"
        asset.unlink()
        assert snapshot(source, dest)
        assert not (dest / "asset").exists()


if __name__ == "__main__":
    test_unchanged_tree_keeps_mtime_and_changed_bytes_replace_it()
    print("PWA snapshot checks passed")
