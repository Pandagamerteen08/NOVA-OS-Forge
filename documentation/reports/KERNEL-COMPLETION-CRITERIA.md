# NOVA OS Kernel Completion Criteria

> **Historical snapshot note:** Candidate ISO and CI values in this report
describe the kernel-foundation completion pass at `6bc1900`. They are not the
current `build/testing/` artifact; see [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md)
for current candidate and validation evidence.

**Status:** Kernel-foundation boundary and capability record for the approved
uniprocessor reference scope. Later Terminal, badge and language-documentation
work at `1af5432`, the build/linker/tooling fix at `1e72a6b`, the
media/logging/placeholder cleanup and the scheduler blocking/sleeping commits
(`348c374`, `2080ca0`) do not change
the recorded kernel-foundation classification; current evidence is in
[PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
[EVIDENCE-INDEX.md](EVIDENCE-INDEX.md).
**Baseline assessed:** `55b5b81b534d506b7238d4c0c26b27cc16f8b142` (`main`).
**Kernel-foundation code commit recorded:** `6bc19008116324b8854e82af48b2cd521c7b78e5` (`main`).
**Report date:** 2026-12-16.
**Current status:** All seven blocking memory/lifecycle findings from the prior
review have fixes and tests. At the historical kernel-foundation completion pass
at `6bc1900`, local host checks and the six-entry QEMU suite passed, the clean
candidate ISO built from that commit had size 22,550,528 bytes and SHA-256
`b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`, and all six
GitHub Actions jobs passed in run `49692611748`. Those candidate and CI values
are historical records for `6bc1900`; current candidate and validation evidence
are in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md). Physical hardware validation is
**NOT RUN**.
The earlier `C. Kernel foundation incomplete` decision from baseline `c569565`
is superseded by this pass. The uniprocessor scope direction in
[KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md) is recorded as the
approved reference scope, with advanced features deferred. Classification:
**Kernel foundation complete for the approved uniprocessor reference scope,
physical hardware validation outstanding.** The summary record is
[KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md).

Status entries in this report reflect the 2026-12-16 pass. Rows that say
CI-verified refer to recorded evidence for the named commit; the historical
final code commit `6bc1900` passed run `49692611748`. Any later change must update the affected row
and add matching test evidence. This report does not replace the evidence rules in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md) or the historical
Kernel v1 record in [KERNEL-V1-READINESS.md](KERNEL-V1-READINESS.md).

## 1. What "kernel foundation complete" means

A kernel foundation is complete when it can reliably create, isolate, schedule,
run and reclaim independent user processes on the declared hardware profile
without relying on test-only shortcuts. "Reliable" means the failure paths,
resource ownership, user/kernel boundaries and interrupt invariants are tested,
not merely that a normal boot reaches a marker.

This boundary is deliberately limited to the kernel mechanisms needed before the
userland foundation milestone. It does not include a desktop, network stack,
audio stack, GPU acceleration, or a complete POSIX-like operating system.
Those belong to later OS subsystem milestones. The boundary also separates a
software-complete kernel from a physically validated hardware platform.

Three completion states are used:

- **A. Kernel foundation complete:** every *Required for kernel foundation
  completion* item is implemented, host-tested, QEMU-tested, CI-verified and
  independently reviewed with no open critical or high findings. Required
  failure-injection tests pass. Physical hardware items may still be tracked
  separately, but they must not be described as hardware support.
- **B. Kernel implementation complete, hardware validation outstanding:** all
  software completion criteria in state A are met, but the declared hardware
  platform has not passed the physical-hardware validation checklist.
- **C. Kernel foundation incomplete:** one or more required foundation items,
  tests, reviews or evidence records are missing. This is the baseline state.

A kernel is not complete because it boots, because the current seven-test QEMU
suite passes, or because a document lists a design. (The historical completion
pass in this report used the then-defined six-entry suite.) Physical hardware
evidence is never inferred from QEMU.

## 2. Kernel-foundation completion-pass evidence summary

| Check | Recorded completion-pass evidence (historical; current evidence in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md)) |
| --- | --- |
| Full host workspace | **PASS** — 1,087 tests passed, 0 failed; `nova-memory` 311, `nova-process` 29 |
| Python tooling | **PASS** — 50 tests passed; `compileall` clean |
| Clippy, formatting and freestanding check | **PASS** — host all-targets and freestanding workspace Clippy, `block-test`/`exception-test`/`page-fault-test` Clippy, `cargo check`, and `cargo fmt --check` |
| Repository verification and links | **PASS** — `nova verify`, `nova links`, `git diff --check` |
| QEMU six-entry suite (historical completion pass) | **PASS** — normal, exception, page_fault, block, driver and DMA passed on 2026-12-16 against the historical clean candidate ISO from `6bc1900`; current evidence is in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md) |
| Final-commit CI workflow (historical completion pass) | **PASS** — run `49692611748` at `6bc1900`: all six jobs successful; earlier run `49619006725` at `c569565` covered the prior baseline only |
| Physical hardware | **NOT RUN** — no checklist item has physical evidence |
| Independent completion review | Review passes found the blocking memory/lifecycle gaps; fixes are applied and tested. Final audit found no open critical or high finding; the adopted-handle cleanup persistence, total fault-line count and partial memory-map overlap findings were fixed with a new `nova-memory` test |

Implemented baseline mechanisms are recorded in
[KERNEL-V1-READINESS.md](KERNEL-V1-READINESS.md), with hardware tests in
[HARDWARE-VALIDATION-CHECKLIST.md](../hardware/HARDWARE-VALIDATION-CHECKLIST.md).

## 3. Required for kernel foundation completion

