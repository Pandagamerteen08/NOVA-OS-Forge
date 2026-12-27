# User process model (K4.11 to K4.15)

**Status:** K4.11 through K4.15 complete and QEMU-verified on 2026-12-12.
**Updated 2026-12-17:** Per-process generation-tagged handle tables, bounded
synchronous copy-through IPC, and a minimal ring-3 supervisor/storage-service
bootstrap now run on this process foundation. Ordinary processes keep the
16 KiB stack; the trusted storage service receives an explicit 8-page (32 KiB)
stack through `loader::load_with_stack`/`process::create_child_with_stack`.
`ServiceControl` handles are kernel-granted only to the supervisor; block
handles are granted only to trusted ring-3 services (storage on every boot;
the installer for the target disk during installation), and IPC state is
released deterministically on exit/fault/cleanup. **Updated 2026-12-21:** the
normal kernel also reads signed disk-backed `.nexe` files for setup, the
installer and six applications from the first FAT32 GPT partition through the
read-only GPT/FAT path in `kernel/src/nexe.rs`; absent files fall back to
embedded copies, while tampered or malformed files are rejected. The remaining
services and applications are still loaded from embedded ELF bytes.
**Updated 2026-12-22:** the kernel now owns one process-principal record per
process slot (`kernel/src/principal.rs`, portable policy in
`crates/security/src/principal.rs`). Trusted kernel-started services and root
images receive a `System` principal. Raw `SYS_SPAWN` children of `System` or
`Unauthenticated` parents become `Unauthenticated`, children of a bound `User`
parent inherit its user fields with a fresh process instance token, and signed
`.nexe` applications launched through `SYS_NEXE_SPAWN` use the same
parent-derived rule and never gain `System` from verification; the built-in
user-facing apps (Terminal, Window Test, Files, System Monitor, Package
Manager, Help and Settings) also launch through the application path rather
than the trusted-service path. The accounts service binds the caller's
principal on sign-in through the `IdentityAuthority` capability and
`SYS_IDENTITY_BIND`, revokes it on lock/sign-out and authorizes every sensitive
account operation from the captured caller identity; the kernel rejects stale
or zombie targets, protects other processes' `System` principals and assigns
a fresh monotonic session generation. A terminated process's principal is
removed with its slot, and stale identities are rejected with
`STATUS_STALE_IDENTITY`. `SYS_IDENTITY_VERIFY` reports instance liveness to
System services only so storage can reap dead-owner handles. See
[Process principal](#process-principal).
**Current state (2026-12-16):** A bounded two-process timer-preemptive test runs
on top of this foundation (see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md)).
The scheduler now also supports validated `Blocked`/`Sleeping` waits with fixed
per-slot descriptors, keyboard IRQ wake-only wakeup, resume-context keyboard
copy, a dedicated idle stack and cleanup that cancels waiting descendants and
rejects stale wakes. Parent exit or fault reaps the descendant subtree,
`ProcessTable::destroy` rejects a process that still has children, failed
cleanup is queued and retried, and the scheduler task slot is released before
process destroy. The K4 close-out evidence and limits below are preserved as the
original milestone record.

