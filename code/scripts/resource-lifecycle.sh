#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Darwin ] || { echo "Requires macOS" >&2; exit 1; }
cargo build --locked --offline --release -p titora-core --example resource_lifecycle
scratch=$(mktemp -d)
trap 'rmdir "$scratch" || echo "Inspect residual snapshots in $scratch" >&2' EXIT
TMPDIR="$scratch" "${CARGO_TARGET_DIR:-target}/release/examples/resource_lifecycle"
