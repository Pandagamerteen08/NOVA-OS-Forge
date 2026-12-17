"""Launch the graphical NOVA virtual machine."""

from __future__ import annotations

import argparse
import os
import shutil
import tempfile
from pathlib import Path

import project as p


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova vm",
        description=(
            "Launch the candidate ISO in a graphical QEMU window with OVMF "
            "and a disposable variable store. Guest serial output is streamed "
            "to the terminal unless --serial-log is given."
        ),
    )
    parser.add_argument(
        "--serial-log",
        metavar="PATH",
        help=("optionally write guest serial output to PATH instead of the terminal"),
    )
    args = parser.parse_args(argv)

    if not p.CANDIDATE_ISO.is_file():
        raise p.ToolError(
            "No candidate ISO found at "
            + str(p.CANDIDATE_ISO)
            + ". Run 'nova build' first."
        )

    qemu = p.find_qemu()
    if not qemu:
        raise p.ToolError("qemu-system-x86_64 was not found. Install QEMU.")

    p.require_file(p.OVMF_CODE, "tools/ovmf/x64/code.fd")
    p.require_file(p.OVMF_VARS, "tools/ovmf/x64/vars.fd")

    if args.serial_log:
        serial_path = Path(args.serial_log).expanduser()
        serial_path.parent.mkdir(parents=True, exist_ok=True)
        serial_arguments = ["-serial", "file:" + serial_path.as_posix()]
    else:
        serial_path = None
        serial_arguments = ["-serial", "stdio"]

    handle, name = tempfile.mkstemp(prefix="nova-ovmf-graphical-", suffix=".fd")
    os.close(handle)
    variables = Path(name)
    shutil.copyfile(p.OVMF_VARS, variables)

    p.info("")
    p.info("NOVA OS graphical virtual machine")
    p.info("Host: " + p.host_description())
    p.info("ISO: " + str(p.CANDIDATE_ISO))
    p.info("QEMU: " + str(qemu))
    if serial_path is not None:
        p.info("Serial log: " + str(serial_path))
    else:
        p.info("Serial: terminal")
    p.info("")
    p.info("Launching the graphical virtual machine...")
    p.info("Close the QEMU window to stop the VM.")

    command = [
        str(qemu),
        "-m",
        "512",
        "-machine",
        "q35",
    ] + serial_arguments + [
        "-monitor",
        "none",
        "-nic",
        "none",
        "-no-reboot",
        "-drive",
        "if=pflash,format=raw,unit=0,readonly=on,file="
        + p.OVMF_CODE.as_posix(),
        "-drive",
        "if=pflash,format=raw,unit=1,file=" + variables.as_posix(),
        "-boot",
        "order=d",
        "-cdrom",
        p.CANDIDATE_ISO.as_posix(),
    ]

    try:
        completed = p.run(command, check=False)
        p.info("QEMU exit code: " + str(completed.returncode))
    finally:
        if variables.exists():
            try:
                variables.unlink()
            except OSError:
                pass

    p.info("")
    p.info("NOVA virtual machine session ended.")
    return 0
