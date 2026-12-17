# Concurrent Preemptive User Processes

**Status:** Implemented and locally QEMU-verified. Two ring-3 processes run
concurrently on one processor in separate address spaces and are switched by
the timer interrupt. This is a bounded kernel self-test path, not a general
multitasking process service. The 2026-12-16 scheduler blocking pass adds
validated `Blocked`/`Sleeping` waits, a dedicated idle stack, keyboard IRQ
wake-only wakeup, resume-context keyboard copy, cleanup of waiting descendants,
MXCSR validation and the blocking, sleep, idle and cleanup QEMU tests. ABI
`0x0410` is unchanged. Local evidence was recorded on 2026-12-15/16;
the historical candidate `6bc1900` passed the six-entry QEMU suite and CI run
`49692611748`. The verified freestanding build/linker commit `1e72a6b` passed
GitHub Actions run `49893573628` (all six jobs); remote `main` also contains
automatic badge-only commits. The earlier Terminal-hardening baseline `226c515`
passed historical run `49840335323`. The historical serial evidence described
in section 4 was removed from the working tree under the visual-only media
policy; it is not current-candidate proof or physical-hardware evidence.

## 1. Purpose and ownership

`kernel/src/user_sched.rs` owns a separate `Scheduler` instance, per-task
slots and a 16 KiB launch stack. It does not modify the existing sequential
loader, isolation and fault tests. The normal kernel scheduler delegates:

- `sched::on_tick()` calls `user_sched::tick()` when the concurrent path is
  active.
- Timer preemption is routed to `user_sched::preempt`.
- `SYS_EXIT` and contained user faults call `user_sched::exit_current` or
  `fault_current`.

Each task slot holds the PID, the process CR3 root, lifecycle flags, the saved
22-word interrupt frame, a fixed `WaitDescriptor` and a per-task `FxSaveArea`.

![Conceptual process lifecycle and cleanup diagram](../../media/diagrams/processes/process-lifecycle.svg)

*Conceptual diagram of the process lifecycle from `Created` through `Ready` and `Running` to `Exited`/`Faulted`, reaping and resource reclamation, plus parent/child and cleanup rules. It is a conceptual illustration, not a screenshot or runtime capture.*

## 2. Timer preemption mechanism

1. A user frame is entered/resumed with user `RFLAGS = 0x202` (`IF` set), so
   the calibrated 100 Hz local APIC timer can interrupt ring 3.
2. The interrupt gate switches to the single TSS `RSP0` kernel stack and the
   shared assembly saves a 22-word frame: 15 general-purpose registers, vector,
   error code, `RIP`, `CS`, `RFLAGS`, `RSP` and `SS`. The frame pointer is
   passed to the dispatcher (`CURRENT_INTERRUPT_FRAME`).
3. The timer handler calls `user_sched::prepare_timer_tick`, which validates the
   live ring-3 frame and slot, saves the frame and `FxSaveArea`, advances time,
   expires sleepers and selects the next task. The handler then sends local APIC
   EOI and calls `user_sched::finish_timer_tick(selected)` to switch tasks or
   contain an invalid current slot. EOI happens before any switch or containment
   action.
4. `finish_timer_tick` switches CR3 through `process::enter`/`process::restore`,
   and `resume_slot` revalidates the saved frame and MXCSR before it restores
   the per-task FPU state and resumes the selected frame with
   `nova_resume_user_frame` (pops all 15 registers, skips vector/error,
   executes `iretq`).
5. The local APIC MMIO window root entry (PML4 index for
   `nova_apic::MMIO_VIRTUAL_BASE = 0xffff_a000_0000_0000`, index 320) is copied
   from the active kernel root into every process root, together with the
   kernel and HHDM entries. Without it, a timer EOI from a user address space
   would fault. `AddressSpace::verify` checks all three shared entries.

