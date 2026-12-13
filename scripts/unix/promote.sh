#!/bin/sh
# Promote a fully validated candidate to known-good.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

exec sh "$here/nova.sh" promote-known-good "$@"
