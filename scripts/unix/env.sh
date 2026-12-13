#!/bin/sh
# Check host tools, payloads and source files.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" env "$@"
