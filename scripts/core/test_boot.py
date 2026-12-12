"""Boot a NOVA ISO under OVMF and check the kernel serial markers."""

from __future__ import annotations

import argparse
import datetime
import os
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import project as p

REQUIRED_MARKERS = [
    ("NOVA OS", "kernel banner"),
    ("Kernel entry point reached.", "kernel entry point"),
    ("[CPU] Vendor: ", "CPUID vendor detection"),
    ("[CPU] Features detected: ", "CPUID feature detection"),
    ("[CPU] Runtime descriptor validation passed.", "descriptor validation"),
    (
        "[MEMORY] Paging capability detection complete.",
        "paging capability detection",
    ),
    ("[MEMORY] Physical address width: ", "physical address width"),
    ("[MEMORY] Active paging validation passed.", "active paging validation"),
    ("[MEMORY] Live page-table walking started.", "live page-table walk started"),
    ("[MEMORY] Kernel entry physical address: ", "kernel entry translation"),
    (
        "[MEMORY] HHDM self-translation verified.",
        "HHDM self-translation verified",
    ),
    ("[MEMORY] Framebuffer physical address: ", "framebuffer translation"),
    ("[MEMORY] Live page-table walking complete.", "live page-table walk completed"),
    ("[MEMORY] Limine memory map discovered.", "memory map discovery"),
    ("[MEMORY] Memory map validation successful.", "memory map validation"),
    (
        "[MEMORY] Physical frame allocator initialized.",
        "physical frame allocator initialization",
    ),
    ("[MEMORY] Test frame allocated at:", "physical frame allocation"),
    ("[MEMORY] Test frame released successfully.", "physical frame release"),
    (
        "[MEMORY] Frame allocation verification passed.",
        "frame allocation verification",
    ),
    (
        "[MEMORY] Page-table store self-test started.",
        "page-table store self-test start",
    ),
    (
        "[MEMORY] Page-table store self-test passed.",
        "page-table store self-test",
    ),
    ("[MEMORY] Mapping clone started.", "mapping clone start"),
    ("[MEMORY] Mapping clone complete.", "mapping clone complete"),
    ("[MEMORY] CR3 switch started.", "CR3 switch start"),
    ("[MEMORY] NOVA-owned page tables are active.", "owned page tables active"),
    ("[MEMORY] CR3 switch complete.", "CR3 switch complete"),
    ("[MEMORY] TLB self-test started.", "TLB self-test start"),
    (
        "[MEMORY] Full address-space invalidation complete:",
        "full address-space invalidation",
    ),
    ("[MEMORY] TLB self-test passed.", "TLB self-test"),
    ("[MEMORY] Kernel layout validated:", "kernel layout validation"),
    ("[MEMORY] Heap mapped:", "heap mapping"),
    ("[MEMORY] Heap guard pages are unmapped.", "heap guard pages"),
    ("[MEMORY] Heap initialized:", "heap initialization"),
    ("[MEMORY] Heap self-test passed:", "heap self-test"),
    ("[ACPI] RSDP validated:", "ACPI RSDP validation"),
    ("[ACPI] Root table:", "ACPI root table"),
    ("[ACPI] MADT found:", "ACPI MADT discovery"),
    ("[ACPI] Local APIC base:", "local APIC base"),
    ("[ACPI] Interrupt topology validated.", "interrupt topology validation"),
    ("[PAT] Uncacheable device mapping support ready.", "PAT uncacheable mapping"),
    ("[APIC] CPUID APIC support:", "APIC CPUID support"),
    ("[APIC] Local APIC physical window:", "local APIC window mapping"),
    ("[APIC] Local APIC ID:", "local APIC identification"),
    ("[APIC] Local APIC version:", "local APIC version"),
    ("[APIC] Spurious vector:", "local APIC spurious vector"),
    ("[APIC] I/O APIC registers read:", "I/O APIC register reads"),
    ("[APIC] Register access complete.", "APIC register access"),
    ("[TIME] Local APIC timer calibrated:", "local APIC timer calibration"),
    ("[IRQ] Registered interrupt vectors: 2", "IRQ registration"),
    ("[IRQ] Registration checks passed.", "IRQ registration checks"),
    ("[IRQ] Local APIC timer ticks:", "local APIC timer delivery"),
    ("[IRQ] I/O APIC interrupts:", "I/O APIC interrupt delivery"),
    ("[IRQ] Unhandled interrupts: 0", "no unhandled interrupt vector"),
    ("[IRQ] Dispatch checks passed.", "IRQ dispatch checks"),
    ("[IRQ] Controlled interrupt test passed.", "controlled interrupt test"),
    ("[IRQ] Test sources masked; interrupts disabled.", "interrupt test cleanup"),
    ("[SCHED] Tasks created: 3", "scheduler task creation"),
    ("[SCHED] Round-robin policy passed.", "scheduler round-robin policy"),
    ("[SCHED] Switch order:", "context switch order"),
    ("[SCHED] Context switch test passed.", "context switch test"),
    ("[SYSCALL] Syscall entry test passed.", "syscall entry test"),
    ("[SYSCALL] Syscalls under preemption:", "syscalls under preemption"),
    ("[USER] Ring-3 test started.", "ring-3 test start"),
    ("[USER] Ring-3 test passed.", "ring-3 test"),
    ("[LOADER] ELF64 images validated and mapped: 4.", "ELF64 validation and mapping"),
    ("[PROCESS] Address-space map, protect and unmap passed.", "reusable address-space operations"),
    ("[LOADER] Loader, syscall, lifecycle and isolation tests passed.", "loader and isolation tests"),
    ("[PROCESS] All process frames were reclaimed.", "process frame reclamation"),
    ("[LOADER] Malformed ELF64 image rejected; no frames remain.", "malformed image rejection"),
    ("[PROCESS] Repeated lifecycle cycles passed.", "repeated process lifecycle"),
    ("[ISOLATION] Private code frames differ", "process address-space isolation"),
    ("[ISOLATION] Code pages are read-only and executable", "user write-xor-execute policy"),
    ("[ISOLATION] Cross-process writes were rejected.", "cross-process write protection"),
    ("[ISOLATION] User code cannot read the supervisor-only kernel image.", "kernel mapping protection"),
    ("[ISOLATION] Invalid user instruction terminated the process.", "invalid user instruction handling"),
    ("[ISOLATION] Execution from the non-executable stack was rejected.", "stack no-execute enforcement"),
    ("[SCHED] Preemption order:", "preemption order"),
    ("[SCHED] Interrupt-driven preemption test passed.", "preemption test"),
    ("[SCHED] Scheduler tick observed:", "scheduler tick delivery"),
    ("[SCHED] Scheduler self-test passed.", "scheduler self-test"),
    ("[SCHED] Tick stopped; interrupts disabled.", "scheduler test cleanup"),
    ("[PCI] PCI configuration access initialized.", "PCI configuration access"),
    ("[PCI] Enumeration complete.", "PCI enumeration completed"),
    ("NOVA kernel is alive.", "kernel liveness"),
]

