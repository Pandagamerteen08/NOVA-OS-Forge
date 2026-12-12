# User process model (K4.11)

**Status:** Complete and QEMU-verified on 2026-12-12.

K4.11 gives the ring-3 test its own page-table root and adds it to the
scheduler as a user task. The kernel switches to the process root, runs the
program, and returns to the kernel root on exit.

## Scope

- One process address space with a private root.
- Shared kernel and HHDM mappings, so the kernel stays reachable after a CR3
  switch.
- Private user code and stack frames at the same virtual addresses that K4.10
  uses.
- A user task record in the scheduler.
- A controlled exit back to the kernel root and to the boot context.
- No loader, no file system, no more syscalls, no process teardown and no SMP.

## Address space

The process root is a new 4 KiB frame. It copies the kernel and HHDM root
entries from the active kernel tree. It builds one low-half table chain for
the two user pages:

| Virtual address | Frame | Permissions |
| --- | --- | --- |
| `0x0000_0060_0000_0000` | Private code | User, writable, executable |
| `0x0000_0060_0000_1000` | Private stack | User, writable, no execute |

QEMU evidence:

```text
[PROCESS] Address space root: 0x178000
[PROCESS] User code frame: 0x17c000, stack frame: 0x17d000
[PROCESS] Kernel and HHDM mappings shared.
```

The kernel tree and the process tree map the same virtual addresses to
different frames. The check walks the process chain and confirms the shared
root entries, the two leaves and the stack NX bit.

The page walk uses these VA indices: PML4 0, PDPT 384, PD 0, PT 0 and 1. The
kernel and HHDM root entries use the addresses of `_start` and the HHDM base,
masked to nine bits.

## CR3 switch

`process::enter` reads CR3, keeps the low 12 PCID bits, writes the process
root, and returns the old value. The user entry runs with the process root
active. On exit, the syscall path restores the saved kernel CR3 before it
continues on the boot stack.

```text
[PROCESS] CR3 switched: 0x164000 -> 0x178000
```

The kernel stack and code stay mapped in the process root through the shared
kernel entry. Interrupts stay disabled for this test.

## Scheduler task

The scheduler crate now records a task kind:

| Kind | Meaning |
| --- | --- |
| `Kernel` | Ring-0 task |
| `User` | Ring-3 task with its own user stack |

The process test resets the scheduler, adds tasks A, B and C as kernel tasks,
adds task D with `add_user`, and starts D. It checks that D is a running
`User` task before the switch. After the exit, boot marks D finished and checks
the state and kind.

## Test flow

1. Create the process root, code frame and stack frame.
2. Copy the user program into the private code frame through the HHDM.
3. Reset the scheduler and add the user task D. Start D.
4. Save the boot context and switch to a kernel entry context.
5. The entry context loads the process root and executes `iretq` to ring 3.
6. The user program checks `SYS_PING` and `SYS_ADD`, then calls `SYS_EXIT(7)`.
7. The syscall handler restores the kernel root and switches to the boot
   context.
8. Boot checks exit code 7, task D state `Finished`, kind `User`, the active
   kernel root and the process mapping.

## Evidence

```text
[PROCESS] Address space root: 0x178000
[PROCESS] User code frame: 0x17c000, stack frame: 0x17d000
[PROCESS] Kernel and HHDM mappings shared.
[PROCESS] User task D started.
[PROCESS] CR3 switched: 0x164000 -> 0x178000
[PROCESS] User window: code and stack pages are private.
[PROCESS] Exit code: 7
[PROCESS] User task finished: D
[PROCESS] Kernel root active: yes
[PROCESS] Process test passed.
[SCHED] Context switch test passed.
[SCHED] Interrupt-driven preemption test passed.
[SCHED] Scheduler self-test passed.
```

The boot harness requires the address-space, user-task and pass markers.

## Tests

- `nova-sched` has 3 new host tests for user tasks: add, kind and the shared
  add rules. The crate now has 22 tests.
- The boot test checks the root entries, the user leaves, the CR3 value, the
  scheduler kind, the exit code and the restored kernel root.
- Workspace tests: 469 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU: the process test passes, then the switch, preemption and tick tests
  pass at 97 Hz.

## Limits

- One hand-built process tree. There is no general map API, no teardown and no
  frame release.
- The frames stay allocated for the rest of the boot.
- The user code page is writable and executable.
- The kernel shares its address space with the process. A separate kernel
  address space and a loader are later work.
- No process list, scheduling of several processes, signals or floating-point
  state.
- One processor. Physical hardware was not tested.

## Code

- `crates/sched/src/lib.rs`: `TaskKind`, `add_user` and user-task tests.
- `kernel/src/arch/x86_64/process.rs`: process root, shared entries, private
  pages, CR3 switch and checks.
- `kernel/src/arch/x86_64/paging/switch.rs`: active root and HHDM accessors.
- `kernel/src/arch/x86_64/user.rs`: program copy to a chosen frame.
- `kernel/src/sched.rs`: user task D, process entry context and boot checks.
- `scripts/core/test_boot.py` and `scripts/Test-NOVA.ps1`: required markers.

K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
