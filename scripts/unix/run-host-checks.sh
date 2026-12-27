#!/bin/sh
# Run the host formatting, test, lint and source checks.
# Works on Linux, Unix, and macOS, including FreeBSD and Git Bash on Windows.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$here/../.." && pwd)
cd "$root"

echo '== Rust formatting =='
cargo fmt --all -- --check

echo '== Workspace tests =='
cargo test --workspace --exclude nova-kernel

echo '== Host Clippy =='
cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings

echo '== Freestanding workspace check =='
cargo check --workspace --target x86_64-unknown-none

echo '== Freestanding Clippy =='
cargo clippy --workspace --target x86_64-unknown-none -- -D warnings

echo '== Block-test feature Clippy =='
cargo clippy -p nova-kernel --features block-test --target x86_64-unknown-none -- -D warnings

echo '== Exception-test feature Clippy =='
cargo clippy -p nova-kernel --features exception-test --target x86_64-unknown-none -- -D warnings

echo '== Page-fault-test feature Clippy =='
cargo clippy -p nova-kernel --features page-fault-test --target x86_64-unknown-none -- -D warnings

echo '== Storage-probe-test feature Clippy =='
cargo clippy -p nova-kernel --features storage-probe-test --target x86_64-unknown-none -- -D warnings

echo '== Storage-write-test feature Clippy =='
cargo clippy -p nova-kernel --features storage-write-test --target x86_64-unknown-none -- -D warnings

python_command=
for candidate in python3 python; do
    if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then
        python_command=$candidate
        break
    fi
done

if [ -z "$python_command" ]; then
    echo 'Python 3.8 or newer was not found.' >&2
    exit 1
fi

echo '== Python tooling syntax =='
"$python_command" -m compileall -q core

echo '== Python tooling tests =='
"$python_command" -m unittest discover -s core -p 'test_*.py'

echo '== Whitespace =='
git diff --check
