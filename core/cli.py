"""Command line dispatcher for the shared NOVA OS tooling."""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import build
import check
import clean
import environment
import format as format_command
import languages
import links
import line_counts
import project
import report_toolchains
import test
import test_boot
import verify
import vm

COMMANDS = {
    "build": (build.main, "build one validated consolidated test ISO"),
    "boot-test": (test_boot.main, "boot a consolidated ISO menu entry in QEMU"),
    "promote-known-good": (
        build.promote_main,
        "promote a fully validated consolidated ISO to known-good",
    ),
    "check": (check.main, "check the host and freestanding workspaces"),
    "clean": (clean.main, "remove disposable build staging safely"),
    "env": (environment.main, "check host tools, payloads and source files"),
    "format": (format_command.main, "check or apply Rust formatting"),
    "languages": (languages.main, "write or check the project language summary"),
    "line-counts": (line_counts.main, "write or check the project line-count report"),
    "links": (links.main, "validate internal Markdown links and heading anchors"),
    "report": (report_toolchains.main, "report installed host toolchains"),
    "test": (test.main, "run the host-side workspace tests"),
    "verify": (verify.main, "verify repository structure and references"),
    "vm": (vm.main, "launch the graphical QEMU virtual machine"),
}

HELP = """NOVA OS development tooling

Usage:
  sh scripts/unix/nova.sh <command>          Linux, Unix, and macOS
  powershell scripts/windows/nova.ps1 <cmd>  Windows

The same Python implementation runs on every supported host. Python 3 is
required; no third-party package is used.

Commands:
  build                 build one validated consolidated test ISO
  boot-test             boot a menu entry from that ISO in QEMU
  promote-known-good    promote only after all required tests pass
  check       check the host and freestanding workspaces
  clean       remove disposable build staging safely
  env         check host tools, payloads and source files
  format      check or apply Rust formatting (--fix)
  languages   write or check the project language summary (--check)
  line-counts write or check the project line-count report (--check)
  links       validate internal Markdown links and heading anchors
  report      report installed host toolchains
  test        run the host-side workspace tests
  verify      verify repository structure and references
  vm          launch the graphical QEMU virtual machine

Examples:
  sh scripts/unix/nova.sh env
  sh scripts/unix/nova.sh build
  sh scripts/unix/nova.sh boot-test --all
  sh scripts/unix/nova.sh promote-known-good
  sh scripts/unix/nova.sh clean --preview

Run a command with --help for its own options.
"""


def main(argv=None):
    arguments = list(sys.argv[1:] if argv is None else argv)

    if not arguments or arguments[0] in ("-h", "--help", "help"):
        print(HELP)
        return 0

    command = arguments[0]
    entry = COMMANDS.get(command)

    if entry is None:
        print("Unknown command: " + command, file=sys.stderr)
        print(HELP, file=sys.stderr)
        return 2

    handler = entry[0]

    try:
        return handler(arguments[1:]) or 0
    except project.ToolError as error:
        project.failed(str(error))
        return 1
    except KeyboardInterrupt:
        print("Interrupted.", file=sys.stderr)
        return 130


if __name__ == "__main__":
    sys.exit(main())