| ID | Capability | Current status | Source files | Dependencies | Security and reliability implications | Required tests | Priority | Completion criteria |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| K01 | Boot handoff, firmware data validation and fail-closed diagnostics | Implemented; QEMU-tested; host-tested; APIC MMIO windows reject RAM/firmware overlap, including partial entries, and permit absent MMIO holes | `kernel/src/main.rs`, `kernel/src/arch/x86_64/acpi.rs`, `crates/boot-protocol` | UEFI, Limine, memory map, HHDM, framebuffer, RSDP | Bad firmware data can corrupt memory or mis-map MMIO. Existing validation rejects malformed maps and missing HHDM. | Clean boot; negative tests for missing or malformed responses; failed-init halt diagnostics | P0 | Every boot input is validated before use; unsupported or malformed firmware state fails with a clear diagnostic and no unsafe memory access |
| K02 | CPU feature and paging capability validation | Implemented; QEMU-tested; CI-verified | `kernel/src/arch/x86_64/cpuid.rs`, `kernel/src/arch/x86_64/paging/capabilities.rs`, `crates/cpu` | CPUID, CR0/CR4 readback, NX/PAT/LA57/INVPCID rules | Enabling unsupported features or assuming paging shape breaks isolation. | CPUID feature matrix unit tests; QEMU checks; fail-closed tests for missing NX/PAT/required features | P0 | Required features are explicitly checked; unsupported configurations halt before unsafe setup; paging mode is read and validated |
| K03 | GDT, TSS, IDT and exception entry | Implemented; host-tested; QEMU-tested; CI-verified | `kernel/src/arch/x86_64/{gdt,tss,idt,validation}.rs`, `crates/cpu/src/descriptor.rs` | Boot CPU state, IST stacks, exception stubs | Wrong selectors or stack switches can corrupt kernel state. NMI, double-fault and machine-check delivery have no controlled test. | Descriptor readback; controlled `#UD`/`#PF`; IST probes; deliberate NMI/DF/MCE test policy | P0 | All exception gates and IST paths have tested entry and reporting; fatal versus contained policy is explicit |
| K04 | Physical frame allocator and out-of-memory behavior | Implemented; host-tested; QEMU-tested; CI-verified | `crates/memory/src/frame.rs`, `kernel/src/main.rs` | Limine map, bitmap capacity, frame ownership | Double-free, overlap and corruption can release live frames. OOM injection is absent. Allocation capacity is bounded by bitmap and region metadata. | Existing allocator tests plus injected exhaustion, corruption, double-free and partial-load cleanup tests | P0 | Exhaustion returns a typed error; failed allocations leave no leaked or aliased frame; capacity failures are diagnosed without corruption |
| K05 | Page tables, address spaces, W^X and TLB maintenance | Implemented with ownership and teardown failure-path tests: owned traversal, shared-table gating, retryable unmap/destroy and persistent adopted-table cleanup retry; sustained corruption stress absent | `crates/memory/src/page.rs`, `crates/memory/src/paging/*`, `kernel/src/arch/x86_64/process.rs`, `kernel/src/arch/x86_64/paging/*` | Frame allocator, NX/PAT, CR3 switching, INVPCID policy | Missing leaf/intermediate checks or stale TLB entries can break isolation. Teardown failures must leave retryable state, not leaked mappings. | Existing map/protect/unmap tests; corrupted entry rejection; owned-table traversal and shared-read validation; TLB flush checks; teardown cleanup failure and retry tests | P0 | Every user mapping has validated permissions and ownership; all teardown failures are contained and reported; stale translations are impossible |
| K06 | Kernel heap and allocation-failure contract | Implemented as fixed bootstrap heap; host-tested; QEMU-tested | `kernel/src/heap.rs`, `crates/memory/src/heap.rs`, `crates/memory/src/tests.rs` | Mapped heap window, interrupt-safe lock | Fixed 1 MiB window, caller-supplied free size and no heap OOM recovery in callers. | Existing marker tests; injected OOM; repeated failed-init/free tests; interrupt reentry test | P1 | Allocation failure is recoverable or cleanly fatal; marker/free-size corruption is rejected; locking and interrupt invariants are tested |
| K07 | Interrupt controllers, timer and IRQ ownership | Implemented; host-tested; QEMU-tested; CI-verified | `kernel/src/arch/x86_64/{interrupts,apic}.rs`, `crates/apic`, `crates/irq` | ACPI MADT, IOAPIC, LAPIC, PIT/TSC calibration | Fixed-delivery/polarity/trigger assumptions and low-8-bit APIC IDs are QEMU-profile restrictions. Duplicate vector claims are rejected. | Duplicate-claim regression; spurious/unhandled accounting; overrides, x2APIC and high-APIC-ID gates for hardware support | P0 | Each IRQ has one owner; EOI and vector state are consistent; unsupported routing is rejected; timer delivery is checked under load |
| K08 | Scheduler and context switching | Implemented for fixed bounded tasks: round-robin, timer preemption, yield, child-wait and keyboard blocking, internal timed sleep, dedicated idle stack, keyboard IRQ wake-only, EOI-before-switch, cleanup cancels waits and rejects stale wakes, contained abort paths and slot release/reuse; no priorities, user sleep/timeout API or general synchronization ABI | `crates/sched/src/lib.rs`, `crates/sched/src/wait.rs`, `kernel/src/sched.rs`, `kernel/src/user_sched.rs`, `kernel/src/arch/x86_64/context.rs` | Timer IRQ, TSS stacks, address-space switch | Bounded ring-0 syscall and interrupt paths stay non-preemptible. A blocked task abandons the shared TSS RSP0 stack; the dedicated idle stack is the only `sti; hlt; cli` sequence. ABI `0x0410` reports blocked/sleeping tasks as `Running`; `Sleeping` is internal and test-only. | Existing tick/preemption tests; lifecycle state tests; blocked/wake/yield/wait tests; host wait-policy tests; QEMU blocking input, copy-fault, revocation, blocked-frame, sleep, idle, cleanup-while-sleeping, cleanup-while-blocked and MXCSR rejection tests | P0 | Scheduler manages user tasks, blocking states, idle behavior and reclaimable finished tasks with no lost wakeups |
| K09 | FPU, x87 and SIMD state ownership | Implemented: eager `FXSAVE`/`FXRSTOR` per user slot, `CR4.OSFXSR`/`OSXMMEXCPT` after CPUID, QEMU XMM0/FCW/MXCSR isolation; dedicated `#XM`/`#MF` test missing | `kernel/src/arch/x86_64/context.rs`, `kernel/src/user_sched.rs`, `kernel/src/arch/x86_64/idt.rs`, `crates/cpu` | FXSAVE/FXRSTOR, CR0/CR4 setup, CPUID XSAVE/FXSR checks, per-task state | Without per-task ownership, one process can read another process's floating-point or SIMD state. Kernel use of SIMD must be controlled. | Host layout tests; QEMU SSE/x87 isolation between two tasks; save/restore across preemption and syscalls; exception handling | P0 | Each task owns initialized state; context switches preserve isolation; `CR4.OSFXSR`/`OSXMMEXCPT` are enabled only after validation; user `#XM`/`#UD` policy is tested |
| K10 | Process table and general lifecycle | Implemented bounded: parent/child, spawn, wait, reap, Blocked state, subtree reaping on parent exit/fault and queued cleanup retry; no signals, thread API or process-tree service beyond bounded cleanup | `crates/process/src/lib.rs`, `kernel/src/process.rs` | Address spaces, ELF loader, scheduler tasks | Bounded process table and PID space; no signals, threads, process wait queues beyond the fixed child wait or disk-backed loading. Slots and PIDs are bounded. | Existing lifecycle unit tests; parent/child, wait, reap, duplicate-exit and capacity tests | P0 | Processes are created, marked ready, run, exit or fault, are waited for and are reaped with deterministic ownership and no PID reuse |
| K11 | Kernel object ownership and cleanup | Implemented for process and address-space teardown: retryable destroy, cleanup queue, task-slot release, adopted-table cleanup retry and failure-injection tests; heap self-test cleanup residual remains | `kernel/src/process.rs`, `kernel/src/arch/x86_64/process.rs`, `kernel/src/arch/x86_64/loader.rs`, `kernel/src/heap.rs` | Frame allocator, page-table ownership, process slots | Leaks or double-release after a partial load can exhaust memory or break isolation. Heap self-test cleanup residual exists. | Partial-load failure tests; repeated create/run/destroy cycles; injected allocator failure during every allocation point; frame accounting checks | P0 | Every error path releases all owned resources or leaves a recorded leak with a clear diagnostic; repeated cycles return to baseline frame count |
| K12 | Syscall entry and validated ABI | Implemented: 17-call ABI `0x0410`, pointer/argument checks, exact selector/canonical RIP-RSP/RFLAGS frame validation, spawn/wait/yield and checked copy-out for surface, keyboard and information calls | `crates/syscall/src/lib.rs`, `kernel/src/arch/x86_64/syscall.rs` | User address spaces, `int 0x80`, register contract | User pointers must never be dereferenced directly. Error values occupy the top five u64 values. | Existing pointer/register tests; copy-out negative tests; privilege and RFLAGS/DF tests; unknown-call and error-range tests; process-call tests | P0 | Every exposed call validates numbers, arguments, user ranges and state; copy-in and copy-out are tested; ABI version changes are explicit |
| K13 | General user process creation, wait and yield | Implemented bounded: `SYS_SPAWN` (16 KiB embedded ELF), `SYS_WAIT`, `SYS_YIELD`, `SYS_GETPPID`, blocked/wake, reap and parent exit/fault descendant cleanup; no signals, threads or disk-backed loader | `crates/process/src/lib.rs`, `crates/syscall/src/lib.rs`, `kernel/src/process.rs`, `kernel/src/user_sched.rs` | K08, K10, K11, K12, bounded ELF loader | Without creation and wait, userland cannot start services or collect child status. A blocking wait must not lose wakeups or leak stacks. | Host lifecycle tests; ring-3 spawn/exit/wait tests; simultaneous spawn/wait; invalid-image and capacity rejection; QEMU markers | P0 | A ring-3 process can create a bounded child from a validated image, yield or wait, collect the child's status and reap it without leaks |
| K14 | ELF64 validation and loader failure paths | Implemented for in-memory static `ET_EXEC`; host/QEMU tested; parser overflow/overlap tests added; OOM/load-failure stress remains absent | `crates/elf/src/lib.rs`, `kernel/src/arch/x86_64/loader.rs` | Frame allocator, page tables, user window | Parser must reject malformed offsets, segments, alignment, permissions and entry points without partial mappings. Fuzzing is absent. | Existing loader tests; deterministic malformed-input corpus; fuzz-style parser tests; partial-map rollback tests | P0 | All malformed images are rejected before or during bounded loading with complete rollback and no leaked frames |
| K15 | Kernel and user fault policy | Partial: user faults and corrupted timer/saved-slot frames contained; NMI/DF/MCE delivery untested and fatal | `kernel/src/arch/x86_64/idt.rs`, `kernel/src/arch/x86_64/interrupts.rs`, `kernel/src/process.rs` | Exception gates, IST, scheduler cleanup | A fault while in kernel must never be reported as a user error. Fatal-path diagnostics and restart/containment policy need explicit tests. | Controlled user `#PF`/`#UD`/`#GP` tests; ring-0 fault tests; NMI/DF/MCE controlled tests or documented hardware-only limits | P0 | Containment is limited to known user vectors; kernel faults are fail-closed with full diagnostics; every fatal vector has a documented test status |
| K16 | Monotonic time and blocking/timeout primitives | Partial: timer tick accounting, blocked/wake waits and internal deadline sleep with timer expiry exist; no user timeout/sleep API or soak campaign | `kernel/src/arch/x86_64/apic.rs`, `kernel/src/arch/x86_64/interrupts.rs`, `crates/time`, `crates/sched/src/wait.rs` | Calibrated LAPIC timer, IRQ tick | User blocking waits have no timeout argument; `SYS_WAIT` and `SYS_KEY_READ` can wait until an event or cleanup. Internal `Sleeping` deadlines expire on the monotonic tick and stale wakes are rejected. | Tick monotonicity tests; sleep expiry, idle scheduling and stale-wake tests; timer calibration and overflow tests | P1 | Scheduler and wait paths use a monotonic tick source; timeouts and sleep cannot lose wakeups |
| K17 | Failure injection and stress verification | Partial: allocator capacity/exhaustion, unmap/destroy cleanup failure, adopted-table cleanup retry, saved-slot/blocked-frame containment, keyboard copy-fault/revocation, cleanup-while-sleeping, cleanup-while-blocked and MXCSR rejection tests exist; OOM soak, sustained page-table corruption stress and NMI/DF/MCE delivery tests are missing | `crates/*/src/*`, `kernel/src/main.rs`, `core/test_boot.py` | Test-only hooks, bounded QEMU entry points | Untested failure paths can mask leaks or corruption. Injections must be test-only and must not weaken normal boot. | Dedicated host tests plus a QEMU failure-injection entry or bounded self-tests for OOM, page-table corruption, keyboard failure and scheduler abort | P0 | Each listed failure path has automated evidence with typed rejection and no silent corruption; normal boots remain unaffected |
| K18 | Kernel diagnostics and logging contract | Partial: COM1 diagnostics and bounded logging sink exist; no runtime ring or structured evidence export | `kernel/src/serial.rs`, `kernel/src/logging.rs`, `crates/logging` | Serial port, boot-stage ordering | Failure diagnostics must be readable without heap allocation. Existing diagnostics bypass the logging crate in many paths. | Serial marker checks; boot and failure-path diagnostics; truncation/error tests | P1 | Fatal and recoverable failures identify the subsystem, cause and state; logging does not allocate or deadlock in interrupt context |