Ring-0 syscall and interrupt paths stay non-preemptible because every gate
clears `IF` and bounded kernel work never enables interrupts. A blocking syscall
saves its frame and FPU state, records a fixed wait descriptor, marks the task
`Blocked` or `Sleeping`, and abandons the shared TSS ring-0 stack by scheduling
the next ready task, entering idle, or returning to boot when no waiting task
remains. The only kernel sequence that enables interrupts is a contiguous
`sti; hlt; cli` block on the dedicated 16 KiB idle stack, entered only when no
ready task exists and waiting tasks remain; timer interrupts from ring 0 are
accepted only while that idle loop is active. There is no nested kernel
preemption and no second ring-0 stack per task.

## 3. Exit and fault path

`SYS_EXIT` and a contained user fault mark the calling task finished. If
another user task is ready, the kernel switches CR3 and resumes its saved
frame; otherwise it restores the kernel root and returns to the boot context
through `context::switch`. `finish_to_boot` terminates and detaches a still-
`Running` active user task before returning to boot. Before returning, the test
checks that the kernel root is active and destroys both processes, releasing all
user and table frames.

Parent exit or fault reaps the descendant subtree, and `ProcessTable::destroy`
rejects a process that still has children (`HasChildren`). Before a descendant
is destroyed, `reap_descendants` releases its capabilities and pending wait,
terminates the orphan and clears its scheduler slot; a simulated late timer
expiry proves the cleaned slot cannot be woken. Parent exit or fault also wakes
a parent blocked in `SYS_WAIT`. Finished-child cleanup uses
`destroy_for_cleanup`. If address-space destroy fails, the process record and
slot stay intact and the PID is queued for cleanup retry; a missing PID is not
queued. `try_destroy_cleanup` releases the scheduler task slot through
`user_sched::release_task_for_cleanup` before calling `destroy` again.
`cleanup_processes` attempts cleanup of both test processes even if one destroy
fails, and quarantine cleans the process owners of an invalid slot before
releasing it.

## 4. Test programs and evidence

Two ELF images (P and Q, indexes 10 and 11 in `kernel/src/user_images.rs`,
bases `0x0000_0060_03a0_0000` and `0x0000_0060_03b0_0000`) each begin by
setting `DF` in ring 3 and calling `SYS_WRITE` on the 17-byte user string
`[USER] DF=1 test\n`; this checks that the kernel syscall stub clears the
direction flag before it calls Rust. They then clear `DF`, call `SYS_GETPID`,
keep the PID stable in a callee-saved register, loop 500,000 times calling
`SYS_ADD(20, 22)` and comparing 42, check the PID again with `SYS_GETPID`, and
exit with `PID + 10`. A failed check exits with `0xff`.

The test requires at least six timer preemptions, both tasks `Exited` with the
expected exit codes, all task slots released to Empty after cleanup, zero user faults in the
normal concurrent test, the kernel root active, and exact frame reclamation
back to the baseline allocation count. The host harness independently reads the
two process creation lines (entries `0x6003a00000` and `0x6003b00000`), parses
`[SCHED] User preemptions`, checks at least six, verifies each exit code equals
its PID plus 10, and requires exactly two `[USER] DF=1 test` outputs.

A separate bounded saved-slot test uses image index 18 (`PROGRAM_Z_BASE` and
`IMAGE_Z` in `kernel/src/user_images.rs`). A `CORRUPT_SAVED_FRAME` hook in
`yield_current` corrupts its saved resume frame. `resume_slot` rejects the frame
before restoring it, marks a contained user fault, logs
`[SCHED] Saved slot frame rejected before resume.`, and reclaims the frames.
The normal boot observes four contained concurrent-user faults in the scheduler
tests: the invalid live timer-frame stack pointer, the invalid saved-slot resume
frame, the corrupted blocked resume frame and the corrupted saved MXCSR state,
plus the explicit vector-0xe Terminal fault test when the Terminal security
probe runs.

A second set of bounded tests runs on the normal entry after the concurrent
test and before the security probe:

