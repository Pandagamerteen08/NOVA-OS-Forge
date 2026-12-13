#!/bin/sh
# Build one consolidated candidate ISO.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" build "$@"