## 4. Required for hardware support

These items are required before claiming physical-hardware support. They do not
all block the software-only QEMU foundation boundary, but they must be resolved
before a real-machine compatibility claim.

| ID | Capability | Current status | Source files | Dependencies | Security and reliability implications | Required tests | Priority | Completion criteria |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| H01 | Physical hardware validation P1 to P12 | **NOT RUN**; no physical evidence | [hardware checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md) | Built candidate ISO, serial capture, test hardware | QEMU/OVMF cannot prove firmware, timing, device or memory-map behavior. | Complete P1 to P12 with recorded machine, firmware, ISO hash and logs | P0 | Every applicable checklist item has recorded PASS or explicit blocked/failed disposition with evidence |
| H02 | General interrupt routing and ACPI overrides | QEMU-profile only; fixed delivery, edge, active-high and low-8-bit APIC ID assumptions | `crates/acpi/src/madt.rs`, `crates/apic/src/lib.rs`, `kernel/src/arch/x86_64/interrupts.rs` | MADT/ISO/override parsing, IOAPIC, LAPIC ID width | Wrong polarity/trigger or destination can lose interrupts or route to the wrong CPU. | Override/polarity/trigger unit tests; high APIC ID/x2APIC gates; physical IRQ tests | P0 | Routing uses validated MADT overrides where supported and rejects unsupported combinations |
| H03 | PAT, MMIO attributes and firmware memory-map coverage | Implemented; QEMU-tested; physical untested | `kernel/src/arch/x86_64/pat.rs`, `kernel/src/arch/x86_64/paging/*`, `crates/memory` | CPU PAT, memory map, PCI BAR claims | Uncached device windows and reserved pages must not overlap RAM or kernel data. | PAT absence/failure tests; overlap rejection; physical APIC/framebuffer mapping checks | P0 | Device windows are mapped with verified attributes; unsupported PAT refuses unsafe device access |
| H04 | Memory-map and allocator capacity limits | Implemented fail-closed; 64 regions and 64 GiB bitmap capacity | `kernel/src/main.rs`, `crates/memory/src/frame.rs` | Firmware map, bitmap storage | Machines above capacity currently halt; silent truncation is forbidden. | Boundary tests at region and bitmap limits; capacity-failure boot tests | P1 | Capacity limits are documented, fail visibly, and are tested without silent memory loss |
| H05 | Timer calibration and idle/interrupt-storm behavior | Implemented in QEMU; physical soak not run | `kernel/src/arch/x86_64/apic.rs`, `kernel/src/arch/x86_64/interrupts.rs`, `crates/apic` | PIT/TSC/LAPIC, IRQ registry | Drift, spurious interrupts or stuck timers can starve scheduling. | Calibration bounds tests; spurious/unhandled accounting; five-minute halt soak; repeated-boot soak | P0 | Tick rate stays within documented bounds; spurious/unhandled counts are explained; idle and halt paths are stable on target hardware |
| H06 | PS/2 keyboard portability and input failure behavior | Implemented for i8042 scan-code set 1; QEMU-tested; physical untested | `kernel/src/drivers/keyboard.rs`, `crates/input/src/lib.rs` | i8042, IOAPIC GSI1, PS/2 hardware | Missing controller, stuck IRQ or USB-only keyboard must fail safely. Auxiliary port handling is limited. | Controller-failure injection; timeout tests; physical keyboard test; USB-only blocked disposition | P1 | Initialization fails safely and restores controller state; physical test evidence exists for supported ports |
| H07 | Storage transport coverage for modern hardware | Partial: read-only ATA PIO primary master; no AHCI | `kernel/src/drivers/ata.rs`, `crates/drivers/src/ata.rs`, `crates/storage` | PCI IDE/legacy or AHCI driver, block abstraction | Polled PIO can hang on absent/quirky controllers; AHCI-only machines cannot boot storage paths. | PIO timeout/error tests; AHCI design and tests; physical IDE/AHCI characterization | P1 | At least one documented physical storage path works read-only, or AHCI-only hardware is explicitly marked unsupported |
| H08 | Firmware, CPU and device failure diagnostics | Partial: most missing features halt with serial text | `kernel/src/main.rs`, `crates/cpu`, `crates/acpi`, `kernel/src/drivers/*` | Boot diagnostics, logging contract | A failed boot without actionable diagnostics is not supportable. | Negative feature/ACPI/PCI tests; clear serial lines for every required failure | P1 | Every unsupported or failed hardware prerequisite reports what failed and stops safely |
| H09 | NMI, double-fault and machine-check delivery | Not tested; fatal path assumed | `kernel/src/arch/x86_64/idt.rs`, `kernel/src/arch/x86_64/interrupts.rs` | IST stacks, exception policy, hardware/emulator injection limits | Silent corruption or a boot loop can hide fatal hardware errors. | Controlled QEMU tests where supported; physical or documented hardware-only disposition | P1 | Fatal delivery has a documented, tested outcome and diagnostics; no false claim of recovery |
| H10 | Shutdown and reboot behavior | Halt only; no ACPI shutdown/reboot | `kernel/src/main.rs`, `crates/acpi` | ACPI PM1/S5 or equivalent platform policy | A kernel that cannot leave halt cleanly is not a complete hardware platform experience. | QEMU shutdown test; physical reset/power-cycle test; failure-safe fallback to halt | P2 | A documented reset/poweroff path works on the declared hardware profile with a safe halt fallback |

