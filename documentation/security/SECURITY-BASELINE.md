# NOVA OS Security Baseline

This document records engineering goals. It is not a security certification.

## Kernel and memory safety

- Prefer safe Rust.
- Keep unsafe blocks small and documented.
- Validate pointer, length, and alignment assumptions.
- Use checked arithmetic for sizes and offsets.
- Separate user and kernel memory when implemented.
- Define clear ownership for DMA and device memory.

## Privilege boundaries

- Define kernel/user boundaries.
- Keep privileged interfaces narrow.
- Apply least privilege to services and applications.
- Require authorization for destructive storage operations.
- Do not allow ordinary applications to terminate protected processes.

### Implemented controls (K4.10 to K4.15, capability/IPC extension 2026-12-17)

These controls are implemented and QEMU-tested against deterministic test
processes. They are not a certification and do not cover general applications.

- Ring 3 runs through a DPL 3 `int 0x80` gate. Kernel image and HHDM mappings
  remain supervisor-only in every process root.
- ELF64 input is validated with checked arithmetic and rejected before mapping
  on bad identity, type, architecture, bounds, alignment, address, permission
  or entry point.
- User buffers are never dereferenced directly. Every page in the range must be
  present, user-accessible and, for a write, writable. Kernel, noncanonical and
  unmapped pointers return defined errors.
- W^X is enforced per page: W+X ELF segments are rejected, code is read-only
  and executable, and data and stacks are NX.
- Ring-3 faults with a live loaded process are contained and recorded. Ring-0
  faults remain fatal and are never reported as user errors.
- Process teardown releases only owned user data and table frames. Shared
  kernel, HHDM and APIC MMIO root entries are excluded from the owned list;
  `AddressSpace::verify` checks all three shared entries. Copying the APIC MMIO
  entry into every user root lets a timer interrupt acknowledge its EOI while
  ring 3 is active without weakening supervision.
- Only user-fault vectors from ring 3 are contained in a live process; NMI,
  double fault, machine check and ring-0 faults remain fatal kernel paths.
- Address-space operations validate intermediate table entries for user/write
  policy during both lookup and new-page mapping, reject five-level paging
  (LA57), bound table/data frame counts, and flush TLB entries after permission
  or mapping changes. Traversal touches only owned table frames and owned leaf
  user frames; non-present leaves with nonzero address bits are rejected. Reads
  of shared tables require active owned-tree membership, alignment and canonical
  HHDM coverage, and shared mappings are capped at 8,192 entries.
- Unmap always reports the unmapped page and records pending cleanup if frame
  release fails. Adopted page-table cleanup is retried through
  `OwnedPageTable::retry_pending_cleanup` and `retry_adopted_cleanup`; the active
  tree shares one static deferred-release list across handles, `open_active`
  sweeps leftover cleanup before reuse, and ECAM and EDU retry pending cleanup
  before their handle drops. The kernel page-table store reserves its
  pending-release slot before removing ownership and fails closed. Cloned tables
  reject zero or misaligned sources and strip USER from copied leaves.
- APIC and BAR MMIO mapping validates every overlapping Limine memory-map
  entry, including partial entries: a page in an uncovered MMIO hole is
  allowed, while any RAM or firmware-owned overlap and malformed maps are
  rejected.
- Syscall entry clears the direction flag (`cld`) at the start of
  `nova_syscall_stub` before touching the stack or calling Rust, so a ring-3
  `std` cannot reverse kernel string copies; the saved user RFLAGS still
  restore DF on `iretq`. Both concurrent test processes set DF and call
  `SYS_WRITE` on a user string, and the harness requires exactly two outputs.
- `SYS_ADD` uses checked addition and returns `ERROR_ARGUMENT` on overflow or
  when a sum lands in the reserved error range, so a successful result cannot
  be mistaken for an error. PIDs are capped below the error range.
