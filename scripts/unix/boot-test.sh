#!/bin/sh
# Boot a candidate ISO menu entry in QEMU.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" boot-test "$@"
