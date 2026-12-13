#!/bin/sh
# Check or apply Rust formatting.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" format "$@"
