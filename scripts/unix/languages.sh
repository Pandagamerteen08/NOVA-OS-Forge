#!/bin/sh
# Write or check the generated language summary.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" languages "$@"
