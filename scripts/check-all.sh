#!/bin/sh
# Run the repository checks that do not need a VM boot.
# Use from any directory; the script moves to the repository root.
set -eu

cd "$(dirname "$0")/.."

./scripts/nova check
./scripts/nova verify
./scripts/nova languages --check
