# FS-1 Final Acceptance Report (2026-12-22; final re-audit 2026-12-23; owner closeout and pre-commit review 2026-12-26)

**Status:** Local implementation and host/QEMU acceptance report for the
FS-1 identity work on `main`, reviewed for commit on 2026-12-26. CI is
**NOT RUN** for this uncommitted tree. Physical-hardware validation is
**NOT RUN**. The candidate is **unpromoted**. Three independent audit passes
were completed: the earlier implementation audit (M1/M2 fixed before the first
final candidate), the fresh final independent audit of 2026-12-23 (Medium M-A
and M-B fixed and retested), and the 2026-12-26 pre-commit change-set review
by six read-only reviewers (Medium M-C and High H-1, Low L-5, L-7 and L-8
fixed; Low L-9 and Informational I-2 recorded; Low L-6 trial change reverted
because the tested classification is intentional). On 2026-12-26 the owner
approved all four FS-1 closeout decisions (section 13), the protected
`tools/README.md` correction was applied, and decision D-148 authorizes the
reviewed commit and normal push without promotion. The final candidate ISO
`build/testing/nova-os-uefi-candidate.iso` (21,164,032 bytes, SHA-256
`36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782`) was
rebuilt from the final code and passed all eight boot tests (with the default
180 s timeout) and all eleven runtime acceptance scenarios. Documentation and
evidence text were updated after that build; the candidate remains
`source_dirty: true` and is not an exact snapshot of the committed tree.

**Scope:** Kernel-managed process principals, additive identity syscalls 48-51,
accounts caller/session authorization, runtime per-user storage authorization,
service-manager and privileged-service caller authorization, last-authority
principal revocation, dead-owner handle reaping, side-channel hardening,
documentation and three independent audit passes.

## 1. Change summary

- **Kernel:** `kernel/src/principal.rs` and
  `kernel/src/arch/x86_64/syscall.rs` add process principals, bind/revoke,
  self-query, System-only liveness verification, live/zombie/instance checks and
  dispatch for calls 48-51. `kernel/src/user_sched.rs` adds
  `spawn_app_with_stack`; `kernel/src/service.rs` launches built-in
  user-facing apps through the parent-derived application path instead of the
  trusted-service path. `kernel/src/capability.rs` adds the fail-closed
  last-`IdentityAuthority` teardown hook: when that last holder exits,
  `kernel/src/principal.rs` lowers every live `User` principal through
  `PrincipalTable::revoke_all_users`.
- **Shared crates:**   `crates/security/src/principal.rs` adds `revoke_user`,
  live target validation, cascade revocation of every live `User` principal
  sharing the revoked `session_generation` (raw children inherited from that
  session), `revoke_all_users` host tests, and rebinding a live `User`
  target lowers every other live `User` principal of the target's previous
  session generation to `Unauthenticated` with PID and instance kept (review
  M-C; host test `rebinding_a_user_parent_lowers_previous_generation_children`).
  `crates/syscall/src/lib.rs` adds call 51 constants, records, dispatch,
  `CallerIdentity::is_system_service()` validation and tests.
  `crates/accounts/src/authority.rs` adds host-tested accounts caller/session
  policy; `crates/accounts/src/session.rs` adds session clear/restore and tests.
- **Accounts service:** `services/accounts/src/main.rs` captures caller
  identity, requires System for owner creation, refuses sign-in preemption and
  System binding, restricts list/password/lock/sign-out to the exact bound
  caller, binds unlock only to the same revoked process instance, revokes on
  lock/sign-out, rolls back failed binds and clears stale bindings through
  `SYS_IDENTITY_VERIFY`.
- **Storage service:** `services/storage/src/main.rs` authorizes every sensitive
  operation from the kernel identity, enforces explicit grants and roles,
  removes the fixed-credential shortcut, reaps dead-owner handles at dispatch,
  authenticates every volume-indexed handler before mount-mode, refusal or
  missing-slot checks (`write_denial_status` included), and preserves legacy
  protocol shapes. An authorized caller with only a read grant keeps the
  precise refusal or mode status on a volume that cannot accept writes (review
  L-5); a FAT32 volume that mounts read-only but fails the writable writer's
  mount check stays read-only with `UNSUPPORTED_FEATURE` (review L-6 trial
  change reverted; the storage-probe fixture covers a valid FAT32 volume with
  FAT mirroring disabled). `services/service-manager/src/common.rs` adds
  `identity_revoke` and `identity_verify` wrappers.
- **Service authorization (final audit M-A):** `services/service-manager/src/main.rs`
  validates the call-48 caller identity for every registry request and rejects
  invalid records. Unauthenticated built-in applications may resolve only
  display, logging, settings, package and storage (storage still enforces its
  own per-user grants); `OP_LIST`, `OP_STOP_SERVICE` and non-allowlisted
  `OP_GET_SERVICE`/`OP_STATUS` require a valid System service caller. Update and
  recovery require System for `OP_PROCESS` and `OP_STOP`; package requires
  System for `OP_STOP` and mutation opcodes while read operations remain
  available; settings requires System for `OP_RESET`, while `OP_GET`, `OP_SET`
  and `OP_STATUS` validate identity and remain available to built-in
  unauthenticated applications. The built-in Settings application therefore
  keeps its documented ability to change non-security settings without an
  OS-wide login gate.
- **Diagnostics and harness:** `tests/probes/storage-write-probe/src/main.rs`
  adds identity/revoke/verify checks, the cleanup fixture and a runtime
  fixture that starts the real accounts service; the cleanup fixture binds a
  standard user before exiting 42 so the kernel last-authority hook revokes one
  live user;
  `kernel/src/service.rs` grants the writable probe a test-only
  `ServiceControl` capability and transferable storage endpoint only under
  `storage-write-test`; `services/supervisor/src/main.rs` starts the verifier
  probe after the cleanup fixture exits 42; `core/test_boot.py` checks the new
  identity, revoke, accounts-runtime, reaping and
  `[IDENTITY] revoked live user principals after authority exit: 1` markers.
  The boot harness timeout defaults are 180 s in `core/test_boot.py` and
  `scripts/windows/Test-NOVA.ps1` (review H-1), and `core/runtime_logs.py`
  selects the FAT layout from `BPB_FATSz16` like the Rust parser (review L-8).
- **Documentation:** `SYSCALL-ENTRY.md`, `PROCESS-MODEL.md`,
  `SECURITY-BASELINE.md`, `STORAGE-ARCHITECTURE.md`,
  `FILESYSTEM-EXPANSION-PLAN.md`, `TESTING-STRATEGY.md`, `HARDWARE-VALIDATION-CHECKLIST.md`,
  `EVIDENCE-INDEX.md`, `PROJECT-STATUS.md`, `CHANGELOG.md`,
  `documentation/README.md` and `README.md` describe the final implementation,
  limits and evidence. This report is the canonical acceptance record and now
  includes dedicated application identity, volume enumeration and filesystem
  boundary sections. The pre-commit review (L-7) corrected call range 17-51,
  accounts and probe handle-slot numbers, the rebind cascade rule, FAT32
  fallback wording, `FAT-VALIDATION.md` section references, Q-009 eight-test
  wording, evidence-index history labels and the NovaFS sweep and paging
  wording.

## 2. Exact syscall and record layout

Global ABI `VERSION_VALUE = 0x0410` and `ABI_RECORD_VERSION = 1` are unchanged.
Calls 0-47 keep their numbers, behavior and fixed layouts. The surface now has
52 calls (0-51).

