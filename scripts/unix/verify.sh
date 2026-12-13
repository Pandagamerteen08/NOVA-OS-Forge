#!/bin/sh
# Verify repository structure and references.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" verify "$@"
