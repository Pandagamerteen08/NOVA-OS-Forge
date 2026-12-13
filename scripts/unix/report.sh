#!/bin/sh
# Report installed host toolchains.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" report "$@"
