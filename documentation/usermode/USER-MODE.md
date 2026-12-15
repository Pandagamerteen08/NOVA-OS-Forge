# User mode (K4.10)

**Status:** K4.10 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-15):** This page is the K4.10 fixed-program record.
Later milestones add per-process address spaces, validated ELF64 loading,
user-pointer checks, containment of user faults and a bounded two-process
timer-preemptive test; see [PROCESS-MODEL](../processes/PROCESS-MODEL.md) and
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md). The
entry trampoline is now a `global_asm!` block that does not execute SSE
instructions; the concurrent path enters user frames with `RFLAGS = 0x202`.
The K4.10 limits below describe that milestone.

K4.10 runs a program at ring 3. The program calls two syscalls, checks their
results and exits. The kernel checks the exit code.

## Scope

- Ring-3 code and data segments in the GDT.
- A ring-3 code page and stack page mapped as user accessible.
- A ring-3 program copied into the code page and entered with `iretq`.
- A DPL 3 syscall gate, so user code can execute `int 0x80`.
- A new `SYS_EXIT` call that returns control to the kernel boot context.
- No per-process address space, file calls, memory calls or scheduler
  integration for user tasks. Those are later work.

## Page window

`paging::layout` maps two allocated frames before the CR3 switch:

| Virtual address | Use | Permissions |
| --- | --- | --- |
| `0x0000_0060_0000_0000` | User code | User, writable, executable |
| `0x0000_0060_0000_1000` | User stack | User, writable, no execute |

The code page is writable so the kernel can copy the program in. That is a
deliberate exception to write-xor-execute for this test. A later milestone
should write the code first and then remove write permission.

The layout code checks both mappings before CR3 is loaded: the permissions must
match and each page must resolve to its allocated frame. The kernel image and
heap stay supervisor-only.

## Segments and stack

Two GDT entries describe the ring-3 segments:

| Selector | Segment |
| --- | --- |
| `0x38` | Ring-3 code, DPL 3 |
| `0x40` | Ring-3 data, DPL 3 |

The GDT now has nine entries. The TSS descriptor and both Limine-compatibility
entries keep their positions.

When user code interrupts into ring 0, the processor loads `RSP0` from the TSS.
That is the existing 32 KiB kernel stack. The syscall stub saves the
callee-saved registers there, calls the Rust handler and returns with `iretq`.

## Entry and exit

1. The boot test copies the user program into the code page.
2. It prepares a kernel context that runs `user_entry`.
3. It switches to that context and saves its own boot context.
4. `user_entry` pushes `SS`, `RSP`, `RFLAGS`, `CS` and `RIP`, then executes
   `iretq` with `IF` clear.
5. The user program runs at ring 3 on the user stack.
6. `SYS_EXIT` (number 3) reaches the kernel handler through the DPL 3 gate.
7. The handler stores the exit code and switches to the saved boot context.
8. Boot checks that the code is 7.

The user program calls `SYS_PING` and compares the marker, calls `SYS_ADD` with
20 and 22 and compares 42, then exits with 7. A failed check exits with `0xff`.

## Evidence

```text
[MEMORY] User window mapped: 2 pages at 0x6000000000.
[USER] Ring-3 test started.
[USER] Exit code: 7
[USER] Ring-3 test passed.
[SCHED] Context switch test passed.
[SCHED] Interrupt-driven preemption test passed.
[SCHED] Scheduler tick observed: 5
[SCHED] Observed scheduler rate: 96 Hz
[SCHED] Scheduler self-test passed.
```

The boot test requires the start and pass markers. The exit code is checked in
the kernel, not by the harness.

## Tests

- `nova-cpu` has a host test for the DPL 3 gate attributes. The crate now has
  33 tests.
- `nova-syscall` has a host test for `SYS_EXIT` and a four-number uniqueness
  check. The crate now has 9 tests.
- The boot test proves the GDT entries, user page permissions, `iretq` entry,
  two ring-3 syscalls, `iretq` return to user mode and the exit path.
- Workspace tests: 466 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU: user exit code 7, then the switch, preemption and tick tests pass.

## Limits

- One fixed program at one fixed address. No loader, ELF parsing or per-process
  page table.
- The kernel remains mapped in the user page table. User code cannot access it
  because supervisor pages need ring 0, but there is no separate address space.
- The code page is writable and executable.
- Syscall arguments are plain integers. There is no pointer validation or
  copy-in and copy-out.
- No user task in the scheduler, no signals, no floating-point state and no
  physical-hardware test.

## Code

- `crates/cpu/src/descriptor.rs`: DPL 3 interrupt gate encoding and test.
- `crates/syscall/src/lib.rs`: `SYS_EXIT`.
- `kernel/src/arch/x86_64/gdt.rs`: ring-3 segments.
- `kernel/src/arch/x86_64/idt.rs`: user interrupt gate.
- `kernel/src/arch/x86_64/syscall.rs`: DPL 3 gate install and exit path.
- `kernel/src/arch/x86_64/paging/layout.rs`: user page mapping and checks.
- `kernel/src/arch/x86_64/paging/switch.rs`: user frames.
- `kernel/src/arch/x86_64/user.rs`: user program, copy and `iretq` entry.
- `kernel/src/sched.rs`: ring-3 boot test and saved return context.

K4.9 record: [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).
K4.11 adds the first process address space:
[PROCESS-MODEL](../processes/PROCESS-MODEL.md).

[Back to top](#user-mode-k410)
