# NOVA OS Project Decisions

**Status:** Active decision record.
**Last updated:** 2026-12-26

This is the record of settled direction. A decision is not deleted when it
changes; it becomes `superseded` and points to its replacement. Anything not
listed here is either an open question or an ordinary engineering choice made
inside a subsystem.

**Status values:** `accepted` (settled), `provisional` (current working
direction, may change), `superseded` (replaced), `open` (not decided).

---

## 1. Product and platform

| ID | Decision | Status |
| --- | --- | --- |
| D-001 | NOVA OS is an independent operating system. It is not based on Linux, Unix or Windows. | accepted |
| D-002 | "NOVA OS" is a working product name. Final branding is not settled. | provisional |
| D-003 | x86-64 is the first target architecture. Other architectures are future ports. | accepted |
| D-004 | The boot path is UEFI firmware with Limine. Custom bootloader work is not a prerequisite. | accepted |
| D-005 | Rust `no_std` is used where a component has no hosted environment. | accepted |
| D-006 | The kernel direction is modular monolithic, subject to review as subsystems appear. | provisional |
| D-007 | The project makes no claim of universal hardware compatibility. Support is reported per validated device and configuration. | accepted |
| D-008 | The first physical development target is the owner's Lenovo LOQ 15ARP9. It is a development target, not a compatibility claim. | accepted |
| D-009 | Virtual machines are validated before physical hardware. | accepted |

---

## 2. Language policy

| ID | Decision | Status |
| --- | --- | --- |
| D-010 | Rust is the primary implementation language by current practice. Every component's language is justified on its own merits. No language is mandated by quota, and configuration formats are not programming languages. | accepted |
| D-011 | Rust is the current kernel and crate language. This is a present fact, not a universal rule. | accepted |
| D-012 | C, C++, C#, Python, Lua and GLSL may be used where a component justifies them. | superseded by D-073 |
| D-013 | TOML, JSON and CFG are configuration and data formats, not programming languages. Documentation must not list them as languages. | accepted |
| D-014 | The kernel must not depend on a managed runtime. | accepted |

Supersedes the earlier "Rust-first, Rust is the preferred implementation
language" policy, which appeared in the README and design principles.

Wording note (2026-12-10): an earlier version of D-010 said only that language
is chosen per component with no quotas. That satisfied "no privileged status"
but did not state the practical position. The current wording states both: Rust
is primary in practice, and no language is mandated. This is a wording change,
not a change of direction.

---

## 3. Operating model and profiles

| ID | Decision | Status |
| --- | --- | --- |
| D-015 | There is one everyday operating mode. There is no separate "Core Mode" and "Desktop Mode". | accepted |
| D-016 | Recovery, installer, diagnostics and development tools are specialized environments or utilities, not everyday modes. | accepted |
| D-017 | First-run setup offers profiles: Everyday, Gaming, School, Work, Creative, Development, Privacy and Accessibility, plus Custom with protected core. Profiles are configuration bundles that can be combined and changed later. | accepted |
| D-018 | Every profile screen explains installs, components, services, storage and RAM estimates, power and performance effects, permissions and reversal. | accepted |
| D-019 | Hardware-based profile suggestions are optional. Nothing is installed without explicit user consent. | accepted |

Supersedes the "Core Mode" and "Desktop Mode" section of the README.

---

## 4. Development and production builds

| ID | Decision | Status |
| --- | --- | --- |
| D-020 | The private development build has the complete development toolset available and installed by default. | accepted |
| D-021 | Development tools launch on demand. Only essential services start automatically. | accepted |
| D-022 | The public production build uses a curated set. Optional development tools can be installed. | accepted |
| D-023 | Development and production have separate build configurations, credentials and signing keys. | accepted |
| D-024 | The developer control centre covers build tools, kernel logs, diagnostics, driver and device information, testing and experimental controls. It is a control panel, not a console, and is restricted in production. | accepted |
| D-025 | A development reset and first-run simulation are supported, safely and reversibly. | accepted |

---

## 5. Service manager

| ID | Decision | Status |
| --- | --- | --- |
| D-026 | A built-in service manager shows purpose, dependencies, state, CPU and RAM use, startup and trigger behaviour, permissions, essential/optional/third-party status and diagnostic history. | accepted |
| D-027 | Administrators may override practically all service settings, including advanced services, with safeguards. | accepted |
| D-028 | Ordinary users have protected controls that cannot break boot, security or data integrity. | accepted |
| D-029 | Safeguards apply to administrators too: explain risk, confirm high-risk changes, prevent unrecoverable boot failures where possible, log changes, and provide recovery and repair. | accepted |

---

## 6. Privacy and telemetry

| ID | Decision | Status |
| --- | --- | --- |
| D-030 | No account is mandatory. Local-only use is supported. | accepted |
| D-031 | Personal data is local-first. There is no automatic cloud synchronisation. | accepted |
| D-032 | One central privacy and diagnostics area lists every telemetry category. | accepted |
| D-033 | Per-application permission controls and overrides are required: denied by default for sensitive access, explicitly granted, revocable and enforced by trusted services. | accepted |
| D-034 | Local diagnostics, telemetry measurement, user export and network transmission are separate concepts and are labelled separately. | accepted |
| D-035 | There is no undisclosed telemetry upload. | accepted |
| D-036 | Local diagnostics are compact, structured, rotated, compressed and retention-controlled, with a user-selectable path. | accepted |
| D-037 | Network features explain what is sent and why. | accepted |

---

## 7. Appearance and accessibility

| ID | Decision | Status |
| --- | --- | --- |
| D-038 | System-wide light, dark, high-contrast and automatic themes, accent colours and an OLED true-black option. | accepted |
| D-039 | Text scaling and interface scaling are separate, with an optional linked toggle. | accepted |
| D-040 | Cursor settings, reduced motion, keyboard navigation, screen reader and colour-vision support are baseline features. | accepted |
| D-041 | Context menus, dialogs and built-in utilities follow the global theme. | accepted |

---

## 8. Applications and ecosystem

| ID | Decision | Status |
| --- | --- | --- |
| D-042 | Official applications use independent names. A mandatory "NOVA" prefix is not used. | accepted |
| D-043 | Application names are not settled. Current names are working examples only. | provisional |
| D-044 | `.nexe`, `.nlib`, `.ndrv` and `.npkg` are proposals, not specifications. | superseded by G-01/D-100 |
| D-045 | A broad language ecosystem requires toolchains, ABI, runtimes, APIs, debugging and a sandbox. Literally every language is not promised. | accepted |
| D-046 | The future store supports official, verified third-party, community, private and external installs across multiple repositories. | provisional |
| D-047 | Public third-party publishing is deferred until NOVA 1.0 or owner-declared readiness. | accepted |
| D-048 | Publishing is intended to be free. A studio website and accounts are future work. | provisional |
| D-049 | The browser direction is Chromium first, behind an engine abstraction, with no implementation now. | provisional |
| D-050 | Network Hub and rich cross-device services are future product work, not kernel work. | provisional |

Supersedes the README's use of "NOVA Explorer", "NOVA Task Monitor" and
"NOVA Taskbar" as settled product names.

---

## 9. GPU and drivers

| ID | Decision | Status |
| --- | --- | --- |
| D-051 | The GPU architecture is vendor-neutral across NVIDIA, AMD and Intel. | accepted |
| D-052 | NVIDIA is the first research target because of the RTX 4060 Laptop GPU on the development machine. | accepted |
| D-053 | Do not contact NVIDIA yet. | accepted |
| D-054 | Do not implement a GPU driver now. | accepted |
| D-055 | Do not assume NVIDIA's Linux open modules can be compiled into NOVA OS. | accepted |
| D-056 | Research covers GSP, firmware, module dependencies, user-space components, licensing and exact GPU IDs. | accepted |
| D-057 | The bootloader-provided framebuffer stays as the display path and the fallback. | accepted |
| D-058 | Driver progression is: PCI enumeration and identity, resource mapping, interrupts, DMA and IOMMU, driver model, vendor-neutral GPU interface, vendor feasibility and prototype, GPU memory and command submission, acceleration and APIs. | accepted |
| D-059 | NVIDIA GSP means GPU System Processor. A Windows `nvidia-smi` result of "GSP Firmware Version: N/A" reports driver state, not hardware absence. | accepted |
| D-060 | NVIDIA's Linux open GPU kernel modules are dual MIT/GPLv2 for the linked Linux module, with per-file MIT. Exact terms must be rechecked before any reuse. | accepted |
| D-061 | AMD and Intel are evaluated later through the same vendor-neutral interface. | accepted |

