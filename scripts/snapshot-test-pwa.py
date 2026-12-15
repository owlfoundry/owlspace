#!/usr/bin/env python3
"""Preserve the PWA input mtimes of hot Rust tests when a web rebuild is identical."""

from pathlib import Path
import shutil
import sys
import tempfile


def read_tree(root):
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"Expected a real PWA directory: {root}")
    files = {}
    for path in root.rglob("*"):
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError(f"Unexpected PWA entry: {path}")
        if path.is_file():
            files[path.relative_to(root)] = path.read_bytes()
    if Path("SHA256SUMS") not in files:
        raise ValueError(f"Missing PWA checksum manifest: {root}")
    return files


def snapshot(source, destination):
    files = read_tree(source)
    if destination.exists() and read_tree(destination) == files:
        return False
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        staged = Path(temporary) / "dist"
        staged.mkdir()
        for path, contents in files.items():
            target = staged / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(contents)
        if destination.exists():
            shutil.rmtree(destination)
        staged.rename(destination)
    return True


if __name__ == "__main__":
    source, destination = map(Path, sys.argv[1:])
    changed = snapshot(source, destination)
    print(f"PWA test input {'updated' if changed else 'unchanged'}: {destination}")
