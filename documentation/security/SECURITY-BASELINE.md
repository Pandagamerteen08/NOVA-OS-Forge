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

### Implemented controls (K4.10 to K4.15, capability/IPC extension 2026-12-17, FS-1 identity and storage authorization 2026-12-22)

These controls are implemented and tested against deterministic test processes
and QEMU diagnostic fixtures unless noted otherwise. They are not a
certification and do not cover every general application flow.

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
  zero is invalid and reused slots have new generations. The eight object types
  are endpoint, one-shot reply, block device, service control, shared surface,
  audio device, network device and identity authority; each has an explicit
  allowed-rights mask (15 rights bits, including `IDENTITY_BIND` bit 14). Every
  operation validates liveness, generation, type and rights. Closing
  invalidates the handle, reuse advances the generation, and stale handles
  return `STATUS_STALE_HANDLE`. Only endpoints and bounded shared surfaces are
  transferable; `duplicate_subset` intersects rights and never grants more
  authority. Block-device, reply, service-control, audio-device,
  network-device and identity-authority objects cannot be transferred by user
  processes. Process teardown clears the handle table, removes the process
  principal, and releases the process's IPC state; these paths are idempotent.
  When the last `IdentityAuthority` handle is closed explicitly through
  `SYS_HANDLE_CLOSE`, or its last holder process exits, the kernel lowers every
  live `User` principal to `Unauthenticated` with its PID and instance
  preserved (`System` and already unauthenticated records stay), so an
  accounts service restart or explicit authority close is fail-closed. The
  `storage_write` regression closes the authority handle explicitly while the
  holder is still running and requires the immediate lowering, a stale second
  close and the `[IDENTITY] revoked live user principals after authority handle
  close: 1` marker.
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
  asynchronous queues are not implemented. **Identity-bearing receive (call
  48):** `SYS_IPC_RECEIVE_IDENTITY` returns the unchanged 64-byte
  `IpcReceiveResponse` followed by the kernel-captured 72-byte `CallerIdentity`
  in one copy. The identity is validated and recorded in `prepare_sender` when
  the message is queued, and resolved again at delivery time from the live
  principal table (`nova_security::principal::delivery_identity`, called by
  `kernel/src/ipc.rs::delivery_sender_identity`), so identity, payload,
  transferred handles and one-shot reply handle cannot disagree. Error, timeout, cancellation, fault and
  peer-death responses carry the structurally empty `CallerIdentity::EMPTY`
  (version 1, size 72 and zero identifiers, fail-closed). The legacy 64-byte
  `SYS_IPC_RECEIVE` and its callers are unchanged; services that need identity
  use call 48 and fail closed when it is missing or invalid. The service-manager
  closes all transferred registry handles on every reply and exit path,
  including one-way and oversized requests (`crates/service-manager/src/handles.rs`,
  unit-tested; follow-up I-2). **Queued-message revocation (I-1 closed,
  2026-12-27):** a receiver authorizes against the sender's current authority,
  not its send-time snapshot. `deliver_message` calls `delivery_identity`
  with the send-time identity and the sender's live principal; a principal
  revoked, rebound or lowered while the message was queued is delivered with
  its current fields (a revoked user arrives as `Unauthenticated` with its
  PID and instance preserved), and a missing principal, invalid record or
  different process instance (PID reuse) fails closed with `STATUS_PEER_DEAD`.
  Every queued handle transfer is revalidated against the sender's live handle
  table before any reply object or receiver handle is installed; a closed,
  revoked or replaced source handle fails the delivery with
  `STATUS_STALE_HANDLE` and installs nothing. The send-time record now only
  binds a queued message to one process instance. Host tests in
  `nova-security` (`delivery_identity_reports_a_principal_revoked_while_queued`,
  `delivery_identity_reports_rebound_and_lowered_current_authority`,
  `delivery_identity_fails_closed_for_dead_or_reused_senders`) cover the
  policy, and the QEMU `storage_write` boot fixture starts a test-only helper
  service that binds itself as a standard user, queues a call with a
  transferred endpoint, is revoked while the call is queued, and must deliver
  the current unauthenticated identity with the endpoint revalidated and the
  handle generation advanced on slot reuse (`[STORAGE-WRITE] queued ipc
  revocation=pass identity=unauthenticated transfer=pass
  generation=advanced`). A revoked sender's already queued request is not
  aborted; it is delivered with current authority, so receiver authorization
  fails closed.