## 5. Required for a later operating-system subsystem

These capabilities are important, but they belong to a later OS service or
userland milestone. They must not be used to inflate the kernel completion
claim, and they must not be hidden from status reports as if they existed.

| ID | Capability | Current status | Source files | Dependencies | Security and reliability implications | Required tests | Priority | Completion criteria |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| L01 | General VFS and path namespace | Not implemented | `crates/filesystem`, `crates/storage` | Mount abstraction, object model, owner decision DEC-02 | Mount crossing, permissions and path parsing are security boundaries. | Parser, namespace, mount and escape tests | P1 after foundation | A documented kernel/service boundary owns paths and mounts with validated operations |
| L02 | General file descriptor and object table | Not implemented | `crates/process`, kernel syscall layer | Process lifecycle, handle ownership, close/reap semantics | Descriptor leaks or wrong ownership can cross process boundaries. | Table, inheritance, close-on-exit and stale-handle tests | P1 after foundation | Each process owns a bounded handle table; close and exit release references deterministically |
| L03 | File syscalls and copy-out path | Not implemented; only code-buffer copy-in exists | `crates/syscall`, `kernel/src/arch/x86_64/syscall.rs`, `kernel/src/arch/x86_64/process.rs` | K12, L01, L02 | Copy-out requires user-write permission checks and partial-failure semantics. | Negative pointer/permission tests; short-buffer and partial-progress tests; ring-3 QEMU tests | P1 after foundation | Read and metadata calls copy safely to user memory and report typed errors |
| L04 | Filesystem cache, mount lifecycle and FAT integration | Partial: read-only FAT mount boundary in block-test build only | `crates/filesystem/src/fat/*`, `kernel/src/drivers/ata.rs` | Block layer, VFS contract, cache policy | O(offset) reads and no cache limit performance; no write path or repair. | Cache bound tests; mount/unmount and stale-handle tests; block-entry regression | P2 | Read-only FAT is reachable through the chosen general interface with bounded resources |
| L05 | Writable filesystems and crash consistency | Not implemented | `crates/filesystem`, host fixtures | L04, write block transport, journal/repair design | Power-loss corruption and data loss are possible without a write model. | Power-loss simulation, corruption recovery and write tests | P2 | A write-capable filesystem has an explicit consistency and repair contract with tests |
| L06 | Disk-backed ELF loading and dynamic linking | Not implemented; loader uses in-memory images | `crates/elf`, `kernel/src/arch/x86_64/loader.rs`, future loader service | L01-L04, process creation | Loading untrusted disk files expands the attack surface; dynamic linking needs ABI and relocation policy. | Loader-from-mount tests; malformed-image corpus; ASLR/relocation tests if adopted | P1/P2 | A defined loader path validates and loads images from storage without blocking kernel creation |
| L07 | Signals and asynchronous process control | Not implemented | `crates/process`, future kernel/syscall layer | K10, K13, scheduler blocked/resume model | Signal delivery can interrupt syscalls and corrupt user stack state if incomplete. | Delivery, mask, restart and exit-race tests | P2 | A documented signal model exists and is tested; otherwise the ABI explicitly says signals are unsupported |
| L08 | Threads and shared address spaces | Not implemented; one task per process model | `crates/process`, `crates/sched`, kernel process layer | K08, K10, memory ownership/refcounts | Shared address spaces need correct page-table ownership, TLS and join semantics. | Thread create/exit/join tests; shared mapping reference tests | P2 | The chosen process model defines whether threads exist; implementation matches the documented ABI |
| L09 | IPC and shared memory | Not implemented | Future kernel/syscall/system-service layer | L02, K12, memory sharing | Shared memory and message passing need explicit capability and lifetime rules. | Handle transfer, close and permission tests | P2 | IPC has bounded queues/handles, explicit permissions and no use-after-free |
| L10 | General driver model, unload and resource manager | Partial: PCI claim table, driver registry, QEMU `edu` only | `crates/drivers`, `kernel/src/drivers/*`, `crates/device-manager` | HAL traits, IRQ allocation, DMA policy | Driver unload can race DMA/IRQ and free live mappings. | Bind/unbind, resource conflict, IRQ release and teardown tests | P1/P2 | Drivers have explicit ownership, resource claims and safe teardown; no unload until tested |
| L11 | Networking, audio, USB/HID, pointer and production GPU/desktop stacks | Not implemented; scaffold crates only (empty placeholder trees were removed) | `crates/{networking,audio,graphics,input}`, `documentation/desktop/DESKTOP.md` | Driver model, userland services, policy decisions | Claiming these without implementation violates the evidence policy; DMA/device isolation is also relevant. | Per-subsystem unit, QEMU and hardware tests | Later milestone | Each subsystem has a real owner, bounded interface, tests and physical evidence before support is claimed |
| L12 | Other architecture ports | Not implemented; x86-64 only | `kernel/src/arch`, architecture docs | Architecture HAL, boot plan, toolchain | Porting without isolation tests can produce hidden x86 assumptions. | Per-architecture boot, exception, memory and QEMU tests | Later milestone | A port is claimed only after its own architecture-specific test record exists |