| Call | Name | Request | Reply | Purpose |
| --- | --- | --- | --- | --- |
| 48 | `SYS_IPC_RECEIVE_IDENTITY` | 48-byte `IpcReceiveRequest` (unchanged from call 21) | 136-byte `IpcReceiveIdentityResponse` = 64-byte `IpcReceiveResponse` + 72-byte `CallerIdentity` | Receive a message with kernel-captured sender identity |
| 49 | `SYS_IDENTITY_BIND` | 72-byte `IdentityBindRequest` | 24-byte `IdentityBindResponse` (`header`, `session_generation`, `reserved`) | Bind or revoke a live target principal with `IdentityAuthority` |
| 50 | `SYS_IDENTITY_INFO` | 8-byte header-only `IdentityInfoRequest` | 80-byte `IdentityInfoResponse` (`ResponseHeader` + `CallerIdentity`) | Query the caller's own identity |
| 51 | `SYS_IDENTITY_VERIFY` | 24-byte `IdentityVerifyRequest` (`header`, `target_pid`, `target_instance`) | 16-byte `IdentityVerifyResponse` (`header`, `live`, `reserved`) | System-only liveness check for one known process instance |

**`CallerIdentity` (72 bytes, `#[repr(C)]`, no implicit padding, independent
`CALLER_IDENTITY_ABI_VERSION = 1`, `CALLER_IDENTITY_BYTES = 72`):**
`abi_version` (u32, offset 0), `size` (u32, 4), `principal_kind` (u32, 8: 0
Unauthenticated, 1 System, 2 User), `role` (u32, 12: 0 None, 1 Standard,
2 Administrator, 3 Service), `sender_pid` (u64, 16), `sender_instance` (u64,
24), `account_id` (u32, 32), `uid` (u32, 36), `gid` (u32, 40), `session_id`
(u32, 44), `session_generation` (u64, 48), `reserved0` (u64, 56, zero),
`reserved1` (u64, 64, zero). Validation rejects nonzero reserved fields,
unsupported version/size, zero PID/instance, unknown kind/role, kind/field
mismatches, System with account fields, non-Service System role, User with
zero account/UID/GID/session values or generation, and any User identity with
UID 0.

**`IdentityBindRequest` (72 bytes):** `header` (8), `authority_handle` (u64),
`target_pid` (u64), `target_instance` (u64), `target_role` (u32), `reserved0`
(u32), `account_id`, `uid`, `gid`, `session_id` (four u32), `reserved1` (u64),
`reserved2` (u64). All reserved fields and PID/instance must be nonzero; the
target must be live (`Created`, `Ready` or `Running`) with the exact instance.
Standard/Administrator bind requires nonzero account/UID/GID/session fields and
returns a fresh nonzero monotonic `session_generation`, keeping the process
instance. With `target_role = None`, all four account fields must be zero and
a bound User is lowered to Unauthenticated with the same PID/instance and
generation 0, and every other live `User` principal sharing that revoked
`session_generation` is lowered to `Unauthenticated` with its own PID/instance
while independently bound sessions and `System` stay valid; revoking an
Unauthenticated target returns
`STATUS_STALE_IDENTITY`. Zombie, stale, dead or untracked targets return
`STATUS_STALE_IDENTITY`; System can only be lowered by that same process holding
the authority; other System targets return `STATUS_PERMISSION`; malformed
fields/roles/headers return `STATUS_INVALID_ARGUMENT`.

**`SYS_IDENTITY_VERIFY` (51):** only a valid System service principal can call
it (other callers get `STATUS_PERMISSION`). `STATUS_OK` with `live = 1` means
the same live instance still holds a principal; exited, faulted, reaped or
reused instances return `STATUS_STALE_IDENTITY` with `live = 0`. Zero PID or
instance returns `STATUS_INVALID_ARGUMENT`. The reply exposes only the liveness
bit and never identity fields.

**IPC compatibility:** call 21 stays 64 bytes and returns no identity; its
receivers are Unauthenticated for identity policy. Call 48 returns a zeroed
`CallerIdentity` with the status on timeout, cancellation, fault, peer death
and pre-delivery errors. Identity is never taken from request bytes.

## 3. Identity establishment and delivery

- **Assignment:** trusted kernel-started services and root images receive
  `System`; raw `SYS_SPAWN` children of `System` or `Unauthenticated` parents
  receive `Unauthenticated`; children of a bound User parent inherit its user
  fields with a fresh `sender_instance`; signed `.nexe` apps launched through
  `SYS_NEXE_SPAWN` use a parent-derived principal and never gain System from
  verification. Terminal, Window Test, Files, System Monitor, Package Manager,
  Help and Settings launch through `spawn_app`/`spawn_app_with_stack`, not the
  trusted-service path. Principals are removed with the process slot; PID reuse
  creates a new instance and cannot inherit authority. If the last process
  holding `IdentityAuthority` exits, capability teardown lowers every live
  `User` principal to `Unauthenticated` with PID/instance preserved before the
  exiting process record is removed, so an accounts restart is fail-closed.
- **Delivery:** `prepare_sender` validates the sender principal and binds the
  pending message to that process instance; delivery resolves the sender's
  current principal again (`delivery_identity`, added by the 2026-12-27 I-1
  follow-up) and revalidates every queued handle transfer against the sender's
  live table before installing it. Call 48 delivers payload, transferred
  handles, one-shot reply handle and the current identity atomically. If the
  response copy or handle installation fails, installed handles and the reply
  object roll back. Closing or transferring endpoints or reply handles never
  changes the sender identity. The accounts service holds the non-transferable
  `IdentityAuthority` (`0x0001_0003`, slot 2); the storage probe holds it, a
  test-only `ServiceControl` capability and a transferable storage endpoint
  only in the `storage-write-test` diagnostic image.

## 4. Accounts and storage runtime authorization

- **Accounts:** `OP_CREATE_OWNER` requires a System service caller. Sign-in
  refuses to bind a System caller or preempt another process's active session.
  List is allowed for System or the exact bound caller; password change, lock
  and sign-out require the exact bound caller identity; unlock and locked
  sign-out require the same revoked process instance and rebind with a rotated
  session ID/generation. Lock revokes the kernel principal and its
  inherited-session children before locking; sign-out revokes then clears the
  session/binding; a failed bind restores the previous session; a stale bound
  session is cleared after `SYS_IDENTITY_VERIFY` reports the instance dead.
  Host-tested `nova_accounts::authority` encodes the policy, and the
  `storage_write` diagnostic boot now exercises the real accounts request
  handlers in QEMU.
- **Storage:** all open/stat/read/write/create/delete/rename/directory/flush/
  unmount/force-unmount/grant operations authorize from the kernel identity and
  service-side mount grants. `System` needs the explicit system grant; `User`
  and `Administrator` need an explicit per-user grant; an administrator still
  needs a data grant; UID 0 has no bypass. Only `System` or an authenticated
  `Administrator` may unmount, force-unmount, mutate grants, enumerate
  partitions, read storage statistics or issue global flush. Read-only grants
  refuse writes; per-volume flush requires write access on a writable mount or
  read access on a read-only mount.