- A bounded concurrent test preempts two ring-3 processes with the timer
  interrupt, switching saved frames and CR3 in separate address spaces; it
  checks exit codes, user-fault count, kernel-root restoration and exact frame
  reclamation. `preempt` verifies that the saved `CS` and `SS` have RPL 3 and
  validates exact selectors and canonical RIP/RSP before saving or switching.
  Invalid live timer frames, syscall frames, saved-slot frames and no-runnable
  yield/wait paths terminate only the offending task as contained user faults;
  `finish_to_boot` terminates/detaches a still-`Running` active user task. See
  [CONCURRENT-USER-PREEMPTION.md](../scheduling/CONCURRENT-USER-PREEMPTION.md).
- Waiting tasks use one fixed `WaitDescriptor` per slot (`ChildExit`,
  `KeyboardInput`, `Timed`) and only enter `Blocked`/`Sleeping` from a
  validated `Running` slot with an active frame and matching process/space.
  The keyboard IRQ is wake-only: it queues the event and changes only the exact
  live blocked owner PID to `Ready`, with no user-memory access, CR3 switch,
  FPU work or resume in interrupt context. The resumed syscall path revalidates
  owner, process state, address space and writable range, peeks and copies one
  event, and pops it only after a successful copy. Copy failure returns
  `ERROR_FAULT` and preserves the event; revoked ownership returns
  `ERROR_PERMISSION`; invalid state quarantines the slot and cleans its process
  owners. Saved MXCSR is validated before restore and invalid state is a
  contained vector-0xd task fault. Parent-exit cleanup cancels descendant waits
  and clears slots before destroy, and a simulated late expiry proves a stale
  wake cannot re-enter a cleaned slot.
- Parent exit or fault reaps the descendant subtree, and `ProcessTable::destroy`
  rejects a process with children (`HasChildren`). Failed address-space cleanup
  is queued and retried instead of being dropped. `try_destroy_cleanup` releases
  the scheduler task slot through `release_task_for_cleanup` before reattempting
  destroy; missing PIDs are not queued. The normal QEMU boot verifies orphan
  cleanup, a corrupt saved-slot resume frame, a corrupt blocked resume frame, a
  corrupt saved MXCSR value and cleanup while sleeping; it expects four
  contained concurrent-user faults plus the explicit Terminal vector-0xe fault
  test.
- The kernel heap is accessed only through an interrupt-safe atomic guard and a
  closure-scoped mutable reference; no `&'static mut` escapes. Duplicate
  initialization is rejected. See [KERNEL-HEAP.md](../memory/KERNEL-HEAP.md).
- **Per-process capabilities and handles:** each process has a fixed 64-slot
  generation-tagged handle table (`kernel/src/capability.rs`, policy in
  `crates/security`). Raw handles encode `(generation << 16) | (slot + 1)`, so
  zero is invalid and reused slots have new generations. The seven object types
  are endpoint, one-shot reply, block device, service control, shared surface,
  audio device and network device; each has an explicit allowed-rights mask
  (14 rights bits). Every operation validates liveness, generation, type and
  rights. Closing invalidates the handle, reuse advances the generation, and
  stale handles return `STATUS_STALE_HANDLE`. Only endpoints and bounded shared
  surfaces are transferable; `duplicate_subset` intersects rights and never
  grants more authority. Block-device, reply, service-control, audio-device
  and network-device objects cannot be transferred by user processes. Process
  teardown clears the table and then releases the process's IPC state; both
  paths are idempotent.
- **Synchronous copy-through IPC (Option A):** endpoints support one pending
  sender and one pending receiver with no persistent kernel payload buffer.
  Payloads are capped at 8192 bytes and handle-transfer lists at four
  descriptors. Complete source and destination ranges are validated before any
  copy; `AddressSpace::copy_from_space` copies directly through the HHDM and a
  failed check exposes no partial payload or handle transfer. One-shot reply
  handles connect one call to one reply. Timeout, cancellation, close, peer
  death and process teardown consume pending state exactly once and wake the
  matching task; stale or invalid handles and unauthorized operations fail
  with distinct statuses. The endpoint and reply tables are bounded at 32
  entries each. Bounded shared-memory surface objects exist only for graphics
  and are validated by the display service; general shared memory and
  asynchronous queues are not implemented.
