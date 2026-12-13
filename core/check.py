"""Check the workspace on the host and on the freestanding target."""

from __future__ import annotations

import argparse

import project as p


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova check",
        description=(
            "Check the workspace twice: crates that build for the host, and "
            "the complete workspace for x86_64-unknown-none. This command "
            "writes no ISO."
        ),
    )
    parser.parse_args(argv)

    cargo = p.find_tool("cargo")
    if not cargo:
        raise p.ToolError("cargo was not found. Install the Rust toolchain.")

    p.section("Host workspace")
    p.run([cargo, "check", "--workspace", "--exclude", "nova-kernel"])
    p.ok("Host workspace check")

    p.section("Freestanding workspace")
    p.run([cargo, "check", "--workspace", "--target", p.KERNEL_TARGET])
    p.ok("Freestanding x86-64 workspace check")

    p.info("")
    p.info("Workspace check passed. No bootable ISO was generated.")
    return 0
