#!/bin/sh
# Run the full local host gate: Rust checks plus repository checks.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

sh "$here/run-host-checks.sh"
sh "$here/check.sh"