- **Kernel-managed process principals and runtime storage authorization:** the
  kernel keeps one fixed 72-byte `CallerIdentity` record per process slot
  (`abi_version = 1`, `size = 72`, `#[repr(C)]`, with explicit reserved-zero
  fields). Trusted kernel-started services and root images receive `System`;
  raw `SYS_SPAWN` children of `System`/`Unauthenticated` parents receive
  `Unauthenticated`; children of a bound `User` parent inherit its user fields
  with a fresh process instance token; signed `.nexe` applications launched
  by `SYS_NEXE_SPAWN` use a parent-derived principal and never gain `System`
  from signature verification. The record is removed with the process slot;
    stale process instances and reused PIDs cannot inherit authority. Only the
  trusted accounts service receives a non-transferable `IdentityAuthority`
  handle (`0x0001_0003`; the writable storage probe receives one only in the
  `storage-write-test` build) and can bind or revoke a live target through
  `SYS_IDENTITY_BIND` (49). A bind never creates `System`; a target `System`
  principal can only be lowered by that same process, and another process's
  `System` target returns `STATUS_PERMISSION`. Stale, zombie or unknown targets
  return `STATUS_STALE_IDENTITY` (26), malformed fields/reserved words/roles
  return `STATUS_INVALID_ARGUMENT`, and each successful bind gets a fresh
  monotonic `session_generation`. A bind with role `None` and zero account
  fields revokes a bound `User` principal to `Unauthenticated` while keeping
  its PID and instance, used by accounts lock and sign-out; unlock rebinds the
  same instance with a fresh generation. Revocation also lowers every other
  live `User` principal that shares the revoked `session_generation` (a raw
  child spawned during that session) to `Unauthenticated` with its own PID and
  instance; independently bound sessions and `System` stay valid. A new bind
  on an existing `User` target also lowers the other live `User` principals of
  that target's previous session generation, so inherited children of the
  earlier session lose user authority while the new binding and independently
  bound sessions stay valid. When the
  last process holding `IdentityAuthority` exits (for example, an accounts
  restart), `PrincipalTable::revoke_all_users()` lowers every live `User`
  principal to `Unauthenticated` with PID and instance preserved while `System`
  and unauthenticated records stay unchanged; capability teardown and explicit
  `SYS_HANDLE_CLOSE` of the last authority handle both invoke it fail-closed
  through the shared kernel helper `revoke_users_without_authority`. `SYS_IDENTITY_INFO` (50) is a
  self-only query. `SYS_IDENTITY_VERIFY` (51) is a System-only liveness check
  for one known PID/instance that returns only one liveness bit, never identity
  fields. The accounts service authorizes `OP_CREATE_OWNER` only for System
  services, refuses System callers or cross-process preemption on sign-in,
  requires the exact bound user identity for list, password change, lock and
  sign-out, requires the same revoked process instance for unlock and locked
  sign-out, restores the previous session when a bind fails, and clears a
  stale binding when the bound process instance is dead. The storage service
  uses call 48 for every request, validates identity against the receive
  sender PID and fails closed (`STATUS_PERMISSION`) on missing, stale,
  malformed or mismatched identity. The fixed `Credentials(0, 0)` shortcut is
  removed from runtime authorization: `System` must have an explicit system
  grant, `User` and `Administrator` need an explicit per-user grant, an
  administrator still needs a data grant, and only `System` or an
  authenticated `Administrator` may unmount, force-unmount, change mount grants,
  enumerate partitions or read storage statistics. A standard user with a
  grant cannot unmount or force-unmount. Read-only grants refuse writes;
  per-volume flush requires write access on a writable mount; global flush
  requires `System`/`Administrator`. UID 0 has no implicit bypass (a `User`
  identity with UID 0 is invalid). Storage handles are tied to the full
  opening principal: a different user/role/account is foreign
  (`STATUS_PERMISSION`), while the same user with a new session generation,
  session, PID or process instance is stale (`STATUS_STALE_HANDLE`). Volume
  visibility is filtered by read grant and appended non-slot partitions are
  administrator-only. Opcode 26 (`STORAGE_OP_MOUNT_GRANT`) is additive at
  `ABI_RECORD_VERSION = 1` and validates nonzero UID, action, mode, label flag
  and reserved fields before checking grant-management authority. Every
  volume-indexed handler authenticates before mount-mode, refusal or
  missing-slot checks, so unauthorized callers cannot distinguish mounted,
  refused, read-only or unmounted slots; an authorized caller with only a read
  grant on a read-only volume still gets the precise refusal or mode status
  (`STATUS_NOT_SUPPORTED` for read-only FAT12/16 mounts and read-only media),
  while a write request on a writable volume without a write grant remains
  `STATUS_PERMISSION`. The legacy `VOLUMES` reply and
  `VOLUME_ENUMERATE` keep fixed slot counts with hidden entries zeroed
  (documented Low, accepted by the owner on 2026-12-26: an unprivileged caller can see the slot count). The storage service checks live handle
  owners with `SYS_IDENTITY_VERIFY` before serving requests and reclaims
  handles of dead process instances, releasing their mount lifecycle counts; a
  dead first probe leaves a directory handle that the verifier probe confirms
  reaped before a clean unmount. Host tests in `nova-security`,
  `nova-accounts` and `nova-filesystem` cover principal lifecycle, revocation,
  PID reuse without inheritance, accounts caller policy, forged/stale/malformed
  identity records and the 15 security test categories required for FS-1:
  authorized read, authorized write, read-only write refusal, unauthorized
  access refusal, unauthorized unmount, unauthorized force-unmount, authorized
  administrator operation, forged UID/PID, stale identity, PID reuse without
  inheritance, termination/resource cleanup, grant revocation, cross-user
  handle isolation, invalid/unsupported identity version and
  malformed/nonzero-reserved identity. The `storage_write`
  diagnostic identity suite exercises the real storage IPC path with System,
  standard-user and administrator principals, grant and principal revocation,
  cross-user and stale handles, identity verification, dead-owner reaping and
  malformed/stale bind requests; on the same first boot the probe starts the
  real accounts service through a test-only service-control handle and checks
  System-only owner creation, sign-in, list, lock, unlock, sign-out and caller
  denials against real kernel principal state. Service endpoints and
  privileged operations use the call-48 kernel identity: the service-manager
  registry validates caller identity and lets unauthenticated built-in apps
  resolve only display, logging, settings, package and storage (storage still
  enforces its own grants), while `OP_LIST`, `OP_STOP_SERVICE` and
  non-allowlisted `OP_GET_SERVICE`/`OP_STATUS` require a valid System service
  caller. Update and recovery require System for `OP_PROCESS`/`OP_STOP`;
  package requires System for `OP_STOP` and mutation opcodes while read
  operations stay available to valid callers; settings requires System for
  `OP_RESET`, while `OP_GET`/`OP_SET`/`OP_STATUS` validate identity and remain
  available to the unauthenticated built-in Settings app for non-security
  settings (an explicit owner-approved decision recorded in the FS-1
  acceptance report; approved 2026-12-26). Accounts `OP_STATUS` is an
  intentionally unauthenticated probe that exposes readiness/owner-state,
  signed-in/locked flags and an account count but no credentials or account
  records, and grants no authorization (recorded Low,
  accepted by the owner on 2026-12-26). Remaining limitation: there is still no OS-wide application
  login gate and user-facing apps run unauthenticated until a session binds
  them; storage has no process-death IPC callback and reaps dead owners during
  request dispatch, not asynchronously at exit. Current QEMU results and
  physical-hardware status are in the testing and hardware-validation
  documents; physical hardware has not been tested.