## 6. Optional advanced capabilities

These are valuable hardening or performance features, but the kernel foundation
does not depend on them if their absence is stated explicitly and their security
consequences are accepted. Some still need an owner decision before they become
required for a particular deployment.

| ID | Capability | Current status | Source files | Dependencies | Security and reliability implications | Required tests | Priority | Completion criteria |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| O01 | KPTI / kernel page-table isolation | Not implemented; kernel mappings remain in every user root | `kernel/src/arch/x86_64/process.rs`, paging modules | PCID/INVPCID policy, entry trampoline, TLB design | Leaving kernel mapped increases exposure to side-channel attacks. It is not the same as basic user/supervisor isolation. | Entry/exit isolation tests; TLB/PCID tests; performance measurement; QEMU six-entry regression | Optional hardening | If adopted, kernel mappings are absent in user mode and every entry/exit path is tested |
| O02 | IOMMU / DMA confinement | Not implemented; physical DMA addresses are not device-isolated | `crates/drivers/src/dma.rs`, `kernel/src/drivers/edu.rs`, future IOMMU driver | IOMMU discovery, page-table/domain model, driver policy | Trusted QEMU `edu` DMA is not safe for untrusted or third-party devices. | Mapping/unmapping, fault and isolation tests; physical IOMMU validation | Required before untrusted DMA; optional for trusted baseline | Device DMA is restricted to owned buffers and invalid accesses fault visibly |
| O03 | Demand paging and copy-on-write | Not implemented; eager bounded ELF and stack pages | `kernel/src/arch/x86_64/process.rs`, `crates/memory`, ELF loader | Page-fault handler, frame refcounts, swap/storage policy, TLB design | Adds complexity to failure paths and page ownership; not needed for a minimal static ELF foundation. | Fault-in, CoW, zero-page, OOM and rollback tests | Optional advanced | The chosen memory model is documented; if added, refcounts and fault paths have stress tests |
| O04 | Guard-page stack growth and ASLR | Not implemented; fixed non-growable 16 KiB stack; fixed user window | `kernel/src/arch/x86_64/process.rs`, loader, user images | User address-space expansion policy, stack fault handling | Fixed layout is simple and predictable but not hardened against guessing or large stacks. | Stack-overflow, growth-limit and ASLR tests | Optional | Growth and randomization have explicit bounds and no overlap with other mappings |
| O05 | SMP and per-CPU execution | Not implemented; single bootstrap processor | `crates/sched`, `kernel/src/user_sched.rs`, `crates/memory`, `crates/apic` | Per-CPU state, AP startup, IPIs, shootdowns, allocator/scheduler locking; owner decision DEC-01 | Uniprocessor assumptions are pervasive; adding CPUs without per-CPU synchronization causes corruption. | AP boot, per-CPU tests, TLB shootdown, cross-CPU scheduling and stress tests | Owner decision | SMP is claimed only after per-CPU, locking, IPI and hot-plug/error paths pass |
| O06 | Advanced scheduling policy and real-time guarantees | Round-robin only; no priorities or budgets | `crates/sched`, `kernel/src/sched.rs`, `kernel/src/user_sched.rs` | Scheduler lifecycle and time source | Priorities can starve tasks without accounting and admission policy. | Priority, starvation, budget, preemption and fairness tests | Optional | Policy is documented with bounded guarantees and tested under load |
| O07 | Kernel fuzzing, sanitizers and continuous stress | No fuzz harness or sanitizer run | `crates/elf`, parsers, `core/test_boot.py` | Test corpus, host toolchain, CI capacity | Parser fuzzing and stress expose failures normal tests miss. | Continuous fuzz corpus, repeated randomized allocator/scheduler stress | Optional/recommended | Corpus and CI job exist with reproducible failures and no unexplained regressions |
| O08 | Debugger, tracing and performance counters | Only serial diagnostics and build logs | `kernel/src/logging.rs`, `crates/logging` | Stable diagnostic interface, symbol strategy | Observability gaps slow fault diagnosis. | Trace/dump tests; bounded logging under interrupt load | Optional | Debug facilities are bounded, safe without heap and documented |

