#!/bin/sh
# Check the unpacked registry layout using only Rust and system build tools.
set -eu
packages="$(pwd)/target/package"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for name in types client server; do
    tar -xzf "$packages/owlspace-$name-0.0.0-dev.crate" -C "$work"
done
# Development versions do not exist in the registry. Resolve them from the
# unpacked sibling crates, the same versions a published server resolves there.
unset OWLSPACE_PWA_DIST_DIR
cargo check --lib --bin owlspace-server \
    --manifest-path "$work/owlspace-server-0.0.0-dev/Cargo.toml" \
    --config "patch.crates-io.owlspace-types.path='$work/owlspace-types-0.0.0-dev'" \
    --config "patch.crates-io.owlspace-client.path='$work/owlspace-client-0.0.0-dev'" \
    --target-dir "$packages/check-target"
