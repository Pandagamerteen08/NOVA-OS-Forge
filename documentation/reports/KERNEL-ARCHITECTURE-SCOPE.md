# NOVA OS Kernel Architecture Scope

**Status:** Approved reference scope for the kernel-foundation completion pass.
**Date:** 2026-12-16.
**Owner scope direction:** The owner approved the uniprocessor reference scope
and deferred the advanced features below. Changes beyond this scope still
require a new owner decision.
**Scope:** Advanced kernel features that are not required to finish the ordinary
kernel foundation.

This report separates the initial kernel boundary from later architecture work.
It does not change the completion criteria in
[KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md) or the current
status in
[KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md). The ordinary
fundamentals — process lifecycle, memory failure handling, syscall validation,
interrupt policy, resource ownership and their tests — must be finished first.
They must not be deferred in favor of the features below. As of 2026-12-16 the
prior blocking memory and lifecycle findings have fixes and tests. This pass
records the uniprocessor reference scope as approved and leaves the advanced
features below deferred.

## 1. Approved initial platform scope

> **Current-status note (2026-12-27):** Section 1 is the 2026-12-16 scope
> baseline. Later work adds signed disk-backed `.nexe` loading through the
> kernel's bounded read-only GPT/FAT reader, bounded NovaFS runtime read/write
> behind the storage service (FS-1), PS/2 mouse, xHCI USB HID, HDA audio and
> VirtIO-net. The approved uniprocessor scope and the deferred features in this
> report are unchanged; current evidence is in `PROJECT-STATUS.md`.

The current implementation is a uniprocessor x86-64 kernel. It runs one active
user task per process, loads static `ET_EXEC` images eagerly into bounded
address spaces, gives each process a fixed 16 KiB stack, and uses a bitmap
frame allocator with unique frame ownership and no reference counts. Storage is
an ATA PIO LBA28 path behind the trusted ring-3 storage service: the runtime
system volume is writable FAT32, and the read-only GPT, partition and FAT stack
remains available. NovaFS is a bounded 16 MiB host-tested model with a 128 KiB
file limit. The only DMA path is the trusted QEMU `edu` test device. There is
no IOMMU, general VFS, disk-backed ELF loader, signal model, kernel-thread API
or SMP support.

**Approved scope:** keep this narrow profile for the initial foundation:

- one bootstrap processor;
- one user task per process;
- eager, bounded in-memory ELF loading;
- a fixed non-growable user stack;
- a trusted ring-3 storage service over bounded IPC (writable FAT32 runtime
  volume; no kernel VFS or disk-backed executable loader);
- trusted test-only DMA;
- no KPTI, IOMMU, demand paging, copy-on-write, signals or kernel threads.

The owner approved this scope as the platform commitment for the pre-desktop
milestone; changes beyond it need a new owner decision. The current
architecture direction is recorded in
[MASTER-ARCHITECTURE-AND-ROADMAP.md](../MASTER-ARCHITECTURE-AND-ROADMAP.md),
the process model in
[PROCESS-MODEL.md](../processes/PROCESS-MODEL.md), the storage boundary in
[STORAGE-ARCHITECTURE.md](../storage/STORAGE-ARCHITECTURE.md), and the driver
boundary in [DEVICE-DRIVERS.md](../hardware/DEVICE-DRIVERS.md).

## 2. Feature assessment