- **Immediate key read:** a pre-queued event completes `SYS_KEY_READ` without a
  wait.
- **Blocking input:** the reader blocks with a `KeyboardInput` wait; a survivor
  task runs while the reader is parked; injected keyboard IRQ input wakes the
  exact blocked owner; the event is copied in resume context. A test-only
  fallback after 250 ticks keeps manual boots from hanging if no key is
  injected; the harness rejects the `[SCHED] Blocking input timeout fallback.`
  marker so QEMU runs require real injected input.
- **Keyboard copy fault:** an invalid user destination returns `ERROR_FAULT`,
  keeps the event queued and exits with code 11.
- **Keyboard revocation:** revoking ownership before completion returns
  `ERROR_PERMISSION` and exits with code 12.
- **Blocked frame corruption:** a corrupted saved frame of a blocked task is
  rejected before resume as one contained vector-0xd fault.
- **Sleep timer:** the test-only timed wait wakes after its deadline while the
  survivor yields; the timer interrupt expires the sleeper.
- **Wait idle:** a parent waiting on its child enters the dedicated idle loop
  until the child exits.
- **Cleanup while sleeping:** parent exit cancels a sleeping descendant's wait,
  clears the slot and rejects a simulated late expiry.
- **Cleanup while blocked:** parent exit cancels a descendant parked in a
  `KeyboardInput` wait, clears the slot and rejects both a direct late keyboard
  wake and a simulated late timer expiry. The sleeping and blocked cases print
  distinct cancel markers (`Cleanup canceled sleeping wait.` and `Cleanup
  canceled blocked wait.`).
- **FPU state rejection:** a corrupted saved MXCSR value is rejected before
  restore as one contained vector-0xd fault.

One observed local QEMU normal boot on 2026-12-15/16 after the lifecycle and
memory fixes (the preemption count varies per run):

```text
[SCHED] Concurrent user process test started.
[SCHED] Concurrent user processes: 2
[SCHED] User preemptions: 107
[SCHED] User process exit codes: 24, 25
[SCHED] Kernel root active: yes
[SCHED] Concurrent process frames reclaimed: yes
[SCHED] Concurrent user process test passed.
```

The historical pre-final QEMU/OVMF serial excerpts from the 2026-12-15/16 normal
entry were removed from the working tree under the visual-only media policy;
their history remains in Git. They are historical evidence, not current-candidate
or physical-hardware evidence. They showed two concurrent PIDs, DF=1 syscall
regression output, user preemptions, exit codes 24/25, frame reclamation and
FPU/SSE isolation, plus bounded spawn/wait counters, four orphan lifecycle
cycles with four reaped descendants, and invalid timer-frame and corrupted
saved-slot tests with frame reclamation.

Existing sequential ring-3, ELF loader, isolation, context-switch, kernel
preemption, syscall and tick tests still run before this test.

## 5. Hardening in this path

- Syscall entry preserves the ABI callee-saved registers; the entry trampoline
  is a `global_asm!` block (`nova_enter_user`) that clears general registers
  and enters with `iretq`. The kernel loads a fresh default x87/SSE
  `FxSaveArea` before sequential ring-3 entry and resets the state on exit;
  `CR4.OSXSAVE` is kept clear so legacy `FXSAVE`/`FXRSTOR` owns all active
  user SIMD state.
- `nova_syscall_stub` executes `cld` before pushing registers or calling Rust,
  so a ring-3 `std` cannot make kernel string operations run backwards. The
  saved user RFLAGS still restore the caller's DF on `iretq`. The DF=1
  `SYS_WRITE` regression is part of both concurrent test programs.