## 7. Requires owner decision

| ID | Decision | Options and trade-offs | Recommendation | Dependencies and consequences |
| --- | --- | --- | --- | --- |
| DEC-01 | Is SMP required for the initial kernel foundation, or is a uniprocessor x86-64 profile acceptable first? | (1) Uniprocessor foundation now: smaller, faster to make reliable; SMP deferred. (2) SMP foundation now: needed for multi-core hardware support, but requires per-CPU state, AP startup, IPI/TLB shootdown, locking and allocator/scheduler redesign. | Keep the initial foundation **uniprocessor** and require per-CPU-ready interfaces before claiming SMP. Do not claim multi-core support. | Affects scheduler, heap, page tables, IRQ routing, APIC, timekeeping and physical validation. If hardware support is declared for multi-core machines, SMP becomes required for that milestone. |
| DEC-02 | Where does VFS/filesystem policy live: in the kernel or in a storage service? | Kernel VFS keeps file syscalls native but expands kernel trust and scope. A service keeps policy out of the kernel but needs IPC, handles and a loader service. | Keep VFS and filesystem services outside the minimal kernel foundation; define an explicit handle/IPC boundary first. Revisit before file syscalls are promised. | Affects L01-L06, syscall ABI, process resource ownership, userland startup and disk-backed ELF. |
| DEC-03 | Are signals and threads part of the first process ABI? | Deferring them allows a smaller process lifecycle. Adding them later is an ABI/compatibility event. | Defer both until the single-threaded process lifecycle and wait model are complete; state the limitation in the ABI. | Affects K10, K13, L07, L08 and userland library design. |
| DEC-04 | Is KPTI required before untrusted native applications run? | Shared kernel mappings are simpler and faster; KPTI reduces side-channel exposure but adds entry/TLB complexity. | Defer KPTI for the initial foundation and make it a gate before untrusted native code or a security-hardening milestone. | Affects paging, syscall/interrupt entry, PCID and performance measurement. |
| DEC-05 | Is IOMMU required before any non-test DMA driver? | Trusted drivers can operate with physical DMA; untrusted or third-party drivers need confinement. | Require an IOMMU or an explicit trusted-driver policy before adding production DMA drivers. | Affects O02, L10, driver loading and hardware support claims. |
| DEC-06 | Does the kernel use eager mapping or demand paging/CoW for the first foundation? | Eager bounded loading is simpler and testable now; demand paging/CoW improves flexibility but adds fault-path complexity. | Finish eager bounded user memory first; evaluate demand paging/CoW as a later memory milestone. | Affects K05, K14, O03, O04 and process memory accounting. |
| DEC-07 | What is the minimum supported hardware profile for the first hardware-support claim? | Examples: UEFI x86-64 with 4-level paging, NX/PAT, APIC/x2APIC rules, legacy PATA vs AHCI, PS/2 vs USB. A narrow profile is testable; broad support requires more drivers. | Declare a narrow profile (UEFI, 4-level paging, required CPUID features, documented storage/input paths) and expand only with physical evidence. | Affects H01-H10, L10-L11 and release claims. |
| DEC-08 | Is a stable syscall ABI required before the userland milestone? | A versioned small ABI stabilizes userland; changing it later breaks binaries. | Freeze and document a versioned foundation ABI only after K08-K13 pass; bump `SYS_VERSION` for every incompatible change. | Affects K12, K13, L03, L06, L07, L08 and SDK work. |
| DEC-09 | Is disk-backed ELF loading part of the kernel foundation or the first loader service? | In-kernel loading enables direct boot of stored programs; a service keeps storage policy out but needs startup IPC and handles. | Keep the foundation loader image-buffer based; decide the disk loader together with DEC-02. | Affects K13, K14, L03, L06 and userland bring-up. |
| DEC-10 | When may the classification change from C to B or A? | Changing the label early hides unfinished work; waiting for perfect hardware is not required for B under the evidence rules. | Change to B only when every K item and required failure/review evidence passes; change to A only with a specifically approved hardware claim. | The coordinator must record the revision, evidence commit and open exceptions. |