- **Side channels:** every volume-indexed handler authenticates before
  mount-mode, refusal or missing-slot checks, including `write_denial_status`,
  `MOUNT_GRANT`, `MOUNT_INFO`, `VOLUME_RECORD` and `FLUSH_VOLUME`, so
  unauthorized callers cannot distinguish mounted, refused, read-only or
  unmounted slots. An authorized caller with only a read grant on a volume
  that cannot accept writes still receives the precise refusal or mode status
  (`STATUS_NOT_SUPPORTED` for read-only FAT12/16 mounts and read-only media);
  a write request on a writable volume without a write grant remains
  `STATUS_PERMISSION`. The legacy `VOLUMES` reply and `VOLUME_ENUMERATE` keep
  fixed slot counts with hidden entries zeroed (documented Low).
- **Service endpoints:** the service-manager registry authenticates callers
  with call 48; unauthenticated apps can resolve only display, logging,
  settings, package and storage; System is required for `OP_LIST`,
  `OP_STOP_SERVICE` and non-allowlisted `OP_GET_SERVICE`/`OP_STATUS`. Update
  and recovery require System for `OP_PROCESS`/`OP_STOP`; package requires
  System for `OP_STOP` and mutations; settings requires System for `OP_RESET`.
  Settings `OP_GET`/`OP_SET`/`OP_STATUS` and package/update/recovery reads
  validate identity and remain available to built-in apps (no OS-wide login
  gate).
- **Dead-owner reaping:** before dispatch, storage calls `SYS_IDENTITY_VERIFY`
  for each live handle owner and reclaims handles of dead or reused process
  instances, releasing mount lifecycle counts and logging
  `[STORAGE] reaped dead owner handles: N`. Unknown/syscall errors keep handles
  (fail safe). This is request-driven, not an asynchronous exit callback.
- **Handles:** each handle stores the complete opening identity. Foreign
  principal/account/UID/GID/role returns `STATUS_PERMISSION`; changed session
  generation/session/PID/instance returns `STATUS_STALE_HANDLE`; closed or
  unmounted handles are stale.

## 5. Security test evidence

- **Host:** full `run-host-checks.sh` passed (exit 0, `commit-host-checks.log`)
  with 2,063 workspace tests across 70 test suites (35 unit-test binaries and
  35 doc-test suites), 11 devtools tests, 174 Python tooling tests (1 skipped),
  formatting, host/freestanding and all five kernel-feature Clippy
  configurations, and whitespace checks. This includes the 15 FS-1 security
  test categories (authorized read, authorized write, read-only write refusal,
  unauthorized access refusal, unauthorized unmount, unauthorized force-unmount,
  authorized administrator operation, forged UID/PID, stale identity, PID reuse
  without inheritance, termination/resource cleanup, grant revocation,
  cross-user handle isolation, invalid/unsupported identity version,
  malformed/nonzero-reserved identity), plus forged/stale/malformed identity
  records, reserved fields, principal inheritance/System protection, user
  revocation/rebind, inherited-session-child revocation, zombie rejection,
  simulated PID reuse, accounts caller/session policy and the final-audit
  `CallerIdentity::is_system_service` classification and
  `revoke_all_users` host tests.
- **Real runtime path:** the `storage_write` identity suite passed inside the
  rebuilt boot suite (and previously standalone) with line
  `[STORAGE-WRITE] identity auth=pass users=2 revoked=1 stale=rejected foreign=rejected invalid=rejected admin=ok negatives=38 principal_revoke=pass`.
  It covers System, standard-user and administrator principals, authorized and
  denied storage operations, grants/revocation, cross-user and stale handles,
  stale target instance, malformed/unknown/invalid-version identities,
  System-only and stale `SYS_IDENTITY_VERIFY`, role-`None` revocation,
  same-instance rebind with a fresh generation, old-handle stale rejection and
  dead-owner handle reaping. On the same first boot the probe starts the real
  accounts service and reports
  `[STORAGE-WRITE] accounts bootstrap=pass negatives=2` and
  `[STORAGE-WRITE] accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`,
  covering System-only owner creation, a weak-password refusal, System
  sign-in refusal, cross-caller denials, sign-in binding, list, lock/unlock
  revocation and rebind, and sign-out against real kernel principal state.
- **Cleanup fixture:** the first probe binds a standard user, leaves a
  directory handle open and exits 42; the kernel last-authority hook logs
  `[IDENTITY] revoked live user principals after authority exit: 1`, and the
  verifier probe observes `[STORAGE] reaped dead owner handles: 1` before its
  clean unmount, then removes the cleanup marker before normal tests.
- **Policy coverage:** accounts caller/session rules and portable principal
  policy are host-tested in `nova-accounts`/`nova-security` and wired into the
  real service handlers; the accounts runtime fixture exercises the live
  handlers and kernel bind/revoke state in QEMU, and the storage identity suite
  exercises the real storage IPC authorization path (38 identity negatives).

## 6. Independent audit passes and resolutions

Three separate independent review efforts covered the FS-1 source tree: two
single-reviewer audit passes and one six-reviewer read-only change-set review.
The single-reviewer passes changed no files; the lead reconciled the six
review reports against the code and made every fix.

### Pass 1: implementation audit (2026-12-22)

One fresh independent audit pass inspected the implementation, traced the
identity/authorization boundary and ran targeted host tests. It recorded no
Critical or High findings; its findings and resolutions are retained below.

| Severity | Finding | Disposition |
| --- | --- | --- |
| Critical | None | None |
| High | None | None |
| Medium M1 | Role-`None` principal revocation lowered only the target and did not revoke raw child processes that inherited the same `session_generation`, leaving inherited authority after lock/sign-out. | **Fixed and retested.** `revoke_user` now cascades to every other live `User` principal sharing the revoked generation with its PID/instance preserved; independent sessions and `System` stay valid. New host test `revoke_user_also_revokes_inherited_session_children` passes (49 `nova-security` tests); docs and QEMU identity run updated. |
| Medium M2 | Accounts caller-authorization handlers were host-tested only and had no runtime QEMU coverage. | **Fixed and retested.** The diagnostic `storage_write` probe now receives a test-only `ServiceControl` capability and transferable storage endpoint (only under `storage-write-test`), starts the real accounts service and exercises its live authorization handlers with real identities: bootstrap `negatives=2`, runtime `negatives=6`, all markers checked by `core/test_boot.py`. |
| Low L1 | Residual storage status side channels: `write_denial_status` checked refusal/mode before authorization; some handlers returned `STATUS_NO_DEVICE` before authenticating a missing slot; `VOLUME_ENUMERATE` exposed slot counts. | **Fixed, one low documented.** `write_denial_status` authorizes first; every volume-indexed handler authenticates before mount-mode/refusal/missing-slot checks. Fixed-slot count visibility in legacy `VOLUMES` and `VOLUME_ENUMERATE` remains a recorded Low. |
| Low L2 | Documentation precision: "15 authorization cases" was not mapped to the required categories; "zeroed identity" wording did not match `CallerIdentity::EMPTY`; the `.nexe` log said "trusted PID". | **Fixed.** `SECURITY-BASELINE`, `PROCESS-MODEL`, `SYSCALL-ENTRY`, `STORAGE-ARCHITECTURE`, `FILESYSTEM-EXPANSION-PLAN` and this report map the 15 FS-1 security test categories explicitly, use `CallerIdentity::EMPTY`, and `kernel/src/nexe.rs` now logs `[NEXE] Spawned verified PID` followed by the PID. |

### Pass 2: fresh final independent audit (2026-12-23)

