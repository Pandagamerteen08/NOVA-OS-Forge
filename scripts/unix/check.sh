#!/bin/sh
# Run the repository checks that do not need a VM boot.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

sh "$here/nova.sh" check
sh "$here/nova.sh" verify
sh "$here/nova.sh" languages --check
