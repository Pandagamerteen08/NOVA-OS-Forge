# NOVA OS Pre-Desktop Milestone Plan and Decision Register

**Status:** Approved by owner on 2026-12-17. Implementation proceeds in the
approved dependency sequence. **Progress note (2026-12-30, acceptance harness
hardening, logging shutdown wait and install rerun):** The host-side harness
(`core/runtime_acceptance.py`) now waits for the flushed session runtime-log
record on the live FAT image instead of stopping QEMU after a fixed sleep, fails
fast with diagnostics when QEMU exits before required markers, and writes an
install failure report before cleanup (`core/test_runtime_acceptance.py`, 11
passing tests; full Python suite 185 tests, 1 skipped; local
`python core/cli.py build` is **NOT RUN** for this host-side change because it
would replace the candidate ISO, and CI runs it on the pushed commit). On candidate
`8318696b...` the `logging` scenario passed with the disk-backed wait
(final rerun after audit fixes),
`install` passed alone (all checks PASS, matching ISO SHA-256), and
`python core/cli.py boot-test --all` passed all eight tests at the default
180 s timeout when run alone (the rerun validation record names `3875e1e` with
`source_dirty: true` because the harness and documentation edits were
uncommitted; the manifest and ISO remain `99c7d39` / `8318696b...`, unchanged
and unpromoted). The D-144 storage-hardware order, FS-2/exFAT runtime,
NTFS/ext, package install/remove/update/rollback transactions,
accessibility/TTS/high contrast/scaling and localization runtime, a separately
bootable recovery environment, and production signing-key separation and
revocation remain open; synchronous IPC clients outside the runtime-log and
registry paths still treat `STATUS_BUSY` as a plain error. The pre-desktop
acceptance gate is **not yet met**. **Historical progress note (2026-12-30,
runtime logging STATUS_BUSY follow-up; superseded by the note above):** Commit
`99c7d39` completes the intermittent
missing runtime-log fix started in `de50572`: the first-run setup service and
Terminal now retry `STATUS_BUSY` for the registry lookup and runtime-log call
through `nova_syscall::ipc_call_retry_busy`, and resolve the logging endpoint
with 64 attempts. A single-pending-sender IPC endpoint returns `STATUS_BUSY`
without delivery to a concurrent caller. Host tests in `nova-syscall` and the
`storage_write` fixture markers (`queued ipc call-busy=pass`,
`queued ipc call-retry=pass`) cover the retry policy. The clean candidate
`8318696b4843eb1f13d588b0268ac3db11f269547bcdba05131ce2767abd49b8`
(21,975,040 bytes) built from `99c7d39` passed the eight boot tests with
`--timeout 300` (three local default-timeout `storage_write` boot1 timeouts
are recorded; the CI QEMU jobs and standalone `storage_write` passed at the
default timeout) and the runtime acceptance scenarios (details in the
changelog). The D-144 storage-hardware order, FS-2/exFAT runtime, NTFS/ext,
package transactions, accessibility/localization runtime, a separately
bootable recovery environment and production signing-key separation remain
open; the pre-desktop acceptance gate is **not yet met**. **Historical progress
note (2026-12-29, runtime logging STATUS_BUSY fix; superseded by the 2026-12-30
note above):** Commit `de50572` fixes the intermittent missing first
application runtime-log record. A single-pending-sender IPC endpoint returns
`STATUS_BUSY` without delivery to a concurrent caller; the runtime-log and
registry clients now retry only that status through
`nova_syscall::ipc_call_retry_busy` (bounded to 200 yields), with host tests
in `nova-syscall` and deterministic `storage_write` fixture markers
(`queued ipc call-busy=pass`, `queued ipc call-retry=pass`). The clean
candidate `34e8ef39344a4d5a6bca19ca585478fd7b2258b0a097aaf4546fb8678f1cbe1e`
built from `de50572` passed all eight boot tests, three consecutive `ui` runs
and the non-install runtime scenarios; `install` PASS (`ok: true`, every
check PASS). The D-144 storage-hardware order, FS-2/exFAT runtime,
NTFS/ext, package transactions, accessibility/localization runtime, a
separately bootable recovery environment and production signing-key
separation remain open; the pre-desktop acceptance gate is **not yet met**.
**Historical progress note (2026-12-27, I-1 closure follow-up; superseded by
the 2026-12-29 note above):** FS-1 is committed on `main` as
`f1471a05896a6a9769a3613645355e78ae8d01c6` (2026-12-26); GitHub Actions run
`52036619416` passed all six jobs for that commit. FS-1 added bounded runtime
FAT32 and NovaFS read/write behind the authenticated storage service, kernel
process principals and additive calls 48-51. The later FS-1 follow-ups L-9
(explicit last-`IdentityAuthority` handle close revokes live user principals
fail-closed) and I-2 (the service manager closes every transferred registry
handle on every exit path) are fixed in commits `bcee31b`, `5f0319a` and
`a4e6d0e` (the last adds a bounded storage-discovery retry that fixes the
`boot-switch` startup race) with tests. Commit `07e4c1b` closes I-1: the
kernel resolves the sender's current principal at IPC delivery
(`nova_security::principal::delivery_identity`) and revalidates every queued
handle transfer against the sender's live handle table before installing it,
so a principal revoked, rebound or lowered while a message was queued cannot
exercise its earlier authority. Host tests in `nova-security` and a test-only
helper service exercised by the QEMU `storage_write` fixture cover the queued
call with a transferred endpoint. The same commit extracts the
`find_writable_volume` retry bounds into the host-tested `DiscoveryRetry`
state machine in `crates/service-manager/src/discovery.rs` (five tests) and
fixes the storage-architecture alt text and pull-request template wording.
The `07e4c1b` candidate `bebbec0c...` (21,901,312 bytes) passed all eight boot
tests and all eleven runtime acceptance scenarios; its validation record
already names the clean `07e4c1b` source; the follow-up clean rebuild from the
ixture-and-FS-2 commit records `source_dirty: false` once the boot suite and
runtime acceptance finish (final hash in the changelog and candidate
validation record). The prior candidate `76b390a2...` is archived under
`D:/Nova OS logs/nova-preserved-isos` before the rebuild. The queued-IPC
fixture uses a kernel-observable gate (the probe polls the endpoint and
observes `STATUS_BUSY` before revocation) instead of scheduler yields for
ordering; after a probe timeout it yields once for fairness. The
`STATUS_PEER_DEAD` and `STATUS_STALE_HANDLE` kernel rejection paths stay
labelled as defense-in-depth with portable policy tests. FS-2 (exFAT) has its first
bounded stage: [EXFAT-DESIGN.md](../filesystems/EXFAT-DESIGN.md),
`nova_storage::exfat` boot validation and `nova_filesystem::exfat` bounded
root-directory reader/writer with host tests; exFAT stays disabled in the
format registry and is not mountable at runtime. The D-144 storage-hardware
order (VirtIO block, AHCI, NVMe, USB mass storage) remains unimplemented, and
accessibility/localization runtime, package transactions, a separately
bootable recovery environment and production signing-key separation remain
open; therefore the pre-desktop acceptance gate is **not yet met**. The rest
of this note is the historical 2026-12-20 progress record.
**Historical progress note (2026-12-20):** Limine A/B boot-entry switching between two separate kernel
files on the ESP, with service-level rollback, is implemented and verified in
QEMU/OVMF. Installed systems receive a generated two-entry Limine configuration on the ESP
(`/NOVA OS` → `/boot/limine/nova-kernel`, `/NOVA OS Slot B` →
`/boot/limine/nova-kernel-b`) and both kernel files; the production ISO keeps
its single-entry configuration. The update service switches `default_entry`
to the candidate slot only after staged files verify, keeps it after a healthy
boot and restores the previous entry on rollback; recovery keeps the entry
aligned with the repaired or restored slot; the kernel detects the booted slot
from the Limine executable-file request and prefers `/slots/a` or `/slots/b`
for disk-backed `.nexe` loads. The clean candidate ISO `f78e70ae…` built from commit `8663b9d` passed the
seven-test boot suite and the `update`, `recovery`, `boot-switch` and
`install` runtime acceptance scenarios on the same ISO; the other runtime scenarios
(`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were last
verified on candidate ISO `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c`
and were not re-run for this change set. The new `boot-switch` scenario boots
a disk-only OVMF ESP through stage → slot B kernel (`[BOOT] Boot slot: B`) →
healthy slot B → idle slot B, then repeats with a failed candidate to observe
slot B candidate failure, rollback restoring the slot A entry and the next
idle boot on the slot A kernel, with user data preserved. The `install`
scenario drives the native installer by keyboard through target selection and
typed `INSTALL`, writes and verifies 40 payload files on the ESP, SystemA and
SystemB (including the generated A/B configuration and the slot B kernel
copy), writes the GPT and formats ESP, Recovery and Data, boots the installed
disk alone under OVMF through the slot A kernel, completes first-run setup
(account creation and persisted settings) and confirms a second boot skips
setup. The kernel verifies and launches signed `.nexe` containers from the
installed FAT32 partition (`setup.nexe` and disk-backed applications) with the
embedded development trust root; a present but tampered disk container is
rejected without fallback to the embedded copy. Earlier findings still apply:
ATA command timeouts are time-based (IDENTIFY 5 s, PIO read/write 10 s, CACHE
FLUSH 15 s); the ring-3 service manager starts its optional boot services from
the validated dependency graph (`services=10 boot=9`) with bounded restart;
and the device catalog reports only legacy-IDE ATA as a validated storage
driver (AHCI, NVMe and other mass-storage controllers are reported as
unsupported). Limine has no boot-attempt counter or fallback entry, so a
candidate kernel that fails before the update service runs still needs the
boot menu or recovery to select the previous slot; service-level failure and
health rollback works automatically. Both installed kernel files are copies of
the source ISO kernel, and update bundles stage only files under
`/slots/<slot>` (bounded to 8 files and a 16 KiB pool), so delivering a
different kernel image through updates is not implemented yet; slot-preferred
`.nexe` lookup under `/slots/<slot>` is implemented but not yet exercised by a
runtime scenario. Still unfinished or **NOT VERIFIED**:
package install/remove/rollback, a separately bootable recovery environment,
account login/session gating, accessibility service/TTS/scaling/localization,
runtime IPv6/NDP/SLAAC, AHCI/NVMe drivers, production/development key
separation beyond the development root, revocation, Secure Boot/TPM/IOMMU
enforcement, physical hardware validation and the desktop shell. See
[Section 8](#8-pre-desktop-completion-inventory-2026-12-19) for the
requirement inventory. The milestone is not complete and desktop development
has not begun.
**Date:** 2026-12-17.
**Baseline:** `c05cc8f3e9ab71d34cd3aeb95b2ec3af5b92b907` on `origin/main`
(the automatic badge refresh after `80f7844`, the capability/IPC/read-only
storage milestone). The earlier capability candidate was 26,587,136 bytes,
SHA-256 `acef814c9f918d64003daef98e7d454121ad847bc3972bb22a6af52a606a2a55`,
built from `68f3677` with `source_dirty: true`; the current clean stabilization
candidate is recorded in [PROJECT-STATUS.md](../../PROJECT-STATUS.md). Both
known-good ISOs are unchanged and unpromoted.

**Phase 0 CI finding:** run `50127287541` for `80f7844` completed with
conclusion `failure`. Jobs `host_linux`, `host_windows`, `qemu_linux` and
`qemu_windows` succeeded. The advisory FreeBSD tooling job failed with
annotation `ssh exited with code 1` inside `vmactions/freebsd-vm@v1`, and the
macOS host job was cancelled. Local Linux/Windows-equivalent checks, including
all 1,255 workspace tests, 113 Python tests, all Clippy configurations and the
then-defined six-entry QEMU suite, passed for the same code. That 2026-12-17
finding was later resolved by the 2026-12-18 FreeBSD VM repair: the job sets
the synced workspace as a Git safe directory, logs and verifies the checked-out
commit, repeats the Python tooling/repository checks, and is a blocking
required job after verified success. The failure was not hidden or called a
pass.

**Stabilization status (2026-12-17):** the owner-approved stabilization work is
committed at `606de54701898a11af4f5f0883afc753a04b5429`. The clean candidate
ISO at the 2026-12-17 migration baseline was 10,110,976 bytes, SHA-256
`c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`
(`source_dirty: false`) and passed all seven sequential QEMU tests. The
production ISO has one auto-booting
`NOVA OS` Limine entry (`timeout: 0`) and the normal kernel only; diagnostic
tests build isolated temporary images outside the repository. The production
supervisor starts the native startup overlay and trusted storage service,
queries real storage state over IPC (no-device is reported and never blocks
boot), and never launches the storage probe; the probe is an isolated
`storage_probe` diagnostic test with a disposable eight-partition FAT disk. The
startup overlay uses dirty-band updates for progress changes, keeps full frames
for initial, error and completed states, and holds the completed frame for
about 1.0 s (reduced from 1.5 s). The original NOVA startup WAV is packaged in
the ISO at `/assets/audio/startup/startup-chime.wav`, disabled by default; only
the host-testable `nova-audio` core exists, so audible HDA playback is not
implemented or validated. The QEMU suite defines seven tests: `normal`,
`storage_probe`, `exception`, `page_fault`, `block`, `driver` and `dma`. See
[BOOT-PLAN](../boot/BOOT-PLAN.md) for measured QEMU TCG timings and
[ISO-CONTENTS](ISO-CONTENTS.md) for the ISO allowlist. CI results for the
pushed stabilization commit are checked in GitHub Actions and recorded in
[PROJECT-STATUS.md](../../PROJECT-STATUS.md).

**Scope boundary:** this plan covers every pre-desktop system approved in the
owner interview. It stops immediately before the desktop environment. The
desktop shell, top bar/taskbar, panels, launcher, workspaces and final desktop
layout or theme are excluded.

## 1. Consolidated decision register

Each row records the question, the owner's answer and accepted decision, its
technical implications, dependencies, effect on existing decisions, and the
required implementation and tests. Decisions marked **provisional** retain a
working name or an unresolved product input.

### 1.1 Startup experience (Section A)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| A-01 | Startup source location? → Root `startup/` → Create a dedicated root startup component. | New top-level directory approved. | None. | Adds to D-092 and Q-010 move map. | Create `startup/` with real source only; update layout docs and build paths. |
| A-02 | Code organization? → App wrapper plus testable core → `startup/` ring-3 entry plus host-testable `crates/startup`. | Shared state, progress and screen logic testable on host. | A-01. | Follows Terminal core/wrapper pattern. | Host tests for startup states, failures and accessibility text; QEMU integration tests. |
| A-03 | Startup role and handoff? → Separate ring-3 app; supervisor orchestrates → Supervisor starts startup and required services, startup renders progress and exits; supervisor starts login, setup or session. | Startup gets no service-control authority. Supervisor owns transition. | Supervisor, service manager, session handoff. | Refines D-087. | Verify startup stays during service bring-up, exits cleanly and cannot start privileged services itself. |
| A-04 | Startup timing and progress source? → Runs during service startup; stage text, progress bar and summary; real supervisor/service-manager state over IPC. | No fake percentages. Unknown phases are indeterminate. Text state feeds accessibility. | Service manager status protocol. | Extends D-087. | Integration test with slow, failed and absent optional services. |
| A-05 | Hardware/device summary? → User-level summary with optional details → Show display, storage, input, network and audio as ready, absent or failed from real detection. | No false ready state; details come from device manager. | Device manager, service manager. | Aligns D-007 and D-071. | Tests for present, absent and failed devices; no fabricated status. |
| A-06 | Required service failure? → Clear error screen with Retry, Recovery/Safe mode, Diagnostics and safe Continue; noncritical failures warn. | Startup remains responsive; error names failed component and cause. | Service manager health, recovery mode. | Refines D-027 to D-029. | Fault-injection tests for critical and optional failures. |
| A-07 | Slow startup? → "Still starting" after 25 seconds; keep waiting, offer details, retry and recovery; never auto-reboot. | Timeout is advisory, not automatic destructive action. | B-01 timing, A-06. | New policy. | Timer-driven QEMU/host test with delayed service. |
| A-08 | Failed/interrupted boot? → Record attempt and offer recovery → Next boot offers Safe mode, Recovery and Retry after one failure; recovery becomes default after two, normal still selectable. | Needs persistent boot-attempt marker; no automatic boot loop. | Writable storage, boot recovery service. | Extends D-016, D-036. | Disposable-disk tests for power loss, repeated failure and marker clearing after healthy boot. |
| A-09 | Startup modes? → Shared engine with normal, installer, first-run, recovery, safe and diagnostic variants. | One accessible startup toolkit; mode chooses stages and actions. | Boot mode selection, UI toolkit. | New policy. | Render and failure tests for every mode; no desktop shell. |
| A-10 | Login and transition? → Login when accounts require sign-in; passwordless single account only by explicit opt-in; supervisor-owned handoff with brief fade/clear. | No implicit passwordless default; startup cannot bypass authentication. | Accounts service, session service, display fade. | Aligns D-030. | QEMU tests for sign-in, lock/resume and setup-to-session handoff. |
| A-11 | Branding and motion? → Working `NOVA OS` name and neutral geometric mark; subtle pulse/line motion with static reduced-motion variant; future commissioned animation assets belong in `assets/startup/`. | Final branding remains open. Motion preference honored globally. | Theme tokens, accessibility settings. | Keeps Q-001 open; aligns D-038 to D-040. | Capture actual startup frames; test static mode and contrast. |
| A-12 | Startup sound? → Optional startup chime, off by default, prebuilt compact PCM/WAV asset at canonical path `/assets/audio/startup/startup-chime.wav` on every ISO and installed system; no generator script in `assets/`. Updated by owner-approved stabilization (2026-12-17): original NOVA warm 2.0 s, 48 kHz stereo PCM16 chime, not the earlier two-note/1.5 s sketch and no Windows XP melody or branding. | Sound plays only when enabled and audio is ready; always paired with a visual cue; failure never blocks boot. Settings policy and disabled-by-default state are preserved. | Audio service, HDA playback, ISO asset layout. | Supersedes earlier two-note sketch; aligns D-076 and D-079. | Verify asset hash, level/format, config toggle, QEMU actual playback counters and mute path; playback is NOT RUN until an audio service exists. |
| A-13 | Startup speed and feel? → Polished Zorin-style graphical boot feel, NOVA identity; first startup screen within 1 s of supervisor handoff and usable session within 15 s in QEMU. | Kernel self-tests do not count as product startup. Do not copy Zorin assets. Current measured stabilization run on this TCG host reached the Terminal prompt 20.6 s after QEMU launch (14.6 s after kernel entry, with kernel self-tests and full ECAM checks dominating); the target is not yet met on this host. | Supervisor timing, service startup order. | New measurable target. | Measure timestamps in QEMU logs; fail when targets regress. |
| A-14 | Startup accessibility? → Baseline now: readable contrast, keyboard-only recovery/error navigation, reduced motion, optional sound with visual cue, screen-reader-ready text model. | Accessibility is part of startup components, not an add-on. | Shared UI/accessibility layer. | Confirms D-040. | Keyboard-only QEMU run; semantic-tree fixture tests; contrast checks. |

### 1.2 Boot and system startup (Section B)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| B-01 | Installed boot model? → Limine loads the kernel file from installed disk; trusted loader starts signed `.nexe` files from storage. | UEFI x86-64 and Limine only. Kernel images and Limine config live on the FAT32 ESP because Limine reads FAT; signed system payloads live in native filesystem slots. ISO keeps an embedded installer runtime. | Storage format, trusted loader, UEFI layout. | Supersedes D-093 deferral; keeps D-004. | Install-to-disk test: reboot from installed disk loads kernel and signed service manager/storage/startup `.nexe`. |
| B-02 | Firmware support? → UEFI x86-64 with Limine only; legacy BIOS deferred. | One boot chain and partition scheme. | Firmware/boot tests. | Confirms D-003 and D-004. | QEMU/OVMF boot on all media; docs label legacy BIOS unsupported. |
| B-03 | Boot menu behavior? → Auto-boot immediately; show Limine menu only on key press or failed boot; keep modes reachable. | Implemented for the current single-entry production ISO with Limine `timeout: 0` and `default_entry: 1`; key-triggered and post-failure menus remain future mode work. | Limine configuration, boot-attempt marker. | Removes the previous 15 s development menu wait. | Auto-boot is covered by the single-entry timeout-0 boot path; key-triggered menu and post-failure menu tests remain future work. |
| B-04 | Boot modes and selection? → Normal, installer, first-run, recovery, safe and diagnostic; bootloader selects OS modes, supervisor auto-detects installer media and setup state with manual override. | Mode state must be explicit and testable. First-run detection needs setup-complete marker and repair backup. | Storage markers, recovery payloads. | Extends D-016. | Tests for each mode and transitions between them. |
| B-05 | Diagnostics visibility? → Quiet normal boot; concise errors with details; full log in diagnostic mode; serial remains development/diagnostic. | Normal users see startup, not raw logs; local records follow diagnostics policy. | Diagnostics service, logging. | Refines D-025 and D-075. | Verify normal boot has no raw test markers; diagnostic mode shows stages and export action. |
| B-06 | Service startup order? → Deterministic staged startup: sequential dependencies, parallel independent optional services. | One-core system still benefits from bounded optional work; fixed core order for tests. | Service manifests and scheduler waits. | New policy. | Measure deterministic logs; test two independent optional services. |
| B-07 | Blocking service policy? → Only core platform services block session: service/session manager, storage, display/input, settings and security. Network, audio and optional hardware fail soft with warning. | Session can start with visible degradation. | Service manager classes and health. | New policy. | Failure tests for each optional and critical class. |
| B-08 | Service timeouts and restarts? → 10 s per attempt, up to 2 attempts; 25 s overall warning; 3 restarts at 1, 2 and 4 s backoff, then failed; reset counter after stable run. | Bounded waits and no tight crash loop. | Service manager timers. | New policy. | Fault-injection tests for hang, crash loop and recovery. |
| B-09 | Safe mode? → Core services, framebuffer, PS/2 keyboard and recovery paths only; no optional drivers, network, audio, startup sound or third-party autostart. | Minimal boot path for repair. | Service classes, driver selection. | New policy. | Safe mode QEMU test proving optional components absent and repair accessible. |
| B-10 | Shutdown, restart and power? → Graceful shutdown stops services in reverse order, flushes storage, then ACPI poweroff/reset with halt fallback; suspend/hibernate/frequency scaling deferred. | Needs ACPI power path, service stop protocol and bounded app termination. | ACPI service, storage flush. | New policy. | QEMU shutdown/restart tests; halt fallback test; no suspend claims. |
| B-11 | Supervisor failure? → Restart supervisor once, then record failed boot and halt to recovery. | Kernel watchdog owns this limit. | Process supervision, boot marker. | Refines D-087. | Inject supervisor crash twice; verify recovery next boot. |
| B-12 | Service definitions? → Essential core services built in; optional services use TOML manifests; service manager publishes real status over IPC. | Recovery-critical services survive damaged config. Optional manifests are validated data. | Package/service manager, config store. | Refines D-013 and D-087. | Tests for missing/corrupt optional manifest and built-in recovery services. |
| B-13 | Boot failure threshold? → After one recorded failure offer Safe mode, Recovery and Retry; after two failures recovery becomes default with normal still selectable. | Threshold must be stored safely and reset after healthy boot. | Boot marker, startup error screen. | Extends A-08. | Simulate one and two failures on disposable disk. |

### 1.3 Installer and installation environment (Section C)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| C-01 | Installer environment loading? → D-089 native environment; installer kernel embeds installer `.nexe` runtime; install ISO also ships canonical `/system/installer.nexe`. | Reliable early boot before writable storage; one `.nexe` build artifact. | `.nexe` format, ISO layout. | Implements D-089. | Verify installer boots from ISO and `/system/installer.nexe` hash matches embedded runtime. |
| C-02 | Installer UI? → Graphical wizard with clear steps, keyboard navigation, help text and final review page. | Uses shared UI/accessibility layer; no pointer-only steps. | UI toolkit, accessibility. | New policy. | Keyboard-only QEMU install; review-screen snapshot tests. |
| C-03 | Install targets? → Validated writable disks only: internal ATA/AHCI/NVMe plus QEMU test disks; removable USB only after validation. | Unsupported controllers are reported as unsupported, never install targets. | AHCI, NVMe, ATA write path. | Refines D-007 and D-085. | QEMU tests on ATA/AHCI/NVMe disposable disks; unsupported target test. |
| C-04 | Disk discovery? → Explicit user selection, never auto-select; show model, bus, decimal and binary capacity, partition map and detected OS names. | No destructive default; unknown devices flagged. | Device manager, partition parser. | Aligns storage capacity policy. | Screen/state tests for multiple disks, unknown identity and empty disk list. |
| C-05 | Partitioning? → Guided ESP, two system slots, recovery partition and user-data partition; optional advanced GPT editor with validation. | Installer reserves space and reports it; exact filesystem layout follows F-01. | NovaFS, GPT write path, storage service. | New policy. | Install to empty and custom layouts; reject overlapping/too-small layouts. |
| C-06 | Existing OS handling and dual boot? → Read-only detection of partitions and UEFI entries; side-by-side only with unallocated space and validated boot entries; never auto-shrink filesystems; otherwise explicit whole-disk choice. | Detection performs no writes. Dual boot preserves existing EFI entries. | GPT/ESP inspection, UEFI variables. | New policy. | Test detection with fake foreign partitions; side-by-side install preserves existing boot entry. |
| C-07 | Destructive confirmation? → Strong confirmation with disk identity, typed phrase, exact partitions/byte ranges and final summary. | No default destructive action. | Installer UI. | New policy. | Negative test: cancel/mismatched phrase leaves disk untouched. |
| C-08 | Installation profiles? → Use D-017 bundles (Everyday, Gaming, School, Work, Creative, Development, Privacy, Accessibility) plus Custom, each explaining components, services, resources, permissions and reversal. | Profiles are reversible configuration bundles. | Settings, packages. | Confirms provisional D-017 and D-018. | Test each profile applies declared set and remains editable. |
| C-09 | Custom installation? → Profiles by default; Custom selects optional components and utilities with dependency/size explanations; boot, storage and security core cannot be removed. | Dependency checks before install; protected core. | Service/package manifests. | Refines D-017. | Negative test: attempting to deselect core is blocked. |
| C-10 | Driver and app selection? → Auto-select validated drivers for detected hardware; optional/experimental drivers separate with risk and rollback; optional built-in apps offered in Custom with profile defaults; system utilities required. | No untested vendor GPU driver; package permissions shown. | Device manager, packages. | Aligns D-019, D-054, D-057. | Tests for validated/unsupported/experimental driver lists and profile app sets. |
| C-11 | Locale, network and account placement? → Language, region and keyboard layout early and carried forward; optional wired/DHCP with full offline install; first administrator account created in first-run, not installer. | Installer never collects credentials; network never required. | Locale data, network service, setup. | New policy. | Offline install test; verify installed locale defaults and no credentials stored during install. |
| C-12 | Installer privacy? → No telemetry opt-in in installer; privacy-first defaults; session-local diagnostics with optional export; privacy choices in first-run. | No automatic upload; logs exclude passwords/keys. | Diagnostics service. | Follows D-030 to D-037 and D-075. | Verify no network telemetry during install and no secrets in exported log. |
| C-13 | Install progress, cancellation and failure? → Real stages and measured progress; cancel before commit and only safe points after; before commit no changes, after writes report exact state and offer retry/recovery; never claim false rollback; stage system writes and activate boot entry only after verification. | Needs transaction/install manifest and inactive-slot writes. | Storage transactions, A/B slots. | Aligns Q-01 and Q-03. | Fault injection at each install stage on disposable disk. |
| C-14 | Installer logs? → Temporary session-local diagnostics with optional export to removable media; no automatic upload; no passwords or keys. | Bounded memory/temp log; export requires user path. | Diagnostics service, removable mount. | Confirms D-075. | Export test checks redaction and no hidden files. |
| C-15 | Bootloader installation and verification? → Validate/install Limine UEFI files to ESP, add/update NOVA UEFI entry, preserve other entries unless explicitly replaced, fallback if variable write fails; verify file hashes, system manifest, filesystem and boot files before Restart now/Power off. | UEFI variable errors reported clearly; no restart until checks pass. | ESP FAT32 writer, Limine payload, verification service. | Implements D-004 and B-01. | Install, reboot and boot-entry verification on QEMU/OVMF; failed-variable fallback test. |
| C-16 | Preflight and minimum hardware? → Check x86-64 UEFI, CPU features, minimum 512 MiB RAM, disk space, supported storage and display; block only required failures and warn on optional unsupported hardware. | Explain requirement, current value and reason. | CPU/ACPI/device detection. | New policy. | Tests for too little RAM, unsupported storage and optional device warning. |
| C-17 | Repair, reinstall, recovery and rollback? → Repair keeps data; reinstall replaces system files and keeps data unless erase chosen; recovery environment provides startup repair, system verification/repair, previous signed version, user-data backup/restore; installer and updater share signed versioned slots; no in-OS uninstaller. | Data preservation is explicit; recovery media can rebuild boot files. | A/B slots, backup archive, recovery env. | Extends D-089 and Q-01. | Repair/reinstall test preserves user tombstone file; rollback and recovery-media boot tests. |
| C-18 | Uninstall and offline packages? → Document removal from recovery/firmware/another OS after data export; offline `.npkg` install uses same signature, integrity and dependency checks. | No running-OS self-deletion. | Recovery tools, package service. | Aligns D-047 and D-069. | Recovery removal warning test; offline package install test. |

### 1.4 First-run setup and onboarding (Section D)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| D-01 | Setup flow? → Guided wizard with sensible presets and a "Use defaults" express path that still confirms privacy defaults and account creation. | Resume-capable state machine shared with UI toolkit. | Settings, accounts, UI toolkit. | New policy. | Keyboard-only QEMU setup; express and full-path tests. |
| D-02 | Locale, time and network? → Carry installer locale/layout choices with live preview and only implemented translations; show firmware clock, timezone and date/time with optional consented network time; optional network step with real DHCP/DNS diagnostics and Skip. | No hidden network calls; offline setup works. | Locale data, RTC, network service. | Aligns N-10 and L-01. | Offline setup; time zone edit; network failure diagnostics test. |
| D-03 | Accessibility, display and audio setup? → Accessibility early with live preview; display supported modes with 10 s preview/revert; audio device, volume, mute/test and startup sound toggle off by default; absent hardware shown honestly. | Settings changes apply transactionally and roll back on preview failure. | UI/accessibility, display service, audio service. | Confirms D-038 to D-040. | Preview revert tests for display and audio; no false audio success. |
| D-04 | First-run privacy and default apps? → Central privacy page with all telemetry categories off by default, separate local diagnostics/export/network consent; default app choices only for roles with two or more installed apps. | Consent is explicit and granular; uninstalled apps never offered. | Privacy service, package/app registry. | Confirms D-031 to D-037. | Settings write/read tests; verify telemetry defaults off and only installed apps listed. |
| D-05 | Updates, backup and recovery setup? → Notify before installing updates by default; optional automatic security updates or manual; offer recovery media/local rollback snapshots and backup archive setup with Skip; cloud off. | Setup may request removable media only when present. | Update service, backup archive. | Aligns Q-01 and Q-03. | Express path preserves defaults; backup skip works without media. |
| D-06 | Completion, resume and interruption? → Save progress after each step, resume after interruption, summary, apply changes, restart only if needed, write setup-complete marker after successful apply; incomplete setup returns to first-run. | No plaintext passwords; transactional apply. | Accounts, settings store, session service. | New policy. | Kill/restart during setup; verify resume and setup marker. |
| D-07 | First administrator account? → Created in first-run setup, not installer; settings can change later. | Account creation requires authentication policy from E-02 and E-06. | Accounts service, auth library. | New policy. | Create owner account, verify admin elevation, password change and recovery. |
| D-08 | Normal session after setup? → Neutral session screen with NOVA mark, clock/status and shortcut help; Terminal not automatic; apps open in windows through shortcuts/commands. | Session service provides landing view and shortcut routing, not a desktop launcher/panel/taskbar/workspace UI. | Session service, display service, Terminal shortcut. | Refines P-01. | Boot to neutral session, open Terminal, Settings, Files and test app in windows. |

### 1.5 Users, authentication, permissions and isolation (Section E)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| E-01 | Users and roles? → Multiple local users, no mandatory online account; owner/administrator, standard user and optional guest with temporary wiped home. | Per-user home, settings, processes, IPC namespace and identity. | Storage permissions, session service, security service. | Confirms D-030; extends role model. | Multi-user creation, isolation and guest logout cleanup tests. |
| E-02 | Admin elevation? → Explicit elevation prompt; rights expire after action or short timeout; no permanent administrator session. | Background apps/services cannot silently elevate; owner can add admins. | Auth service, trusted prompt UI. | Refines D-027 to D-029. | Elevation timeout, cancellation and standard-user denial tests. |
| E-03 | Authentication and password policy? → Local password plus optional PIN; at least 8 characters, passphrases allowed, local weak-password check, no forced periodic rotation; security keys/biometrics deferred. | PIN has retry limits; password remains recovery method. | Credential storage, key store. | New policy; aligns E-06. | Policy validation, weak-password rejection and PIN lockout tests. |
| E-04 | Sign-in, lock and lockout? → Sign-in required by default; passwordless single account only explicit opt-in; configurable idle lock; progressive delay and temporary lockout with generic errors and admin/recovery unlock. | Local account state and lockout counters are protected. | Sessions, accounts, recovery. | Refines A-10. | Idle lock, lockout, recovery unlock and generic-error tests. |
| E-05 | Sessions and termination? → One active session; lock keeps processes alive, logout ends them after bounded wait and flushes data; fast user switching deferred. | Uniprocessor resource model; no concurrent sessions. | Session service, service manager. | New policy. | Logout with hung app, lock/resume and process cleanup tests. |
| E-06 | Credential storage and account management? → Argon2id salted memory-hard hashes via an audited pure-Rust crate with license/security review; Settings account manager; users change own password, admin required for others; recovery key/local recovery. | No plaintext or reversible passwords; secrets isolated per user; no credential logs. | Key store, crypto dependency, settings UI. | Requires dependency approval under R-06/R-07. | Hash/verify/change/reset tests; check secrets absent from logs and exports. |
| E-07 | Application, service and device permissions? → Apps declare capabilities, sensitive access denied by default, explicit user consent, revocable, cannot self-grant; services get per-service identity/declared capabilities; devices brokered with camera/mic permission and indicator. | Trusted prompt UI owns consent; raw device/block handles stay with trusted brokers. | Kernel capabilities, security service, device manager. | Confirms D-033 and refines D-084. | Negative tests for self-grant, raw access, revoked permission and app-to-app spying. |
| E-08 | File permissions and capability delegation? → NOVA-native capability plus identity model: file owner, private home, explicit shared grants, no global root bypass; app access by user-selected file/dir grants and opaque handles; privilege-nonincreasing delegation only; per-user process/IPC isolation. | Storage service enforces ownership; kernel enforces handle rights; apps cannot read other users' files/processes. | Storage permissions, security handles, session identity. | Refines D-084 and D-085. | Tests for cross-user read/process denial, handle-rights narrowing, stale/forged handles. |
| E-09 | Security prompts? → Specific trusted prompt showing requester, permission, scope and duration; credentials only in trusted UI; no blanket yes-to-all. | Secure input path; apps never receive passwords/PINs. | Session UI, compositor trusted path. | New policy. | Prompt cannot be spoofed by app; credential input isolated; permission persistence tests. |

### 1.6 Storage, filesystem and namespace (Section F)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| F-01 | Writable filesystem architecture? → Owner amended 2026-12-21 (Q-014 option A, D-124): users choose the filesystem independently per partition; every official format must ultimately pass genuine read/write, formatting, recovery and acceptance tests. Official long-term list: FAT12/16/32, exFAT, NTFS, ext2/3/4 and NovaFS; UDF for optical/large writable removable media once driver support exists; Btrfs/XFS conditional only after validated full read/write/format implementation; HFS+/APFS/ZFS/ReFS/F2FS/ISO 9660 not official. FAT32 remains the firmware ESP format; no silent reformatting. System-partition/boot split is resolved by D-136 (Q-026); foreign-volume mount policy by D-125 (Q-015) and formatting eligibility/confirmation by D-126 (Q-016). | Trusted ring-3 storage service owns format engines, mounts and permissions; new parsers/writers stay in ring 3. Kernel keeps block transport/capability boundary and the current read-only FAT `.nexe` loader until the D-136 early-loader phase is implemented and validated. | Block drivers, reviewed filesystem crates, storage protocol, encryption. | Amends F-01 and the filesystem-support scope of D-085/D-099; D-123 principles apply; current runtime unchanged until phases pass. | Host, malformed-image, QEMU disposable-disk and independent check-tool tests for every advertised level; no format promoted without read/write, format and recovery evidence. |
| F-02 | Disk layout? → Owner amended 2026-12-21 (Q-026 option A, D-136): small FAT32 ESP/boot partition with Limine, A/B kernels, boot configuration, signed read-only early ring-3 loader and recovery fallback; two system slots (A/B) each using a user-selected official filesystem that passes early read-only boot, dirty-refusal and recovery tests (initially NovaFS and FAT32); separate recovery partition and user-data partition. Boot files requiring firmware or recovery stay on the FAT32 ESP; kernel still verifies every `.nexe`. Q-027 (D-137) sets the five-role guided default and optional advanced application, shared-data, temporary and extra data partitions. | Supports signed updates, rollback, repair, data preservation and system-filesystem choice; early loader holds only read-only partition-scoped block access. | Installer, A/B update, bootloader, early loader, read-only system filesystem parsers. | Amends F-02 and D-096 for selectable system filesystems; D-123 principles apply; aligns C-05 and Q-01. | Disposable-disk installs for NovaFS/FAT32 first, then each approved format only after boot, dirty-refusal, malformed-image, rollback, recovery and data-survival tests pass. |
| F-03 | Crash consistency and durability? → Copy-on-write metadata with checksums, atomic root switch and transactions; explicit flush/fsync for files/directories where needed with ordered commits. | Interrupted writes keep previous consistent tree; durable commits for settings, packages and boot markers. | Block write path, cache, QEMU power-loss tests. | New policy. | Simulated torn-write/power-loss tests; fsync ordering and metadata checksum tests. |
| F-04 | Encryption and recovery keys? → Extended 2026-12-21 by D-140/D-141 (Q-030/Q-031): optional per-partition encryption chosen at install or format for system, user-data, removable, backup and recovery volumes; local recovery keys shown once, local confirmation required, no cloud escrow; recovery environment unlocks; unencrypted install explicit with warning; key loss means data loss; per-volume random data key, wrapped passphrase and recovery slots, passphrase rewrap, verified data-key rotation, offline backup, no TPM required. Shared foreign volumes use a reviewed compatible standard or NOVA-layer encryption only with an explicit other-OS warning. | Needs key derivation, cryptographic storage format, boot unlock UI and recovery-key workflow; rotation needs confirmation, backup and crash tests. | Crypto dependency, recovery env, installer UI. | Extends F-04; aligns J-04. | Encrypt/unlock/recovery/unlock-failure tests, wrong-key tests, no plaintext leakage, rotation and power-loss tests. |
| F-05 | Primary namespace and volumes? → Unified `/` tree with `/system`, `/users/<name>`, `/apps`, `/settings`, `/temp`, `/volumes/<label>`; stable volume ID plus editable label; unique aliases like `N:` bind to volume ID; duplicate labels disambiguated; no boot-order letters. | Volume identity survives hardware moves; no hidden drive-letter assumptions. | Volume manager, storage service, settings. | New policy; owner-approved NOVA-native namespace. | Mount alias stability test across port changes; duplicate label test. |
| F-06 | System, user and app folders? → Versioned system slots under `/system/versions/<id>`; `/system/apps/<id>/<version>` and `/users/<name>/apps/<id>/<version>`; user settings `/users/<name>/settings/<app-id>`; standard user folders Documents, Downloads, Pictures, Music, Videos, Desktop, Projects, Shared; per-user RAM-backed temp quotas cleaned on logout/restart. | `Desktop` is only a file folder, not a desktop shell. Large temp files require explicit disk temp. | Storage API, quotas, settings. | New policy. | Directory/permission tests; temp quota/cleanup tests; paths in ISO/install layout match. |
| F-07 | Mounting and removable media? → Refined 2026-12-21 by D-143 (Q-033): internal fixed volumes mount at boot; never mount removable media writable automatically; clean media may show a read-only offer; optional explicit per-user auto-mount-as-read-write preference in Settings with visible grant; unexpected removal fails pending I/O, invalidates handles, keeps apps and other volumes running and never repairs automatically; reinsertion offers a mount and never auto-writes; safe unmount before removal; never auto-executes files. | No autorun; explicit mount permissions and per-user preferences. | Block drivers, storage service, Files UI. | Refines F-07; D-125 applies. | Hotplug mount/unmount, removal/reinsertion and ejection tests; verify no automatic execution or writes. |
| F-08 | File API, metadata and IPC? → Open/read/write/seek/stat/create/mkdir/remove/rename/truncate/flush/copy/directory listing; metadata type, size, created/modified times, owner, group, grants, flags, checksum, no arbitrary xattrs yet; bounded 4 KiB file-transfer messages and streaming, defer general shared memory; capacity reporting follows STORAGE-ARCHITECTURE decimal SI/binary IEC policy. | Versioned storage IPC records; no direct block handle to apps; transfer limits validated. | Kernel ABI extension, storage service, UI toolkit. | Refines D-084 and D-086 additively. | API host tests; malformed request/partial copy tests; 4 KiB chunk/streaming tests. |
| F-09 | Corruption, disk-full and storage-service recovery? → Mount read-only on corruption, never auto-repair/zero silently, recovery verifies/repairs from redundant metadata, backup or previous slot; reserve metadata/recovery space and fail writes cleanly with quota/space errors; storage service restarted via supervisor with open handles invalidated and mounts rebuilt. | No kernel VFS bypass; clear errors; preserve evidence. | Service manager, recovery env, block transport. | Extends D-085 and H-01. | Corruption, full-disk, quota, crash/restart and stale-handle tests. |
| F-10 | Backup and restore format? → Versioned archive with manifest, permissions, metadata and checksums; full or selected folder restore validates before writing and confirms overwrite; session-local installation logs as C-14. | Portable backup to removable media; restore is offline-capable. | Storage API, recovery env, backup UI. | New policy. | Round-trip backup/restore, corruption rejection and conflict-confirmation tests. |

### 1.7 Native formats, signing, packages and executable loading (Section G)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| G-01 | Native formats Q-003? → Adopt `.nexe`, `.nlib`, `.ndrv`, `.npkg` as versioned formats; implement executable/package paths now, reserve library/driver specs until loaders are ready. | Strict headers/manifests; one Windows-independent artifact identity. | Devtools, loader, package service. | Supersedes provisional D-044; resolves Q-003. | Validator/pack/unpack tests for all four; reject malformed/unknown versions. |
| G-02 | `.nexe` structure and metadata? → Versioned NOVA container wrapping validated static ELF64 payload, metadata (app ID, version, x86-64 arch, ABI major/minor range, publisher/key ID, permissions, dependencies, payload hash, signature, optional display metadata/resources). | ABI additive minor compatibility; reject incompatible executable at load. | Signing crate, ELF loader, format tools. | Extends G-01; preserves kernel ELF validation. | Pack/sign/verify/load tests; malformed header, hash mismatch, ABI mismatch and oversized-image tests. |
| G-03 | Relocations, libraries and disk loading? → Static non-relocating payloads only now; define `.nlib` but link statically; reject runtime relocations; disk-backed loading only through signed `.nexe` and trusted loader. | Trusted loader validates container/signature before kernel maps ELF pages; no arbitrary disk ELF. | Kernel bootstrap loader, storage, trust store. | Supersedes D-093 and keeps loader strict. | Negative tests: unsigned, wrong key, corrupted, truncated, oversized, relocated ELF. |
| G-04 | NOVA CA and signing algorithms Q-004? → YES to NOVA-operated root CA hierarchy for OS/built-in apps/drivers/official packages; Ed25519 signatures + SHA-256 with audited pure-Rust crate and license/security review; development and production keys separated; production private root offline and owner-controlled; only public dev root/test metadata committed; dev keys outside Git. | Trust store, key IDs, expiry, signed revocation data delivered by updates; offline recovery never bricked by revocation. | Crypto dependency, devtools, update service. | Resolves Q-004; implements D-023. | Verify dev-signed packages, reject unknown/revoked keys, test rotation/expired metadata; scan repo for private production keys. |
| G-05 | Execution authorization? → Signed-only in production; development builds allow unsigned local executables only with explicit developer-mode warning and visible indicator; ordinary apps cannot grant themselves execution rights. | Boot/service loader requires trusted signature; developer-mode flag is build/configuration-gated. | Trust store, security service, loader. | Confirms E-07 and G-04. | Tests for production rejection of unsigned, dev-mode visible warning, and no self-elevation path. |
| G-06 | Package format and contents? → Signed versioned `.npkg` archive with TOML manifest, file list, per-file hashes, declared permissions/dependencies; no arbitrary install scripts; app `.nexe`, resources, translations/docs, static libs; drivers separate `.ndrv`; OS updates separate signed bundles; semantic version/build/revision, no silent downgrade. | Deterministic resolver; staged atomic install; previous version kept until new version runs; offline install uses same checks. | Package service, signing, storage, settings. | Refines D-044 and D-046. | Pack/verify/install/remove/update/rollback tests; conflict, missing dependency, downgrade, corrupt archive and offline tests. |
| G-07 | Package sources, locations and permissions? → Offline local `.npkg`, one configured official signed repository and private local repositories; public third-party publishing deferred; system packages under `/system` with admin approval, per-user apps under user app area; manifest permissions shown at install/first use, updates adding permissions re-consent, sandbox enforced. | Signed repository metadata with freshness checks; no hidden bundled services; autostart explicit. | H-01, J-01, network service. | Confirms D-046/D-047; extends E-07. | Repo metadata expiry/downgrade tests; permission-increase consent test; install-path isolation test. |
| G-08 | `.ndrv` driver packages? → Signed `.ndrv` packages loaded by trusted device manager with hardware IDs and bounded capabilities; boot-critical storage/input/display drivers remain built-in until driver model ready; experimental drivers disabled by default with rollback/Safe mode fallback. | Driver lifecycle in device manager; no raw driver access for ordinary apps. | Device manager, service manager, trust store. | Fills scaffold `crates/device-manager`; refines K-02. | Driver pack/load/rollback tests; invalid signature and unsupported hardware-ID tests. |
| G-09 | Host tools and dependencies? → Format, signing and package tools live under `devtools/` (Rust); shared host validation stays in `core/` Python; new crates from crates.io pinned in Cargo.lock, license/security reviewed, vendored only if offline/reproducible tests require it; no new programming language adopted. | Avoid redundant host tooling; maintain third-party inventory. | R-06, R-07, R-18. | Aligns D-010, D-073, D-091. | Rebuild tool tests; license inventory check; no network required at runtime. |

### 1.8 Service manager and services (Section H)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| H-01 | Service manager architecture? → Dedicated signed ring-3 service manager started by minimal supervisor; supervisor bootstraps/watches manager; manager owns manifests, dependencies, health, limits and lifecycle. | Manager is restartable and separate from bootstrap recovery. | Supervisor, `.nexe` loading, service manager service. | Refines D-081 and D-087. | Start manager, kill/restart it, verify supervisor watchdog and recovery. |
| H-02 | Service identity, classes, dependencies and triggers? → Reverse-domain IDs (`org.nova.storage`) plus version; classes built-in critical, optional system, per-user session; explicit `requires`/`wants` with cycle rejection and deterministic order; triggers boot, on-demand IPC/device, user session; explicit readiness before dependents; critical set includes boot/startup, service manager, storage, security/accounts, input, display/routing, settings, session handoff and recovery. | Manifest validator rejects duplicate IDs, cycles and bad classes. Built-in core plus TOML optional manifests from B-12. | Settings/package formats, UI. | New policy; extends B-12 and D-087. | Manifest parser/validator tests; dependency order, cycle, missing service and per-user instance tests. |
| H-03 | Health, isolation and restart? → Process liveness + readiness + periodic health IPC/timeouts; service per process/address space/least privilege; crash contained with handles revoked; only own restart policy; bounded backoff and limits; per-service memory/handle/IPC/CPU/child/diagnostic quotas; one system instance, per-user session instances. | Service failure cannot kill manager or other services; state recovery through storage. | Kernel limits, storage, service manager. | Refines B-08 and D-085. | Crash-loop, health timeout, quota exhaustion, cross-service isolation and per-user service tests. |
| H-04 | Service controls, logging, installation, updates and discovery? → Admin controls with risk confirmation, critical services protected; users manage own session services; bounded structured per-service diagnostics with optional export, no auto upload; signed packages/admin approval, no silent autostart; staged update/drain/rollback; third-party services unprivileged; Settings/IPC + Terminal share backend; service manager brokers capabilities by ID/version; Settings lists autostart. | No direct editing of live service state; service endpoints not guessable by PID. | E-07, G-06, I-01, J-02. | Confirms D-026 to D-029, D-033. | Control authorization tests, diagnostic size cap, install/remove/update rollback, autostart consent and capability broker tests. |
| H-05 | Critical service failure? → Record failed boot, notify supervisor/startup, show recovery/error screen and offer Safe mode, Repair or Retry. | Startup progress reflects real state; no silent continue when critical. | A-06, A-08, B-13. | Confirms H-02. | Inject failure of each critical service; verify startup error screen and recovery offer. |

### 1.9 Settings, configuration and notifications (Section I)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| I-01 | Settings interface and store? → Native full-screen Settings utility with keyboard navigation/search/pages, later windowed; shared backend; versioned typed store with layers defaults → system policy → user preferences → app/session override; transactional validation; TOML for human-readable config/exports; secrets in separate protected key store. | UI never edits live service files directly; validation and schema metadata needed. | UI toolkit, settings service, service manager, security. | New policy; aligns D-013. | Store layering, validation, transactional rollback and TOML export/import tests; Settings app accessibility tests. |
| I-02 | Settings change, reset and migration behavior? → Live apply where safe, otherwise Restart required; preview display/audio changes with automatic revert; reset per setting/page/app/user profile with backup; full reset keeps user files unless erase chosen; versioned idempotent migrations with backup, rollback/read-only fallback and unknown-key preservation; admin policy locks visible and explained. | No silent loss of preferences or app overrides. | Storage transactions, settings schemas. | New policy. | Preview timeout tests, reset scopes, migration from old fixtures and failed-migration rollback tests. |
| I-03 | Settings coverage? → Implement startup, display, audio, keyboard/pointer, language/region, network, storage, accounts, security, central privacy, accessibility, app permissions, updates, recovery and power pages; show only implemented/tested controls; no fake suspend or unsupported hardware controls. | Each page backed by real service APIs; controls disabled or absent with honest reason. | All subsystem services. | New policy. | Page integration tests and QEMU walkthroughs; unsupported feature state tests. |
| I-04 | Notifications? → Build notification service and simple system banners; per-app permission and Do Not Disturb; no notification center/history UI until desktop milestone. | Notification service needs delivery routing through session/display; no desktop shell. | Session/display services, E-07. | New policy. | Permission, DND and banner tests in QEMU/headless. |
| I-05 | Update, recovery and power settings? → Update policy/channel/repo/history/rollback controls; rollback slots/recovery media/backup/restore/startup repair/reset; shutdown/restart/lock/idle lock/display blank/battery health only when supported; hide suspend until implemented. | Settings coordinates with update and recovery services; destructive actions confirm and summarize. | Q-01 to Q-06. | New policy. | Settings-to-service integration tests; unsupported power-state test. |

### 1.10 Privacy and security policy (Section J)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| J-01 | App sandbox, network and firewall? → Every app own process/address space with broker services; no direct device/raw FS/network; per-app network denied by default with local vs Internet prompt and revocation; unsolicited inbound denied, outbound per-app, local IPC separate from network, optional admin firewall controls; services connect only for declared inspectable purpose, updates follow policy. | Requires kernel/permission enforcement in security, storage, network, audio and device services. | E-07, E-08, L-01, M-01. | Refines D-033/D-084. | Negative tests: direct device/network/file access, cross-app reads, inbound connection, revoked network permission and background connection. |
| J-02 | Diagnostics, crash reports, telemetry and audit? → Local diagnostics off by default; when enabled bounded rotated/compressed, 7-day default retention, `/system/diagnostics` and `/users/<name>/diagnostics`, user-selectable path, no auto upload (Q-012 resolved); crash capture local with explicit view/export, secret stripping; separate opt-in telemetry categories crash/hardware/usage/update with no profiling IDs; local structured audit for sensitive changes, no secret contents; permission visibility with last use/resource; data export/delete; explicit export preview/redaction; update checks send only version/arch/channel with no machine fingerprint. | Privacy and diagnostics services; strict redaction; retention quotas. | Service manager, settings, permissions, update service. | Extends D-032 to D-037 and D-075; resolves Q-012. | Default-off test, retention/rotation, redaction, export confirmation, telemetry category isolation, audit visibility and update-check payload tests. |
| J-03 | Secure Boot, TPM, IOMMU and hardware security? → Do not implement Secure Boot now; detect/report state; keep Limine unsigned and design future signing chain; detect/report TPM, IOMMU and Secure Boot; defer TPM sealing, measured boot and IOMMU enforcement. | Security summary must state actual active protections; no false claims. | Device manager, ACPI/security services. | New policy; respects D-054/D-055. | State reporting tests in QEMU; docs label unavailable protections. |
| J-04 | Security failure, recovery keys, guest and build separation? → Fail closed with clear error and recovery available; local recovery key shown once, no cloud escrow; guest gets temporary empty home/wiped data/no admin/no other-user files; development build exposes restricted developer controls/verbose diagnostics/explicit unsigned mode with visible build type; production hides debug controls and blocks unsigned; factory reset destroys keys/data on encrypted volumes and warns unencrypted data may remain. | Trusted UI, security service and recovery environment enforce policy; no misleading secure erase. | E-06, F-04, G-05, Q-02. | Extends D-020 to D-024 and D-030 to D-037. | Fail-closed negative tests; recovery key workflow; guest cleanup; build-type flag test; factory-reset key-destruction test. |

### 1.11 Hardware, drivers and device management (Section K)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| K-01 | Hardware scope and validation? → Broad x86-64 UEFI PC profile with QEMU-validated device classes and documented per-model physical validation only; QEMU/OVMF is milestone gate; prepare physical test instructions and claim physical support only after owner-run tests; x86-64 SSE2 required, report CPUID details; one active CPU, SMP deferred; minimum 512 MiB RAM, recommend 2 GiB, test both. | No universal compatibility or SMP claims. Fixed capacities require measured justification. | Device manager, CI/QEMU harness. | Confirms D-003, D-007, D-009; extends D-082. | QEMU tests at 512 MiB and 2 GiB; CPU feature report tests; docs clearly separate QEMU and physical evidence. |
| K-02 | PCI and device manager? → Inherit firmware-assigned PCI BARs, preserve/validate, defer reassignment (Q-005); trusted ring-3 device manager owns device tree, matching, lifecycle, permissions and recovery; kernel owns interrupts/DMA/MMIO; states detected/unsupported/bound/failed; safe re-probe/unload for optional drivers; boot-critical drivers built in. | No BAR reassignment; resource ownership tracked; device manager exposes real state. | ACPI/PCI mechanism, services, `.ndrv`. | Resolves Q-005; refines D-058. | BAR preservation tests, device tree state tests, driver bind/unbind/failure tests. |
| K-03 | Storage, input and USB? → Amended 2026-12-21 by D-144 (Q-034): harden ATA PIO, add VirtIO block for QEMU test loops, then AHCI SATA and NVMe, then USB mass storage through the xHCI stack before desktop work; optical read later. Keep PS/2 keyboard, PS/2 mouse and USB HID keyboard/mouse; minimal xHCI-first USB stack with EHCI/UHCI/OHCI as needed, hubs and HID boot devices; USB audio/network remain deferred. USB mass storage is not implemented yet. | New drivers need DMA/interrupt safety, hotplug/disconnect recovery and QEMU disposable-disk tests; storage must work through the common block interface. | Kernel drivers, HAL, device manager. | Extends Phase 3 closeout; amends D-103; confirms D-058. | QEMU ATA/VirtIO/AHCI/NVMe/USB mass-storage tests on disposable disks; PS/2 and USB HID input tests; disconnect/removal tests. |
| K-04 | Display, audio, networking, Wi-Fi and Bluetooth hardware? → Firmware framebuffer required/fallback; detect/report graphics without vendor GPU; Intel HDA output on QEMU `ich9-intel-hda` with real playback/mixer tests; VirtIO-net and Intel e1000e/82574 QEMU-tested wired NICs; detect Wi-Fi/Bluetooth as unsupported and defer. | Software compositor only; no GPU firmware/acceleration; no fake network/audio; exact tested device profiles documented. | Graphics/display service, audio service, network service, device manager. | Confirms D-054 to D-057. | HDA playback counters/audio capture tests; NIC link/DHCP/DNS/TCP/UDP tests; Wi-Fi/Bluetooth unsupported reporting. |
| K-05 | Power, failure recovery, unsupported devices and driver updates? → ACPI shutdown/restart, battery/AC state/health, read-only thermal/fan when available; suspend/hibernate/frequency deferred; optional driver faults contained with fallback (framebuffer/PS2), boot-critical failure to recovery/Safe mode; unsupported devices listed with reason and continue when noncritical, block install only for required unsupported storage/display/input; validated drivers only via signed updates/`.ndrv`, admin approval, experimental disabled by default, rollback/Safe mode. | Driver crash isolation, capability checks and visible device status. | Device manager, service manager, ACPI, update service. | Extends K-02 and G-08. | Driver fault injection, unsupported-device reporting, battery/AC report tests, rollback test. |

### 1.12 Networking (Section L)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| L-01 | Network stack and protocols? → Trusted ring-3 network service owns IPv4/IPv6, TCP/UDP, DHCP, DNS and configuration; NIC drivers provide packet transport; apps use capability-checked API; IPv4 complete (DHCPv4, DNS, ICMP, UDP, TCP) plus IPv6 link-local, NDP, router advertisements/SLAAC, TCP/UDP; DHCPv6 optional. | No raw packet/device access for apps; real state and packets required. | NIC drivers, service manager, permissions. | Confirms architecture doc; extends D-084 boundaries. | Host protocol tests; QEMU connectivity tests to host services (ARP/IPv4/IPv6/ICMP/UDP/TCP/DHCP/DNS); negative malformed packet tests. |
| L-02 | Address config, discovery, profiles and auth? → DHCPv4 by default with static IPv4/gateway/DNS override and editable hostname; `.local` mDNS resolution and opt-in service discovery, no SSDP/UPnP advertising by default; per-interface profiles with priority/auto-connect; no 802.1X, captive portal or enterprise auth; fully usable offline; optional network service failure never blocks session; real diagnostics; loopback for local tests; hostname not derived from MAC/serial, mDNS opt-in, no hardware IDs in DHCP by default. | Profiles stored in settings; diagnostics read real counters; no hidden probes. | Settings service, RTC? none, device manager, service manager. | Confirms L-01 and setting choices; supports privacy policy. | DHCP/static/DNS tests, profile switching, offline boot, mDNS resolution, hostname privacy, service crash/restart, diagnostics test. |

### 1.13 Audio (Section M)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| M-01 | Audio architecture, devices and permissions? → Trusted ring-3 audio service owns discovery/routing/mixing/volume; HDA driver in driver layer; apps use capability-checked streams; enumerate HDA outputs/inputs with persistent default output; playback required, capture only if HDA input path is tested; master and per-app 0–100 volume, mute, 40% startup sound level; recording requires per-app grant and visible indicator; system sound channel separate. | Apps cannot touch registers or hear other apps/system sounds. | HDA driver, audio service, device manager, permissions. | New policy; aligns J-01. | QEMU HDA playback/mixer tests and host mixer/routing tests; permission/indicator tests; capture only if implemented. |
| M-02 | Audio formats, startup sound and failures? → Accept linear PCM 16-bit 48 kHz stereo, mix/convert/resample with bounded buffers/underrun handling; PCM/WAV decoding only; startup chime `/assets/audio/startup/startup-chime.wav` plays only when enabled and audio ready at 40%, with visual cue, off by default; audio failure shows "audio unavailable" and never blocks session; system sounds under `/assets/audio/system/` with global mute; QEMU tests verify real playback/capture counters, no mock success. | Audio service/UI settings play test tone; ISO and installed assets match repository assets. | A-12, F-01 assets, device manager. | Confirms A-12 and M-01. | Asset hash/toggle tests, actual QEMU audio verification, failure-path test, mixer bounds/underrun tests. |

### 1.14 Accessibility and localization (Section N)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| N-01 | Shared accessible UI foundation? → Shared accessible UI layer for startup, installer, setup, Settings and test windows with semantic roles/names/states/focus; text scale 75–200% and interface scale 100–200% separate with optional linked toggle and preview/revert; semantic theme tokens light/dark/high contrast/OLED black plus accents, no final desktop look; every control keyboard reachable with visible focus/logical order/dialog focus handling; global reduced motion; visual captions/sound cues; all flows accessible from first screen. | Requires `crates/ui` plus userland helpers; layouts reflow with scalable fonts; accessibility tree feeds reader. | Display/input services, session, apps. | Confirms D-038 to D-041; resolves R-02. | Keyboard-only QEMU tests for startup/installer/setup/Settings/test app; contrast/focus/scaling/reduced-motion tests. |
| N-02 | Screen reader, speech, service privacy and acceptance target? → Compositor/toolkit expose semantic tree over IPC; separate signed screen-reader service reads focused node, announces changes and may request actions; real local TTS with approved small engine/voice starting English if technical/legal review passes, otherwise ship tested tree/reader/keyboard/captions and mark spoken output unsupported; service enabled explicitly, can read trees/focus, cannot bypass security prompts, input control only when enabled, visible indicator; WCAG 2.2 AA principles as design/test target without certification claim. | TTS requires audio service and asset/engine license review; no cloud TTS. | N-01, O-06, audio service, R-06/R-07. | New policy; matches A-14. | Mock reader fixtures; semantic-tree and keyboard/screen-reader sync tests; TTS spoken-output test if engine approved, otherwise explicit limitation. |
| N-03 | Localization, Unicode, fonts, shaping, IME, layouts and regional formats? → English complete baseline; other languages only with complete reviewed translations and explicit fallback indicator; external string resources with stable keys/context/plural/parameter validation; UTF-8 everywhere with strict validation/normalization/safe fallback; scalable permissive fonts for Latin/Greek/Cyrillic/symbols with ordered fallback, East Asian optional/on-demand, missing glyphs reported; vetted shaping/BiDi library after license/security review with representative RTL/complex-script tests, otherwise documented limits; text-input composition events designed now but no IME engine claimed; US English plus owner-specified layouts (none named yet) with preview/switch; regional date/time/number/measurement/currency/timezone/DST formats for supported locales. | Font/CLDR/shaping data can grow ISO/media size; no unsupported language or script claims. | `crates/ui`, assets/fonts, locale/layout data, license review. | New policy; implements D-039/D-040 foundations. | String validation tests, UTF-8/normalization tests, font fallback/glyph coverage tests, shaping/BiDi samples if library approved, keyboard-layout tests, locale format tests, Terminal Unicode renderer tests. |

Unresolved input under N-03: additional keyboard layouts and complete translations
were not named. Unless the owner supplies them, US English/English is the
baseline and the framework remains ready for validated additions.

### 1.15 Graphics, compositor and window management (Section O)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| O-01 | Compositor, window manager and surfaces? → Trusted ring-3 display service owns outputs, surfaces, composition, window management, focus and display policy; one service initially; apps own bounded offscreen surfaces created/mapped/unmapped/resized/destroyed and revoked on exit; double-buffered surfaces with damage, atomic frame commit, one pending frame; versioned IPC create with role/title/size limits, map/unmap, configure/resize ack, close request, destroy; compositor validates all fields and buffers. | Software compositor to framebuffer; compositor and WM share lifecycle initially. | Framebuffer/display driver, service manager, UI toolkit, shared memory. | Extends Phase 5 direction; supersedes O-location choice because R-01 places services under `services/display/`. | Headless protocol tests for create/map/configure/commit/close; QEMU window lifecycle tests; malformed buffer/overflow tests. |
| O-02 | Graphics API direction Q-006 and surface transfer? → Software 2D rendering and surface-present API first; no Vulkan surface extensions now; backend-neutral interface; bounded shared-memory surface object for graphics only, compositor validates ownership/size/format/revocation; file transfers stay on 4 KiB IPC path. | Resolves Q-006 for this milestone. New shared-memory capability object is a versioned ABI extension; security review required. | Kernel shared-memory object, display service, security model. | Resolves Q-006; extends D-084/D-086 additively. | Shared-surface alloc/map/revoke/forge/out-of-bounds tests; software presentation tests; no Vulkan/GPU claims. |
| O-03 | Focus, input routing and app isolation? → One keyboard-focused window with click-to-focus, explicit focus events, no focus stealing, visible focus indicator; input router applies active layout/modifiers, system shortcuts first, trusted credential path un-interceptable by apps; pointer events go to window under pointer with drag capture and compositor cursor; apps see only events for their surfaces; surfaces isolated, clipboard/screen capture/notifications/accessibility brokered; app crash removes windows/grabs and focuses next window, hung apps can close after timeout, display-service crash restarted by service manager to login/framebuffer fallback; compositor exposes focused window/semantic tree/actions to signed accessibility service. | Focus and credential path are security boundaries; key release/grab cleanup on focus change. | Input router, accessibility service, security prompts, service manager. | New policy; integrates N-01/N-02. | Focus/click/drag/key routing tests; focus-stealing and cross-window spying negative tests; crash/hang recovery tests; accessibility sync tests. |
| O-04 | Displays, modes, scaling and decorations? → One primary display required; extra outputs only when firmware exposes them and arrangement tests pass, moving windows between outputs deferred; firmware framebuffer mode primary, runtime mode change only with validated display driver, Settings shows real modes with 10 s preview/revert; compositor interface scale per output, apps logical coordinates/scale-change events, text scale separate; trusted WM draws neutral frame/title/close/resize controls/borders, client-side decorations deferred. | No fake mode lists; no final desktop theme; fractional scaling only if tested. | Display hardware, settings, UI toolkit. | New policy; refines D-039/D-057. | Mode list/preview/revert tests, scale-change layout tests, decoration hit-target and keyboard-close tests. |
| O-05 | Testing and graphical test app? → Display service supports headless/offscreen host/CI backend and QEMU/OVMF framebuffer backend using same protocol/input injection; real QEMU captures required; native test app has two movable/resizable windows, focus cycle, clickable controls, text input, timer updates and clean close; explicitly test utility, not desktop. | Test app source lives under `tests/apps/`; video/screenshots from real QEMU runs. | Headless harness, QEMU harness, UI toolkit, O-01. | Confirms R-03 media rules. | Automated headless tests + QEMU multi-window input/focus test; capture screenshots/video and docs. |
| O-06 | Source location? → Originally `userland/display/` under D-092; R-01 later approved moving trusted services to `services/<name>/` and host-testable logic to existing crates. | Final implementation location is `services/display/`, host-testable policy in `crates/graphics` and `crates/ui`; no duplicate service. | R-01, R-02. | R-01 supersedes the provisional location in this answer. | Move commit updates build scripts, kernel image embedding and tests. |

### 1.16 Applications, Terminal and pre-desktop utilities (Section P)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| P-01 | Normal session and launching? → Neutral session screen with NOVA mark, clock/status and shortcut help; Terminal never opens automatically; apps launch through Terminal `run`/app commands, documented shortcuts, or Files opening files; session service starts declared defaults; test app has a shortcut; no launcher grid, panel, taskbar or workspaces. | Neutral landing UI is part of session service, not a desktop shell. | Display service, session service, Terminal, Files. | Resolves owner's open normal-session question; aligns D-015/D-016. | QEMU login-to-session test, shortcut launch tests, verify no desktop shell controls. |
| P-02 | Existing Terminal integration and command language? → Preserve existing Terminal and core crate; full-screen or compositor window; Ctrl+Alt+T; shared accessible/localized UI; stays alive hidden; Unicode-capable scalable renderer and fallback; extend NOVA language with app/service/storage/network/power/date-time/permission commands using shared backends; no POSIX pipes/redirection/scripting yet. | No Terminal rewrite; commands delegate to services; no shell clone. | UI toolkit, fonts/shaping, session service, services. | Confirms D-078 spirit and Terminal design; extends docs. | Existing Terminal tests plus Unicode rendering, windowed/focus, new command integration, negative access tests. |
| P-03 | Pre-desktop utility set? → Files (full browse/copy/move/rename/delete/search/preview/mount/open with confirmations), Package Manager (repos/local `.npkg`/permissions/update/remove/rollback/history), System Monitor/info (CPU/memory/processes/services/storage/network/audio/hardware/drivers/diagnostics), Settings, Help (offline shortcuts/recovery/accessibility/files/network/security); network config in Settings, storage in Settings + Files; no separate Network/Disk Manager, browser, media player or office suite; signing built-in system utilities; optional apps via packages. | Shared UI toolkit and service APIs; no extra apps before desktop. | Services, packages, UI toolkit. | Confirms working names Q-002; keeps Q-002 final names open. | UI/service integration tests; file operation confirmation tests; package install/remove; system monitor real data; help links valid. |
| P-04 | Devtools and application lifecycle? → Development tools in `devtools/` or developer control centre, default only in development builds; app single-instance by default with raise/focus, extra windows declared, multi-instance only if declared; app exits when last window closes unless background role declared; close requests allow unsaved-work prompt; background roles need explicit permission/autostart. | Shared UI/accessibility/localization rules for every app; no hidden background processes. | Service manager, package service, UI toolkit. | Confirms D-020 to D-024, D-078. | Instance/raise/close tests; background-role permission test; dev-vs-production app list tests. |

### 1.17 Updates, recovery, diagnostics and maintenance (Section Q)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| Q-01 | OS update model and package? → A/B signed system slots; signed update bundles using common package/signing system with manifests/file hashes/declarative migrations, full or verified deltas; verify signature/hashes/ABI/deps/free space/rollback slot/migrations/filesystem before stage and activation; stable/development channels with separate keys, stable default, explicit switch; visible background download, install/restart on user choice or notified shutdown, urgent warning never forced mid-work; signed expiry/monotonic metadata prevents downgrade/freeze; power-loss-safe staging/activation; preserved data; no reboot loop. | Update service coordinates storage, boot marker, trust store, settings and UI. | F-01/F-02, G-04/G-06, B-01, service manager. | Refines C-17/D-05/I-05; new detailed policy. | Disposable-disk update tests: good update, bad signature, hash mismatch, insufficient space, interrupted staging, failed boot rollback, channel switch, metadata downgrade/freeze. |
| Q-02 | Recovery environment and startup repair? → Separate signed native recovery environment on recovery partition and bootable recovery/installer ISO; includes startup repair, file verify/repair, restore previous system slot, unlock encrypted volumes, backup/restore user data, diagnostics, reset confirmation, NOVA removal; no user session/background network; offline fully required; recovery itself signed/versioned/updated and rebuildable from media; startup repair inspects ESP/boot files/entries/active slot/manifest/hashes/filesystem/critical services and proposes safe repairs with confirmation. | Recovery kernel/boot payload lives in ESP or recovery media; recovery tools independent of broken slot; no hidden cloud/network. | F-02, F-04, F-09, G-04, C-17. | Extends D-016 and D-089-era recovery direction. | Boot recovery ISO/partition, repair boot files, restore slot, unlock encrypted volume, backup/restore offline, rebuild recovery partition tests. |
| Q-03 | Rollback, snapshots, data preservation and maintenance? → System rollback affects OS slots/system components only; user data untouched and restored only from explicit backup; keep previous working slot and versioned settings snapshots before migrations/resets/recovery changes; user files never auto-snapshotted or auto-deleted; on-demand FS verification, bounded idle checks, disk-health reporting when available, cache/temp cleanup with approval; maintenance visible, bounded, low priority, resumable, respects idle/power and hidden-network ban. | Data migration warnings when app-data format differs; maintenance scheduler respects single CPU and battery. | Q-01, Q-02, F-03, F-10, I-02. | Extends C-17 and D-05. | Snapshot/restore tests, update rollback preserves tombstone user file, settings snapshot restore, maintenance pause/resume, disk-full cleanup approval tests. |
| Q-04 | Diagnostics and boot-failure threshold? → Diagnostic mode/System Monitor show boot stages, failed services, hardware/device tree, storage health, network/audio/permissions and recent bounded diagnostics; export only by explicit user action; after one failed boot offer Safe mode/Recovery/Retry, after two failures recovery becomes default with normal still selectable. | Diagnostics service aggregates real state and strips secrets; boot marker counters reset after healthy boot. | J-02, H-05, A-08, B-13, I-03. | Integrates A/J/I decisions. | Stage/state diagnostics tests, export redaction test, one/two failure boot tests and counter reset test. |

### 1.18 Repository, process and final acceptance (Section R)

| ID | Question → owner answer → accepted decision | Technical implications | Dependencies | Existing decision impact | Implementation and test requirements |
| --- | --- | --- | --- | --- | --- |
| R-01 | Source-tree layout and move map? → Use `services/<name>/` for trusted system services, `applications/<app>/` for end-user utilities, `startup/` at root, `crates/` for shared libraries, `userland/` for shared client libraries/toolkit; move existing supervisor/storage services, Terminal and native probes in one approved tested move commit; fill existing scaffold crates (`audio`, `networking`, `hal`, `device-manager`) in place; canonical runtime assets in `assets/startup/` and `assets/audio/startup/`. | Major move needs one dedicated commit with all build, docs and test paths updated. | Branch workflow, build scripts, kernel embedding, tests. | Resolves D-078/D-092 and Q-010; supersedes provisional O-06 location. | Move commit: `cargo fmt`, all workspace tests/checks, Python tests, build, all QEMU entries; verify no stale paths. |
| R-02 | Shared UI toolkit? → New `crates/ui` for host-testable layout/theme/string/accessibility tree; `userland/libs/ui/` for ring-3 rendering/input helpers; pre-desktop apps use both. | New workspace crate and client library; no copied UI code. | N-01, O-01, service/app UI. | Adds new crate with owner approval. | Host tests for UI layout/focus/semantic tree/strings; QEMU app tests. |
| R-03 | Dependency and license policy? → Audited crates from crates.io pinned in Cargo.lock, GPL-3.0-compatible, preferring MIT/Apache-2.0/BSD/ISC; review licenses and update inventory; vendor only if offline/reproducible tests require; no public `sdk/` tree yet; host format/signing/package tools in `devtools/`; shared internal libraries in `crates/`/`userland/libs/`. | Exact crate selection remains an implementation gate requiring license/security review. | R-02, G-09, crypto/shaping/TTS choices. | Refines D-010/D-073 and Q-007 scope. | License inventory update, Cargo.lock pin checks, `cargo deny`-equivalent or repository audit, dependency review notes. |
| R-04 | ISO artifacts, end-to-end gate and media? → Separate development/test ISO, install media with installer plus system/recovery payloads, and bootable recovery media; each has manifest/source commit/SHA-256 and canonical `/assets/...` and `/system/...` layout under `build/testing/` (with `build/production/` for an owner-approved public release and `build/known good ISO/` for preserved rollback ISOs); automate disposable-disk QEMU/OVMF sequence install → verify → reboot → first-run → normal session → graphical test app with input → shutdown/restart; silent real screen-capture videos with captions/title cards under `media/videos/{startup,installer,setup,graphics}/`; `media/` visual-only. | Build system needs per-artifact staging allowlists and validation; known-good remains untouched. | Q-01/Q-02, C-15, O-05, P-01, core tooling. | Extends D-076 and build rules; new artifact set. | Build all ISOs reproducibly; validate manifests/hashes/file lists; full e2e QEMU gate; video/screenshot provenance in EVIDENCE-INDEX; media validator passes. |
| R-05 | Git workflow, known-good and reproducibility? → Work directly on `main` (D-111 supersedes the earlier dedicated-branch requirement; no branch without explicit owner approval); coherent commits; commit and push completed validated work directly to `main`; verify remote SHA and CI; leave candidate unpromoted and both known-good ISOs unchanged for owner review; reproducible inputs/deterministic output where toolchains permit, record tool versions/source commit/hash/nondeterministic fields, rebuild final candidate from clean committed source. | No force push/reset; known-good protected; no automatic branch or pull request workflow. | CI, build, release docs. | Confirms D-069 and D-111 and protected-artifact rules; adds workflow. | Clean-tree final build, manifest provenance check, remote SHA and CI verification, known-good hash check. |
| R-06 | Documentation layout and scope wording? → Keep docs in existing `documentation/development/` and subsystem folders; do not create `documentation/engineering/`; correct `KERNEL-ARCHITECTURE-SCOPE.md` wording to call the uniprocessor profile owner-approved working direction, not final universal architecture; keep `NOVA OS` working name and Q-001 open; finalize branding later. | Docs must label implemented/tested/runtime-verified/planned/deferred/unsupported accurately. | Docs update phase. | Resolves Q-008 and Q-013; keeps Q-001 open. | `core/cli.py links`, verify, markdownlint and manual doc contradiction audit. |
| R-07 | Deferrals, TTS fallback and owner confirmation? → Owner approves recorded deferrals: Wi-Fi/Bluetooth, USB audio/network (USB mass storage moved ahead of desktop work by D-144, Q-034), vendor GPU acceleration, SMP, suspend/hibernate/frequency scaling, dynamic `.nlib` loading, TPM sealing/IOMMU enforcement/Secure Boot, full IME engines/CJK fonts, public third-party publishing, physical-hardware validation and desktop shell; if no local TTS engine passes technical/legal review, ship tested accessibility tree/reader/keyboard/captions with spoken output marked unsupported; no extra requirements beyond interview. | Deferrals must appear as explicit limitations in final report; no fake completion. | Approval, docs, validation. | Updates Q-001/Q-007/Q-011 status only where relevant; Q-001/Q-007/Q-011 remain non-blocking future items. | Final report lists every deferral and limitation; docs do not claim deferred features as implemented. |

## 2. Remaining unresolved decisions and gates

The owner approved this plan as written on 2026-12-17. The owner confirmed
English and US English as the only baseline language and keyboard layout; no
additional layouts or complete reviewed translations were named. No product
decision blocks implementation.

- **Final product name and branding (Q-001):** non-blocking; `NOVA OS` working
  name and neutral mark remain.
- **Final license position for potential vendor GPU code (Q-007):**
  non-blocking; no vendor GPU code or GPU driver is in scope.
- **Owner personal guide document (Q-011):** non-blocking; not needed for the
  pre-desktop system.
- **Additional keyboard layouts and complete translations:** none named by the
  owner; the approved baseline is English and US English, with externalized
  strings and layout tables ready for owner-approved additions.
- **Dependency gates:** exact crates and assets for Ed25519/SHA-256, Argon2id,
  shaping/BiDi, TTS, fonts and locale data must pass license and security
  review. R-03 approves the policy; if no TTS or shaping dependency passes,
  the approved fallback is implemented and recorded as a limitation. No custom
  cryptography, no unreviewed binary assets.
- **Engineering naming:** working native filesystem name (`NovaFS` suggested)
  and exact new-crate names are implementation details, not product blockers.

## 3. Final pre-desktop architecture

### 3.1 Boot and installed layout

- UEFI x86-64 with Limine only. ESP is FAT32 and holds Limine, boot
  configuration, signed kernel images for active/previous/recovery and boot
  metadata because Limine reads FAT. Two native filesystem system slots (A/B),
  a recovery partition and a separate user-data partition follow C-05/F-02.
- Install media boots an embedded installer `.nexe` environment and also ships
  `/system/installer.nexe`, `/system/...`, `/assets/...` and recovery payloads.
  Recovery media boots the signed recovery environment. Development/test media
  retains diagnostic and test entries. All artifacts live under ignored
  `build/testing/` with manifests and SHA-256 records; known-good stays
  untouched.
- Kernel mechanisms remain in ring 0: paging, scheduler, syscall entry,
  capabilities/IPC, basic block/display/input/PCI/ACPI mechanisms and a minimal
  trusted bootstrap loader. A small signed early loader reads trusted `.nexe`
  system components from the active NOVA FS slot; the signed storage service
  then owns filesystem policy and all higher-level file access. Existing
  `0x0410` calls 0–27 remain valid. New capabilities (4 KiB file-transfer
  records/streaming and bounded shared-memory graphics surfaces, plus needed
  service/session controls) are additive, versioned ABI extensions with
  security review and negative tests.

### 3.2 Services and libraries

- Trusted services live under `services/`: minimal supervisor, service manager,
  storage/filesystem, security/accounts/trust, settings, device manager,
  network, audio, display/compositor/window manager/input routing, session,
  package/update, notifications and accessibility. Each runs in its own ring-3
  process with a signed `.nexe` and declared capabilities. Boot-critical
  storage/input/display mechanisms stay in the kernel until the driver model is
  proven; the service manager orchestrates all ordinary services.
- Portable, host-testable policy stays in `crates/`. Fill `audio`, `networking`,
  `hal` and `device-manager` in place; add `crates/ui` and `crates/startup` when
  real code lands, plus other real shared crates only as needed. The shared
  UI/accessibility/localization layer is `crates/ui` plus
  `userland/libs/ui/`.
- Native filesystem, optional encryption, FAT32 ESP/removable path, namespace
  and permissions follow Section F. Storage service failure is restarted by the
  service manager; no kernel VFS bypass.

### 3.3 Security, formats, hardware and services

- `.nexe` is a versioned signed container around strict static ELF64;
  `.npkg`, `.ndrv` and `.nlib` follow G-01 to G-08. NOVA operates its own CA.
  Production private keys never enter Git. Production runs signed-only; dev
  builds have explicit unsigned mode and visible type. Repository metadata is
  signed with expiry/rollback protection. Trust store supports key IDs and
  revocation.
- Hardware scope is the approved x86-64 UEFI QEMU-validated profile: ATA/AHCI/
  NVMe, PS/2 keyboard/mouse, USB HID via xHCI-first stack, firmware framebuffer,
  Intel HDA playback, VirtIO-net/e1000e wired NICs, ACPI power/battery/thermal
  reporting. Wi-Fi, Bluetooth, USB audio/network, vendor GPU, SMP,
  suspend/hibernate/frequency scaling, TPM sealing/IOMMU enforcement and
  Secure Boot implementation are deferred and reported honestly. USB mass
  storage is not deferred ahead of desktop work: D-144 (Q-034) places it after
  AHCI/NVMe and before desktop work, with no implementation claim yet.
- Networking is a ring-3 service with IPv4, selected IPv6, DHCPv4/DNS/ICMP/UDP/
  TCP, mDNS resolution, profiles, real diagnostics and privacy-preserving
  hostname behavior. Audio is a ring-3 HDA/mixer service with capabilities,
  per-app volume, startup chime off by default and real QEMU verification.
- Services use reverse-domain IDs, built-in critical definitions plus TOML
  optional manifests, explicit dependencies and readiness, bounded timeouts/
  restarts/quotas, health checks, admin controls, signed service packages and
  capability-brokered discovery.

### 3.4 Settings, accessibility, graphics and applications

- Settings is a native full-screen utility sharing a typed layered backend,
  TOML human-readable system config/exports, protected key store, transactional
  migration/reset, admin locks and real service APIs. Notifications use a small
  service/banner layer without a desktop notification center.
- Accessibility is built into `crates/ui`, startup, installer, setup, Settings
  and test apps: keyboard-only operation, semantic accessibility tree, separate
  text/interface scaling, theme tokens including high contrast, reduced motion,
  captions/visual sound cues, signed accessibility service, local TTS if an
  approved engine passes review, and WCAG 2.2 AA principles without a
  certification claim. Unicode/UTF-8, fonts/fallback, shaping/BiDi if a vetted
  library passes review, no IME-engine claim, keyboard layouts and regional
  formats follow Section N.
- Graphics is software 2D composition to the framebuffer through a ring-3
  display service and window manager: isolated double-buffered window surfaces,
  damage/atomic commit, bounded shared-memory surface objects, versioned window
  protocol, focus/keyboard/pointer routing, pointer capture, neutral WM-drawn
  decorations, semantic accessibility integration, crash/hang recovery,
  headless and QEMU backends. One primary display; no Vulkan/OpenGL/vendor GPU
  claims. The test app has two movable/resizable windows, focus cycling,
  controls, text input, timer updates and clean close. It is not a desktop.
- Normal session shows a neutral NOVA landing screen with clock/status and
  shortcut help; Terminal is never automatic and opens with Ctrl+Alt+T in a
  window or full-screen. Utilities are Terminal, Settings, Files, System
  Monitor, Package Manager, Help, Installer, Recovery and Startup; no browser,
  media player, office suite or desktop shell. Terminal keeps its NOVA command
  language and gains Unicode/windowed support plus service-backed commands
  without POSIX pipes/scripting.

## 4. Repository move map (one approved move commit)

- `userland/supervisor/` → `services/supervisor/`
- `userland/storage-service/` → `services/storage/`
- `userland/terminal/` → `applications/terminal/`
- `userland/storage-probe/` → `tests/probes/storage-probe/`
- `userland/terminal-security/` → `tests/probes/terminal-security/`
- New `services/`: `service-manager`, `security`, `settings`, `device`, `network`,
  `audio`, `display`, `session`, `package`, `accessibility`, `notifications`
  (each created only when its real source lands; no placeholder directories).
- New `applications/`: `settings`, `files`, `system-monitor`, `package-manager`,
  `help`, `installer`, `recovery` (Terminal moves in; Startup stays in root
  `startup/`).
- New `startup/` (source/tests only); `crates/startup` and `crates/ui` when real;
  keep `userland/libs/ui/` for ring-3 client helpers; fill existing scaffold
  crates in place; add other shared crates only with real code.
- `devtools/` for Rust host tools that pack/validate/sign `.nexe/.nlib/.ndrv/`
  `.npkg` and repository metadata; `core/` stays shared Python build/test/
  capture/verify/badge tooling. No public `sdk/` tree yet.
- `assets/startup/`, `assets/audio/startup/`, `assets/audio/system/`, real
  fonts under `assets/fonts/`; `media/videos/{startup,installer,setup,graphics}/`
  for real demonstration captures; keep `media/` visual-only.
- New canonical docs under `documentation/` for startup, installer, first-run,
  service manager, storage/namespace, native formats/trust, device/network/
  audio, accessibility/localization, graphics foundations and pre-desktop
  acceptance; update stale ROADMAP, BOOT-PLAN, ISO-CONTENTS, PROJECT-STATUS,
  README, decision record, architecture and evidence documents after verified
  implementation.

## 5. Dependency-aware implementation sequence

1. **Plan and move foundation:** commit this register/plan; create the move
   commit and update build/embedding/test paths; re-run host, freestanding,
   Python and QEMU baseline. The 2026-12-17 FreeBSD VM failure was investigated
   and repaired on 2026-12-18; the job is now a blocking required check rather
   than an advisory retry.
2. **Trust, formats and host tools:** approve/pin crypto/shaping/format
   dependencies; build `devtools/` pack/verify/sign tools, public dev root,
   `.nexe/.npkg/.ndrv/.nlib` validation, trust store and signed repo metadata;
   add negative format/signature tests.
3. **Kernel and ABI extensions:** implement additive ABI support for bounded
   4 KiB file-transfer records/streaming, shared-memory graphics surfaces,
   service/session controls, boot-attempt markers and trusted early `.nexe`
   loading; add pointer input, ACPI power/battery, AHCI/NVMe, HDA, NIC and USB
   HID foundations; keep all existing tests and ABI calls.
4. **Storage, security and accounts:** native NOVA FS with CoW/checksums/
   transactions, FAT32 ESP/removable write path, permissions, optional
   encryption/recovery keys, backup archive, accounts/auth/Argon2id, trust
   store, capability enforcement and local audit/diagnostics. Test power loss,
   corruption, disk full, quota, cross-user isolation and malformed input.
5. **Service manager, settings, device manager and session:** manifests,
   dependencies/health/limits/restart, settings store/UI backend, device
   lifecycle, session/login/neutral landing screen, notifications and startup
   status IPC. Test crashes, quotas, upgrades/rollbacks and settings migration.
6. **Hardware services:** device manager drivers and QEMU tests for AHCI/NVMe,
   PS/2/USB HID, network service IPv4/IPv6/DHCP/DNS/mDNS, audio HDA service/
   mixer/startup sound, power/battery/thermal; unsupported hardware reporting.
7. **Graphics, UI and accessibility:** `crates/ui`, shared-memory surfaces,
   display service/window manager/input router, headless + QEMU framebuffer
   backends, accessibility tree/service/TTS decision, fonts/shaping/locales,
   Terminal Unicode/windowed update and two-window test app. Validate focus,
   input, isolation, crash recovery and accessibility.
8. **Startup, installer, first-run, recovery and updates:** `startup/` app and
   assets, startup modes/progress/sound, installer environment and ISO payloads,
   first-run setup, A/B update service, recovery environment, startup repair,
   backup/restore and media artifacts. Validate destructive confirmations,
   repair and rollback.
9. **Pre-desktop utilities:** Files, Settings, Package Manager, System Monitor,
   Help, Installer, Recovery UIs and enhanced Terminal, sharing UI toolkit and
   service APIs. No desktop shell.
10. **Integration, media, documentation and release gate:** build the three
    ISO artifacts reproducibly; run the full automated install → reboot →
    first-run → session → graphical test → shutdown/restart chain; capture real
    QEMU screenshots/videos; update all docs and decision records; run full
    Rust/Python/docs/ISO/QEMU/negative/reproducibility suites; rebuild from clean
    committed tree; merge, push, verify remote SHA and CI; keep known-good
    unchanged and candidate unpromoted.

## 6. Validation and acceptance gates

- Required existing checks remain: formatting, all workspace tests, Clippy for
  host/freestanding/test kernels, Python tests, repository verification, links,
  Markdown lint, badge checks, ISO construction and QEMU entries.
- New automated gates: installer on disposable ATA/AHCI/NVMe disks; UEFI boot
  and reboot into installed system; first-run resume/express/full paths;
  normal session and graphical test app; shutdown/restart; recovery/safe/
  diagnostic modes; boot failure and update rollback; corrupt/truncated/
  unsigned/unauthorized `.nexe/.npkg/.ndrv/.nlib`; filesystem torn-write/power-
  loss/corruption/disk-full/quota; user/app/service isolation; settings
  migrations; service crash/restart/limits; network/DHCP/DNS/IPv6; HDA actual
  playback; USB HID; compositor focus/input/window/accessibility.
- CI must be green for the pushed final commit, or every non-green job must be
  reported accurately. The FreeBSD VM tooling job failure was investigated and
  repaired on 2026-12-18 (Git safe directory in the guest, environment and
  commit checks, repeated tooling sequence, blocking after verified success);
  it is not renamed as success, and its scope remains VM Python tooling and
  repository checks only.
- Final candidate ISO(s) record exact clean source commit, size and SHA-256.
  Known-good ISOs stay byte-identical. Physical hardware is documented as
  untested unless owner-run tests are supplied.

## 7. Approved deferrals and honest limits

Wi-Fi/Bluetooth drivers; USB audio and USB networking (USB mass storage is
moved ahead of desktop work by D-144, Q-034, and is not implemented yet);
vendor GPU acceleration and GPU firmware; SMP; suspend/hibernate and CPU frequency
scaling; dynamic `.nlib` shared libraries; TPM sealing/measured boot/IOMMU
enforcement/Secure Boot implementation; full IME engines and CJK fonts; public
third-party repository publishing; physical-hardware validation; full IME/CJK
claims; and the entire desktop environment are deferred. Networking/audio are
validated only on the declared QEMU devices unless separately tested. TTS or
complex shaping may be limited if no dependency passes review, under the
approved fallback policy.

## 8. Pre-desktop completion inventory (2026-12-19)

Status labels: **Not implemented**, **Implemented, not verified**, **Verified
in QEMU**, **Verified on physical hardware** (none yet; physical validation is
deferred by R-07), **Deferred by approved decision**. QEMU evidence is never
physical-hardware evidence. The current candidate identity and exact test
results are recorded in [PROJECT-STATUS.md](../../PROJECT-STATUS.md).

| Area | Requirement | Status | Implementing code and tests | Remaining gap / dependency |
| --- | --- | --- | --- | --- |
| A. Kernel and boot | Approved uniprocessor kernel scope: UEFI/Limine boot, CPU/GDT/TSS/IDT/exceptions, APIC/timers, memory, address spaces, scheduler, syscalls, IPC, capabilities, PCI/ACPI, diagnostics | Verified in QEMU | `kernel/src/**`, `crates/**`; `python core/cli.py boot-test --all` (8 entries); host/freestanding tests and Clippy | Physical hardware deferred (R-07); no SMP (approved deferral) |
| B. Memory and processes | Allocator, isolation, mapping, teardown, generation handles, IPC timeout/cancel/peer death, limits | Verified in QEMU | `kernel/src/{memory,capability,ipc,scheduler,user_sched}.rs`, `crates/security`; boot and security self-tests, workspace tests | No new stress tests added in this pass |
| C. Devices and drivers | PCI/ACPI, ATA PIO, PS/2, xHCI + USB HID, framebuffer, HDA, virtio-net (e1000e runtime fallback wired, not acceptance-covered) | Verified in QEMU | `kernel/src/drivers/**`, `kernel/src/hardware.rs`, `crates/device-manager`; acceptance `usb`, `audio`, `network`, `window`; catalog host tests | **Not implemented** (D-144 pre-desktop order): VirtIO block, AHCI SATA, NVMe and USB mass storage; all are reported as unsupported. `.ndrv` loading **Not implemented**; physical validation deferred |
| D. Storage and filesystems | Block abstraction, GPT, FAT32 writable system runtime, FAT12/16 read-only, user data, logs | Verified in QEMU | `kernel/src/drivers/ata.rs`, `services/storage/**`, `crates/filesystem`; `storage_write`, acceptance `logging`, `ui`, `audio`, `update`, `recovery`, `install`, `boot-switch`; CPU-host tests | FS-1 (2026-12-26) added bounded NovaFS runtime read/write and per-user storage authorization. A unified NovaFS namespace service, per-user disk quotas, encryption, FAT repair and full power-loss handling remain **Not implemented**; exFAT and other official formats are **Not implemented** |
| E. Disk-backed executable loading | Signed `.nexe` from installed system, trust policy, dev/prod keys, revocation, `.nlib`/`.ndrv`/`.npkg` loading | Verified in QEMU for disk-backed signed `.nexe` launch and tampered-file rejection; embedded signed verification verified in boot self-test | `kernel/src/nexe.rs`, `kernel/src/service.rs`, `crates/signed-format`; acceptance `install`, `disk-nexe`; boot self-test | Development trust root only; production/development key separation and revocation enforcement **Not implemented**; `.nlib`/`.ndrv`/`.npkg` runtime loading **Not implemented** |
| F. IPC and service communication | Bounded synchronous copy-through IPC, handle transfer, revocation, timeouts, cancellation, peer death | Verified in QEMU | `kernel/src/ipc.rs`, `kernel/src/capability.rs`, `crates/security`; host tests and boot self-tests | General shared memory and async queues remain not implemented by design |
| G. Service manager | Dependency-ordered startup, health/liveness, restart/backoff, shutdown, manifests, capability assignment, resource limits | Verified in QEMU for boot startup of nine services, registry resolution and on-demand display start; restart/backoff, timeouts and stop ordering host-tested | `crates/service-manager`, `services/service-manager`, `kernel/build.rs`; `cargo test -p nova-service-manager` (48 tests); acceptance `logging`, `ui`, `window` | TOML optional manifests, idle-stop policy, quotas and ordered shutdown **Not implemented**; runtime fault-injection not run |
| H. Networking | Ethernet, ARP, IPv4, DHCPv4, ICMP, UDP, TCP, DNS, IPv6/NDP/SLAAC, mDNS, profiles, per-app API | Verified in QEMU for virtio-net DHCP/ARP/ICMP/UDP/TCP/DNS lookup; remainder **Not implemented** at runtime (library/host-tested only) | `services/network`, `crates/networking`; acceptance `network` with host UDP/TCP echo peers and DNS lookup | IPv6/NDP/SLAAC, mDNS, static/profile config and per-app socket API not wired to runtime; e1000e self-test not covered by acceptance |
| I. Audio | HDA output, startup chime opt-in (off by default), mixer/volume | Verified in QEMU (HDA output and opt-in chime); volume/mixer host-tested | `kernel` HDA driver, `services/audio`, `crates/audio`; acceptance `audio` | Per-application streams, persistent volume settings and capture are **Not implemented**; audible physical output not verified |
| J. Display and graphics foundation | Framebuffer, display service, software compositor, surfaces, window lifecycle, focus, input routing, two-window test | Verified in QEMU | `services/display`, `crates/graphics`, `crates/ui`, `tests/apps/window-test`; acceptance `window`, `ui` | Modes/scaling, compositor crash recovery, accessibility tree over IPC **Not implemented**; desktop shell out of scope |
| K. Accounts and authentication | Local accounts, password hashing, sign-in, session lifecycle, admin elevation, lock/recovery | Account creation and persistence verified in QEMU (`install`); no runtime login/session gating or sign-in | `services/accounts`, `crates/accounts`, `services/setup`; acceptance `install` | Login UI, supervisor session handoff, elevation, lockout and recovery flows missing |
| L. Installer | Native installer environment, target planning, ESP/system/data volumes, copy/verify, boot entry, installed-disk boot | Verified in QEMU (`install`): keyboard confirmation, 40-file write including generated A/B Limine configuration and slot B kernel, read-back verification, host disk check, installed-disk boot via the slot A kernel | `services/installer`, `crates/installer`, `crates/updates/src/bootentry.rs`, `kernel/src/service.rs`; acceptance `install`, `boot-switch`; installer and boot-entry host tests | Legacy-IDE ATA only (target primary master, source primary slave); no AHCI/NVMe; no selectable installation profile; slow under software emulation; installed systems use A/B entries but there is no separate recovery entry or Limine boot-attempt counter |
| M. First-run setup | Welcome, language/region, keyboard, accessibility, account, privacy, network, hardware, apps, resume, persistence | Verified in QEMU (`install`) for keyboard-driven account creation, persisted settings and completion marker, setup skip on second boot, and neutral-session handoff; non-default choices and optional components not implemented | `services/setup`, `crates/setup`, `startup`; acceptance `install` | Region/display/privacy/audio steps use fixed defaults; resume/interruption, network configuration, required-vs-optional application selection missing; owner decision needed on profile contents |
| N. Package management | `.npkg` metadata/signatures/dependencies, install/remove/update/rollback/history | Not implemented (UI lists packages; service returns `STATUS_NOT_SUPPORTED`) | `services/package`, `crates/package`, `applications/package-manager` | Real transactions, verification wiring, rollback, repositories and installed inventory missing |
| O. Updates and recovery | A/B slots, signed updates, staging, boot switch, rollback, recovery environment, repair, backup, encryption recovery | Verified in QEMU: metadata staging, real Limine A/B default-entry switch, slot B kernel boot, healthy boot, candidate-failure rollback restoring the slot A entry, interrupted staging, corrupt-metadata recovery and recovery entry sync (`update`, `recovery`, `boot-switch`). Separately bootable recovery environment, bundle signature/ABI/downgrade checks, backup/restore and encryption recovery **Not implemented** | `services/update`, `services/recovery`, `crates/updates` (`bootentry`, `storage`, `engine`), `crates/recovery`, `kernel/src/bootslot.rs`; acceptance `update`, `recovery`, `boot-switch`; boot-entry host tests | Recovery is still a normal-boot service (no separate recovery boot entry/ISO); Limine has no boot-attempt counter/fallback, so a candidate kernel that fails before the update service runs needs the boot menu or recovery; bundle signature/ABI/downgrade enforcement and update signing are missing; both ESP kernel files are identical copies of the current kernel and update bundles cannot replace a kernel image yet |
| P. Settings and applications | Terminal (no auto-launch), Files, Settings, System Monitor, Package Manager, Help, Startup | Verified in QEMU for launch/close, runtime logs and Settings verbosity persistence; deeper app functions partial | `applications/**`, `services/settings`, `crates/settings`, `crates/ui`; acceptance `ui`, `window` | Advanced file operations, package actions and monitor detail not complete; Terminal remains NOVA-native |
| Q. Accessibility and localization | Semantic tree, screen reader, TTS/fallback, scaling, contrast, keyboard-only, layouts, localization | Not implemented as a complete feature (window-level semantic data exists) | `crates/ui` semantic structures; host tests | Accessibility service, TTS, scaling/contrast validation, localization beyond English baseline missing; TTS/shaping/CJK fallbacks approved by N-02/N-03/R-07 |
| R. Security | Capability enforcement, isolation, signing, package signing, key management, account security, encryption, audit, Secure Boot/TPM/IOMMU reporting | Verified in QEMU for capability/IPC isolation, embedded `.nexe` verification, disk-backed `.nexe` verification and tampered-file rejection; remainder partial or **Not implemented** | `kernel/src/{capability,ipc,service,nexe}.rs`, `crates/security`, `crates/signed-format`; boot security tests; acceptance `install`, `disk-nexe` | Secure Boot/TPM/IOMMU state reporting, encryption, package/update signing enforcement, production trust store and revocation missing (J-03/J-04 approved policy; TPM/IOMMU enforcement deferred) |

Owner decisions applied on 2026-12-20: `CI-REPAIR-REPORT.md` and
`K4-COMPLETION-REPORT.md` were removed; `ASSET-MEDIA-ORGANIZATION-REPORT.md`,
`EVIDENCE-INDEX.md`, `KERNEL-ARCHITECTURE-SCOPE.md`,
`KERNEL-COMPLETION-CRITERIA.md` and `KERNEL-COMPLETION-REPORT.md` were kept;
`KERNEL-HARDWARE-VALIDATION-PLAN.md` was merged into the active
[hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
and removed; and JavaScript and TypeScript documentation stays separate (the
earlier consolidation suggestion is withdrawn). The owner confirmed the three
remaining reports one at a time and chose to keep all three:
`KERNEL-V1-READINESS.md`,
`LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` and `PHASE-3-CLOSEOUT.md`.
Other open owner decisions for this milestone are installation-profile
contents, encryption-key setup placement (F-04 vs C-11), dual-boot default
boot entry, and creating installation or recovery media from inside the
installed system. File deletions and consolidations wait for explicit owner
answers.

[Back to top](#nova-os-pre-desktop-milestone-plan-and-decision-register)
