#!/bin/sh
# POSIX entry point for the shared NOVA OS tooling.
# Works on Linux, Unix, and macOS, including FreeBSD. The implementation is Python and uses
# the standard library only.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)

# A command can exist and still be unusable. Windows Git Bash, for example,
# exposes a python3 App Execution Alias that prints an install hint and exits
# nonzero. Test the interpreter, not only the command name.
python_command=
for candidate in python3 python py; do
    if ! command -v "$candidate" >/dev/null 2>&1; then
        continue
    fi

    if [ "$candidate" = "py" ]; then
        if "$candidate" -3 -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then
            python_command="$candidate -3"
            break
        fi
    elif "$candidate" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 8) else 1)' >/dev/null 2>&1; then
        python_command=$candidate
        break
    fi
done

if [ -z "$python_command" ]; then
    echo "Python 3.8 or newer was not found. Install it and run this command again." >&2
    exit 1
fi

# `py -3` needs two words; the other candidates are one command name.
exec $python_command "$here/../../core/cli.py" "$@"
