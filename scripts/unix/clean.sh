#!/bin/sh
# Remove disposable build staging safely.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" clean "$@"