A separate fresh read-only audit pass inspected the actual repository,
candidate and evidence, traced process creation -> IPC -> storage
authorization and reviewed the service boundary. It recorded no Critical or
High findings and the following open items:

| Severity | Finding | Disposition |
| --- | --- | --- |
| Medium M-A | Unauthenticated built-in applications could obtain privileged service endpoints from the service-manager registry, and update/recovery/package/settings handlers did not check caller identity. An unauthenticated app could stop update/recovery/package/display, trigger update/recovery cycles, modify settings or inspect managed service endpoints. | **Fixed and retested.** The registry uses call 48, validates the identity record and applies the System/allowlist policy described in section 1; update, recovery and package require System for privileged operations and settings requires System for `OP_RESET`. `CallerIdentity::is_system_service()` is shared by services. Host tests, the 8-test QEMU boot suite and all 11 runtime scenarios were rerun on the rebuilt candidate; the `ui`, `logging`, `window` and package paths confirm built-in apps still resolve their needed services while privileged operations are denied. |
| Medium M-B | Accounts `BOUND_CALLER`/session state was process-local while live kernel `User` principals survived an accounts service restart, losing the single-session invariant and leaving old session storage authority alive. | **Fixed and retested.** `PrincipalTable::revoke_all_users()` lowers every live `User` principal to `Unauthenticated` with PID/instance preserved; kernel capability teardown invokes it when the last process holding `IdentityAuthority` (object 1) exits, fail-closed on accounts restart, leaving `System`/unauthenticated records unchanged. Host test `revoke_all_users_lowers_every_user_and_keeps_system_and_unauthenticated` passes; the QEMU `storage_write` cleanup fixture binds a standard user and exits, and `core/test_boot.py` verifies the kernel log `[IDENTITY] revoked live user principals after authority exit: 1`. |
| Low L-1 | Legacy `VOLUMES`/`VOLUME_ENUMERATE` keep a fixed five-slot count with hidden zeroed entries. | **Owner-approved (2026-12-26) and documented for FS-1.** See section 12 for bounds, ambiguity, information-disclosure assessment and the additive versioned-enumeration compatibility plan. No existing interface changed. |
| Low L-2 | Accounts `OP_STATUS` is an unauthenticated status probe. | **Owner-approved (2026-12-26) and documented.** It returns readiness and owner-state flags plus signed-in/locked state flags and an account count; it exposes no credentials, password material or account records, grants no authorization, and setup/status flows use it. It remains a Low; restricting it is deferred until a login UI or session owner needs a stricter probe. |
| Low L-3 | Documentation drift: `STORAGE-ARCHITECTURE.md` reported stack 51,856 instead of 51,872/11,975 samples; `PROJECT-STATUS.md` said 48 calls 0-47; this report lacked dedicated application-identity, volume-enumeration and filesystem-boundary sections and misquoted `tools/README.md` lines 52-53 (DMA is on line 54). | **Fixed.** Stack figures, syscall count and the protected-file quote (now lines 52-54) are corrected; sections 11-14 add the dedicated reviews. The owner approved the protected `tools/README.md` correction on 2026-12-26 and it is now applied (`eight` tests with `storage_write` after `storage_probe`, lines 52-54). |
| Low L-4 | Existing documented product limits: FAT32 is not journaled and has no fsck/repair; NovaFS recovery is host fault-sweep tested but has no QEMU multi-boundary crash suite; five-slot volume table; request-driven dead-owner reaping; one accounts session controller; no quotas; CI and physical hardware NOT RUN. | **Documented and dispositioned.** See sections 10 and 13; none blocks FS-1 acceptance within the stated guarantees. |
| Informational I-1 | IPC sender identity was captured when a message was queued; revoking a principal did not retract an already queued in-flight message. | **Closed (2026-12-27 follow-up).** The kernel now resolves the sender's current principal at delivery (`nova_security::principal::delivery_identity`; `deliver_message` in `kernel/src/ipc.rs`) and revalidates every queued handle transfer against the sender's live handle table before installing it. A principal revoked, rebound or lowered while a message is queued is delivered with its current fields (revoked user → `Unauthenticated` with PID/instance preserved); a missing principal or reused process instance fails closed with `STATUS_PEER_DEAD`, and an invalid queued transfer fails with `STATUS_STALE_HANDLE` and installs nothing. Host tests cover the policy and the QEMU `storage_write` fixture covers the real queued-call sequence with a transferred endpoint; see [SECURITY-BASELINE.md](../security/SECURITY-BASELINE.md). |

### Pass 3: pre-commit change-set review (2026-12-26)

Six independent read-only reviewers covered identity, principals, syscall ABI
and IPC; filesystem authorization, volume access and handles; filesystem
implementation; kernel/service integration, teardown and cleanup; tests,
QEMU/runtime evidence and CI; and documentation, decisions and change-set
scope. The lead verified each report against the code and tests. No Critical
finding was reported. The confirmed in-scope findings were fixed, one trial Low
change was reverted after the storage probe showed the existing classification
is intentional, and the candidate was rebuilt and revalidated (section 7):

| Severity | Finding | Disposition |
| --- | --- | --- |
| Medium M-C | `PrincipalTable::bind_user` replaced an existing `User` target with a fresh session generation but left other live `User` principals of the target's previous generation (raw children spawned during the earlier session) bound; the accounts service allows the already-bound process to sign in again, so a second sign-in followed by lock or sign-out could leave a child with user-UID storage access. | **Fixed and retested.** Rebinding a `User` target now lowers every other live `User` principal of the previous session generation to `Unauthenticated` with PID and instance preserved; the new binding, independently bound sessions and `System` stay valid. New host test `rebinding_a_user_parent_lowers_previous_generation_children` passes; `SYSCALL-ENTRY.md`, `PROCESS-MODEL.md`, `STORAGE-ARCHITECTURE.md` and `SECURITY-BASELINE.md` describe the cascade. |
| High H-1 | CI boot jobs call `boot-test --all` without `--timeout`; the harness default was 90 s while the `storage_write` first boot takes about 130-140 s under TCG, so the Windows and Linux boot jobs would time out. Local evidence had used `--timeout 180`. | **Fixed.** `core/test_boot.py` (single-test and suite parsers) and `scripts/windows/Test-NOVA.ps1` now default to 180 s; the rebuilt boot suite and runtime scenarios were rerun with the default timeout. |
| Low L-5 | `write_denial_status` mapped a read grant on a read-only mount to `STATUS_PERMISSION`, so authorized callers (including `System` on FAT12/16) lost the documented `STATUS_NOT_SUPPORTED` refusal or mode status that pre-FS-1 code returned. | **Fixed.** A read-only grant on a write-refusing or read-only volume now falls through to the refusal or mode status; a write request on a writable volume without a write grant remains `STATUS_PERMISSION`. |
| Low L-6 | A writable FAT32 mount failure was always classified `UnsupportedFeature`, including corrupt FAT head or root metadata and invalid writable geometry. | **Reviewed; trial change reverted.** The reported case is intentional: the storage-probe fixture mounts a valid FAT32 volume with FAT mirroring disabled (a read-only feature the writer does not support) and the probe pins `UNSUPPORTED_FEATURE`. A trial classification change made the rebuilt candidate fail the probe (`partition position=4 ... refusal=14`; preserved as `commit-boot-suite-attempt1-reverted-classification`); the change was reverted and every writable FAT32 fallback remains `UNSUPPORTED_FEATURE`. |
| Low L-7 | Documentation drift: `SYSCALL-ENTRY.md` still said calls 17-50; the accounts `IdentityAuthority` slot number and the probe handle-slot comment disagreed; `FAT-VALIDATION.md` cited section 16 instead of 15 and split a list; this report overstated the NovaFS sweep operations and NovaFS paging memory behavior; Q-009 still described a seven-test suite; old `EVIDENCE-INDEX.md` bullets implied current files described superseded candidates. | **Fixed.** Wording corrected; Q-009 now lists eight tests including `storage_write`; current candidate details and counts are updated in sections 7 and 8. |
| Low L-8 | `core/runtime_logs.py` still rejected FAT12/16 extended boot parameters at bytes 36..42 as a non-zero FAT32 size, unlike the fixed Rust parser. | **Fixed.** The host log parser now selects the layout from `BPB_FATSz16` like the Rust parser; new unit test `test_fat16_extended_boot_parameters_are_not_read_as_fat32_geometry` passes. |
| Low L-9 | An explicit early close of the last `IdentityAuthority` handle would not trigger the fail-closed user revocation (only last-holder process teardown does); no current caller closes the handle. | **Documented** as an accepted Low in section 10 and `SECURITY-BASELINE.md`; the path is not reachable with current code. |
| Informational I-2 | Pre-existing service-manager registry early returns leave a transferred endpoint handle installed until service exit. | **Recorded** in section 10 as a pre-existing follow-up; unchanged by FS-1. |