## 8. Requires physical hardware validation

No QEMU result closes these items. The complete test procedure and evidence
fields are in the
[HARDWARE-VALIDATION-CHECKLIST.md](../hardware/HARDWARE-VALIDATION-CHECKLIST.md).
The checklist covers P1 to P12: UEFI/Limine handoff, CPU/paging capabilities,
GDT/TSS/IDT and controlled exceptions, memory/frames/MMIO/heap, APIC/timer/IRQ,
PS/2 keyboard, pointer boundary, ATA PIO storage, GPT/FAT media, framebuffer,
halt/reboot behavior and stress/soak.

| ID | Physical item | Current status | Source or impact | Required evidence | Priority | Completion criteria |
| --- | --- | --- | --- | --- | --- | --- |
| P01 | P1 UEFI, Limine handoff and kernel entry | **NOT RUN** | `kernel/src/main.rs`, boot protocol | Machine/firmware header, serial log, ISO hash, exact entry | P0 | Normal, exception and page-fault entries behave as recorded on physical firmware |
| P02 | P2 CPU features and paging mode | **NOT RUN** | `crates/cpu`, paging capabilities, NX/PAT/LA57 rules | CPUID values, CR4/paging validation, NX/PAT results | P0 | Declared feature profile is confirmed; unsupported machines fail closed with diagnostics |
| P03 | P3 GDT, TSS, IDT and exception paths | **NOT RUN** | `kernel/src/arch/x86_64/{gdt,tss,idt}.rs` | Live descriptor readback, `UD2`, `#PF`, IST stack results | P0 | Controlled exceptions and stack selection match evidence; ring-0 faults remain fatal |
| P04 | P4 memory map, frame allocator, MMIO and heap | **NOT RUN** | `crates/memory`, `kernel/src/main.rs` | Memory map count/ranges, free frames before/after, PAT/APIC/heap lines | P0 | No overlap with reserved regions; allocator and heap checks pass |
| P05 | P5 local APIC, IOAPIC, PIT and timer | **NOT RUN** | `crates/apic`, `kernel/src/arch/x86_64/interrupts.rs` | LAPIC/IOAPIC IDs, calibration, spurious/unhandled counts | P0 | Timer delivery and IRQ accounting are stable; unsupported overrides are recorded as blocked |
| P06 | P6 physical PS/2 keyboard | **NOT RUN** | `kernel/src/drivers/keyboard.rs`, `crates/input` | Controller IRQ route, event sequence and counters | P1 | Supported PS/2 path produces ordered events; USB-only hardware is explicitly blocked |
| P07 | P7 pointer/USB input boundary | **NOT RUN** | input drivers | Evidence of no pointer claim; auxiliary-port behavior | P2 | No unsupported input is claimed; observed behavior matches limits |
| P08 | P8 physical ATA PIO read-only storage | **NOT RUN** | `kernel/src/drivers/ata.rs`, `crates/storage` | IDENTIFY, sector checksums, unchanged media hash | P1 | Read-only block path passes on supported hardware or AHCI-only hardware is recorded blocked |
| P09 | P9 GPT/FAT media on real devices | **NOT RUN** | `crates/storage`, `crates/filesystem` | Fixture hashes, GPT/FAT/mount lines, corruption rejection | P1 | All documented read-only cases pass on disposable media with unchanged hashes |
| P10 | P10 framebuffer and display output | **NOT RUN** | `crates/graphics`, `kernel/src/main.rs` | Resolution/pitch/bpp lines and captured screen | P1 | Framebuffer boot screen renders; limitations are recorded per output path |
| P11 | P11 halt, reset and power-cycle behavior | **NOT RUN** | `kernel/src/main.rs` | Final serial lines, soak observation, reset results | P2 | Halt is stable; shutdown/reboot status is accurate and not overstated |
| P12 | P12 stress and soak (at least 50 boots or documented smaller run) | **NOT RUN** | harness and all kernel subsystems | Per-run ledger, preemption/frame/interrupt statistics | P1 | Repeated boots remain stable with frame counts and IRQ counters within bounds |