EXCEPTION_MARKERS = [
    ("[TEST] Controlled CPU exception test build.", "test build identified"),
    ("[TEST] IST 1 stack check: PASS", "IST 1 stack switch verified"),
    ("[TEST] IST 2 stack check: PASS", "IST 2 stack switch verified"),
    ("[TEST] IST 3 stack check: PASS", "IST 3 stack switch verified"),
    ("[TEST] Triggering invalid opcode (UD2).", "controlled UD2 issued"),
    ("[EXCEPTION] NOVA CPU EXCEPTION", "CPU exception handler entered"),
    ("[EXCEPTION] Type: INVALID OPCODE", "invalid-opcode exception identified"),
    ("[EXCEPTION] Vector: 0x6", "exception vector 6"),
    ("[EXCEPTION] Error code: 0x0", "zero error code for invalid opcode"),
    ("[EXCEPTION] Code segment: 0x8", "kernel code segment in the frame"),
    ("[EXCEPTION] IST: none (kernel stack)", "invalid opcode used no IST stack"),
    ("[EXCEPTION] System halted.", "exception handler halted safely"),
]

PAGE_FAULT_MARKERS = [
    ("[TEST] Controlled page-fault test build.", "test build identified"),
    (
        "[TEST] Triggering page fault at 0xffffc800000000",
        "controlled page fault issued",
    ),
    ("[EXCEPTION] NOVA CPU EXCEPTION", "CPU exception handler entered"),
    ("[EXCEPTION] Type: PAGE FAULT", "page fault identified"),
    ("[EXCEPTION] Vector: 0xe", "page-fault vector 14"),
    (
        "[EXCEPTION] Page fault address: 0xffffc800000000",
        "CR2 reported the faulting address",
    ),
    ("[EXCEPTION] Page-fault error: 0x0", "error code decoded"),
    ("[EXCEPTION] Not present: yes", "not-present cause reported"),
    ("[EXCEPTION] Write access: no", "read access reported"),
    ("[EXCEPTION] User access: no", "supervisor access reported"),
    (
        "[EXCEPTION] Reserved bit violation: no",
        "no reserved-bit violation reported",
    ),
    ("[EXCEPTION] Instruction fetch: no", "data access reported"),
    ("[EXCEPTION] Protection violation: no", "no protection violation reported"),
    ("[EXCEPTION] System halted.", "exception handler halted safely"),
]

