"""Report which host toolchains exist. This command is read-only."""

from __future__ import annotations

import argparse

import project as p


def _first_line(path, arguments):
    completed = p.run(
        [str(path)] + [str(item) for item in arguments],
        capture=True,
        check=False,
    )
    output = (completed.stdout or "").strip()
    if not output:
        return "(no version output)"
    return output.splitlines()[0].strip()


def _report(name, arguments, required=False, fallbacks=()):
    path = p.find_tool(name, fallbacks)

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
            "this host. A missing optional tool is not an error."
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

    p.section("Required for the NOVA build")
    _report("cargo", ["--version"], required=True)
    _report("rustc", ["-V"], required=True)
    _report("rustup", ["-V"], required=True)
    _report("xorriso", ["--version"], required=True, fallbacks=p.xorriso_fallbacks())
    _report(
        "qemu-system-x86_64",
        ["--version"],
        required=True,
        fallbacks=p.qemu_fallbacks(),
    )

    rustup = p.find_tool("rustup")
    if rustup:
        targets = p.run(
            [rustup, "target", "list", "--installed"], capture=True, check=False
        )
        if p.KERNEL_TARGET in (targets.stdout or ""):
            p.ok("Rust target " + p.KERNEL_TARGET)
        else:
            p.failed("Rust target " + p.KERNEL_TARGET + " is not installed.")

        components = p.run(
            [rustup, "component", "list", "--installed"],
            capture=True,
            check=False,
        )
        installed = components.stdout or ""
        for component in ("rustfmt", "clippy", "llvm-tools", "rust-src"):
            if component in installed:
                p.ok("Rust component " + component)
            else:
                p.info("[MISSING] Rust component " + component)

    p.section("C and C++ toolchains")
    _report("clang", ["--version"])
    _report("gcc", ["--version"])
    _report("cl", [])
    _report("zig", ["version"])

    p.section("Assemblers and linkers")
    _report("nasm", ["-v"])
    _report("ld", ["--version"])
    _report("ld.lld", ["--version"])
    _report("lld-link", ["--version"])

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
    _report("ruby", ["--version"])
    _report("perl", ["-e", "print $^V"])

    p.section("Build, packaging and version control")
    _report("cmake", ["--version"])
    _report("make", ["--version"])
    _report("ninja", ["--version"])
    _report("git", ["--version"])

    p.info("")
    p.info("This report does not prove that any language runs on NOVA OS.")
    return 0
