#!/bin/sh
# Launch the graphical QEMU virtual machine with the candidate ISO.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" vm "$@"
