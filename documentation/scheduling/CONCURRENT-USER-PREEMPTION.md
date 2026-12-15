# Concurrent Preemptive User Processes

**Status:** Implemented and locally QEMU-verified on 2026-12-15. Two ring-3
processes run concurrently on one processor in separate address spaces and are
switched by the timer interrupt. This is a bounded kernel self-test path, not
a general multitasking process service.

## 1. Purpose and ownership

`kernel/src/user_sched.rs` owns a separate `Scheduler` instance, per-task
slots and a 16 KiB launch stack. It does not modify the existing sequential
loader, isolation and fault tests. The normal kernel scheduler delegates:

- `sched::on_tick()` calls `user_sched::tick()` when the concurrent path is
  active.
- Timer preemption is routed to `user_sched::preempt`.
- `SYS_EXIT` and contained user faults call `user_sched::exit_current` or
  `fault_current`.

Each task slot holds the PID, the process CR3 root, lifecycle flags and the
saved 22-word interrupt frame.

## 2. Timer preemption mechanism

1. A user frame is entered/resumed with user `RFLAGS = 0x202` (`IF` set), so
   the calibrated 100 Hz local APIC timer can interrupt ring 3.
2. The interrupt gate switches to the single TSS `RSP0` kernel stack and the
   shared assembly saves a 22-word frame: 15 general-purpose registers, vector,
   error code, `RIP`, `CS`, `RFLAGS`, `RSP` and `SS`. The frame pointer is
   passed to the dispatcher (`CURRENT_INTERRUPT_FRAME`).
3. The timer handler counts the tick, selects the next task, sends local APIC
   EOI, then calls `preempt_interrupt(selected)`.
4. `user_sched::preempt` saves the current frame, switches CR3 through
   `process::enter`/`process::restore`, and resumes the selected frame with
   `nova_resume_user_frame` (pops all 15 registers, skips vector/error,
   executes `iretq`).
5. The local APIC MMIO window root entry (PML4 index for
   `nova_apic::MMIO_VIRTUAL_BASE = 0xffff_a000_0000_0000`, index 320) is copied
   from the active kernel root into every process root, together with the
   kernel and HHDM entries. Without it, a timer EOI from a user address space
   would fault. `AddressSpace::verify` checks all three shared entries.

The single TSS `RSP0` stack is reused safely only because every interrupt and
syscall gate clears `IF`. A syscall runs with interrupts disabled, so it cannot
be preempted by the timer in the middle of kernel work. There is no nested
kernel preemption and no second ring-0 stack per task.

## 3. Exit and fault path

`SYS_EXIT` and a contained user fault mark the calling task finished. If
another user task is ready, the kernel switches CR3 and resumes its saved
frame; otherwise it restores the kernel root and returns to the boot context
through `context::switch`. Before returning, the test checks that the kernel
root is active and then destroys both processes, releasing all user and table
frames.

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
expected exit codes, all scheduler tasks finished, zero user faults, the kernel
root active, and exact frame reclamation back to the baseline allocation count.
The host harness independently reads the two process creation lines (entries
`0x6003a00000` and `0x6003b00000`), parses `[SCHED] User preemptions`, checks
at least six, verifies each exit code equals its PID plus 10, and requires
exactly two `[USER] DF=1 test` outputs.

Observed local QEMU normal boot on 2026-12-15 after the final fixes:

```text
[SCHED] Concurrent user process test started.
[SCHED] Concurrent user processes: 2
[SCHED] User preemptions: 74
[SCHED] User process exit codes: 24, 25
[SCHED] Kernel root active: yes
[SCHED] Concurrent process frames reclaimed: yes
[SCHED] Concurrent user process test passed.
```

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
  `FxSaveArea` with `FXSAVE`/`FXRSTOR`; `resume_slot` keeps a final invariant
  check before restoring a frame.
- `process::destroy` rejects a running process, retries address-space release
  with the slot intact, clears the slot only after frame release succeeds and
  removes the process-table record last; `user_sched::run` attempts cleanup of
  both processes even if one destroy fails.
- Syscall frames are checked for exact selectors, canonical RIP/RSP and
  sanitized RFLAGS. The user programs set `RFLAGS.NT` before a syscall and
  verify the kernel clears it.
- `map_new_page` checks the USER bit and, for writable leaves, the WRITABLE bit
  on existing intermediate entries, matching the walk validation.
- Only user-fault vectors from ring 3 are contained; NMI, double fault,
  machine check and ring-0 faults remain fatal kernel paths.
- `AddressSpace` validates intermediate entries (USER/WRITABLE policy), rejects
  five-level paging, and flushes TLB entries after user mapping changes.
- `SYS_ADD` uses checked addition and returns `ERROR_ARGUMENT` on overflow or
  when the sum falls in the reserved error range.
- Process IDs are capped below the syscall error range.

## 6. Limits

- General-purpose registers, `RIP`, segments, sanitized flags, stack pointer,
  CR3 and per-task x87/SSE state (`FXSAVE`/`FXRSTOR`) are context-switched.
  The QEMU test checks XMM0, x87 control word and MXCSR isolation across
  preemption. `#XM`/`#MF` containment uses the generic user-fault policy but
  has no dedicated QEMU test.
- Single bootstrap processor only. No SMP, TLB shootdown or cross-CPU
  scheduling.
- One shared TSS `RSP0` stack. Safe only while gates clear `IF` and kernel code
  never enables interrupts during a syscall/exception; nested kernel preemption
  would require per-task kernel stacks.
- Round-robin with fixed task slots and `Blocked`/wake support used by
  `SYS_WAIT`; bounded `SYS_YIELD`, `SYS_SPAWN`, `SYS_WAIT` and `SYS_GETPPID`
  exist. No priorities, idle service, signals or thread API.
- The test loads fixed in-memory images, not files from storage; there is no
  filesystem-backed ELF loader or application process service.
- No KPTI: the supervisor-only kernel and APIC mappings stay present in every
  user address space.
- QEMU only; no physical hardware validation.

## 7. Code and tests

- `kernel/src/user_sched.rs`: concurrent scheduler slots, frame save/restore,
  `nova_resume_user_frame`, exit/fault handling and test.
- `kernel/src/arch/x86_64/{idt.rs,interrupts.rs}`: frame pointer, timer delegate
  and `dispatch_with_frame`.
- `kernel/src/arch/x86_64/process.rs`: kernel/HHDM/APIC shared root entries.
- `kernel/src/arch/x86_64/user.rs`: `nova_enter_user` entry trampoline.
- `kernel/src/user_images.rs`: concurrent test ELF images P and Q.
- `kernel/src/sched.rs`: delegation between sequential and concurrent paths.
- `core/boot_markers.json`, `core/test_boot.py`: concurrent markers required on
  all six boot entries.
- Host tests for the syscall and process crates cover checked `SYS_ADD`, PID
  limits, address-space checks and lifecycle rules.

[Back to top](#concurrent-preemptive-user-processes)
