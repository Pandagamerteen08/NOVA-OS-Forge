"""Report which host toolchains exist. This command is read-only."""

from __future__ import annotations

import argparse
import glob
import os
import sys
from pathlib import Path

import project as p

WINDOWS_CL_GLOB = (
    "C:/Program Files/Microsoft Visual Studio/*/*/VC/Tools/MSVC/*/"
    "bin/HostX64/x64/cl.exe"
)


def _first_line(path, arguments):
    try:
        completed = p.run(
            [str(path)] + [str(item) for item in arguments],
            capture=True,
            check=False,
        )
    except p.ToolError:
        return "(no version output)"

    for line in (completed.stdout or "").splitlines():
        if line.strip():
            return line.strip()
    return "(no version output)"


def _glob_paths(patterns):
    """Return existing files matching glob patterns, newest-looking first."""
    matches = []
    for pattern in patterns:
        expanded = os.path.expandvars(os.path.expanduser(str(pattern)))
        for match in glob.glob(expanded):
            path = Path(match)
            if path.is_file():
                matches.append(path)
    matches.sort(key=lambda item: str(item), reverse=True)
    return matches


def _resolve_tool(name, fallbacks=(), globs=()):
    found = p.find_tool(name, fallbacks)
    if found:
        return Path(found)

    matches = _glob_paths(globs)
    if matches:
        return matches[0]
    return None


def _rust_lld_globs():
    """Return fallback locations for the rust-lld linker shipped with Rust."""
    home = Path.home()
    patterns = [
        str(
            home
            / ".rustup"
            / "toolchains"
            / "*"
            / "lib"
            / "rustlib"
            / "*"
            / "bin"
            / "rust-lld.exe"
        ),
        str(
            home
            / ".rustup"
            / "toolchains"
            / "*"
            / "lib"
            / "rustlib"
            / "*"
            / "bin"
            / "rust-lld"
        ),
    ]

    rustc = p.find_tool("rustc")
    if rustc:
        try:
            completed = p.run(
                [str(rustc), "--print", "sysroot"],
                capture=True,
                check=False,
            )
        except p.ToolError:
            completed = None

        if completed is not None and completed.returncode == 0:
            sysroot = ""
            for line in (completed.stdout or "").splitlines():
                if line.strip():
                    sysroot = line.strip()
                    break
            if sysroot:
                base = Path(sysroot)
                patterns.extend(
                    [
                        str(base / "bin" / "rust-lld.exe"),
                        str(base / "bin" / "rust-lld"),
                        str(
                            base
                            / "lib"
                            / "rustlib"
                            / "*"
                            / "bin"
                            / "rust-lld.exe"
                        ),
                        str(
                            base
                            / "lib"
                            / "rustlib"
                            / "*"
                            / "bin"
                            / "rust-lld"
                        ),
                    ]
                )

    return patterns


def _report(name, arguments, required=False, fallbacks=(), globs=()):
    path = _resolve_tool(name, fallbacks, globs)

    if not path:
        if required:
            p.failed(name + " is missing and is required.")
        else:
            p.info("[MISSING] " + name)
        return False

    version = _first_line(path, arguments)
    p.ok(name.ljust(22) + version)
    return True


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova report",
        description=(
            "Report which compilers, assemblers and build tools exist on "
            "this host. A missing optional tool is not an error; missing "
            "required build tools return a nonzero exit status."
        ),
    )
    parser.parse_args(argv)

    p.info("")
    p.info("NOVA OS toolchain report")
    p.info("Host: " + p.host_description())
    p.info("Project: " + str(p.ROOT))
    p.info("")
    p.info("[PASS] means the tool exists on this host.")
    p.info("It does not mean NOVA OS supports the language.")
    p.info("Only a QEMU boot test proves in-kernel code.")

    required_missing = False

    p.section("Required for the NOVA build")
    if not _report("cargo", ["--version"], required=True):
        required_missing = True
    if not _report("rustc", ["-V"], required=True):
        required_missing = True
    if not _report("rustup", ["-V"], required=True):
        required_missing = True
    if not _report(
        "xorriso", ["--version"], required=True, fallbacks=p.xorriso_fallbacks()
    ):
        required_missing = True
    if not _report(
        "qemu-system-x86_64",
        ["--version"],
        required=True,
        fallbacks=p.qemu_fallbacks(),
    ):
        required_missing = True

    rustup = p.find_tool("rustup")
    if rustup:
        targets = p.run(
            [rustup, "target", "list", "--installed"], capture=True, check=False
        )
        target_names = [
            line.strip() for line in (targets.stdout or "").splitlines()
        ]
        if targets.returncode != 0:
            p.failed("Unable to list installed Rust targets.")
            required_missing = True
        elif p.KERNEL_TARGET in target_names:
            p.ok("Rust target " + p.KERNEL_TARGET)
        else:
            p.failed("Rust target " + p.KERNEL_TARGET + " is not installed.")
            required_missing = True

        components = p.run(
            [rustup, "component", "list", "--installed"],
            capture=True,
            check=False,
        )
        component_names = [
            line.strip() for line in (components.stdout or "").splitlines()
        ]
        for component in ("rustfmt", "clippy", "llvm-tools", "rust-src"):
            installed = any(
                name == component or name.startswith(component + "-")
                for name in component_names
            )
            if installed:
                p.ok("Rust component " + component)
            else:
                p.info("[MISSING] Rust component " + component)

    p.section("C and C++ toolchains")
    _report("clang", ["--version"])
    _report("gcc", ["--version"])
    _report(
        "cl",
        [],
        globs=(WINDOWS_CL_GLOB,) if p.IS_WINDOWS else (),
    )
    _report("zig", ["version"])

    p.section("Assemblers and linkers")
    _report("nasm", ["-v"])
    _report("ld", ["--version"])
    _report("ld.lld", ["--version"])
    _report("lld-link", ["--version"])
    _report(
        "rust-lld",
        ["-flavor", "gnu", "--version"],
        globs=_rust_lld_globs(),
    )

    p.section("Other languages and runtimes (not used by the build)")
    python = "python" if p.IS_WINDOWS else "python3"
    _report(python, ["--version"])
    _report("node", ["--version"])
    _report("npm", ["--version"])
    _report("dotnet", ["--version"])
    _report("java", ["-version"])
    _report("go", ["version"])
    _report("lua", ["-v"])
    _report("swift", ["--version"])
    _report("kotlinc", ["-version"])
    _report("ruby", ["--version"])
    _report("perl", ["-e", "print $^V"])

    p.section("Build, packaging and version control")
    _report("cmake", ["--version"])
    _report("make", ["--version"])
    _report("ninja", ["--version"])
    _report("git", ["--version"])

    p.info("")
    p.info("This report does not prove that any language runs on NOVA OS.")
    if required_missing:
        p.failed("One or more required NOVA build tools are missing.")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