No unresolved Critical, High or Medium finding remains after the three
passes. Pass 1 found M1/M2, pass 2 found M-A/M-B, and pass 3 found M-C and
H-1; each fix is in the rebuilt candidate validated below.

## 7. Validation results

| Check | Result | Evidence |
| --- | --- | --- |
| Host checks (`CARGO_INCREMENTAL=0 sh scripts/unix/run-host-checks.sh`) | **PASS** (exit 0; 2,063 workspace tests across 70 test suites — 35 unit-test binaries and 35 doc-test suites; 174 Python tests with 1 skipped; new `rebinding_a_user_parent_lowers_previous_generation_children` test passed) | `D:\Nova OS logs\final-evidence-identity\commit-host-checks.log` (exit 0 observed; the log is retained without a separate `.exit` file) |
| Devtools tests (`CARGO_INCREMENTAL=0 cargo test --manifest-path devtools/Cargo.toml`) | **PASS** (exit 0; 11 tests) | `D:\Nova OS logs\final-evidence-identity\commit-devtools.log` (exit 0 observed; the log is retained without a separate `.exit` file) |
| Storage-service Clippy (`CARGO_INCREMENTAL=0 cargo clippy -p nova-kernel --features storage-write-test --target x86_64-unknown-none -- -D warnings`) | **PASS** (exit 0) | `D:\Nova OS logs\final-evidence-identity\commit-storage-clippy.log` (exit in `commit-storage-clippy.exit`) |
| Candidate build (`CARGO_INCREMENTAL=0 python core/cli.py build`) | **PASS** (exit 0; rebuilt candidate 21,164,032 bytes) | `D:\Nova OS logs\final-evidence-identity\commit-build.log`; `build/testing/nova-os-uefi-candidate.iso` |
| Full eight-test suite (`python core/cli.py boot-test --all --report-dir ...`, no `--timeout`; default 180 s) | **PASS** (exit 0; all eight tests `passed`; the log records `Timeout: 180 seconds` for all eight tests) | `D:\Nova OS logs\final-evidence-identity\commit-boot-suite.log`; `commit-boot-suite`; `build/testing/nova-os-uefi-candidate.validation.json` |
| Runtime acceptance (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`) | **PASS** (11 scenarios, exit 0 each, `ok: true`, sequential standalone runs on the rebuilt candidate; `install` checks installer completion, installed-disk verification and boot, signed setup spawn, disk-backed setup and application launch, first-run setup completion, account and settings persistence, second boot skipping setup) | `D:\Nova OS logs\final-evidence-identity\commit-acceptance-<scenario>.log`; `commit-acceptance/<scenario>` |
| Repository verification/link/badge/Markdown lint/whitespace | **PASS** (exit 0 each; `nova verify` and `nova links` report 125 tracked Markdown files after staging the new report, badge check 32 badges, Markdown lint 125 files, `git diff --check` clean) | `D:\Nova OS logs\final-evidence-identity\commit-verify.log`, `commit-links.log`, `commit-badges.log`, `commit-markdownlint.log`, `commit-diffcheck.log` (paired `.exit` files) |
| CI | **NOT RUN** | Uncommitted work on `main` at authoring; the Actions run for the pushed commit is checked after push |
| Physical hardware | **NOT RUN** | All checklist items remain open |

Earlier attempt logs (`reaudit-host-checks-attempt1.*` and
`reaudit-storage-write-attempt1.*`) record a fixed compile error and a
rejected diagnostic `--iso` invocation; neither is counted as a validation
pass. The pre-commit attempt-1 rebuild (`d6f3baab...`, 21,164,032 bytes) with
the reverted FAT32 classification trial failed `storage_probe`
(`partition position=4 ... refusal=14`); its logs are preserved as
`commit-boot-suite-attempt1-reverted-classification.*` and are not counted as
a validation pass.

`storage_probe` in the suite reported
`[IPC] Storage probe: volumes=5 dirs=4 reads=10 negative=30` and
`[IPC] Storage probe partitions=8 mounted=5 unrecognized=2 slot_limit=1`.
`storage_write` boot 1 reported the legacy streaming summary
`volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`,
the accounts runtime fixture reported
`[STORAGE-WRITE] accounts bootstrap=pass negatives=2` and
`[STORAGE-WRITE] accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`,
identity negatives 38 with `principal_revoke=pass`, the kernel last-authority
line `[IDENTITY] revoked live user principals after authority exit: 1`, and
`[STORAGE-WRITE] STATS stack=51856 stack_limit=81920 samples=11975
static=43568 static_limit=65536 cache=0 open_files=4 open_dirs=2 reply=7200
partitions=6 volumes=2`. Boot 2 reported
`REBOOT volumes=2 files=2 bytes=73024` with identical volume IDs and an
unchanged disk. The fault boot reported `retained=2 mounted=2 dirty=2` and
`volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=10`
with global flush attempted on volume 0 then volume 1. The `ui` scenario logs
show Files mapped normally with `[FILES] Storage unavailable; showing truthful
empty state.` because apps start unauthenticated.

## 8. Candidate, repository and protected artifacts

- **Candidate ISO:** `build/testing/nova-os-uefi-candidate.iso`, 21,164,032
  bytes, SHA-256
  `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782`, matching
  `build/testing/nova-os-uefi-candidate.iso.sha256`. Manifest
  `build/testing/nova-os-uefi-candidate.json` records commit
  `d51b31d9048b677953151c7c81380d4352c66884`, `source_dirty: true`; validation
  record `build/testing/nova-os-uefi-candidate.validation.json` records all
  eight tests `passed` for this SHA-256.
- **Repository state:** `main` at
  `d51b31d9048b677953151c7c81380d4352c66884` before the D-148 commit. The FS-1
  change set (this report, code, tests, tooling, documentation, and the
  approved protected-file corrections) is committed in one commit on `main`
  under the 2026-12-26 owner authorization recorded as D-148; the manifest's
  `source_dirty: true` reflects the pre-commit build tree. No branch, PR, reset,
  revert, force-push or promotion was used. `Cargo.lock` adds only the two
  internal workspace dependency edges (`nova-filesystem` and `nova-security`
  depend on workspace `nova-syscall`); no external package changed.
- **Prior candidates:** the 2026-12-23 reviewed candidate
  `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8`
  (21,166,080 bytes) is preserved with its checksum, manifest and validation
  record in
  `D:\Nova OS logs\final-evidence-identity\prior-candidate-fc8ef656\`.
  `build/testing/nova-os-uefi-previous.iso` now holds the attempt-1 rebuild
  `d6f3baabf3c76385682b9ee88e48593f7285e39c9952d3eeebb1209b71f5b353`
  (21,164,032 bytes) that carried the reverted FAT32 classification trial
  (`commit-attempt1-candidate.txt`); it is not a validated candidate. Earlier
  candidates `ab8ae041...`, `177465fd...`, `370d9ef4...`, `d3ab72f6...` and
  `97911f2a...` remain historical records in the changelog and evidence
  index.
- **Known-good ISOs (unchanged):**
  `build/known good ISO/nova-os-uefi-working.iso` 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`;
  `build/known good ISO/nova-os-uefi-previous.iso` 4,675,584 bytes, SHA-256
  `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676`.
  Hashes were rechecked after the final rebuild and stored in
  `D:\Nova OS logs\final-evidence-identity\commit-known-good-hashes.txt`.
- **Protected `tools/README.md`:** corrected under the explicit owner approval
  recorded in section 13 (2026-12-26), with only the approved change. Lines
  52-54 now read:
  ``manifest; `boot-test --all` runs the eight sequential QEMU/OVMF tests``,
  ``(`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`,``,
  and `` `block`, `driver`, `dma`) and checks the kernel markers. ...``. The
  wording is preserved; line wrapping after the list was adjusted to keep
  line width. Before this closeout the file said seven tests and omitted
  `storage_write`; the audit record above keeps that earlier state as history.
- **Post-build documentation-only changes:** after the final candidate was
  built and tested, the 2026-12-26 pre-commit review updated documentation and
  evidence text only (this report, status/evidence documents, decision
  register and `tools/README.md`). The candidate ISO, checksum, manifest and
  validation JSON were not changed after that build; `source_dirty: true`
  remains accurate and the candidate is not an exact snapshot of the committed
  tree. The trial FAT32 classification change and its failed probe run are
  preserved separately as attempt 1
  (`commit-boot-suite-attempt1-reverted-classification.*`) and are not counted
  as a validation pass.

## 9. Resource limits and evidence

- **Resource limits met (final state after the 2026-12-26 cleanup):**
  `D:\Nova OS logs` holds 51,607,917 bytes (49.22 MiB) after removing the
  `commit-work` scenario directories and the leftover `nova-boot-*`,
  `nova-iso-config-*` and `nova-nexe-iso-*` temporary directories; only
  `final-evidence-identity`, `nova-dev-keys` and `nova-preserved-isos` remain
  at the top level, under the 100 MB limit. Final evidence is kept under
  `D:\Nova OS logs\final-evidence-identity\` (31,394,816 bytes, 29.94 MiB,
  533 files): build, host checks, devtools, storage-service Clippy, boot suite
  (including the failed attempt 1), all eleven runtime acceptance scenario logs
  and reports, prior candidate `fc8ef656...` with its checksum/manifest/
  validation copies, cleanup log, hashes and the pre-commit validation logs
  (`commit-*.log`, with paired `.exit` files for the build, storage-service
  Clippy, boot suite, runtime scenarios, cleanup and repository checks; the
  host-check, devtools and attempt-1 logs are kept without separate `.exit`
  files).
- **Target trimmed:** `target/` and `devtools/target/` are absent (0 bytes)
  after the final `python core/cli.py clean --include-target` run (exit 0,
  `commit-clean.log`), below the 1.5 GB limit. The command ran only after all
  builds, host checks and QEMU tests finished and preserved the candidate and
  known-good ISOs, checksums, manifests and validation records.
- **Repository state (staged for commit):** `git diff --cached --name-status`
  reports 100 paths: 89 modified (including the protected `tools/README.md`,
  `Cargo.lock` and `core/test_runtime_logs.py`), 3 new Markdown documents
  (`DESKTOP-BACKGROUND-POLICY.md`, `ARCHITECTURE-EXPANSION-ASSESSMENT.md`,
  `FILESYSTEM-EXPANSION-PLAN.md`) and 8 new files (seven Rust source modules
  and this report). They are committed together on `main` under D-148.

## 10. Remaining limits and unresolved items

- No OS-wide application login gate; user-facing apps run unauthenticated until
  a session binds them. Built-in apps can resolve only display, logging,
  settings, package and storage from the registry; storage grants remain
  required for data access, and Files shows its truthful empty state under `ui`.
- Settings `OP_GET`/`OP_SET`/`OP_STATUS` validate caller identity but remain
  available to the unauthenticated built-in Settings app so non-security
  settings persist without login; accounts `OP_STATUS` is an unauthenticated
  readiness/owner-flag probe. Both are owner-approved dispositions
  (2026-12-26); section 13 lists the approved decisions.
- Dead-owner handle reaping is request-driven, not an asynchronous exit
  callback. Accounts has one active session controller; an accounts restart
  revokes all live `User` principals to `Unauthenticated`. There is no per-user
  disk quota.
- Legacy `VOLUMES` and `VOLUME_ENUMERATE` keep fixed slot counts with hidden
  zeroed entries (Low L-1; section 12). FAT12/FAT16 remain read-only; FAT32 is
  not journaled and has no fsck/repair; NovaFS recovery guarantees are
  host-sweep-tested within section 13's boundaries; at this FS-1 closeout no
  foreign filesystem was enabled. Current status: FS-2 has a bounded
  host-tested exFAT library stage; exFAT remains disabled in the registry and
  no foreign filesystem is runtime-enabled (see [EXFAT-DESIGN.md](../filesystems/EXFAT-DESIGN.md)).
- Informational (later closed): at this pass revocation did not retract an
  already queued in-flight IPC message; receivers authorized at dispatch from
  the captured identity. The 2026-12-27 follow-up resolves the sender's current
  principal and revalidates queued handle transfers at delivery (see the I-1
  row in section 15).
- Low (not reachable with current code): the fail-closed last-holder
  revocation runs on process teardown of the last `IdentityAuthority` holder.
  An explicit early close of that handle would not trigger it; no current
  caller closes the handle, and future code that closes it early must add the
  same fail-closed revocation.
- Informational (pre-existing, unchanged by FS-1): the service-manager
  registry handler does not close a transferred endpoint argument on early
  malformed-request returns, so the handle stays installed until the service
  exits. This availability-only path exists at `HEAD` as well and is recorded
  for a follow-up fix.
- Physical hardware remains **NOT RUN**. CI has not run for this tree at
  authoring; the Actions run for the pushed commit is checked after push. The
  candidate is unpromoted.

## 11. Application identity and authentication review

- **Launch path:** built-in user-facing apps are launched by the supervisor
  through `SYS_SERVICE_START` using the kernel application path
  (`spawn_app_with_stack`), not the trusted-service path. Signed `.nexe`
  applications launched through `SYS_NEXE_SPAWN` also use parent-derived
  principals. Signature verification proves code integrity only; it never
  grants `System`.
- **Principal establishment:** kernel process creation assigns `System` only
  to kernel-trusted services and root images, `Unauthenticated` to raw
  children of `System` or `Unauthenticated` parents, and inherits a bound
  `User` parent's account fields with a fresh process instance to its raw or
  signed children. Built-in apps launched by the System supervisor inherit no
  `User` session; they run as `Unauthenticated` (`role=None`) and cannot
  impersonate another user. The neutral session is a System service, so an
  app launched by the supervisor is not a child of a bound user session; it
  cannot become `User` without valid account credentials through accounts
  operations.
- **Storage behavior without a session:** storage authenticates every request
  through call 48 and fails closed (`STATUS_PERMISSION`) for
  `Unauthenticated` callers; no fixed-credential shortcut exists. Built-in
  Files therefore shows its truthful empty state
  (`[FILES] Storage unavailable; showing truthful empty state.`), and other
  built-in apps cannot read or write user or system volumes. The registry
  allows apps to resolve storage only so the storage service itself can answer
  and enforce authorization.
- **System-launched vs user-launched:** System services (for example,
  `supervisor`, `storage`, `accounts`, `settings`, `package`, `update`,
  `recovery`, `service-manager`, `setup`, `installer` and the diagnostic
  probes) carry valid `System` service identities from the kernel; raw or signed children of
  a bound `User` carry inherited user fields and a distinct instance token.
  Applications launched as built-in apps never receive `System`, block,
  service-control or identity-authority handles.
- **Settings exception and consistency:** the built-in Settings app has no
  authenticated user session; under the owner's no-OS-wide-login-gate
  constraint it intentionally calls settings `OP_GET`/`OP_SET`/`OP_STATUS`
  for non-security settings (verified by the persisted runtime log level in
  the `ui` and `logging` acceptance scenarios). It cannot call `OP_RESET`
  (System-only), stop or mutate packages, trigger update/recovery cycles or
  stop services. This is an explicit owner decision (section 13), not an
  implicit privilege: if per-application settings authorization is wanted
  later, bind the Settings app to a user session or add a capability grant
  without introducing an OS-wide login gate.
- **Conclusion:** process-principal establishment, inheritance and storage
  default-deny are secure and internally consistent on the rebuilt candidate;
  no OS-wide application login gate exists or is required by FS-1.

## 12. Volume enumeration assessment

- **Legacy interfaces:** `STORAGE_OP_VOLUMES` returns `reply.count` equal to
  the current mounted-slot count (0 to 5) inside a fixed five-entry array with
  unused entries zeroed; `STORAGE_OP_VOLUME_ENUMERATE` returns the mounted and
  tombstone entries first, then appends non-slot partitions for authorized
  administrators while the five-entry capacity remains. The underlying volume
  table is fixed at five slots and the installer layout has
  five partitions; no valid granted volume can become inaccessible because
  every granted volume keeps its stable slot index and access through
  `VOLUME_RECORD` and file/directory operations regardless of enumeration.
- **Ambiguity and bounds:** an authorized caller can infer that the slot table
  has a fixed five-entry array with the current mounted count in `reply.count` (a documented Low); a zeroed entry is indistinguishable
  from an empty or unauthorized slot. This does not leak volume contents,
  labels, identities or grants, and unauthorized callers are denied before
  mount-mode or slot checks. Requests are bounded to the fixed record and
  reply sizes; invalid or stale handles and malformed requests fail closed.
  Administrators use admin-only `PARTITION_ENUMERATE` for the full discovered
  partition map with distinct unrecognized, disabled, mount-failed,
  duplicate-rejected, corrupt and `slot_limit` states; the storage probe
  confirms `partitions=8 mounted=5 unrecognized=2 slot_limit=1`.
- **Compatibility decision:** this is an acceptable FS-1 Low and no legacy
  interface was changed. The future compatibility plan is an additive
  versioned enumeration opcode (new opcode/version, old layouts unchanged)
  that returns explicit per-caller visible entries and distinct
  empty/unavailable/refused states with no fixed slot count, plus a larger
  volume table if FS-2 or later work needs more mounts. No FS-2 filesystem
  expansion was started.

## 13. Filesystem support boundaries, crash consistency and owner decisions

- **Supported stack:** GPT validation, bounded partition views, FAT12/FAT16
  read-only, FAT32 read/write, and NovaFS read/write (the writable backup
  filesystem on slot 1) behind the authenticated storage service. Unsupported
  or disabled formats and corrupt volumes are classified visibly and never
  mounted or modified; `storage_write` verifies six partition states (live
  read-write, unmounted, unrecognized, disabled, mount-failed, corrupt-NovaFS
  damaged) and duplicate volume IDs are rejected fail-closed.
- **FAT32 limits:** FAT32 is not journaled and has no fsck/repair. A torn or
  interrupted metadata update can leave orphaned clusters or mixed rename
  names; the `storage_write` `blkdebug` flush-fault boot verifies failed
  mutations and flushes leave both mounts dirty and mounted, refuse clean and
  forced unmount, retain data and report I/O errors truthfully. Full
  dirty-mount repair is not implemented.
- **NovaFS crash guarantees:** recovery mounts read-write, passes verify/fsck,
  and recovers either the previous complete snapshot or the complete new
  snapshot after a simulated crash; host fault-injection sweeps cover create,
  mkdir, extend, rewrite, 10 KB write, truncate, delete, rename and `fsync`
  boundaries. A multi-boundary QEMU crash suite for NovaFS is not present and remains a
  future testing item; QEMU flush-fault behavior is the documented boundary.
- **Resource budgets:** measured under `storage_write`: stack 51,872 of 81,920
  bytes (11,975 samples), static 43,568 of 65,536 bytes, directory cache 0,
  open files/directories peak 4/2, largest reply 7,200 bytes, no heap, six
  partitions and two volumes; the 20-page stack margin is 30,048 bytes.
- **Directory continuation and validation:** FAT32 71-entry and NovaFS
  16-entry directories paginate completely; legacy `LIST_DIR` and
  `LIST_DIR_V2` reject stale/forged/foreign/replayed continuation cookies;
  `max_entries=0` is rejected. FAT12/16/32 boot-sector/BPB validation remains
  covered by the host tests, including the expanded FAT12/FAT16
  extended-boot-parameter rule (bytes 36..42 are accepted for a non-zero
  16-bit FAT size).
- **Owner decisions (approved 2026-12-26):** all four closeout decisions are
  final owner approvals. (1) The no-OS-wide-login-gate design is retained:
  unauthenticated applications may use ordinary, non-security Settings
  operations (`OP_GET`, `OP_SET`, `OP_STATUS`), security-sensitive operations
  stay protected, and per-application session binding is a separate future
  item. (2) The five-slot legacy enumeration limit is accepted as a documented
  Low; the existing ABI is preserved and any future expansion uses an additive,
  versioned enumeration interface. (3) Accounts `OP_STATUS` is accepted as an
  unauthenticated readiness and owner-state probe; it discloses no credentials
  and grants no authorization. (4) The protected `tools/README.md` correction
  is approved and applied: the boot-test count says eight and `storage_write`
  follows `storage_probe` in the list at lines 52-54. These owner approvals and
  revisions are recorded in the decision register as D-147. The owner
  assignment of 2026-12-26 then authorized the reviewed FS-1 commit and normal
  push after the acceptance gates (decision D-148); candidate promotion, FS-2
  and unrelated work stay unauthorized.

## 14. Documentation consistency and protected file

- Active docs and this report agree on ABI `0x0410`, 52 syscalls (0-51),
  `CallerIdentity` 72 bytes, model/tests and candidate values where updated.
  Historical rows remain labeled as history.
- `tools/README.md` is corrected under the owner approval of 2026-12-26. Its
  lines 52-54 now say `boot-test --all` runs the eight sequential QEMU/OVMF
  tests and list `normal`, `storage_probe`, `storage_write`, `exception`,
  `page_fault`, `block`, `driver`, `dma`. Only the approved words changed;
  the wording is preserved and line wrapping after the list was adjusted to
  keep line width. The earlier report misquote of lines 52-53 (DMA is on line
  54) is corrected in the audit record.
- Owner-approved dispositions are recorded in this report (sections 13-15),
  `PROJECT-STATUS.md`, `CHANGELOG.md`, `SECURITY-BASELINE.md`,
  `EVIDENCE-INDEX.md` and the decision register D-147 and D-148; the 2026-12-26
  documentation-only closeout checks are logged as `closeout-*.log` and the
  pre-commit review checks as `commit-*.log` under
  `D:\Nova OS logs\final-evidence-identity\`.
- Validation labels distinguish implemented, host-tested, QEMU-tested,
  runtime-acceptance-tested, CI-tested (NOT RUN), physical-hardware-tested
  (NOT RUN) and planned/deferred.

## 15. Criterion verdict

All FS-1 completion criteria are met on the final tree at
`d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true` at build) for
the D-148 commit on `main`; the candidate remains unpromoted. The criteria and
their observed results are:

- **Implementation:** kernel process principals, additive calls 48-51,
  accounts caller/session authorization, runtime per-user storage
  authorization, dead-owner handle reaping, side-channel ordering fixes and
  parent-derived application launch are implemented with ABI `0x0410`,
  `ABI_RECORD_VERSION = 1` and fixed layouts 0-47 unchanged. Pre-commit review
  fixes add the `bind_user` previous-generation cascade (M-C), precise
  read-only-grant write denial status (L-5), a 180 s boot-harness default
  timeout (H-1) and the FAT12/16-aware Python FAT layout parser (L-8).
- **Security tests:** the 15 FS-1 security test categories are mapped to host
  tests and the real QEMU runtime path in section 5; the rebuilt `storage_write`
  run passed the identity suite (`negatives=38 principal_revoke=pass`) and the
  accounts runtime fixture (`negatives=2` bootstrap, `negatives=6` runtime).
- **Independent audit:** three separate independent passes completed. Pass 1
  (implementation audit) found M1 (inherited-session cascade revocation) and
  M2 (accounts runtime coverage); both were fixed and retested. Pass 2 (fresh
  final independent audit on 2026-12-23) found no Critical or High findings and
  Medium M-A (registry/privileged-service authorization) and M-B (accounts
  restart session survival); both were fixed and retested. Pass 3 (pre-commit
  change-set review on 2026-12-26, six read-only reviewers) found Medium M-C
  (`bind_user` rebinding left previous-generation children bound) and High H-1
  (the CI boot timeout would expire in `storage_write`); both were fixed and
  retested. Low L-5, L-7 and L-8 were fixed; the L-6 trial change was reverted
  because the probe pins the existing `UNSUPPORTED_FEATURE` classification;
  L-9 is an accepted Low and I-2 a pre-existing informational follow-up. L-1
  (fixed legacy slot counts), L-2 (accounts `OP_STATUS`), L-3 (documentation
  drift, fixed) and L-4 (existing product limits) are documented and
  dispositioned; I-1 (in-flight IPC message not retracted on revocation) is
  recorded with no bypass found.
- **Host validation:** PASS — `commit-host-checks.log` exit 0 with 2,063
  workspace tests across 70 test suites (35 unit-test binaries and 35 doc-test
  suites) and 0 failed, 11 devtools tests (`commit-devtools.log`), 174 Python
  tests (1 skipped), formatting, host/freestanding and five kernel-feature
  Clippy configurations; `commit-storage-clippy.log` exit 0; `verify`, `links`,
  `badges --check`, markdownlint and `git diff --check` exit 0
  (`commit-verify.log`, `commit-links.log`, `commit-badges.log`,
  `commit-markdownlint.log`, `commit-diffcheck.log`).
- **QEMU boot validation:** PASS — all eight sequential boot tests with the
  default 180 s timeout on candidate
  `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782`
  (`commit-boot-suite`, `build/testing/nova-os-uefi-candidate.validation.json`).
- **Runtime acceptance:** PASS — all eleven scenarios on the same candidate
  (`commit-acceptance-*.log`, `commit-acceptance/`), including the fresh
  complete `install` run and the `boot-switch` run in section 7.
- **Documentation and resources:** docs updated with honest labels and limits;
  protected `tools/README.md` is corrected under the explicit owner approval of
  2026-12-26 (eight tests; `storage_write` after `storage_probe`), `Cargo.lock`
  changed only by the two internal workspace edges, known-good hashes are
  unchanged, `D:\Nova OS logs` is below 100 MB and `target` is absent (0 bytes,
  <1.5 GB) after final cleanup. Documentation and evidence text were updated
  after the candidate build; the candidate remains `source_dirty: true` and is
  not an exact snapshot of the committed tree.
- **Not run:** CI is **NOT RUN** for this uncommitted tree and
  physical-hardware validation is **NOT RUN**; remaining product limits are
  listed in section 10.

**Formal recommendation: `FS-1 COMPLETE, READY FOR COMMIT ON MAIN`.** This
recommendation covers the rebuilt local candidate and the reviewed change set.
The owner approved all four closeout decisions on 2026-12-26 (section 13) and
authorized the reviewed commit and normal push (D-148); the recorded Low and
Informational dispositions are accepted, and no Critical, High or Medium finding
is open. CI and physical hardware remain **NOT RUN** at authoring. Promotion
still needs a separate owner-approved step; nothing in this review authorizes
promotion or FS-2.

## Post-acceptance note (2026-12-27)

The historical record above is unchanged. After this report, the reviewed FS-1
change set was committed on `main` as `f1471a05896a6a9769a3613645355e78ae8d01c6`
and pushed; GitHub Actions run `52036619416` passed all six jobs. L-9, recorded
here as an accepted Low, was later fixed as directed by the 2026-12-27 owner
assignment (decision D-149): explicit close of the last `IdentityAuthority`
handle now revokes all live `User` principals and the `storage_write` marker is
`[IDENTITY] revoked live user principals after authority handle close: 1`.
Informational I-2 was also fixed: the service-manager closes all transferred
registry handles on every exit path, with unit tests in
`crates/service-manager/src/handles.rs`. Follow-up commit `a4e6d0e` adds a
bounded storage-discovery retry that fixes the `boot-switch` startup race. The
final clean candidate `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e`
(21,870,592 bytes) built from `0cd8bad` with `source_dirty: false` passed the
eight boot tests and all eleven runtime acceptance scenarios; GitHub Actions
run `52147126646` for `0cd8bad` passed all six jobs. The earlier candidate
`008f84a4...` built from `a4e6d0e` is preserved as `nova-os-uefi-previous.iso`. The queued-IPC revocation window (I-1) is closed by the
2026-12-27 follow-up (delivery-time identity refresh and queued-transfer
revalidation). The pre-desktop gate remains unmet (FS-2 and the D-144 storage
drivers are not implemented); physical hardware remains **NOT RUN**.