Additional physical evidence is required for per-task x87/SSE state, bounded
spawn/wait/yield and the updated memory failure handling: isolated FPU/SSE
tasks, child-process creation/wait, failure diagnostics and the unfiltered
hardware checklist must be repeated on the declared physical machine. These are
new test rows, not a substitute for P1 to P12.

## 9. Priority order for closing the boundary

1. **P0 safety and foundation:** K02-K05, K07-K12, K14-K15, K17. Finish the
   FPU/SIMD ownership, process lifecycle, scheduler blocking/wait and syscall
   boundary before adding optional features.
2. **P0 evidence:** complete K13 and K14 tests, failure injection, independent
   security review and QEMU markers for every new path.
3. **P1 reliability and hardware readiness:** K06, K16, K18, H02-H09, DEC-01,
   DEC-07, then physical P1-P12 on the declared profile.
4. **Later OS milestones:** L01-L12 after the owner accepts DEC-02, DEC-03,
   DEC-08 and DEC-09.
5. **Optional hardening/performance:** O01-O08 only when the owner accepts the
   corresponding scope and risk decision.

## 10. Minimum evidence before moving to the userland milestone

Before the project starts userland implementation, all of the following must be
true:

- Every K item is implemented or has an explicit, owner-approved exception with
  its security consequence recorded.
- The process lifecycle supports bounded creation, scheduling, exit/fault,
  wait and reclamation from ring 3, with no leaked frames or stale mappings
  under repeated cycles and injected failures.
- FPU/SIMD state is isolated between tasks and tested in QEMU; the kernel/user
  exception policy for SIMD faults is defined.
- User pointers and syscall arguments are validated for every call, including
  copy-out and partial-failure cases.
- The scheduler handles blocking/yield/timeout paths without lost wakeups.
- Failure-injection tests cover OOM, page-table corruption, scheduler abort,
  keyboard failure and the documented fatal exception vectors; the results are
  recorded.
- An independent security review of the final diff has no open critical or
  high findings; medium findings are fixed or explicitly accepted.
- Host tests, Clippy, formatting, `nova verify`, Markdown lint, link checks,
  Python tooling checks and all six existing QEMU entries pass on the commit
  under review.
- A clean candidate ISO is built from the reviewed commit and its manifest, size
  and SHA-256 are recorded. The known-good ISO remains unchanged unless the
  owner explicitly approves promotion.
- The owner has reviewed this report and the open decisions DEC-01 to DEC-10.

Physical hardware validation is not required to call the software foundation
complete under this report, but the classification must remain **B**, not **A**,
until the declared physical hardware profile has evidence.

## 11. Current status and review triggers

**Current status: Kernel foundation complete for the approved uniprocessor
reference scope, physical hardware validation outstanding.** The historical
2026-12-16 completion pass at `6bc1900` fixed all seven blocking
memory/lifecycle findings and added the matching tests. That pass recorded
1,087 workspace tests, 311 `nova-memory` tests, 29 `nova-process` tests, 50
Python tests, all Clippy variants, formatting, repository verification, links,
Markdown lint and Python tooling checks; its six-entry QEMU suite passed against
the historical candidate ISO built from `6bc1900` (22,550,528 bytes, SHA-256
`b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`), and all six
CI jobs passed for `6bc1900` in run `49692611748`. Those figures are historical
records for that pass; current candidate, checks and validation evidence are in
[EVIDENCE-INDEX.md](EVIDENCE-INDEX.md) and [PROJECT-STATUS.md](../../PROJECT-STATUS.md).
The uniprocessor scope and deferred advanced features in
[KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md) are the approved
reference scope. Physical hardware validation has not run and is not claimed. Documented residual limits (long OOM and page-table corruption
soaks, keyboard-controller fault injection, user `#XM`/`#MF` and NMI/DF/MCE
delivery tests) remain outside the blocking findings.

Change the classification only in a reviewed commit that:

1. updates the affected rows and tests in this report;
2. records the exact commit, commands and PASS/FAIL/NOT RUN results;
3. links the independent review and security review findings;
4. records any owner decision and exception; and
5. preserves the known-good ISO and artifact-safety rules.

[Back to top](#nova-os-kernel-completion-criteria)
