#!/bin/sh
# Run or type-check the core tests from the local Cargo cache without resolving GPUI.
set -eu
core=$(CDPATH= cd -- "$(dirname -- "$0")/../crates/core" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp "$core/Cargo.toml" "$core/build.rs" "$scratch/"
ln -s "$core/src" "$scratch/src"
ln -s "$core/tests" "$scratch/tests"
action=test
if [ "${1-}" = "--check" ]; then
    action=check
    shift
fi
cargo "$action" --offline --manifest-path "$scratch/Cargo.toml" "$@"