PCI_DISCOVERED = re.compile(r"\[PCI\] Devices discovered:\s*(\d+)")
PCI_STORED = re.compile(r"\[PCI\] Devices stored:\s*(\d+)")
INSTRUCTION_POINTER = re.compile(r"\[EXCEPTION\] Instruction pointer: 0x([0-9a-f]+)")
PROCESSOR_FLAGS = re.compile(r"\[EXCEPTION\] Processor flags: 0x([0-9a-f]+)")
PAGE_FAULT_ADDRESS = re.compile(r"\[EXCEPTION\] Page fault address: 0x([0-9a-f]+)")
PAGE_FAULT_ERROR = re.compile(r"\[EXCEPTION\] Page-fault error: 0x([0-9a-f]+)")

PAGE_FAULT_ADDRESS_VALUE = 0xFFFFC80000000000


def _timestamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


def _select_iso(argument, exception_test, page_fault_test=False):
    if argument:
        iso = Path(argument)
    elif page_fault_test and p.PAGE_FAULT_ISO.is_file():
        iso = p.PAGE_FAULT_ISO
    elif exception_test and p.EXCEPTION_ISO.is_file():
        iso = p.EXCEPTION_ISO
    elif p.CANDIDATE_ISO.is_file():
        iso = p.CANDIDATE_ISO
    else:
        iso = p.LEGACY_ISO

    if not iso.is_file():
        raise p.ToolError(
            "No ISO image found at "
            + str(iso)
            + ". Run 'nova build"
            + (" --exception-test" if exception_test else "")
            + "' first."
        )

    return iso.resolve()


def _temporary_vars():
    handle, name = tempfile.mkstemp(prefix="nova-ovmf-vars-", suffix=".fd")
    os.close(handle)
    shutil.copyfile(p.OVMF_VARS, name)
    return Path(name)


def _command(qemu, iso, serial_path, variables, display):
    command = [
        str(qemu),
        "-m",
        "512",
        "-machine",
        "q35",
        "-serial",
        "file:" + serial_path.as_posix(),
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
        iso.as_posix(),
    ]

    command.extend(["-monitor", "none"])

    if display:
        command.extend(["-display", display])

    return command


def _check_pci(text, missing):
    discovered = PCI_DISCOVERED.search(text)
    stored = PCI_STORED.search(text)

    if not discovered or not stored:
        p.failed("PCI device discovery returned no valid inventory.")
        missing.append("valid PCI device inventory")
        return

    found = int(discovered.group(1))
    kept = int(stored.group(1))

    if found > 0 and kept > 0 and kept <= found:
        p.ok("PCI devices discovered: " + str(found))
        p.ok("PCI devices stored: " + str(kept))
        return

    p.failed("PCI device discovery returned no valid inventory.")
    missing.append("valid PCI device inventory")


def _check_exception_details(text, missing):
    pointer = INSTRUCTION_POINTER.search(text)
    flags = PROCESSOR_FLAGS.search(text)

    if not pointer or int(pointer.group(1), 16) == 0:
        p.failed("The exception frame has no usable instruction pointer.")
        missing.append("instruction pointer value")
    else:
        p.ok("Exception instruction pointer: 0x" + pointer.group(1))

    if not flags or int(flags.group(1), 16) == 0:
        p.failed("The exception frame has no usable processor flags.")
        missing.append("processor flags value")
    else:
        p.ok("Exception processor flags: 0x" + flags.group(1))