[![NOVA OS kernel: Rust no_std](../../assets/badges/static/kernel-rust.svg)](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
[![NOVA OS security: validated syscall boundary](../../assets/badges/static/security-boundary.svg)](../syscalls/SYSCALL-ENTRY.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

NOVA moved from one hand-built ring-3 program to a tested user-process
foundation:

- K4.11 gave one process its own page-table root.
- K4.12 added a validated ELF64 loader.
- K4.13 added a documented syscall boundary and user-pointer checks.
- K4.14 added reusable lifecycle, address-space and frame-reclamation code.
- K4.15 added isolation, write-xor-execute and controlled user faults.

The sequential process tests still execute one process at a time on one
processor. A separate bounded concurrent test runs two ring-3 processes with
timer-driven preemption, separate CR3 roots, per-task eager `FXSAVE`/`FXRSTOR`
x87/SSE state and frame reclamation. Bounded `SYS_SPAWN`, `SYS_WAIT`,
`SYS_YIELD` and `SYS_GETPPID` support child creation and reaping with exact
parent records. Parent exit or fault reaps its descendant subtree, and a failed
address-space teardown is queued for retry instead of leaving a task or slot
stuck. NOVA does not claim a general multitasking process service, signals,
threads or SMP.

## Ownership boundary

| Layer | Owner | Responsibility |
| --- | --- | --- |
| `nova-process` | Host-testable records | PIDs, states, exit status and legal transitions |
| `crates/security/src/principal.rs` (`nova-security`) | Host-testable policy | Fixed `CallerIdentity` validation, principal creation/inheritance, bind rules, System protection, session generation, cleanup and process-instance tokens |
| `kernel::principal` | Kernel | One principal per process slot, identity lookup for IPC, `SYS_IDENTITY_BIND`, `SYS_IDENTITY_INFO` and `SYS_IDENTITY_VERIFY` |
| `nova-elf` | Host-testable parser | ELF64 header, segment, permission and address validation |
| `kernel::arch::x86_64::process` | Kernel | Address-space roots, user mappings, pointer checks and frame release |
| `kernel::arch::x86_64::loader` | Kernel | Maps a validated plan, copies bytes and creates the stack |
| `kernel::process` | Kernel | Joins a process record, an ELF image and one address space; owns descendant cleanup and retry queue |
| `nova-sched` | Host-tested policy | Task kind, state and round-robin selection |
| `kernel::sched` | Kernel | User task entry, sequential path, exit/fault routing and delegation to the concurrent path |
| `kernel::user_sched` | Kernel | Bounded two-process concurrent scheduler: own task slots, saved user frames, CR3 switch, timer preemption, cleanup retry and frame validation |

A scheduler task is not a process. The task record controls selection. The
process record controls lifecycle, PID and memory ownership. One user task is
active for one process run.

## User address space

The approved user window is 64 MiB:

| Range | Contents | Permissions |
| --- | --- | --- |
| `0x0000_0060_0000_0000` to `+64 MiB` | ELF load segments | Per segment, user accessible |
| Last 4 pages of the window | Default user stack | Read/write, no execute |
| Last 8 pages of the window (storage service only) | Trusted service stack | Read/write, no execute |
| Everything else in the window | Unmapped unless loaded | Not present |

The stack top is `0x0000_0060_0400_0000`. The default stack is 4 pages (16 KiB)
and the trusted storage service uses 8 pages (32 KiB), still ending at the
fixed stack top and checked against loaded segments by the loader. The initial
`rsp` is 16-byte aligned. The stack is not growable. An access beyond its mapped
pages faults.

Each process root copies the kernel, HHDM and APIC MMIO root entries from the
active kernel tree. The APIC MMIO entry is required so a timer interrupt can
send its local APIC end-of-interrupt while ring 3 is active; it stays
supervisor-only. `AddressSpace::verify` checks all three shared entries. The
process cannot change them because they need ring 0. Kernel code, kernel data,
kernel stacks, the HHDM and the APIC registers stay reachable after the CR3
switch. The kernel image remains supervisor-only in every user space.

The root also owns every page-table frame below the user window. A destroyed
space releases those tables and its data frames. Shared kernel table frames are
never in the owned list and are never released. Address-space traversal touches
only owned table frames and owned user leaf frames, and rejects a non-present
leaf with nonzero address bits. Reads of shared tables require membership in
the active owned tree, alignment and canonical HHDM coverage.

## ELF64 loader

`nova-elf` accepts 64-bit, little-endian, `ET_EXEC`, x86-64 images with static
`PT_LOAD` segments. It rejects:

- Bad magic, class, encoding, identification version or header version.
- A non-executable type, a non-x86-64 machine or a wrong header size.
- A wrong program-header size, zero headers, too many headers or a table
  outside the file.
- File offsets or sizes outside the image, including checked-add overflow.
- `p_memsz < p_filesz`, an empty segment or an invalid alignment.
- A noncanonical address, an address outside the user window or a kernel-range
  address.
- A writable and executable segment.
- Two segments that share a page, which would give one page conflicting
  permissions.
- A missing executable segment or an entry point outside an executable
  segment.
- `PT_INTERP` or `PT_DYNAMIC`, because interpreters and dynamic linking are not
  supported.

The loader maps one page at a time, copies only the file-backed bytes and keeps
the rest of each page zero. The physical frame is zeroed when it is allocated,
so bytes beyond `p_filesz` are zero even when a segment shares a page with file
data. It creates the non-executable stack and requires the entry page to be
non-writable and executable.

The executable source is an explicit in-memory `&[u8]`. The normal production
boot embeds the supervisor, startup, storage-service and Terminal ELF files in
kernel `.rodata` and loads them through the same validated loader. The storage
probe is embedded only in the isolated `storage-probe-test` diagnostic build;
the production kernel contains no probe image or launch path. The loader
has `load_with_stack` so the kernel-only service spawn path can give the
trusted storage service its 8-page stack; ordinary `SYS_SPAWN` and all other
processes use the default 4-page stack. `MAX_IMAGE_BYTES = 512 KiB` for kernel
service loading; `SYS_SPAWN` keeps its existing 16 KiB cap.

**Stage E status (disk-backed signed `.nexe` loading implemented):** the kernel
loads signed `.nexe` containers from the installed system through its own
bounded read-only GPT/FAT reader in `kernel/src/nexe.rs` (`load_disk_backed`),
not through the storage-service file-read IPC. It verifies the container
signature, purpose and name against the embedded development trust root,
prefers the booted slot directory (`/slots/a` or `/slots/b`), rejects a present
but tampered or malformed disk file with no fallback to the embedded copy, and
falls back to the embedded copy only when the disk file is absent. The
`install` and `disk-nexe` acceptance scenarios exercise this path. A general
arbitrary filesystem ELF loader, kernel file syscall and VFS do not exist; the
storage-service file IPC remains a separate bounded interface, and signature
verification never grants `System`.

## Lifecycle

| State | Meaning | Allowed next state |
| --- | --- | --- |
| `Created` | Record exists, image not ready | `Ready`, `Empty` |
| `Ready` | Image loaded, task assigned | `Running`, `Empty` |
| `Running` | Started process; CPU is in ring 3, or parked in `SYS_WAIT`/`SYS_KEY_READ` with scheduler task `Blocked` (or internal `Sleeping`); snapshot still reports `Running` | `Exited`, `Faulted` |
| `Exited` | Normal exit recorded | `Empty` |
| `Faulted` | Controlled user fault recorded | `Empty` |
| `Empty` | Slot is free | `Created` |

A process waiting in `SYS_WAIT` or `SYS_KEY_READ`, or in the internal test-only
sleep state, keeps `ProcessState::Running` while its scheduler task is
`Blocked` or `Sleeping`; this preserves ABI `0x0410`, so the process snapshot
still reports state code 3 for it.

`nova-process` implements and host-tests these rules. It rejects a duplicate
destroy, a second start, destruction of a running process and destruction while
children remain (`HasChildren`). Parent exit or fault reaps the descendant
subtree before destroying the parent. PIDs increase monotonically and are not
reused; a destroyed slot can hold a new PID.

The kernel returns to the kernel root before it calls `destroy`. A tree that is
still active is rejected. Every user frame and table frame must be released
before the record is cleared. When release fails, the record and address-space
slot stay intact, the PID is queued for cleanup retry, and the scheduler releases
its task slot through `release_task_for_cleanup` before `destroy` is attempted.
`try_destroy_cleanup` retries queued cleanup; a missing PID is not queued or
treated as a new error. The allocator's `allocated_frames` count is checked
before and after the tests. The process-principal record is removed only after
the address space and process record are destroyed; a failed creation or
failed teardown that is retained for retry keeps the principal aligned with its
slot until the retry completes.

## Process principal

The kernel-managed principal is a fixed 72-byte `CallerIdentity` record with
its own `abi_version = 1` and `size = 72`, independent of the global syscall
ABI `0x0410` and `ABI_RECORD_VERSION = 1`. Its exact `#[repr(C)]` layout,
field widths, reserved-zero rules and validation constraints are in
[SYSCALL-ENTRY: Authenticated identity and principal calls 48-51](../syscalls/SYSCALL-ENTRY.md#authenticated-identity-and-principal-calls-48-51).
The fields are `abi_version`, `size`, `principal_kind` (`Unauthenticated`,
`System`, `User`), `role` (`None`, `Standard`, `Administrator`, `Service`),
`sender_pid`, `sender_instance`, `account_id`, `uid`, `gid`, `session_id`,
`session_generation` and two zeroed reserved fields. The record has no
pointers or implicit padding, and `CallerIdentity::validate()` rejects unknown
kinds or roles, zero PID/instance, nonzero reserved fields and fields that do
not match the kind. A `User` principal can never hold UID 0; `System` is a
separate kind and is never represented by UID 0.

Principal rules:

- **Creation.** Creating a process slot allocates its principal atomically
  with the process record. Root images (`parent_pid == 0`) and kernel-started
  trusted services receive `System` with role `Service` and a fresh
  `sender_instance`. Raw `SYS_SPAWN` children get a fresh instance and either
  `Unauthenticated` (when the parent is `System` or `Unauthenticated`) or the
  parent's bound user fields (same account/UID/GID/session fields) with a fresh
  `sender_instance` when the parent is a bound `User`. Signed-container apps
  spawned by `SYS_NEXE_SPAWN` use the same parent-derived rule; signature
  verification proves the code, not System privilege. Built-in user-facing
  apps launched by the kernel service-start path (Terminal, Window Test, Files,
  System Monitor, Package Manager, Help and Settings) use
  `spawn_app`/`spawn_app_with_stack`, so they are Unauthenticated or inherit a
  user parent and cannot use System storage authority. Child processes never
  keep the parent's process instance token.
- **Sign-in binding.** Only a caller holding a non-transferable
  `IdentityAuthority` handle with `IDENTITY_BIND` may call `SYS_IDENTITY_BIND`
  (49). The kernel installs this capability only for the trusted accounts
  service (`0x0001_0003`, slot 3) and, in the `storage-write-test` diagnostic
  build only, for the writable storage probe. On a successful accounts
  `OP_SIGN_IN`, the accounts service binds the calling process's live
  `sender_pid` and `sender_instance` with role mapping Owner/Admin to
  `Administrator` and Standard/Guest to `Standard`, a nonzero account/UID/GID,
  a nonzero session ID and a kernel-assigned monotonic nonzero
  `session_generation`. A bind cannot create or upgrade to `System`; a target
  `System` principal can only be lowered by that same process, and another
  process's `System` target returns `STATUS_PERMISSION`. Stale, zombie or
  unknown targets return `STATUS_STALE_IDENTITY` (26); malformed fields,
  reserved values and non-user roles return `STATUS_INVALID_ARGUMENT`. A
  bind request with `target_role = PRINCIPAL_ROLE_NONE` and zero account
  fields revokes a bound `User` principal to `Unauthenticated` while keeping
  the process PID and instance; the accounts service uses this on lock and
  sign-out, and unlock rebinds the same instance with a fresh generation.
  Revocation also lowers every other live `User` principal that shares the
  revoked `session_generation` (a raw child spawned while that session was
  active) to `Unauthenticated` with its own PID and instance; independently
  bound sessions and `System` principals stay valid.
  The accounts service authorizes `OP_CREATE_OWNER` only for a System service
  caller, refuses to bind a System caller or preempt another process's active
  session, requires the exact bound user identity for list, password change,
  lock and sign-out, requires the same revoked process instance for unlock
  and locked sign-out, and restores the previous session if a bind fails.
- **Spoofing and delivery.** Services obtain identity only from the kernel.
  `SYS_IPC_RECEIVE_IDENTITY` (48) returns the 64-byte `IpcReceiveResponse`
  followed by the 72-byte `CallerIdentity` in one copy. The kernel validates
  the sender identity in `prepare_sender` when the message is queued and binds
  the pending message to that process instance; at delivery it re-reads the
  sender's current principal (`nova_security::principal::delivery_identity`)
  and returns that identity, so a principal revoked, rebound or lowered while
  the message was queued is reported with its current fields and a dead sender
  or reused instance fails closed. Every queued handle transfer is revalidated
  against the sender's live handle table before installation, so identity,
  payload, transferred handles and one-shot reply handle cannot disagree.
  Error, timeout,
  cancellation and peer-death responses carry the structurally empty
  `CallerIdentity::EMPTY` (version 1, size 72 and zero identifiers,
  fail-closed). The old
  `SYS_IPC_RECEIVE` stays 64 bytes and carries no identity. `SYS_IDENTITY_INFO`
  (50) is a self-only query. `SYS_IDENTITY_VERIFY` (51) is a System-only
  liveness check for one known PID/instance; it never returns identity fields.
  Identity is never read from ordinary message bytes; transferring an endpoint
  or reply handle does not change the recorded sender.
- **Termination and PID reuse.** A process's principal is removed when its
  slot is destroyed; no principal is inherited through a freed slot. Every
  process instance receives a fresh monotonic `sender_instance`, including a
  simulated slot reuse with the same PID, so a stale identity or a process
  that guesses another PID fails validation. `nova-process` currently assigns
  monotonic PIDs and does not reuse them, but the instance token and host
  tests enforce the same rule for a future reuse policy. `CallerIdentity`
  includes the session generation as well, so a new sign-in by the same
  account invalidates handles and identities from the earlier session,
  including raw children that inherited the previous generation (a rebind
  lowers them to `Unauthenticated` with their PID and instance preserved).
- **Accounts and multiple users.** Principal records carry an account ID,
  UID, GID, session ID and session generation, and mount grants index stored
  user grants by UID. The accounts store can hold multiple local accounts;
  the current service has a single active session controller and no general
  OS-wide application login gate. The accounts service clears a stale bound
  session when `SYS_IDENTITY_VERIFY` reports that its bound process instance
  is dead. Services that require identity (storage) fail closed for
  `Unauthenticated` callers until a successful sign-in binds the calling
  process. Storage calls `SYS_IDENTITY_VERIFY` for live handle owners before
  serving requests and reclaims handles of exited, faulted or reaped process
  instances, releasing their mount lifecycle counts so normal unmount can
  proceed; handles from a reused PID have a different instance and are also
  treated as dead owner state. Storage still does not persist grants across
  remount or provide per-user quotas.

Host tests in `crates/security/src/principal.rs` cover System creation, raw
child rules, user inheritance, System protection, self-lowering, stale/zombie
target checks, role-none user revocation and same-instance rebound, inherited
session-child revocation with independent sessions preserved, rebind lowering
of previous-generation inherited children, monotonic
session generations, negative bind roles/fields, cleanup and simulated PID
reuse without inherited authority. Host tests in
`crates/accounts/src/authority.rs` cover the accounts caller policy for owner
creation, sign-in preemption refusal, exact bound-user operations, locked
unlock/sign-out and session rollback. The real storage runtime path is
exercised by the `storage_write` diagnostic identity suite, which starts as
`System`, lowers itself through the authority, binds administrator and
standard user identities, tests accepted and denied storage operations,
revokes a grant and a principal, checks cross-user and stale handles, verifies
System-only instance liveness, rejects stale, malformed and invalid-version
identity requests, and leaves a directory handle owned by an exited first
probe that the verifier probe observes reaped before its clean unmount
(38 identity negatives). On the same first boot the probe starts the real
accounts service through a test-only service-control handle and passes its
storage endpoint (granted the transfer right only in this diagnostic build)
as the service argument, then checks System-only owner creation, System
sign-in refusal, sign-in, list, lock, unlock and sign-out against real caller
identities and kernel revoke/rebind state. Current validation evidence and run status are
tracked in [TESTING-STRATEGY](../testing/TESTING-STRATEGY.md) and
[EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md).

## Syscall boundary

The ABI and call table are in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md). The process-relevant calls are
`SYS_EXIT`, `SYS_GETPID`, `SYS_GETPPID`, `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD`
and `SYS_WRITE`, plus the additive identity calls 48
`SYS_IPC_RECEIVE_IDENTITY`, 49 `SYS_IDENTITY_BIND`, 50 `SYS_IDENTITY_INFO`
and 51 `SYS_IDENTITY_VERIFY` for kernel-managed principals. `SYS_GETPPID` returns the exact parent PID
recorded at spawn, or `0` for a root process, with the error ABI unchanged. A
no-runnable yield or wait path is contained as a user fault instead of leaving
the task `Running`. `SYS_NEXE_SPAWN` signed-container children are ordinary
applications with a parent-derived principal, not trusted services.

A user pointer is never used directly. `AddressSpace::validate_user_range`
walks every page in the range and requires the user bit and, for a write, the
writable bit. `copy_from_user` then copies through the HHDM. It rejects
noncanonical addresses, addresses outside the window, unmapped pages and
read-only pages. A buffer that crosses a page boundary is checked page by page.

The current writer path reads user memory for `SYS_WRITE` and `SYS_SPAWN`; ABI
`0x0410` also has checked `copy_to_user` paths for `SYS_SURFACE_INFO`,
`SYS_SURFACE_PRESENT`, `SYS_KEY_READ` and the four read-only information calls
(13-16). A pointer is checked immediately before the copy and the process
cannot run concurrently on another processor, so no separate lock is used.

## Fault policy

A fault from ring 3 with a live loaded process is contained:

1. The exception entry records the vector, error code, CR2 and RIP.
2. The process becomes `Faulted` with status `0x8000_0000_0000_0000 | vector`.
3. In the sequential path the kernel root returns and the saved boot context
   resumes. In the concurrent path the task is finished and the next ready task
   or the boot context resumes after CR3 is restored.
4. A corrupt saved resume frame is rejected before `FXRSTOR`/`iretq` and is
   contained as a user fault. The QEMU saved-slot test logs
   `[SCHED] Saved slot frame rejected before resume.` and verifies that its
   frames are reclaimed. `finish_to_boot` terminates and detaches a still-
   `Running` active user task before returning to boot.
5. The boot test checks the fault and destroys the process.

A fault from ring 0 keeps the fatal kernel path. The handler prints the full
exception and halts. Kernel corruption is never reported as an ordinary user
error.

The isolation tests produce real faults:

- A process reads another process's virtual base, which is unmapped in its own
  tree. Error code `0x4` (user, not present).
- A process writes another live process's virtual base, in both directions.
  Error code `0x6` (user, write, not present).
- A process reads the kernel image. Error code `0x5` (present, user).
- A process writes its read-only code page. Error code `0x7` (present, write,
  user).
- A process executes `UD2`. Vector 6.
- A process executes a byte on its non-executable stack. Error code `0x15`
  (present, user, instruction fetch).

## Write-xor-execute

- ELF segments that request write and execute are rejected before mapping.
- Loader code pages are read-only and executable.
- Loader data pages are writable and non-executable.
- The user stack is writable and non-executable.
- The K4.10 fixed code page is copied while writable, then its writable bit is
  cleared before ring 3.
- The boot test checks the leaf permissions through the process tree.

x86-64 has no execute-only page. A readable code page is the strongest
available form of read/execute user memory.

## Reusable address-space operations

`AddressSpace` provides:

- Create an empty space with shared kernel mappings.
- Map a new zeroed user page with explicit permissions.
- Query one translation and its permissions.
- Change page permissions.
- Unmap one page and release its data frame.
- Validate a user range.
- Copy from user memory.
- Verify the shared root entries.
- Destroy the space and release owned frames.

The boot test maps, protects, unmaps and destroys a temporary space. It checks
the translation before and after each step and checks that the allocator count
returns to its starting value.

## Evidence

K4 close-out QEMU boot:

Selected QEMU lines. Frame and teardown lines are shown in their actual order;
unrelated lines are omitted.

```text
[LOADER] Frames before processes: 279
[PROCESS] Created PID 1: entry 0x6000000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 2: entry 0x6001000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 3: entry 0x6002000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 4: entry 0x6003000000, stack 0x6004000000, segments 1, pages 5
[LOADER] ELF64 images validated and mapped: 4.
[PROCESS] Address-space map, protect and unmap passed.
[ISOLATION] Private code frames differ and cross-process bases are unmapped.
[ISOLATION] Code pages are read-only and executable; stacks are non-executable.
[PROCESS] PID 1 status 7, state Exited
[ISOLATION] Vector: 0xe, error: 0x4, address: 0x6000000000, RIP: 0x600100002e
[PROCESS] PID 2 status 9223372036854775822, state Faulted
[ISOLATION] PID 2 could not read PID 1's memory.
[ISOLATION] Vector: 0xe, error: 0x5, address: 0xffffffff80000000, RIP: 0x6002000007
[ISOLATION] User code cannot read the supervisor-only kernel image.
[ISOLATION] Vector: 0xe, error: 0x7, address: 0x6003000000, RIP: 0x600300000a
[ISOLATION] A write to the read-only code page was rejected.
[ISOLATION] Vector: 0xe, error: 0x6, address: 0x6000000000, RIP: 0x600390300a
[ISOLATION] Vector: 0xe, error: 0x6, address: 0x6001000000, RIP: 0x600390400a
[PROCESS] Destroyed PID 1, released 10 frames.
[PROCESS] Destroyed PID 2, released 10 frames.
[ISOLATION] Cross-process writes were rejected.
[ISOLATION] Invalid user instruction terminated the process.
[ISOLATION] Execution from the non-executable stack was rejected.
[LOADER] Malformed ELF64 image rejected; no frames remain.
[PROCESS] Frames after processes: 279
[PROCESS] All process frames were reclaimed.
[PROCESS] Repeated lifecycle cycle 1 reclaimed all frames.
[PROCESS] Repeated lifecycle cycle 2 reclaimed all frames.
[PROCESS] Repeated lifecycle cycle 3 reclaimed all frames.
[PROCESS] Repeated lifecycle cycles passed.
[LOADER] Loader, syscall, lifecycle and isolation tests passed.
```

Status `9223372036854775822` is `0x8000_0000_0000_000e`, the fault status for
vector 14.

Each process with one code page and four stack pages released 5 data frames
and 5 table frames. Four process images plus the temporary operations space,
four further fault-only images, the malformed image and the oversized image all
returned the allocator to 279 allocated frames. Three further create/run/destroy
cycles did the same.

Later local concurrent evidence before the final clean candidate: one normal
QEMU boot printed two processes, 107 user preemptions, exit codes 24 and 25,
kernel root active and all concurrent process frames reclaimed, followed by
`[SCHED] Concurrent user process test passed.` The same normal boot recorded
spawn counters `spawned=7, waited=7, yielded=1`, orphan counters `cycles=4,
reaped=4, failed=0`, the invalid live timer-frame test and the invalid saved-slot
test, with two contained concurrent-user faults and reclaimed frames. Exact
preemption counts vary per run.

## Tests

| Check | Result |
| --- | --- |
| Host workspace tests recorded on 2026-12-16 (scheduler blocking pass) | 1,214 passed, 0 failed |
| `nova-process` | 29 tests |
| `nova-sched` | 44 tests, including wait descriptors, keyboard wake matching, stale wakes, copy failure and revocation decisions |
| K4 close-out `cargo test --workspace` (historical) | 522 passed, 0 failed |
| Host Clippy, all targets except the kernel, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| Normal QEMU boot | Pass |
| Exception QEMU boot | Pass |
| Page-fault QEMU boot | Pass |
| Block, driver and DMA QEMU boots | Pass |

## Limits

- The fixed process table has 16 process slots, the scheduler has 24 task
  slots, and each user address space has 40 table frames and 128 user data
  frames. Limits fail with an explicit error. Check the recorded validation
  record for measured frame use; the 280-frame kernel baseline is unchanged.
  See [KERNEL-VIRTUAL-LAYOUT](../memory/KERNEL-VIRTUAL-LAYOUT.md).
- Per-process handle tables have 64 generation-tagged slots; kernel tables
  have 32 endpoints and 32 one-shot replies. Only endpoints and bounded shared
  surfaces are transferable, and a transfer can only pass a rights subset.
  `IdentityAuthority` is non-transferable and only the kernel service-start
  path installs it (accounts service in production). The storage service owns
  12 open-file slots, 8 open-directory slots, 128 partition outcomes and no
  static directory cache in its image pages, with no heap allocation and an
  explicit 20-page (80 KiB) stack; current measurements are in
  [STORAGE-ARCHITECTURE](../storage/STORAGE-ARCHITECTURE.md#88-verification-and-memory-budget).
- The storage service reaps handles of dead process instances before serving
  requests, using `SYS_IDENTITY_VERIFY` for each live handle owner and
  releasing mount lifecycle counts. This is request-driven, not an
  asynchronous process-exit callback; stale owner identities also prevent a
  new process or reused PID from using old handles, and unmount clears the
  volume's handles.
- The sequential tests still run one process at a time. A separate bounded
  concurrent path runs two ring-3 processes under timer preemption with saved
  frames, separate CR3 roots, per-task `FxSaveArea` x87/SSE state and frame
  reclamation; see
  [CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).
  It reuses one shared TSS RSP0 stack while a task is running in ring 0; gates
  clear IF, a blocked task abandons that stack, and the only interrupt-enabled
  kernel sequence is the contiguous `sti; hlt; cli` on the dedicated 16 KiB
  idle stack when no ready task exists.
- No general filesystem-backed ELF loader; service and application images
  come from embedded bytes or verified signed disk-backed `.nexe` containers
  loaded by the kernel's bounded read-only GPT/FAT reader (first FAT32 GPT
  partition; absent disk file falls back to the embedded copy, tampered file
  is rejected). The storage-service file-read protocol is separate; there is
  no kernel file syscall and no general VFS.
- Closing the last `IdentityAuthority` handle explicitly through
  `SYS_HANDLE_CLOSE`, or exiting its last holder process, lowers every live
  `User` principal to `Unauthenticated` fail-closed; see
  [SECURITY-BASELINE](../security/SECURITY-BASELINE.md) and
  [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).
- No dynamic linking, shared libraries, ASLR, demand paging or copy-on-write.
- Bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID` exist for the current user task table; there are no signals, threads, priorities or a general application process service. Per-task x87/SSE state is saved/restored eagerly; AVX and wider state remain disabled.
- The kernel is mapped in every user space. KPTI is not implemented.
- The heap is not used for process records.
- Frame ownership is an owned list, not a reference count. User pages are not
  shared between processes. Shared mappings are bounded, and failed unmap
  cleanup is recorded and retried before success is reported.
- Allocator exhaustion, capacity and release-failure paths have failure-injection
  host tests, and failed process cleanup is queued and retried. There is no full
  out-of-memory stress campaign.
- TLB invalidation flushes all contexts after every user/kernel root change.
  This is safe but slower than a per-space flush.
- One processor. Physical hardware was not tested.

K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.13 record: [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).
K4 close-out: historical record removed from current documentation by owner
decision on 2026-12-20; it remains in Git history.

[Back to top](#user-process-model-k411-to-k415)