| Feature | Foundation fit | Main dependency and benefit | Implementation and test scope | Recommendation |
| --- | --- | --- | --- | --- |
| SMP | Not required for the initial single-processor foundation | Per-CPU state, AP startup, locking, IPIs and TLB shootdown. Benefit is multi-core capacity and performance, not single-core correctness. | AP trampoline and INIT-SIPI, per-CPU GDT/TSS/IDT and stacks, allocator and scheduler locking, cross-CPU scheduling, TLB shootdown, IRQ routing and timekeeping; QEMU SMP boot, stress and isolation tests. | **Defer; exclude from the initial foundation.** Deferred in the approved scope. |
| Per-CPU state | Not a standalone foundation item | Only meaningful once more than one processor executes kernel code. | Per-CPU blocks for stack, TSS, current task, CR3, APIC/IRQ state and CPU identity; migration and cross-CPU interrupt tests. | **Defer with SMP.** Do not claim per-CPU readiness before SMP exists. |
| Kernel threads | Not required for the current one-task-per-process model | A background worker or service model would need kernel stacks, blocking, join and shutdown rules. No current foundation function requires one. | Kernel-thread create/exit/join API, bounded stacks and guards, kernel address-space ownership, blocking and timeout rules, teardown ordering; stack-reclamation and concurrent-scheduling tests. | **Defer; exclude from the initial foundation.** Revisit with the service/storage architecture. |
| Signals | Not required for the bounded process lifecycle | Asynchronous user-frame injection, masks, dispositions, syscall restart and wait/exit races. The current ABI has no signal calls. | ABI additions and version bump, pending/masked state, validated delivery to a user frame, default actions, interrupted-syscall rules, permission checks; delivery, mask, race and invalid-frame tests. | **Defer; document signals as unsupported in the ABI.** Deferred in the approved scope. |
| Demand paging | Not required for eager static images | A page-fault resolver, retained mapping plans, on-demand frame allocation, zero-fill and out-of-memory rollback. Benefit is sparse memory and larger images. | Fault-in for code, data and stack, invalid-access rejection, out-of-memory handling, rollback and frame accounting, TLB and copy-in/copy-out interaction; fault-injection and QEMU tests. | **Defer; keep eager bounded loading for the initial foundation.** Deferred in the approved scope. |
| Copy-on-write | Not required without `fork` or shared mappings | Frame reference counts, shared read-only mappings, write-fault breaking and release rules. Benefit is fast process creation and shared libraries, neither of which the current spawn model needs. | Refcounted frame ownership, shared-mapping API, write-protect fault path, rollback and overflow checks, teardown tests. | **Defer; exclude from the initial foundation.** Group with the memory-model decision. |
| KPTI | Hardening, not basic isolation | Every user root currently copies supervisor-only kernel, HHDM and APIC entries. KPTI reduces side-channel exposure but adds dual roots, entry trampolines and TLB/PCID work. | Separate user and kernel roots or a minimal user root, CR3 switching on every entry and exit, PCID/TLB policy, APIC end-of-interrupt handling, verification that kernel mappings are absent in ring 3, and regression tests for all exception and interrupt paths. | **Defer as hardening; make it a gate before untrusted native applications run.** Deferred in the approved scope. |
| IOMMU | Not required for the trusted QEMU test device | DMA confinement for untrusted or third-party devices. The current DMA lease validates addresses and lifetime but does not confine device access. | IOMMU discovery through ACPI DMAR or AMD-Vi, domains and I/O page tables, DMA map/unmap/invalidate API, fault reporting, driver resource policy and QEMU/physical tests. | **Defer; exclude from the trusted test baseline. Require it, or an explicit trusted-driver policy, before non-test DMA.** Deferred in the approved scope. |
| Broader storage integration | Outside the minimal kernel foundation | A VFS, per-process handles, copy-out syscalls, writable consistency and a loader service. The current read-only FAT boundary is sufficient for the block-test scope. | VFS or storage-service boundary, namespace and mount policy, handle table and permissions, cache limits, writable filesystem consistency, disk-backed ELF loading and transport expansion; handle-lifetime, corruption and power-loss tests. | **Defer outside the minimal kernel foundation.** Owner decisions required for VFS and disk-backed ELF policy. |

## 3. Owner decisions

The following decisions are the recorded scope direction for this completion
pass. A later change to any decision still requires a new owner record.

| Decision | Question | Recommendation | Consequence if changed |
| --- | --- | --- | --- |
| Initial processor scope | Is the first foundation uniprocessor, or must SMP be included now? | Approve the uniprocessor x86-64 profile and do not claim multi-core support. | SMP adds per-CPU state, AP startup, locking, IPIs, TLB shootdown and a large test matrix. |
| Signals and threads | Are signals or kernel threads part of the first process ABI? | Defer both and state that they are unsupported. | Either feature changes the process ABI and the scheduler/wait model. |
| KPTI gate | Is KPTI required before untrusted native code? | Defer now; require it before untrusted native applications or a security-hardening milestone. | KPTI changes every user/kernel transition and needs a new TLB and entry design. |
| IOMMU gate | Is IOMMU required before non-test DMA? | Require IOMMU or an explicit trusted-driver policy before any production DMA driver. | Untrusted devices could otherwise read or write arbitrary physical memory. |
| Memory model | Eager bounded memory, or demand paging and copy-on-write? | Keep eager bounded memory for the initial foundation; evaluate demand paging and copy-on-write later. | Demand paging and copy-on-write add fault-path, refcount and rollback complexity. |
| Storage and loader policy | Does VFS or disk-backed ELF loading belong in the kernel foundation? | Keep both outside the minimal foundation; define the service and handle boundary first. | In-kernel VFS or disk loading expands kernel trust and the syscall surface. |

## 4. Boundary rules

- Do not use an advanced feature to excuse an unfinished ordinary fundamental.
- Do not claim SMP, per-CPU support, kernel threads, signals, demand paging,
  copy-on-write, KPTI, IOMMU confinement or a general VFS until the feature and
  its tests exist.
- Keep the current uniprocessor assumptions explicit in code and documentation.
- Treat the trusted QEMU `edu` DMA path as a test exception, not a general
  driver policy.
- Record any owner approval in the project decision record before changing the
  declared platform scope. The 2026-12-16 completion pass records the
  uniprocessor reference scope; broader scope decisions remain open.

[Back to top](#nova-os-kernel-architecture-scope)