def _check_page_fault_details(text, missing):
    address = PAGE_FAULT_ADDRESS.search(text)
    error = PAGE_FAULT_ERROR.search(text)

    if not address or int(address.group(1), 16) != PAGE_FAULT_ADDRESS_VALUE:
        p.failed("The page-fault handler did not report the controlled address.")
        missing.append("controlled fault address in CR2")
    else:
        p.ok("Page-fault address: 0x" + address.group(1))

    if not error or int(error.group(1), 16) != 0:
        p.failed("The page-fault handler did not report a not-present error code.")
        missing.append("not-present error code")
    else:
        p.ok("Page-fault error code: 0x" + error.group(1))


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova boot-test",
        description=(
            "Boot a NOVA ISO under OVMF in QEMU, capture the serial log and "
            "check the required kernel markers."
        ),
    )
    parser.add_argument("--iso", help="ISO to boot (default: candidate ISO)")
    parser.add_argument(
        "--timeout",
        type=int,
        default=90,
        help="seconds to wait for the markers (default: 90)",
    )
    parser.add_argument(
        "--exception-test",
        action="store_true",
        help=(
            "boot the controlled exception test ISO and require the exception, "
            "IST stack and descriptor markers"
        ),
    )
    parser.add_argument(
        "--page-fault-test",
        action="store_true",
        help=(
            "boot the controlled page-fault test ISO and require the CR2, "
            "error-code and handler markers"
        ),
    )
    args = parser.parse_args(argv)

    if args.exception_test and args.page_fault_test:
        parser.error("choose only one test build")

    iso = _select_iso(args.iso, args.exception_test, args.page_fault_test)

    qemu = p.find_qemu()
    if not qemu:
        raise p.ToolError("qemu-system-x86_64 was not found. Install QEMU.")

    p.require_file(p.OVMF_CODE, "tools/ovmf/x64/code.fd")
    p.require_file(p.OVMF_VARS, "tools/ovmf/x64/vars.fd")

    p.QEMU_REPORTS.mkdir(parents=True, exist_ok=True)
    stamp = _timestamp()
    serial_path = p.QEMU_REPORTS / ("boot-" + stamp + ".log")
    latest_path = p.QEMU_REPORTS / "latest-boot.log"
    stdout_path = p.QEMU_REPORTS / ("qemu-stdout-" + stamp + ".log")
    stderr_path = p.QEMU_REPORTS / ("qemu-stderr-" + stamp + ".log")

    markers = list(REQUIRED_MARKERS)
    if args.exception_test:
        markers.extend(EXCEPTION_MARKERS)
    if args.page_fault_test:
        markers.extend(PAGE_FAULT_MARKERS)

    variables = _temporary_vars()
    process = None
    exited_early = False

    p.info("")
    p.info("NOVA OS QEMU boot test")
    p.info("Host: " + p.host_description())
    p.info("ISO: " + str(iso))
    p.info("QEMU: " + str(qemu))
    p.info("Serial log: " + str(serial_path))
    p.info("Timeout: " + str(args.timeout) + " seconds")

    if args.exception_test:
        p.info("Test mode: controlled CPU exception (#UD, vector 6) and IST stacks")

    if args.page_fault_test:
        p.info("Test mode: controlled page fault (#PF, vector 14)")

    try:
        command = _command(qemu, iso, serial_path, variables, "none")
        p.info("Starting QEMU...")

        with open(stdout_path, "w", encoding="utf-8") as out, open(
            stderr_path, "w", encoding="utf-8"
        ) as err:
            process = subprocess.Popen(
                command, cwd=str(p.ROOT), stdout=out, stderr=err
            )

            deadline = time.monotonic() + args.timeout

            while time.monotonic() < deadline:
                time.sleep(0.5)

                if serial_path.is_file():
                    current = serial_path.read_text(
                        encoding="utf-8", errors="replace"
                    )

                    if all(text in current for text, _label in markers):
                        break

                if process.poll() is not None:
                    exited_early = True
                    break

        if process.poll() is None:
            p.info("Stopping QEMU...")
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
    finally:
        if process is not None and process.poll() is None:
            process.terminate()
        if variables.exists():
            variables.unlink()

    serial = ""
    if serial_path.is_file():
        serial = serial_path.read_text(encoding="utf-8", errors="replace")
        shutil.copyfile(serial_path, latest_path)

    if not serial:
        p.failed("QEMU produced no serial output.")
        p.failed("The ISO did not reach the NOVA kernel.")

        if exited_early and process is not None:
            p.info("QEMU exit code: " + str(process.returncode))

        for label, path in (
            ("QEMU standard error", stderr_path),
            ("QEMU standard output", stdout_path),
        ):
            if path.is_file():
                text = path.read_text(encoding="utf-8", errors="replace").strip()
                if text:
                    p.info(label + ":")
                    p.info(text)
        return 1

    missing = []
    for text, label in markers:
        if text in serial:
            p.ok("Serial marker: " + label)
        else:
            p.failed("Missing serial marker: " + label)
            missing.append(text)

    _check_pci(serial, missing)

    if args.exception_test:
        _check_exception_details(serial, missing)

    if args.page_fault_test:
        _check_page_fault_details(serial, missing)

    p.info("")
    p.info("Serial output:")
    p.info("----------------------------------------")
    p.info(serial.rstrip())
    p.info("----------------------------------------")

    if missing:
        p.info("")
        p.info("QEMU BOOT TEST FAILED")
        p.info("Serial log: " + str(serial_path))
        return 1

    p.info("")
    p.info("QEMU BOOT TEST PASSED")
    p.info("Serial log: " + str(serial_path))
    return 0
