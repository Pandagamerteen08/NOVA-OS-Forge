#!/bin/sh
# Run the host-side workspace tests.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" test "$@"