- **Hybrid storage boundary:** the kernel owns the ATA PIO transport
  (read/write/flush with geometry/LBA/bounds validation and bounded 4 KiB
  scratch buffers) and grants block capabilities only through the trusted
  service-start path. The kernel-granted trusted storage service receives
  `BLOCK_READ | BLOCK_INFO | BLOCK_WRITE` for the primary disk and owns GPT
  discovery, FAT validation, writable FAT32 mounts on the system volume,
  path normalization, the namespace and generation-tagged file/directory
  handle tables. The installer receives a writable primary block handle and a
  read-only secondary source block handle. FAT12/16 mounts stay read-only and
  writes to read-only mounts are rejected. Ordinary applications receive
  endpoint capabilities only and cannot bypass the service. The storage
  service allocates no heap; its static tables live in its ELF image pages. Production boot never launches
  the storage probe: the supervisor queries `STORAGE_OP_VOLUMES` once and
  reports the real state (volumes, no device, or unavailable) without blocking
  startup. The probe itself is isolated in the `storage_probe` diagnostic test
  with a disposable three-volume disk fixture; it checks 3 volumes, 3
  directory enumerations, 10 reads and 21 negative checks over IPC, including
  invalid handles, stale handles, unauthorized block access, invalid IPC
  pointers, timeout and unauthorized service start. The disposable disk hash
  is unchanged after the test. Existing block-test checks for malformed GPT/FAT
  metadata remain in place.
- **Minimal trusted bootstrap supervisor:** a kernel-launched ring-3
  supervisor receives one kernel-granted `ServiceControl` handle and no block
  handle. It starts the startup overlay and trusted storage service, queries
  real storage volume state over IPC (no-device and unavailable states never
  block startup), sends progress and READY to the overlay, waits for its clean
  exit and then starts the neutral session. Terminal is **not** launched
  automatically: Ctrl+Alt+T makes the session exit with status `42`, the
  supervisor launches Terminal with kernel-granted display, keyboard and
  pointer ownership, and Ctrl+Alt+Q closes Terminal and returns to a new
  neutral session. The session and Terminal receive no block handle. The
  storage-probe launch path and service ID are compile-time gated behind the
  `storage-probe-test` feature and exist only in the isolated `storage_probe`
  diagnostic image. Orphan cleanup, capability release and frame reclamation
  are deterministic on exit/fault.
- The PS/2 keyboard handler drains at most 16 controller bytes per interrupt,
  forwards auxiliary-port bytes to the PS/2 mouse handler, drains pending
  bytes during controller reads, uses a bounded fixed keyboard queue with
  overflow counting, and bounds-checks the I/O APIC index on release. The PS/2
  mouse handler uses IRQ12 through vector `0x62`, a bounded pointer queue with
  queue-overflow and invalid-packet counters, and a separate single-owner PID
  check. `SYS_INPUT_POLL` requires the live keyboard owner and pops a pointer
  event only when the caller also owns the pointer queue; `SYS_INPUT_STATUS` is
  read-only. On the normal entry the routes and IDT gates are retained after the
  boot self-test as persistent single-owner services; exception, page-fault
  and block entries release the bounded test routes. See
  [PS2-KEYBOARD.md](../input/PS2-KEYBOARD.md) and
  [PS2-MOUSE.md](../input/PS2-MOUSE.md).