Full detail:
[`../hardware/HARDWARE.md`](../hardware/HARDWARE.md).

---

## 10. Licensing

| ID | Decision | Status |
| --- | --- | --- |
| D-062 | Do not change licenses, SPDX metadata, legal wording, copyright or trademarks without owner approval. | accepted |
| D-063 | The root workspace reports GPL-3.0-or-later. This is not assumed to be the final license for every future component. | provisional |
| D-064 | Legal text is preserved exactly. | accepted |
| D-065 | Maintain a third-party inventory and record firmware and binary redistribution duties. | accepted |
| D-066 | Attribution alone does not satisfy every license. Legal review is required before public distribution. | accepted |

---

## 11. Repository and documentation

| ID | Decision | Status |
| --- | --- | --- |
| D-067 | `documentation/` is the single documentation root. Do not create `docs/`. | accepted |
| D-068 | `tools/` and the protected C source `tools/limine/limine.c` must not be edited, reformatted, moved or deleted. | accepted |
| D-069 | No deletion, destructive cleanup, force push or history rewrite. | accepted |
| D-070 | Source restructuring and file moves need separate approval and a dedicated branch. | accepted; branch requirement superseded by D-111 |
| D-071 | Documentation must label claims as implemented, tested, runtime-verified, planned or deferred. | accepted |
| D-072 | Documents are named `UPPERCASE-WITH-HYPHENS.md`; directories are lowercase. | accepted |
| D-073 | C and C++ remain under evaluation. No C/C++ toolchain or NOVA-owned C/C++ code is adopted until a named component justifies it with owner approval. Vendored Limine C is protected third-party input. C#, Go, Kotlin, Java, JavaScript, TypeScript, Lua, WebAssembly, GLSL, HLSL and WGSL remain not adopted; Rust, Python, PowerShell, Shell and x86-64 assembly keep their documented host/kernel roles. | accepted |
| D-074 | Cargo remains the primary Rust build system. Do not add a project-owned Makefile now; the only tracked Makefile belongs to vendored Limine. Add a Makefile only for a concrete non-Cargo workflow need with owner approval. | accepted |
| D-075 | Local tooling is log-free by default: build/promotion print to the terminal with optional `--report PATH`; boot-test uses cleaned system-temp diagnostics with optional `--report-dir DIR`; VM and capture use terminal/temp serial output with optional `--serial-log PATH`. The single validation record is `build/testing/nova-os-uefi-candidate.validation.json`; routine legacy logs/reports are disposable. | accepted |
| D-076 | `media/` is visual-only. The nonvisual `media/evidence/` tree is retired; old records remain in Git history/CI, and `core/media.py` rejects nonvisual files under `media/`. | accepted |
| D-077 | All 372 `.gitkeep` placeholder files and their empty directories are removed, including empty placeholders under protected `tools/` and `boot/` under an explicit owner exception. Real files stay; create directories with their first real file. | accepted |
| D-078 | Terminal stays under `userland/terminal` during the scheduling milestone; a separate owner-approved move to `applications/terminal/` is deferred and the security probe moves to a test/tooling path when that move happens. Future NOVA development tools live in `devtools/`; `applications/<app>/` is only for end-user applications; engines stay deferred until real code exists. | superseded by D-109 (move map) |
| D-079 | Empty root `audio/`, `configuration/`, `compatibility/`, `benchmarks/`, `examples/` and `recovery/` trees are removed and boundaries are defined only when real content exists. First real audio assets use `assets/audio/` (replacing the empty `assets/sounds/` category); tool configuration stays in standard root locations. | accepted |
| D-080 | All Windows task scripts are thin wrappers over `scripts/windows/nova.ps1` and the shared Python CLI after parity fixes to `core/report_toolchains.py` (the report command was removed later by D-091); no duplicated implementation remains in those scripts. | accepted |
| D-081 | Milestone 2 process lifecycle/service supervision begins with a minimal kernel-owned or embedded-service supervisor and lifecycle contracts; a ring-3 service manager waits for milestone 3 capabilities/IPC and milestone 4 disk loading. | accepted |
| D-082 | Milestone 1 scheduler direction: user-mode timer preemption only with bounded non-preemptible ring-0 code, a dedicated idle stack, validated Blocked/Sleeping states, fixed per-slot waits, keyboard IRQ wake-only behavior, EOI-before-switch ordering and task-fault containment for corrupt saved FPU state. ABI `0x0410` and process snapshots keep blocked/sleeping tasks as Running; Sleeping is internal/test-only; no new user sleep or general synchronization ABI yet. | accepted |
| D-083 | Owner approved protected-path exceptions for placeholder cleanup under `tools/` and `boot/` and for documentation-only edits to `tools/README.md` and `licenses/README.md`; no licence or protected payload text is changed. | accepted |
| D-084 | Owner-approved IPC architecture is Option A: synchronous copy-through request/reply IPC with per-process generation-tagged handles, explicit object types and rights, bounded payloads and handle-transfer lists, endpoint send/receive/call/reply/cancel, one-shot reply handles, privilege-nonincreasing transfer, close/revocation, timeout/cancellation, peer-death handling, stale-handle rejection and deterministic teardown cleanup. No persistent kernel payload staging buffer and no general shared memory in this milestone; interfaces remain extensible to later asynchronous queues and shared-memory objects. | accepted |
| D-085 | Owner-approved storage architecture is hybrid and read-only: the kernel owns the read-only ATA transport, isolation, capability enforcement and bounded block access; a trusted ring-3 storage/filesystem service owns GPT/FAT parsing, mounts, namespace, path validation and file/directory handles; ordinary applications access files only through the service and never receive block-device handles. Writable storage is deferred. | superseded by D-099 (writable storage) |
| D-086 | ABI `0x0410` is extended additively with calls 17-27 using four arguments `(req_ptr, req_len, resp_ptr, resp_len)` with the fourth argument in `r10` and versioned fixed request/response records. Calls 0-16, fixed layouts and the four-entry process snapshot are unchanged. Legacy top-five `ERROR_*` values remain for syscall-level failures; new calls return zero when a response record is written and carry detailed signed 32-bit `STATUS_*` in the record. `SYS_EXIT` rejects statuses in the top-five error range with `ERROR_ARGUMENT`, so `SYS_WAIT` cannot return an error-looking success value; high fault statuses remain valid and distinct. | accepted |
| D-087 | The bootstrap supervisor is a minimal ring-3 process launched by the kernel from an embedded ELF with one kernel-granted `ServiceControl` handle. It starts the trusted storage service, runs an ordinary probe with a rights-limited endpoint capability, waits for probe exit 0, then starts the Terminal. The supervisor, probe and Terminal receive no block handle. This refines D-081: the minimal ring-3 bootstrap supervisor is permitted with the implemented capability/IPC layer; a general service manager and disk-backed executable loading remain deferred. Updated by the 2026-12-17 stabilization: the production supervisor starts the startup overlay and storage service, queries real volume state over IPC and never launches the probe; the probe is isolated in the `storage_probe` diagnostic test. | superseded by D-096 (service manager/startup architecture) |
| D-088 | Corrected memory budget: the measured normal kernel image is 1,060 pages (4.14 MiB) and already includes embedded ELF bytes in `.rodata`; the separate 56-frame embedded-image allowance is removed as a double count (56 frames is only the Terminal's loaded image pages). The 1 MiB heap is 256 separately allocated frames, not `.bss`. The measured allocator baseline is 280 frames and normal steady state is 398 frames. Existing process/task/frame/table/heap/loader limits are not increased; only the trusted storage service receives an explicit 8-page (32 KiB) stack because the default 16 KiB stack faulted in nested GPT/FAT parsing with live 4 KiB sector buffers. | accepted |
| D-089 | Owner-approved installer architecture is Option 2: develop the installer environment inside a native NOVA environment using an existing supported loading mechanism, implement installer logic as a shared Rust component, and package the eventual installer as a native `.nexe` executable. A bootable ISO is not a `.nexe` executable. The installer is not implemented in this milestone; `.nexe` remains a provisional format proposal under Q-003. | accepted |
| D-090 | Complete repository language reporting is integrated into the existing NOVA badge system: `core/badges.py` fetches the GitHub Languages API, stores all byte counts in `assets/badges/data.json`, and renders `assets/badges/generated/languages.svg` listing every detected language, including below-1% languages. `.github/workflows/badges.yml` refreshes it automatically; no separate `languages.py` or `LANGUAGES.md` system is created and no percentages are hardcoded. `.gitattributes` was verified correct for all tracked source files; no rule change was needed. Updated by the 2026-12-17 stabilization: language percentages use exact integer one-decimal round-half-up formatting matching GitHub display precision, with `<0.1%` for positive values that round to zero, `0%` for zero bytes and `unavailable` for no total; exact bytes remain in `data.json`. | accepted |
| D-091 | Redundant host tooling was removed: `core/report_toolchains.py`, `core/test_report_toolchains.py`, `scripts/unix/report.sh`, `scripts/windows/Report-Toolchains.ps1` and the `report` CLI command (covered by `nova env` and build metadata), and `core/test_repository.py` (its `.gitkeep` invariant moved into `core/verify.py`). `capture_evidence.py`, `test_reporting.py`, `test_media.py`, `test_links.py`, `test_badges.py` and `test_language_classification.py` remain because each covers a NOVA-specific capture, validation or reporting responsibility. | accepted |
| D-092 | Next-stage source structure keeps trusted ring-3 services under `userland/<service>/` and uses existing real crates for portable policy; no empty placeholder trees are created. Moving services or Terminal, and filling or retiring the four remaining scaffold crates (`audio`, `networking`, `hal`, `device-manager`), require a separate owner-approved move map or decision. | superseded by D-109 (move map) |
| D-093 | Disk-backed ELF loading is not implemented in this milestone. The storage-service read-only file-read IPC boundary exists, but executable loading from disk needs an owner decision on who may authorize execution and a separate bounded kernel/trusted-loader streaming design with explicit capability grants and QEMU negative tests. Embedded/in-memory ELF loading remains the only executable path. | superseded by D-100 (signed `.nexe` disk loading) |

## 12. Open decisions

These remain open and non-blocking unless their subsystem starts:

| ID | Question | Affects |
| --- | --- | --- |
| Q-001 | Final product name and branding. `NOVA OS` remains the approved working name. | Everything user-facing |
| Q-002 | Final official application names. Working names are approved for this milestone. | Desktop, store, SDK |
| Q-007 | Final license position for components that may combine with MIT/GPLv2 vendor code. No vendor GPU code is in scope. | Licensing, GPU |
| Q-011 | Whether the owner's personal guide is committed to the repository. | Documentation |

### Resolved questions

| ID | Resolution |
| --- | --- |
| Q-003 | Resolved: adopt `.nexe`, `.nlib`, `.ndrv` and `.npkg` as versioned NOVA formats; implement `.nexe` and `.npkg` paths now, with `.nlib` static-only and `.ndrv` defined for the trusted driver manager (G-01 to G-09/D-100). |
| Q-014 | Resolved 2026-12-21: owner chose option A. Official long-term list is FAT12/16/32, exFAT, NTFS, ext2/3/4 and NovaFS; UDF for optical/large writable removable media once driver support exists; Btrfs/XFS conditional after a validated full read/write/format implementation; HFS+/APFS/ZFS/ReFS/F2FS/ISO 9660 not official. Recorded as D-124; F-01 amended. |
| Q-015 | Resolved 2026-12-21: owner chose option A (D-125). Foreign-volume detection/validation is read-only; clean removable volumes may show a read-only mount offer; writable mounts need an explicit user action/grant; dirty, hibernated, Fast Startup, pending-log or unsupported-feature volumes refuse writes with a visible reason; no automatic journal replay, dirty-flag clearing or repair. |
| Q-016 | Resolved 2026-12-21: owner chose option A (D-126). Every official format becomes formattable after its gates pass; the installer may create/format its selected partitions; elevated Settings storage management may format eligible existing data or removable partitions; the running OS never formats a system partition; every format needs the required warning, explicit confirmation and final cancel. |
| Q-017 | Resolved 2026-12-21: owner chose option A (D-127). Foreign volumes use an explicit volume-level mount grant; foreign uid/gid, SIDs and ACLs are not treated as NOVA identities; supported metadata is preserved where practical and unsupported security features are reported; grants and removable handoff are explicit. |
| Q-018 | Resolved 2026-12-21: owner chose option A (D-128). The top bar/dock presents tray indicators and notification banners on behalf of the trusted notification service; no separate persistent notification overlay exists; menus and the notification list are transient views. |
| Q-019 | Resolved 2026-12-21: owner chose option A (D-129). Trusted update/package services with an approved role may continue downloads after their window closes; ordinary applications stop at window close unless the user grants a declared background-download role; progress and Cancel stay visible. |
| Q-020 | Resolved 2026-12-21: owner chose option A (D-130). One background role per permission, declared in the signed package manifest and denied by default; granted explicitly per application; visible with Stop; auto-stops when the declared work ends; revoked if an update adds a new role. |
| Q-021 | Resolved 2026-12-21: owner chose option A (D-131). Startup list is empty by default; an application can only open a Settings request and never adds itself; the user sees permissions, resource impact and start reason before enabling or disabling an entry; Safe mode ignores the list. |
| Q-022 | Resolved 2026-12-21: owner chose option A (D-132). Essential services never stop; optional services are classified by trigger and idle condition, demand-start, and stop after a configurable idle period (for example 5 to 10 minutes) when no clients, handles, jobs or device state need them, with tested restart. |
| Q-023 | Resolved 2026-12-21: owner chose option A (D-133). Applications report dirty state and respond to close; the OS shows a Save / Discard / Cancel fallback prompt when needed; after a fixed bounded wait (for example 5 seconds) an unresponsive app may be force-closed only after explicit confirmation with a lost-work warning; Cancel aborts the close or logout. |
| Q-024 | Resolved 2026-12-21: owner chose option A (D-134). The session manager restarts the top bar/dock with bounded backoff (for example up to three attempts in a short window); windows, applications and the compositor survive; repeated failure shows a visible recovery state and never loops. |
| Q-025 | Resolved 2026-12-21: owner chose option A (D-135). The top bar shows a small activity indicator while a declared background task or user-approved long job runs; clicking opens System Monitor listing processes and services with CPU, memory, I/O, permissions, start reason, idle state and Stop; shared metric services feed both views. |
| Q-026 | Resolved 2026-12-21: owner chose option A (D-136). Keep a small FAT32 ESP/boot partition with Limine, A/B kernels, boot config, signed read-only early ring-3 loader and recovery fallback; system slots use a user-selected official filesystem that passes early read-only boot, dirty-refusal and recovery tests (initially NovaFS and FAT32); the kernel still verifies every .nexe. |
| Q-027 | Resolved 2026-12-21: owner chose option A (D-137). Guided default keeps ESP, System A, System B, Recovery and user Data (five roles); advanced layout allows those mandatory roles plus optional application, shared-data, temporary and extra data partitions with independent filesystem choice for each new partition; recovery and A/B slots stay required; users are not forced to add optional roles. |
| Q-028 | Resolved 2026-12-21: owner chose option A (D-138). GPT for NOVA-managed installs; read-only inspection of existing GPT/MBR where validated; MBR creation only after separate validation and owner approval; no partition resizing until an offline filesystem-specific implementation passes backup, preflight, power-loss and independent-check tests; never automatically shrink Windows or Linux partitions. |
| Q-029 | Resolved 2026-12-21: owner chose option A (D-139). Preserve supported metadata within a volume and across same-format copy; on cross-format copy, show what cannot be preserved or will be converted before proceeding and never silently drop it; unsupported features block writes and mount read-only or refuse with a clear reason where safe; preserve foreign ACL/SID/uid metadata where allowed without treating it as NOVA identity policy. |
| Q-030 | Resolved 2026-12-21: owner chose option A (D-140). Optional per-partition encryption chosen at install or format for system, user-data, removable, backup and recovery volumes; local recovery keys and offline use only; shared volumes use a compatible standard only where a reviewed implementation exists, otherwise NOVA-layer encryption only with an explicit warning that the other OS cannot read the volume. |
| Q-031 | Resolved 2026-12-21: owner chose option A (D-141). One random data key per encrypted volume; wrapped key slots for user passphrases and recovery keys; system volumes unlock at boot with passphrase or recovery key and data/removable volumes at mount; passphrase changes rewrap the data key; data-key changes require verified re-encryption; recovery keys are saved by the user offline; no TPM required; rotation requires confirmation, backup and crash tests. |
| Q-032 | Resolved 2026-12-21: owner chose option A (D-142). Standard users can view volume details and refusal reasons, mount explicitly granted volumes, safely eject their own removable media, and change labels only where granted; administrator elevation is required for partitioning, formatting, check/repair, granting access to other users, and encryption/key changes; the installer controls its selected layout during installation. |
| Q-033 | Resolved 2026-12-21: owner chose option A (D-143). Never mount removable media writable automatically; clean media may show a read-only offer; optional user-enabled per-user auto-mount-as-read-write preference with a visible grant; unexpected removal fails pending I/O, invalidates handles, preserves apps and other volumes, never repairs automatically; reinsertion offers a mount and never auto-writes. |
| Q-034 | Resolved 2026-12-21: owner chose option A (D-144). Harden ATA PIO, add VirtIO block for QEMU test loops, then AHCI SATA and NVMe, then USB mass storage through xHCI before desktop work; optical read later. Amends D-103 to move USB mass storage ahead of desktop work; USB audio/network remain deferred. |
| Q-035 | Resolved 2026-12-21: owner chose option A (D-145). Always show unsupported or unrecognized partitions with stable ID, capacity, validated filesystem type or "unrecognized" label, and a clear refusal reason; never auto-mount or auto-format; format only as an explicit confirmed authorized action; no raw block access in Files. |
| Q-036 | Resolved 2026-12-21: owner chose option A (D-146). Basic metadata everywhere; on-demand read-only advanced details for supported features; edits only through trusted dialogs or administrator storage management; unsupported or read-only features labelled and never silently converted. |
| Q-004 | Resolved: NOVA operates its own root CA with Ed25519 and SHA-256, offline owner-held production root, separate development keys outside Git, and signed revocation data (G-04). |
| Q-005 | Resolved: inherit firmware-assigned PCI BARs; defer reassignment (K-02). |
| Q-006 | Resolved: software 2D composition and bounded shared-memory surface objects first; no Vulkan surface extensions or GPU acceleration (O-02). |
| Q-008 | Resolved: keep documentation in existing `documentation/` folders; do not create `documentation/engineering/` (R-06). |
| Q-010 | Resolved: approved move map in R-01 and section 4 of `PRE-DESKTOP-MILESTONE-PLAN.md`; one dedicated tested move commit. |
| Q-012 | Resolved: local diagnostics off by default; when enabled, bounded rotated/compressed with 7-day default retention, `/system/diagnostics` and `/users/<name>/diagnostics`, user-selectable path, no automatic upload (J-02). |
| Q-013 | Resolved: correct `documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md` to say uniprocessor is the owner-approved working profile, not final universal architecture (R-06). |

---

## 13. Pre-desktop milestone approval (2026-12-17)

**D-094** — The owner approved the consolidated pre-desktop decision register,
architecture, repository move map and dependency sequence as written. The full
128-decision register (sections A–R) is
[`PRE-DESKTOP-MILESTONE-PLAN.md`](PRE-DESKTOP-MILESTONE-PLAN.md). The owner also
confirmed English and US English as the only baseline language and keyboard
layout; additional languages and layouts require complete reviewed translations
or owner-specified validated layouts.

Summary records for the approved workstreams:

| ID | Decision | Status |
| --- | --- | --- |
| D-095 | Startup: root `startup/` app plus host-testable `crates/startup`; supervisor orchestrates startup during service bring-up and exits into login/setup/session; shared engine for normal, installer, first-run, recovery, safe and diagnostic modes; real progress/error/25-second slow-state handling; working `NOVA OS` name and neutral geometric mark; optional startup chime off by default with canonical `/assets/audio/startup/startup-chime.wav` and visual cue (updated by the 2026-12-17 stabilization to the original 2.0 s NOVA stereo PCM16 chime; audible playback is still not implemented); keyboard-accessible, reduced-motion and screen-reader-ready; real QEMU startup demo under `media/videos/startup/`. | accepted |
| D-096 | Boot and services: Limine UEFI only loads kernel/boot config from FAT32 ESP; trusted early loader starts signed `.nexe` system components from the active system slot; signed ring-3 service manager under minimal supervisor owns manifests, dependencies, health, limits, restart backoff and lifecycle; auto-boot with key/failure menu; one-failure and two-failure recovery thresholds; ACPI shutdown/restart with halt fallback; supervisor restart once then recovery halt. Amended by D-136 (Q-026): the FAT32 ESP/boot partition holds Limine, A/B kernels, boot configuration, a signed read-only early ring-3 loader and recovery fallback; system slots use a user-selected validated official filesystem; the kernel still verifies every `.nexe`. | accepted, amended by D-136 |
| D-097 | Installer and first-run: native `.nexe` installer embedded in install ISO and shipped at `/system/installer.nexe`; graphical keyboard-accessible wizard; explicit disk choice with strong confirmation; guided ESP/two system slots/recovery/data layout plus advanced GPT; read-only foreign OS/UEFI detection, no auto-shrink; profiles plus Custom with locked core; optional wired/DHCP, fully offline; first admin created in first-run; real progress, safe pre-commit cancel, honest post-write recovery; bootloader/entry/hash/FS verification; resumed transactional setup with express path, privacy defaults off, display/audio preview/revert, setup-complete marker and neutral normal session. | accepted |
| D-098 | Accounts and isolation: multiple local users (owner/admin, standard, optional guest); explicit expiring elevation; Argon2id local password hashes, optional PIN, minimum 8 characters, no forced rotation; local recovery key/reset; one active session; progressive lockout; per-app/service/device permissions denied by default; capability plus identity ownership and opaque file handles; per-user process/IPC/file isolation; no global root bypass. | accepted |
| D-099 | Storage: native copy-on-write checksummed transactional filesystem for system and user data; FAT32 read/write only for ESP and validated removable media; FAT12/16 read-only; other filesystems detected only; optional system/user encryption with local recovery key shown once; unified namespace `/system`, `/users/<name>`, `/apps`, `/settings`, `/temp`, `/volumes/<label>` with stable volume IDs and aliases; per-user temp quotas; removable media never auto-executes; read-only corruption fallback, disk-full reserve, bounded service restart, versioned checksummed backup archive; 4 KiB file-transfer IPC/streaming. | accepted |
| D-100 | Native formats and trust: versioned `.nexe` container around strict static non-relocating ELF64 with metadata/signature; `.nlib` static-only; `.npkg` signed TOML-manifest archive with hashes/permissions/dependencies and no install scripts; `.ndrv` signed driver package for trusted device manager with boot-critical drivers built in; NOVA-owned root CA; Ed25519/SHA-256 and Argon2id via reviewed pinned pure-Rust crates; signed-only production, explicit visible developer mode for unsigned builds; production private keys never committed; versioned trust store/revocation. | accepted |
| D-101 | Service manager, settings and notifications: reverse-domain service IDs with built-in critical and TOML optional manifests; explicit dependencies/readiness, parallel optional startup, classes and quotas; admin service controls with risk confirmation; signed service updates/rollback; brokered capability discovery; typed layered settings store defaults/system policy/user preferences/app overrides with TOML config/export, separate secret store, transactional apply/preview/revert/reset backup and idempotent migrations; native full-screen Settings utility; notification service and simple permissioned banners with Do Not Disturb, no notification-center UI. | accepted |
| D-102 | Privacy and security policy: apps sandboxed with network denied by default, inbound denied, outbound per-app, privileged services only; explicit granular telemetry categories off by default, local diagnostics off by default with 7-day bounded retention and explicit redacted export, no auto upload; local crash capture; local audit trail without secrets; permission visibility and user export/delete; Secure Boot/TPM/IOMMU detected and reported only; guest temporary wiped home; visible developer controls only in dev builds; fail-closed recovery; factory reset destroys keys/data with unencrypted warning. | accepted |
| D-103 | Hardware: QEMU/OVMF-validated x86-64 UEFI profile, single active CPU, 512 MiB minimum/2 GiB recommended, CPUID reporting; inherit firmware PCI BARs; trusted ring-3 device manager with kernel mechanisms; validated ATA PIO write, AHCI, NVMe; PS/2 keyboard/mouse and USB HID via minimal xHCI-first USB stack; firmware framebuffer; Intel HDA playback on QEMU `ich9-intel-hda`; VirtIO-net and e1000e/82574 NICs; ACPI power and battery/AC/thermal read-only reporting; Wi-Fi/Bluetooth, USB audio/network, vendor GPU, SMP, suspend/hibernate/frequency scaling and TPM sealing/IOMMU enforcement deferred; signed `.ndrv` updates with experimental disabled and fault containment. Amended by D-144 (Q-034): USB mass storage is no longer deferred ahead of desktop work; the approved storage-hardware order is ATA hardening, VirtIO block, AHCI SATA and NVMe, then USB mass storage through xHCI, with optical read later. USB mass storage is not implemented yet. | accepted, amended by D-144 |
| D-104 | Networking and audio: trusted ring-3 network service with IPv4 full stack (DHCPv4, DNS, ICMP, UDP, TCP), IPv6 link-local/NDP/SLAAC/TCP/UDP, editable hostname, static override, per-interface profiles, `.local` mDNS resolution and opt-in discovery, no 802.1X/captive portal, offline usable, real diagnostics, loopback, no hardware-derived identifiers; trusted ring-3 audio service with HDA output/input validation, 16-bit 48 kHz stereo mixer/conversion, persistent default output, master/per-app volume/mute, capability-checked capture with indicator, startup chime off by default with visual cue, real QEMU audio verification and honest failure state. | accepted |
| D-105 | Accessibility and localization: shared semantic accessible UI layer (`crates/ui` plus `userland/libs/ui/`), 75–200% text scale and 100–200% interface scale, token themes (light/dark/high contrast/OLED/accent, no final desktop theme), keyboard-only flows, reduced motion, captions/visual sound cues, screen-reader semantic tree and signed service, local TTS if reviewed engine passes (otherwise tested fallback with spoken output marked unsupported), WCAG 2.2 AA design target only; English baseline with externalized strings, UTF-8/normalization, scalable fallback fonts, reviewed shaping/BiDi or documented limits, composition protocol without IME claims, US English layout only now, regional formats. | accepted |
| D-106 | Graphics and windows: trusted ring-3 display/compositor/window-manager service; apps own bounded offscreen double-buffered surfaces with damage and one pending atomic commit; versioned create/map/unmap/configure/commit/close protocol; software 2D surface-present path; bounded shared-memory surface objects as versioned ABI extension; click-to-focus with no focus stealing and visible focus; keyboard routed to focused window, system shortcuts and trusted credential path first; pointer drag capture only for own surfaces; one primary display, extra outputs only if validated; WM-drawn neutral decorations; isolated surfaces and brokered clipboard/screenshot/accessibility/notifications; crash/hang recovery; headless and QEMU framebuffer backends; two-window input/resize/timer/close test app under tests, not a desktop shell. | accepted |
| D-107 | Applications and Terminal: neutral session landing view (mark, clock/status, shortcut help); Terminal never auto-opened, full-screen/windowed, Ctrl+Alt+T, kept alive when hidden, existing NOVA language preserved and extended with service-backed commands without POSIX pipes/scripting; Files, Settings, Package Manager, System Monitor, Help, Installer, Recovery and Startup utilities; network configuration in Settings, storage in Settings + Files; no browser/media player/office suite or desktop shell; signed built-in utilities; shared UI/accessibility/localization; single-instance default, declared multi-instance/background roles, close confirmation. | accepted |
| D-108 | Updates, recovery and maintenance: signed A/B OS update bundles with expiry/monotonic metadata, separate stable/development channels/keys, visible user-approved download/install/restart, verification before staging/activation, automatic rollback and no boot loop; separate signed offline recovery environment on partition and bootable media with startup repair, verify/repair, previous slot restore, encryption unlock, backup/restore, diagnostics, reset and removal instructions; system rollback excludes user data; versioned settings snapshots before migrations/resets/recovery changes; bounded visible resumable maintenance; on-demand/idle FS checks; no automatic user-file deletion. | accepted |
| D-109 | Repository structure: approved move map — trusted services under `services/`, end-user apps under `applications/`, root `startup/`, shared libraries in `crates/` and `userland/libs/`, existing supervisor/storage services and Terminal/probes moved in one dedicated tested commit, scaffold crates filled in place, real devtools in `devtools/`, no placeholder directories, startup/audio assets under `assets/startup/` and `assets/audio/startup/`. | accepted |
| D-110 | Delivery: separate development/test, install and recovery ISO artifacts with manifests/commit/SHA-256; automated disposable-disk QEMU/OVMF install → verify → reboot → first-run → normal session → graphical test app → shutdown/restart gate; real silent demo videos/screenshots under `media/videos/` and `media/screenshots/` with `media/` visual-only; clean committed candidate rebuild, full validation, dedicated branch, merge/push to `origin/main` after validation, verify remote SHA/CI, keep known-good ISOs unchanged and candidate unpromoted; physical-hardware validation remains untested until owner-run tests. | accepted; branch workflow superseded by D-111 |
| D-111 | Git workflow: work directly on `main` by default; never create another branch (milestone, feature, fix or temporary) without asking the owner first and receiving explicit approval; the default answer to a branch request is no; do not use a branch or pull request as an automatic workflow requirement; commit and push completed validated work directly to `main`; if a task genuinely cannot be completed safely on `main`, stop and ask the owner before creating a branch. | accepted (owner directive, 2026-12-17) |

---

## 14. 2026-12-18 pipeline reliability and artifact organization

| ID | Decision | Status |
| --- | --- | --- |
| D-112 | Local ISO artifacts use three sibling directories directly under `build/`: `build/production/`, `build/testing/` and `build/known good ISO/`. The testing collection keeps current and previous testing ISO, manifest, checksum and validation evidence; the known-good collection preserves both existing known-good ISOs with manifests, checksums and provenance; `build/production/` is reserved for an owner-approved public release and currently has no ISO. A testing candidate is not automatically a production release or known-good ISO. | accepted (owner directive, 2026-12-18) |
| D-113 | The custom NOVA validation badge `validation-overall.svg` shows the aggregate result of all tracked validation jobs plus workflow completeness; a failed tracked job prevents an unqualified green complete-validation badge even when GitHub's workflow conclusion is green. A separate `validation-workflow.svg` badge shows GitHub's actual workflow conclusion, while host, QEMU and FreeBSD states remain separately visible. No third-party badge service is used. | accepted (owner directive, 2026-12-18) |
| D-114 | The FreeBSD VM tooling check is repaired by configuring the synced workspace as a Git safe directory inside the FreeBSD guest, logging the guest environment and checked-out commit, and running the Python compile/help/links/verify sequence twice. It is a required blocking CI job after verified success (run `50200191134` passed both tooling passes on `95f2ec2`, then `continue-on-error` was removed and the job renamed `FreeBSD tooling check`), with scope limited to FreeBSD VM Python tooling and repository checks — not a native FreeBSD Rust build or QEMU boot. Link and media checks reject an unreadable tracked-file list instead of silently walking untracked files. The badge's displayed label is `FREEBSD · TOOLING`; its internal key and filename retain the historical `advisory` identifier. | accepted (owner directive, 2026-12-18) |
| D-115 | The owner authorized the 2026-12-18 migration of protected `build/candidate/` and `build/known-good/` contents into the new layout and a factual correction to protected `tools/README.md` (QEMU suite count and current testing path). The exception is recorded in the commit message; the existing known-good ISO bytes and both known-good hashes remain unchanged. | accepted (owner exception, 2026-12-18) |

## 15. Superseded summary

The following statements appeared in earlier documents and are no longer the
project direction. They are recorded so a reader who finds them knows why they
changed.

| Earlier statement | Replaced by |
| --- | --- |
| "Core Mode" and "Desktop Mode" as two operating modes | D-015, D-016 |
| "The project is Rust-first. Rust is the preferred implementation language" | D-010, D-011 |
| TOML and JSON listed under "Languages" | D-013 |
| "NOVA Explorer", "NOVA Task Monitor" and "NOVA Taskbar" as settled names | D-042, D-043 |
| "The required OVMF and Limine firmware binaries are intentionally ignored by Git" | They are tracked project inputs; see `tools/README.md` |
| Graphics listed entirely after memory, interrupts and storage in the roadmap | The framebuffer path shipped early; see the master roadmap |
| CI not building the ISO or running QEMU (open question Q-009) | Settled: CI builds the single-entry production ISO and runs the current eight-test QEMU suite (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) on Windows and Linux; the earlier six-entry suite is historical |
| `.nexe/.nlib/.ndrv/.npkg` only proposals; `.nexe` remains provisional | D-100 (formats adopted and specified; Q-003/Q-004 resolved) |
| Read-only storage only; embedded ELF loading only | D-099 and D-100 (writable native filesystem and signed disk-backed `.nexe` loading approved) |
| `userland/` service/Terminal layout; future moves deferred | D-109 (approved move map under `services/`, `applications/`, `startup/`, `crates/`, `userland/libs/`) |
| Dedicated milestone/feature branch and pull request workflow required | D-111 (work directly on `main`; no branch without explicit owner approval; no automatic pull request workflow) |

## 16. Pre-desktop milestone owner approvals (2026-12-18)

| ID | Decision | Status |
| --- | --- | --- |
| D-116 | Application runtime logging uses live files at `/system/runtime-logs/<component>/runtime.log` on the writable NOVA system volume, mirrored for inspection into the in-repository `runtime-logs/` tree; development logs stay under `D:\Nova OS logs`; no runtime or sample logs are packaged in the ISO. Levels are Error, Warning, Info (default) and Debug. Each active file is capped at 128 KiB; a component rotates its existing file to `runtime.log.1` when it first logs in a service run, retaining at most three previous files in total. Settings changes verbosity, persists it in the settings snapshot and mirrors it to `/system/runtime-log-level`. Logging failures and rotation failures must not crash the OS. | accepted (owner interview, 2026-12-18) |
| D-117 | The production ISO layout is `/startup.nexe`, `/system/setup.nexe`, `/system/installer.nexe`, `/system/apps/<app-id>.nexe` and `/system/packages/<app-id>.npkg`. All built-in utilities are mandatory. Only signed `.nexe`/`.npkg` artifacts are packaged; PE or plain `.exe` payloads are not used. | accepted (owner interview, 2026-12-18) |
| D-118 | Report cleanup (owner decision, 2026-12-20): keep `ASSET-MEDIA-ORGANIZATION-REPORT.md`, `EVIDENCE-INDEX.md`, `KERNEL-ARCHITECTURE-SCOPE.md`, `KERNEL-COMPLETION-CRITERIA.md`, `KERNEL-COMPLETION-REPORT.md`, `KERNEL-V1-READINESS.md`, `LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` and `PHASE-3-CLOSEOUT.md`; remove `CI-REPAIR-REPORT.md` and `K4-COMPLETION-REPORT.md`; merge the unique procedures of `KERNEL-HARDWARE-VALIDATION-PLAN.md` into the active hardware validation checklist and remove the old plan. The owner confirmed the three remaining reports one at a time, and chose to keep each of `KERNEL-V1-READINESS.md`, `LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` and `PHASE-3-CLOSEOUT.md`. | accepted (owner decision, 2026-12-20) |
| D-120 | Installed systems use two Limine entries on the ESP: `/NOVA OS` (slot A, `/boot/limine/nova-kernel`) and `/NOVA OS Slot B` (slot B, `/boot/limine/nova-kernel-b`), with `default_entry: 1` for slot A and `default_entry: 2` for slot B. The production ISO keeps its single-entry configuration. The installer validates the source configuration and writes the generated A/B configuration plus both kernel files. The update service switches `default_entry` to the candidate slot only after staged files verify, fails closed if the configuration is missing, invalid or unwritable, keeps the candidate entry after a healthy boot, and restores the previous entry on rollback. Recovery keeps the entry aligned with the repaired or restored slot. The kernel detects the booted slot from the Limine executable-file request and loads disk-backed `.nexe` files from `/slots/a` or `/slots/b` before the base path. Limine has no boot-attempt counter or fallback entry, so a candidate kernel that fails before the update service runs still needs the boot menu or recovery to select the previous slot; service-level failure and health rollback works automatically. The installer writes both kernel files as copies of the source ISO kernel (the ISO produces one kernel image), and update bundles stage only files under `/slots/a` or `/slots/b` (bounded to 8 files and a 16 KiB pool), so delivering a different kernel image through updates is not implemented yet. Slot-preferred `.nexe` lookup under `/slots/<slot>` is implemented, but no runtime scenario has staged a `.nexe` there yet. | accepted (implementation, 2026-12-20) |
| D-119 | JavaScript and TypeScript documentation stays separate. Do not combine the two documents or consolidate their language classifications. Update either document individually only to correct outdated or inaccurate information, and preserve its existing organization unless a specific correction requires a change. The earlier consolidation suggestion is withdrawn. | accepted (owner decision, 2026-12-20) |

## 17. 2026-12-21 owner directives and open review

| ID | Decision | Status |
| --- | --- | --- |
| D-121 | Desktop background-process policy: the only persistent desktop-facing background application or component is the top bar (dock). Essential OS services (storage, security, input, display, account/session management and IPC) may remain active. Other applications launch when requested, close and release resources when no longer needed, and do not start automatically. No unnecessary indexing, telemetry, advertising, tracking or profiling services, startup applications or resident utilities run. Optional services are demand-started where safe and practical. The top bar is the only persistent desktop UI process; launcher, menus, popovers, notification list and any workspace overview are transient on-demand views. Full design is in `../desktop/DESKTOP-BACKGROUND-POLICY.md`; the desktop shell remains outside the pre-desktop milestone. All detail questions Q-018 to Q-025 are resolved by D-128 to D-135. | accepted (owner directive, 2026-12-21) |
| D-122 | Language strategy restatement: Rust is the primary implementation language; C only when a real interoperability or library requirement justifies it; C++ only when a real interoperability, graphics, library or component requirement justifies it; PowerShell and Shell keep their host-side automation roles; Linker Script is a necessary build descriptor. Do not add other languages without a concrete requirement. Keep new functionality in Rust where practical, minimize new Python, do not duplicate implementations across Python, PowerShell and Shell, and do not turn Python into an OS runtime dependency. Retain existing Python where replacement gives no meaningful benefit. Do not change `.gitattributes`, file names or classifications to improve language percentages. The existing custom NOVA language badge and GitHub Linguist integration remain the only language-reporting system. | accepted (owner directive, 2026-12-21) |
| D-123 | Storage freedom principles: users choose a filesystem independently for each partition; NOVA must not force one filesystem for a whole drive or every partition. Every officially supported filesystem must ultimately provide genuine read/write functionality (and formatting) where the format permits; read-only is only an intermediate stage or safety fallback, never the final claim for an official format. User choice applies to system partitions where technically possible, while the firmware-readable FAT ESP stays separate from the main system/data filesystems. NOVA never silently reformats and never formats an unrecognized partition automatically; every destructive format shows device, partition, current/target filesystem, capacity and data-loss warning, requires explicit confirmation and a final cancel. Data integrity outranks compatibility claims. Full plan: `../filesystems/FILESYSTEM-EXPANSION-PLAN.md`. This directive did not amend F-01 or D-099 by itself; Q-014/D-124 recorded the amendment. | accepted (owner directive, 2026-12-21) |
| D-124 | F-01 amendment from owner answer Q-014 option A (2026-12-21): official long-term filesystem list is FAT12, FAT16, FAT32, exFAT, NTFS, ext2, ext3, ext4 and NovaFS, each required to reach genuine read/write, formatting, interruption recovery and production acceptance; UDF is official for optical/large writable removable media once the relevant driver exists; Btrfs and XFS are conditional candidates that may become official only after a validated full read/write and format implementation and owner approval; HFS+, APFS, ZFS, ReFS, F2FS and ISO 9660 are not official supported formats (optional read compatibility only, never called full support). D-123 per-partition choice and no-forced-reformat rules apply. This amends F-01 and the filesystem-support scope of D-099; all other D-099 points remain. Runtime capability is unchanged until each phase passes its gates. | accepted (owner answer, 2026-12-21) |
| D-125 | Foreign-volume mount safety policy from owner answer Q-015 option A (2026-12-21): detection and validation hold no writable capability; foreign internal volumes are not mounted writable automatically; clean removable volumes may show a read-only mount offer; every writable foreign mount requires an explicit user action and mount grant. Dirty, hibernated, Windows Fast Startup, pending-log, read-only-media and unsupported-feature volumes refuse writes with a visible reason. NOVA never automatically replays a journal, clears a dirty flag, resets a log or repairs a volume. Refusals must leave bytes unchanged and be tested. Refines F-07 for foreign formats; existing NOVA ESP/runtime FAT32 behavior is unchanged. | accepted (owner answer, 2026-12-21) |
| D-126 | Formatting eligibility and confirmation from owner answer Q-016 option A (2026-12-21): every official format becomes formattable after its writable and formatting gates pass. The installer may create and format its selected partitions. Settings storage management may format an existing eligible data or removable partition with administrator elevation. The running OS never formats a system partition. Every format shows physical device, exact partition, current filesystem, selected replacement, capacity and data-loss warning, requires explicit confirmation and offers a final cancel. Never format an unrecognized partition automatically. Refines D-123; P-04/F-04 role checks apply. | accepted (owner answer, 2026-12-21) |
| D-127 | Foreign-volume ownership and permission mapping from owner answer Q-017 option A (2026-12-21): access uses an explicit volume-level mount grant; the user who mounts or is granted a volume gets access according to the mount mode, and other users get no access unless granted. Foreign uid/gid, Windows SIDs and ACLs are not treated as NOVA identities. Supported foreign metadata is preserved where practical; unsupported security features are reported; administrator grants and removable-media handoff are explicit. Detailed cross-format metadata behavior is Q-029. | accepted (owner answer, 2026-12-21) |
| D-128 | Notification and tray presentation from owner answer Q-018 option A (2026-12-21): the top bar/dock is the only persistent desktop-facing UI component and presents tray indicators and notification banners on behalf of the trusted notification service. The notification service owns policy, permissions, Do Not Disturb, history and delivery. No separate notification overlay process exists; the notification list and menus are transient views that open on demand and exit when dismissed. Applications cannot draw their own persistent tray icons or banners. Refines D-121; desktop shell remains out of scope. | accepted (owner answer, 2026-12-21) |
| D-129 | Background downloads from owner answer Q-019 option A (2026-12-21): trusted update and package services with an approved background role may continue approved system downloads after their window closes, independent of any window. Ordinary applications stop at window close unless the user grants a declared background-download role. Progress and Cancel remain visible through the top bar and notification service; service downloads obey network, power and privacy settings; ordinary background-download grants are declared and revocable. Refines D-121 and Q-01. | accepted (owner answer, 2026-12-21) |
| D-130 | Background-role grants from owner answer Q-020 option A (2026-12-21): each background role is one declared permission in the signed package manifest, denied by default and granted explicitly per application in Settings or on first use. The grant covers only the declared tasks, shows a visible indicator with Stop, auto-stops when the declared work ends, and is revoked if an update adds a new role. Refines P-04 and D-121. | accepted (owner answer, 2026-12-21) |
| D-131 | Startup-list defaults and request flow from owner answer Q-021 option A (2026-12-21): the per-user startup list starts empty. An application can only open a Settings prompt to request an entry and can never add itself. The user sees the entry's permissions, resource impact and start reason before enabling or disabling it. Safe mode ignores every startup-list entry. Refines H-04, P-04 and D-121. | accepted (owner answer, 2026-12-21) |
| D-132 | Optional-service idle policy from owner answer Q-022 option A (2026-12-21): each service is classified by start trigger and idle condition. Essential services never stop. Optional services start on demand and stop after a configurable idle period (for example 5 to 10 minutes) when no clients, handles, jobs or device state need them. Restart must be tested; Settings may show state and adjust the delay. Candidate optional services are audio, network, package, update, recovery and runtime logging; each change needs measured boot, trigger, idle, stop and restart evidence and is not part of this assessment. Refines D-121 and H-03. | accepted (owner answer, 2026-12-21) |
| D-133 | Unsaved-work close mechanics from owner answer Q-023 option A (2026-12-21): applications report modified state and respond to close requests. The OS shows Save / Discard / Cancel when the application does not draw the prompt or when logout or shutdown needs one. After a fixed bounded wait (for example 5 seconds), the OS marks the application unresponsive and offers confirmed force-close with a warning about lost work. Cancel aborts the close or logout. An automatic-save close needs a completed, confirmed save. Refines P-04 and D-121. | accepted (owner answer, 2026-12-21) |
| D-134 | Top bar/dock restart policy from owner answer Q-024 option A (2026-12-21): the session manager restarts the bar with bounded backoff (for example up to three attempts within a short window). Application windows, applications and the compositor survive. Repeated failure shows a visible recovery state and never loops. Application windows and the compositor are not restarted when only the bar fails. Refines D-121 and D-106. | accepted (owner answer, 2026-12-21) |
| D-135 | Background-activity presentation from owner answer Q-025 option A (2026-12-21): the top bar shows a small activity indicator whenever a declared background task or user-approved long job runs. Clicking it opens System Monitor, which lists processes and services with CPU, memory, I/O, permissions, start reason, idle state and Stop where safe. Shared metric services feed the bar and System Monitor with no duplicate hardware polling; per-service quotas and accounting from H-03 must be real. No hidden network, telemetry or indexing activity exists. Refines D-121 and H-03. | accepted (owner answer, 2026-12-21) |
| D-136 | System-filesystem choice and boot chain from owner answer Q-026 option A (2026-12-21): keep a small FAT32 ESP/boot partition with Limine, A/B kernels, boot configuration, a signed read-only early ring-3 loader and recovery fallback. The system slots use a user-selected official filesystem that passes early read-only boot, dirty-refusal, malformed-image and recovery tests; initially NovaFS and FAT32, with other formats added only after their gates pass and owner approval. The loader holds only read-only partition-scoped block access and never writes, replays a journal, clears dirty state or executes unverified files. The kernel still verifies every `.nexe`. This amends F-02 and D-096; F-04 and encryption/Q-030 to Q-032 were open at that time (Q-030 is now resolved by D-140). Runtime boot and installer remain unchanged until separate implementation phases pass. | accepted (owner answer, 2026-12-21) |
| D-137 | Installer partition-layout policy from owner answer Q-027 option A (2026-12-21): the guided default keeps ESP, System A, System B, Recovery and user Data (the five roles). The advanced custom layout allows those mandatory roles plus optional application, shared-data, temporary and extra data partitions, with independent filesystem choice for each new partition. Recovery and A/B system slots remain required for rollback; users are not forced to add optional roles. Layout changes apply only through the installer. Refines F-02 and D-136. | accepted (owner answer, 2026-12-21) |
| D-138 | Partition-table and resize policy from owner answer Q-028 option A (2026-12-21): GPT is used for NOVA-managed installs. Existing GPT and MBR layouts may be inspected read-only where validated. MBR creation is allowed only after separate validation and owner approval. No partition shrink or grow is offered until an offline, filesystem-specific implementation passes backup, preflight, power-loss and independent check-tool tests and the owner approves. NOVA never automatically shrinks Windows or Linux partitions. Refines F-02 and D-123. | accepted (owner answer, 2026-12-21) |
| D-139 | Metadata fidelity and unsupported-feature policy from owner answer Q-029 option A (2026-12-21): preserve supported metadata within a volume and during same-format copy. For cross-format copy, show which metadata cannot be preserved or will be converted before proceeding; never silently drop it. Unsupported features block writes and mount read-only or refuse with a clear explanation where safe. Preserve foreign ACL/SID/uid metadata where the format allows without treating it as NOVA identity policy. The storage API exposes metadata and unsupported-feature flags; Files shows conversion/loss warnings; tests cover round-trip metadata and refusal without writes. Refines D-127. | accepted (owner answer, 2026-12-21) |
| D-140 | Encryption scope and foreign-filesystem compatibility from owner answer Q-030 option A (2026-12-21): optional per-partition encryption chosen at install or format for system slots, user-data, removable media, backups and recovery data. Local recovery keys and offline use only; no forced encryption, online accounts or TPM requirement. Volumes shared with Windows or Linux use a compatible standard encryption only where a reviewed implementation exists; otherwise NOVA-layer encryption is offered only with an explicit warning that the other OS cannot read the volume. Extends F-04; key hierarchy and rotation are resolved by D-141 (Q-031). | accepted (owner answer, 2026-12-21) |
| D-141 | Encryption key workflow from owner answer Q-031 option A (2026-12-21): one random data key per encrypted volume, with wrapped key slots for user passphrases and recovery keys. System volumes unlock during boot with a passphrase or recovery key; data and removable volumes unlock at mount. Changing a passphrase rewraps the data key; changing the data key requires verified re-encryption. Recovery keys are random, high-entropy, shown once, confirmed saved by the user to a chosen offline location, and accepted by the recovery environment. No TPM is required. Rotation requires confirmation, a verified backup path and power-loss tests; key creation, change, rotation or removal is never destructive without approval. Extends F-04 and D-140. | accepted (owner answer, 2026-12-21) |
| D-142 | Storage-action permissions from owner answer Q-032 option A (2026-12-21): standard users can view volume capacity, filesystem type, health, mount mode and refusal reasons; explicitly mount volumes granted to them; safely eject their own removable media; and change labels only where granted. Administrator elevation is required for partitioning, formatting, filesystem check/repair, granting access to other users, and encryption/key changes. The installer controls its selected layout during installation. Accounts/security and storage IPC need explicit admin checks, elevation prompts and audit records. Refines D-126 and D-127. | accepted (owner answer, 2026-12-21) |
| D-143 | Removable-media mount and removal policy from owner answer Q-033 option A (2026-12-21): never mount writable automatically on insertion. A clean removable volume may show a read-only mount offer. A user may enable an explicit per-user auto-mount-as-read-write preference in Settings with a visible mount grant. Unexpected removal immediately fails pending I/O, invalidates handles, keeps applications and other volumes running with a clear error, and never repairs automatically. Reinsertion never auto-writes; it offers a mount. Refines F-07 and D-125. | accepted (owner answer, 2026-12-21) |
| D-144 | Storage-hardware order from owner answer Q-034 option A (2026-12-21): harden ATA PIO; add VirtIO block for fast QEMU test loops; AHCI SATA and NVMe for internal drives; USB mass storage through xHCI (BOT, optionally UAS) before desktop work and before real removable-media claims; optical read later, with optical packet writing needing separate approval. Amends D-103: USB mass storage is no longer deferred ahead of desktop work; USB audio/network remain deferred. No driver is implemented and no hardware is claimed until QEMU and physical disposable-media tests pass. | accepted (owner answer, 2026-12-21) |
| D-145 | Unsupported and unrecognized filesystem display from owner answer Q-035 option A (2026-12-21): always show the partition or volume with stable ID, capacity, filesystem type only when validated or labelled "unrecognized", and a clear reason it cannot be mounted or written. Never mount or format it automatically. Formatting remains an explicit confirmed action from an authorized storage flow (D-126), never an automatic consequence. No raw block access in Files. Storage records need detected/unsupported state and reason text; tests cover unknown signatures and unreadable metadata. Refines D-123 and D-126. | accepted (owner answer, 2026-12-21) |
| D-146 | Filesystem-specific features in Files from owner answer Q-036 option A (2026-12-21): show basic metadata everywhere and an on-demand read-only advanced-details view for supported features such as alternate data streams, xattrs, ACLs, compression, sparse files, links, snapshots, quotas and encryption state. Editing happens only through trusted dialogs or administrator storage management where supported. Unsupported or read-only features are labelled and never silently converted. The storage protocol needs typed metadata/feature flags and permission checks; tests cover unsupported-feature display and denial without writes. Refines D-139 and D-142. | accepted (owner answer, 2026-12-21) |
| D-147 | FS-1 owner closeout decisions (owner approval, 2026-12-26): (1) retain the no-OS-wide-login-gate design; unauthenticated applications may use ordinary, non-security Settings operations (`OP_GET`, `OP_SET`, `OP_STATUS`) while security-sensitive operations stay protected; per-application session binding is a separate future item. (2) Accept the fixed five-slot legacy `VOLUMES`/`VOLUME_ENUMERATE` limit as a documented Low; preserve the existing ABI and use an additive, versioned enumeration interface for any future expansion. (3) Accept accounts `OP_STATUS` as an unauthenticated readiness and owner-state probe that discloses no credentials and grants no authorization. (4) Correct the protected `tools/README.md` so the boot-test count says eight and `storage_write` follows `storage_probe` in lines 52-54; this documentation-only protected-path exception is owner-approved and applied on the uncommitted tree. No commit, push or promotion is authorized at closeout. | accepted (owner approval, 2026-12-26) |
| D-148 | FS-1 commit and push authorization (owner assignment, 2026-12-26): after an independent review of the complete accumulated change set, correction of confirmed in-scope findings and passing local acceptance gates, commit the reviewed FS-1 change set on `main` (including the D-147 protected `tools/README.md` exception and the intended in-workspace `Cargo.lock` edges) and push normally to `origin/main`; monitor GitHub Actions for the pushed commit until every required workflow succeeds. Because the review corrected source defects, the candidate ISO is rebuilt and its QEMU and runtime acceptance evidence re-run before commit. Candidate ISO promotion, FS-2, desktop-shell work and unrelated changes remain unauthorized. | accepted (owner assignment, 2026-12-26) |
| D-149 | FS-1 follow-up correction and pre-desktop continuation (owner assignment, 2026-12-27): L-9 is fixed inside ABI `0x0410` by revoking every live `User` principal when the last `IdentityAuthority` handle is explicitly closed (regression in `storage_write`), and I-2 is fixed by closing all transferred registry handles on every service-manager exit path (unit tests in `nova-service-manager`). The owner assignment also directs documentation consolidation, a full pre-desktop audit, validation, a clean committed-source candidate ISO, CI monitoring, and then Desktop Interview Section A. It does not authorize promotion, FS-2 design changes, new syscalls, breaking the five-slot enumeration or `OP_STATUS` readiness rules, an OS-wide login gate, or desktop-shell implementation before the interview and owner-approved specification. The pre-desktop gate stays unmet until FS-2/D-144 and remaining scope are implemented and validated. | accepted (owner assignment, 2026-12-27) |

**F-01 is amended by D-124** from the owner's Q-014 option A answer on
2026-12-21, together with D-123 storage-freedom principles. **F-02 and D-096
are amended by D-136** from the owner's Q-026 option A answer for a separate
FAT32 ESP/boot chain and user-selectable validated system filesystems. No
runtime format, boot or filesystem capability changes until implementation
phases pass their gates.
The current filesystem capability, format and library
research, boot/installer architecture, hardware, encryption, safety and
proposed phased plan are in
[`../filesystems/FILESYSTEM-EXPANSION-PLAN.md`](../filesystems/FILESYSTEM-EXPANSION-PLAN.md).
No foreign filesystem support is implemented. All new owner questions Q-014 to
Q-036 are resolved as D-124 to D-146; the desktop detail set Q-018 to Q-025 is
complete. No framework question from this assessment remains open. The owner
asked that remaining questions be presented in batches, which was used for
Q-033 to Q-036. Runtime work still waits for the phase design, owner-approved
scope and tests in the canonical plan.

[Back to top](#nova-os-project-decisions)