- **Hybrid storage boundary:** the kernel owns the ATA PIO transport
  (read/write/flush with geometry/LBA/bounds validation and bounded 4 KiB
  scratch buffers) and grants block capabilities only through the trusted
  service-start path. The kernel-granted trusted storage service receives
  `BLOCK_READ | BLOCK_INFO | BLOCK_WRITE` for the primary disk and owns GPT
  discovery, FAT validation, writable FAT32 and NovaFS mounts, path
  normalization, the namespace, principal-owned generation-tagged
  file/directory handle tables and runtime per-user mount-grant enforcement
  using `SYS_IPC_RECEIVE_IDENTITY`. Its NovaFS credentials are derived from the
  authenticated principal (`System` maps to the trusted service credentials
  only after the explicit system grant is authorized; `User` maps to its
  non-zero UID/GID). The installer receives a writable primary block handle and a
  read-only secondary source block handle. FAT12/16 mounts stay read-only and
  writes to read-only mounts are rejected. Ordinary applications receive
  endpoint capabilities only and cannot bypass the service. The storage
  service allocates no heap; its static tables live in its ELF image pages. Production boot never launches
  the storage probe: the supervisor queries `STORAGE_OP_VOLUMES` once and
  reports the real state (volumes, no device, or unavailable) without blocking
  startup. The probe itself is isolated in the `storage_probe` diagnostic test
  with a disposable eight-partition FAT disk fixture; it checks 5 mounted
  volumes, 4 directory enumerations, 10 reads and 30 negative checks over IPC,
  plus partition states including slot-limit refusal, invalid handles, stale
  handles, unauthorized block access, invalid IPC pointers, timeout and
  unauthorized service start. The disposable disk hash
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
no general VFS, kernel file syscall or arbitrary filesystem executable loader
(the storage service exposes the bounded file IPC boundary, and signed
`.nexe` disk loading uses the kernel's own bounded read-only GPT/FAT reader
after signature and purpose verification), no general mandatory-access-control model and no
OS-wide application login gate. Kernel-managed process principals, principal
revocation, accounts caller binding and runtime per-user storage authorization
now exist; FS-1 writable FAT32 and NovaFS mounts
are validated by host fault sweeps and QEMU diagnostic probes, while FAT32 is
not journaled and NovaFS recovery evidence is limited to the tested
previous-or-complete-new-snapshot behavior. Graphics shared memory is bounded
to shared surfaces. Capability handles, object rights and per-process
handle tables now exist; the legacy information calls remain open to any
active ring-3 process, while block, audio, network, identity-bind and
service-start access require explicit kernel-granted handles. User return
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
- Keep the FS-1 writable path limited to tested FAT32/NovaFS behavior. FAT32 is
  not journaled and has no fsck/repair; NovaFS recovery evidence covers only
  host fault sweeps showing the previous or complete new snapshot, not a
  general torn-sector or physical power-loss guarantee.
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
