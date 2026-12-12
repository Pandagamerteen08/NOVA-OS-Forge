#!/bin/sh
# Run the host formatting, test and lint checks.
# Use from any directory; the script moves to the repository root.
set -eu

cd "$(dirname "$0")/.."

cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings
cargo clippy --workspace --target x86_64-unknown-none -- -D warnings
