"""Run the host-side Rust workspace tests."""

from __future__ import annotations

import argparse

import project as p


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova test",
        description=(
            "Run cargo test --workspace --exclude nova-kernel. The freestanding "
            "kernel has no host test harness."
        ),
    )
    parser.parse_args(argv)

    cargo = p.find_tool("cargo")
    if not cargo:
        raise p.ToolError("cargo was not found. Install the Rust toolchain.")

    p.section("Workspace tests")
    completed = p.run(
        [cargo, "test", "--workspace", "--exclude", "nova-kernel"], check=False
    )

    if completed.returncode != 0:
        p.failed("Workspace tests failed.")
        return completed.returncode

    p.ok("Workspace tests")
    return 0