- `user_sched::preempt` validates the live ring-3 interrupt frame (exact
  selectors, canonical RIP/RSP) before saving it, terminates only the offending
  task via a contained fault if invalid, and sanitizes RFLAGS before any
  `iretq` (including the no-switch path). It saves/restores a per-task
  `FxSaveArea` with `FXSAVE`/`FXRSTOR`. `resume_slot` rejects a corrupt saved
  resume frame before restore; the saved-slot image proves termination and
  frame reclamation. `finish_to_boot` terminates and detaches a still-`Running`
  active user task, and no-runnable yield/wait paths contain the fault through
  `fault_current`.
- Keyboard waits use one fixed descriptor per slot. The keyboard IRQ only
  queues the event and calls `notify_keyboard_event(owner)`, which changes only
  the exact live `Blocked` owner with a `KeyboardInput` wait to `Ready`; it does
  not copy user memory, switch CR3, touch FPU state or resume a task. The
  resumed syscall path revalidates owner PID, process state, address-space root
  and writable range, peeks the event, copies it to user memory and pops it
  only after a successful copy. A copy failure clears the wait, returns
  `ERROR_FAULT` and keeps the event queued; a lost owner returns
  `ERROR_PERMISSION`; an empty queue re-blocks a still-valid owner; an invalid
  process or space quarantines the slot and cleans its process owners.
- Saved MXCSR state is validated before every resume. An invalid value is a
  contained vector-0xd task fault before `FXRSTOR`; `fpu::restore` also refuses
  invalid state. The QEMU test corrupts saved MXCSR and requires one contained
  fault with frame reclamation.
- Blocking and sleeping tasks are cleaned safely. Parent-exit cleanup releases
  capabilities and waits, destroys descendants through the retryable path and
  clears their scheduler slots before slot reuse; a late timer expiry cannot
  wake a cleaned slot. `Blocked` and `Sleeping` states are only entered from
  `Running` with an active frame and validated process/space state.
- `process::destroy` rejects a running process or one with children,
  `ProcessTable::destroy` rejects `HasChildren`, and failed address-space
  cleanup is queued for retry with the process record and slot intact.
  `try_destroy_cleanup` releases the scheduler task slot with
  `release_task_for_cleanup` before reattempting `destroy`; missing PIDs are not
  queued. `user_sched::run` attempts cleanup of both processes even if one
  destroy fails.
- Syscall frames are checked for exact selectors, canonical RIP/RSP and
  sanitized RFLAGS. The user programs set `RFLAGS.NT` before a syscall and
  verify the kernel clears it. A ring-3 `SYS_WRITE` with `DF=1` proves the stub
  executes `cld` before kernel string operations.
- `map_new_page` checks the USER bit and, for writable leaves, the WRITABLE bit
  on existing intermediate entries, matching the walk validation. Address-space
  traversal touches only owned table frames and owned leaf user frames, and
  rejects a non-present leaf with nonzero address bits.
- Shared-table reads validate membership in the active owned tree, alignment
  and canonical HHDM coverage. Shared mappings are capped at 8,192 entries.
  Unmap always reports `UnmappedPage` and records `cleanup_pending` when frame
  release fails; adopted table cleanup is retried through
  `OwnedPageTable::retry_pending_cleanup` and `retry_adopted_cleanup`. The active
  tree shares one static deferred-release list across handles, `open_active`
  sweeps leftover cleanup before reuse, and ECAM and EDU retry pending cleanup
  before their handle drops. Cloned tables reject zero or misaligned sources
  and strip USER from copied leaves. The kernel page-table store reserves its
  pending-release slot before removing ownership and fails closed.
- APIC MMIO windows are validated with optional memory-map coverage: an APIC
  window in an uncovered MMIO hole is allowed, while explicit RAM or
  firmware-owned overlap and malformed memory maps are rejected.
- Only user-fault vectors from ring 3 are contained; NMI, double fault,
  machine check and ring-0 faults remain fatal kernel paths.
- `AddressSpace` validates intermediate entries (USER/WRITABLE policy), rejects
  five-level paging, and flushes TLB entries after user mapping changes.