Limits: one processor and a fixed bounded task/process table, per-task
x87/SSE state with eager `FXSAVE`/`FXRSTOR` (`CR4.OSXSAVE` is cleared; AVX and
wider state are not enabled), one shared TSS RSP0 stack while a task runs in
ring 0 (gates clear IF and a blocked task abandons the stack; the only
interrupt-enabled kernel sequence is the contiguous `sti; hlt; cli` on the
dedicated idle stack), kernel mapped in every user space (no KPTI), bounded
`SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD` process calls, single-owner input services
and blocking `SYS_KEY_READ`
with no user sleep/timeout or general synchronization ABI, no signals/threads,
no filesystem-backed executable loader (the read-only storage service exposes
the file-read IPC boundary only), no writable filesystem, no shared memory, no
MAC or user-identity model. Capability handles, object rights and per-process
handle tables now exist; the legacy information calls remain open to any
active ring-3 process, while block access and service start require explicit
kernel-granted handles. User return
frames are checked for exact selectors and canonical RIP/RSP, and RFLAGS is
sanitized (clearing NT/TF/IOPL) on syscall, resume and live timer return. The
current
kernel completion classification and evidence are recorded in
[KERNEL-COMPLETION-REPORT](../reports/KERNEL-COMPLETION-REPORT.md). Not a
security certification and not tested on physical hardware.

## Storage safety

- Validate partition tables and filesystem metadata. The read-only GPT
  validator checks both copies, CRCs, bounds, overlaps and GUID uniqueness
  before reporting a partition; see
  [../storage/GPT.md](../storage/GPT.md).
- Publish a partition set only when the whole selected entry array passed.
  The parser fills a bounded caller-owned list and leaves it empty on every
  error, so a partial scan cannot be mistaken for a validated table.
- Make a validated partition a distinct type. `gpt::PartitionEntry` has
  private fields and only the parser builds it, so a caller cannot pass an
  arbitrary range off as a partition. A separate generic `BlockRange` makes no
  GPT claim and may cover GPT metadata; it must not be used as a partition.
- Validate FAT volume metadata before it can be used. The read-only FAT
  validator checks the boot sector, variant, checked geometry, FAT capacity,
  FAT32 extended fields, FSInfo and backup boot sector through a bounded
  partition view, and returns a private-field result only on success; see
  [../storage/FAT-VALIDATION.md](../storage/FAT-VALIDATION.md).
- Read FAT entries only through the validated table layer. Every table read
  uses the same bounded partition view, is checked against the declared FAT
  region and entry capacity, and preserves partition-relative and absolute
  LBAs plus the original transport error.
- Bound every cluster chain by the validated data-cluster count. A cycle or an
  over-long chain must return a traversal-limit error, never loop or allocate a
  visited set proportional to attacker-controlled input. Free, reserved, bad
  and out-of-range next clusters are errors, not chain continuations.
- Select a FAT copy deterministically: copy 0 for FAT12, FAT16 and mirrored
  FAT32; the validated active copy when FAT32 mirroring is disabled. Do not
  compare, trust or repair copies silently.
- Keep the read-only FAT mount a distinct trust boundary. `ReadOnlyFatMount::new`
  accepts only a parser-generated partition view and validates the volume
  itself. It owns the view and exposes no raw device, absolute LBA or write
  method. Its eight-slot handle table uses generation counters and rejects
  stale or invalid handles; a failed open or read leaves slots and offsets
  unchanged. Each read revalidates the chain and is capped at the current
  logical sector. See [FAT-MOUNT.md](../filesystems/FAT-MOUNT.md).
- Do not treat metadata/table validation or a read-only mount as a general VFS or
  writable filesystem; neither has a write method or application file ABI.
- Preserve device failures. A transport error keeps its failing LBA and the
  original device error, and is never reported as a malformed table.
- Keep the storage path read-only until writes have power-loss, partial-write
  and corruption tests.
- Avoid writing to a disk before the user confirms the target.
- Make destructive installer operations explicit.
- Provide recovery and diagnostic paths.
- Test power-loss and interrupted-write behavior.

## Drivers

- Validate device-provided data.
- Track resource ownership and cleanup.
- Isolate failures where practical.
- Do not treat untrusted device firmware or data as trusted input.

## Updates and supply chain

- Review dependency licenses and provenance.
- Pin and audit dependencies as the project matures.
- Design authenticated update delivery before public releases.
- Avoid silently executing downloaded code.

## Reporting

Security features must be described according to their actual implementation
and test status. A design document is not evidence that a control exists.

[Back to top](#nova-os-security-baseline)
