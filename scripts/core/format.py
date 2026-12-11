"""Check or apply Rust formatting."""

from __future__ import annotations

import argparse

import project as p


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova format",
        description=(
            "Check Rust formatting. With --fix, rewrite the workspace "
            "sources instead of checking them."
        ),
    )
    parser.add_argument(
        "--fix",
        action="store_true",
        help="apply cargo fmt instead of checking formatting",
    )
    args = parser.parse_args(argv)

    cargo = p.find_tool("cargo")
    if not cargo:
        raise p.ToolError("cargo was not found. Install the Rust toolchain.")

    if args.fix:
        p.info("Applying Rust formatting...")
        p.run([cargo, "fmt", "--all"])
        p.ok("Formatting applied")
        return 0

    p.info("Checking Rust formatting...")
    completed = p.run(
        [cargo, "fmt", "--all", "--", "--check"], check=False
    )

    if completed.returncode != 0:
        p.failed(
            "Formatting check failed. Run this command with --fix to apply "
            "formatting."
        )
        return completed.returncode

    p.ok("Formatting check")
    return 0