- `SYS_ADD` uses checked addition and returns `ERROR_ARGUMENT` on overflow or
  when the sum falls in the reserved error range.
- Process IDs are capped below the syscall error range; `SYS_GETPPID` returns
  the exact parent PID or zero for a root process.

## 6. Limits

- General-purpose registers, `RIP`, segments, sanitized flags, stack pointer,
  CR3 and per-task x87/SSE state (`FXSAVE`/`FXRSTOR`) are context-switched.
  The QEMU test checks XMM0, x87 control word and MXCSR isolation across
  preemption. `#XM`/`#MF` containment uses the generic user-fault policy but
  has no dedicated QEMU test.
- Single bootstrap processor only. No SMP, TLB shootdown or cross-CPU
  scheduling.
- One shared TSS `RSP0` stack, used only while a task is running in ring 0.
  Gates clear `IF`, syscall and interrupt paths keep interrupts disabled, and a
  task that parks a wait abandons the TSS stack. The only interrupt-enabled
  kernel sequence is the contiguous `sti; hlt; cli` on the dedicated 16 KiB
  idle stack while no ready task exists. There is no nested kernel preemption.
- Round-robin with fixed task slots and fixed wait descriptors (`ChildExit`,
  `KeyboardInput`, `Timed`). Bounded `SYS_YIELD`, `SYS_SPAWN`, `SYS_WAIT` and
  `SYS_GETPPID` exist; `SYS_WAIT` and `SYS_KEY_READ` block and wake. `Sleeping`
  is internal and reached only through test hooks; there is no user sleep or
  timeout syscall, priority, signals or thread API.
- Cleanup-while-waiting QEMU coverage uses a `Sleeping` descendant. Cleanup of
  a descendant blocked on another wait kind is covered by the same
  `reap_descendants` path and host wait-policy tests, not by a separate QEMU
  case. The test-only blocking-input timeout fallback is rejected by the QEMU
  harness.
- ABI `0x0410` adds read-only `SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`,
  `SYS_PROCESS_INFO` and `SYS_UPTIME_INFO` (13-16). They validate length, active
  ring-3 process and writable user range before copying fixed records; they do
  not change scheduling policy or expose kernel pointers.
- The test loads fixed in-memory images, not files from storage; there is no
  filesystem-backed ELF loader or application process service.
- No KPTI: the supervisor-only kernel and APIC mappings stay present in every
  user address space.
- QEMU only; no physical hardware validation.

## 7. Code and tests

- `kernel/src/user_sched.rs`: concurrent scheduler slots, frame and FPU
  save/restore, fixed wait descriptors, blocking/sleeping/idle scheduling,
  keyboard wait completion, `nova_resume_user_frame`, exit/fault handling,
  cleanup retry, task-slot release and quarantine, and tests including the
  blocking, sleep, idle, cleanup-while-sleeping, blocked-frame, MXCSR and
  corrupt saved-slot cases.
- `crates/sched/src/wait.rs`: host-tested wait descriptors, keyboard wake
  matching and completion policy (stale wakes, copy failure, ownership
  revocation and re-blocking).
- `kernel/src/arch/x86_64/{idt.rs,interrupts.rs}`: frame pointer, timer delegate
  and `dispatch_with_frame`.
- `kernel/src/arch/x86_64/process.rs`: kernel/HHDM/APIC shared root entries.
- `kernel/src/arch/x86_64/user.rs`: `nova_enter_user` entry trampoline.
- `kernel/src/user_images.rs`: concurrent test ELF images P and Q, plus saved-slot image Z.
- `kernel/src/sched.rs`: delegation between sequential and concurrent paths.
- `core/boot_markers.json`, `core/test_boot.py`: concurrent, spawn, orphan and
  saved-slot rejection markers checked by the normal boot harness.
- Host tests for the syscall and process crates cover checked `SYS_ADD`, PID
  limits, address-space checks and lifecycle rules.

[Back to top](#concurrent-preemptive-user-processes)
