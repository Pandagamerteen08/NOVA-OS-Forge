# NOVA OS Project Decisions

**Status:** Active decision record.
**Last updated:** 2026-12-17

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
| D-017 | First-run setup offers profiles: Everyday, Gaming, School, Work, Creative, Development, Privacy and Accessibility. Profiles are configuration bundles that can be combined and changed later. | provisional |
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
| D-033 | Per-application permission controls and overrides may exist. | provisional |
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
| D-044 | `.nexe`, `.nlib`, `.ndrv` and `.npkg` are proposals, not specifications. | provisional |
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
| D-070 | Source restructuring and file moves need separate approval and a dedicated branch. | accepted |
| D-071 | Documentation must label claims as implemented, tested, runtime-verified, planned or deferred. | accepted |
| D-072 | Documents are named `UPPERCASE-WITH-HYPHENS.md`; directories are lowercase. | accepted |
| D-073 | C and C++ remain under evaluation. No C/C++ toolchain or NOVA-owned C/C++ code is adopted until a named component justifies it with owner approval. Vendored Limine C is protected third-party input. C#, Go, Kotlin, Java, JavaScript, TypeScript, Lua, WebAssembly, GLSL, HLSL and WGSL remain not adopted; Rust, Python, PowerShell, Shell and x86-64 assembly keep their documented host/kernel roles. | accepted |
| D-074 | Cargo remains the primary Rust build system. Do not add a project-owned Makefile now; the only tracked Makefile belongs to vendored Limine. Add a Makefile only for a concrete non-Cargo workflow need with owner approval. | accepted |
| D-075 | Local tooling is log-free by default: build/promotion print to the terminal with optional `--report PATH`; boot-test uses cleaned system-temp diagnostics with optional `--report-dir DIR`; VM and capture use terminal/temp serial output with optional `--serial-log PATH`. The single validation record is `build/candidate/nova-os-uefi-candidate.validation.json`; routine legacy logs/reports are disposable. | accepted |
| D-076 | `media/` is visual-only. The nonvisual `media/evidence/` tree is retired; old records remain in Git history/CI, and `core/media.py` rejects nonvisual files under `media/`. | accepted |
| D-077 | All 372 `.gitkeep` placeholder files and their empty directories are removed, including empty placeholders under protected `tools/` and `boot/` under an explicit owner exception. Real files stay; create directories with their first real file. | accepted |
| D-078 | Terminal stays under `userland/terminal` during the scheduling milestone; a separate owner-approved move to `applications/terminal/` is deferred and the security probe moves to a test/tooling path when that move happens. Future NOVA development tools live in `devtools/`; `applications/<app>/` is only for end-user applications; engines stay deferred until real code exists. | accepted |
| D-079 | Empty root `audio/`, `configuration/`, `compatibility/`, `benchmarks/`, `examples/` and `recovery/` trees are removed and boundaries are defined only when real content exists. First real audio assets use `assets/audio/` (replacing the empty `assets/sounds/` category); tool configuration stays in standard root locations. | accepted |
| D-080 | All Windows task scripts are thin wrappers over `scripts/windows/nova.ps1` and the shared Python CLI after parity fixes to `core/report_toolchains.py` (the report command was removed later by D-091); no duplicated implementation remains in those scripts. | accepted |
| D-081 | Milestone 2 process lifecycle/service supervision begins with a minimal kernel-owned or embedded-service supervisor and lifecycle contracts; a ring-3 service manager waits for milestone 3 capabilities/IPC and milestone 4 disk loading. | accepted |
| D-082 | Milestone 1 scheduler direction: user-mode timer preemption only with bounded non-preemptible ring-0 code, a dedicated idle stack, validated Blocked/Sleeping states, fixed per-slot waits, keyboard IRQ wake-only behavior, EOI-before-switch ordering and task-fault containment for corrupt saved FPU state. ABI `0x0410` and process snapshots keep blocked/sleeping tasks as Running; Sleeping is internal/test-only; no new user sleep or general synchronization ABI yet. | accepted |
| D-083 | Owner approved protected-path exceptions for placeholder cleanup under `tools/` and `boot/` and for documentation-only edits to `tools/README.md` and `licenses/README.md`; no licence or protected payload text is changed. | accepted |
| D-084 | Owner-approved IPC architecture is Option A: synchronous copy-through request/reply IPC with per-process generation-tagged handles, explicit object types and rights, bounded payloads and handle-transfer lists, endpoint send/receive/call/reply/cancel, one-shot reply handles, privilege-nonincreasing transfer, close/revocation, timeout/cancellation, peer-death handling, stale-handle rejection and deterministic teardown cleanup. No persistent kernel payload staging buffer and no general shared memory in this milestone; interfaces remain extensible to later asynchronous queues and shared-memory objects. | accepted |
| D-085 | Owner-approved storage architecture is hybrid and read-only: the kernel owns the read-only ATA transport, isolation, capability enforcement and bounded block access; a trusted ring-3 storage/filesystem service owns GPT/FAT parsing, mounts, namespace, path validation and file/directory handles; ordinary applications access files only through the service and never receive block-device handles. Writable storage is deferred. | accepted |
| D-086 | ABI `0x0410` is extended additively with calls 17-27 using four arguments `(req_ptr, req_len, resp_ptr, resp_len)` with the fourth argument in `r10` and versioned fixed request/response records. Calls 0-16, fixed layouts and the four-entry process snapshot are unchanged. Legacy top-five `ERROR_*` values remain for syscall-level failures; new calls return zero when a response record is written and carry detailed signed 32-bit `STATUS_*` in the record. `SYS_EXIT` rejects statuses in the top-five error range with `ERROR_ARGUMENT`, so `SYS_WAIT` cannot return an error-looking success value; high fault statuses remain valid and distinct. | accepted |
| D-087 | The bootstrap supervisor is a minimal ring-3 process launched by the kernel from an embedded ELF with one kernel-granted `ServiceControl` handle. It starts the trusted storage service, runs an ordinary probe with a rights-limited endpoint capability, waits for probe exit 0, then starts the Terminal. The supervisor, probe and Terminal receive no block handle. This refines D-081: the minimal ring-3 bootstrap supervisor is permitted with the implemented capability/IPC layer; a general service manager and disk-backed executable loading remain deferred. | accepted |
| D-088 | Corrected memory budget: the measured normal kernel image is 1,060 pages (4.14 MiB) and already includes embedded ELF bytes in `.rodata`; the separate 56-frame embedded-image allowance is removed as a double count (56 frames is only the Terminal's loaded image pages). The 1 MiB heap is 256 separately allocated frames, not `.bss`. The measured allocator baseline is 280 frames and normal steady state is 398 frames. Existing process/task/frame/table/heap/loader limits are not increased; only the trusted storage service receives an explicit 8-page (32 KiB) stack because the default 16 KiB stack faulted in nested GPT/FAT parsing with live 4 KiB sector buffers. | accepted |
| D-089 | Owner-approved installer architecture is Option 2: develop the installer environment inside a native NOVA environment using an existing supported loading mechanism, implement installer logic as a shared Rust component, and package the eventual installer as a native `.nexe` executable. A bootable ISO is not a `.nexe` executable. The installer is not implemented in this milestone; `.nexe` remains a provisional format proposal under Q-003. | accepted |
| D-090 | Complete repository language reporting is integrated into the existing NOVA badge system: `core/badges.py` fetches the GitHub Languages API, stores all byte counts in `assets/badges/data.json`, and renders `assets/badges/generated/languages.svg` listing every detected language, including below-1% languages. `.github/workflows/badges.yml` refreshes it automatically; no separate `languages.py` or `LANGUAGES.md` system is created and no percentages are hardcoded. `.gitattributes` was verified correct for all tracked source files; no rule change was needed. | accepted |
| D-091 | Redundant host tooling was removed: `core/report_toolchains.py`, `core/test_report_toolchains.py`, `scripts/unix/report.sh`, `scripts/windows/Report-Toolchains.ps1` and the `report` CLI command (covered by `nova env` and build metadata), and `core/test_repository.py` (its `.gitkeep` invariant moved into `core/verify.py`). `capture_evidence.py`, `test_reporting.py`, `test_media.py`, `test_links.py`, `test_badges.py` and `test_language_classification.py` remain because each covers a NOVA-specific capture, validation or reporting responsibility. | accepted |
| D-092 | Next-stage source structure keeps trusted ring-3 services under `userland/<service>/` and uses existing real crates for portable policy; no empty placeholder trees are created. Moving services or Terminal, and filling or retiring the four remaining scaffold crates (`audio`, `networking`, `hal`, `device-manager`), require a separate owner-approved move map or decision. | accepted |
| D-093 | Disk-backed ELF loading is not implemented in this milestone. The storage-service read-only file-read IPC boundary exists, but executable loading from disk needs an owner decision on who may authorize execution and a separate bounded kernel/trusted-loader streaming design with explicit capability grants and QEMU negative tests. Embedded/in-memory ELF loading remains the only executable path. | accepted |

---

## 12. Open decisions

These are recorded as open. Each needs an owner decision before the related
work starts.

| ID | Question | Affects |
| --- | --- | --- |
| Q-001 | Final product name and branding. | Everything user-facing |
| Q-002 | Final official application names. | Desktop, store, SDK |
| Q-003 | Whether the native formats `.nexe`, `.nlib`, `.ndrv` and `.npkg` are adopted, and their specifications. | SDK, loader, store |
| Q-004 | Whether NOVA creates its own certificate authority for driver and application signing. | Security, driver model |
| Q-005 | Whether to inherit firmware-assigned PCI BARs or re-assign them. | PCI, GPU, framebuffer lifetime |
| Q-006 | Whether Vulkan surface extensions are implemented, or graphics starts headless. | Compositor, GPU interface |
| Q-007 | Final license position for components that may combine with MIT/GPLv2 vendor code. | Licensing, GPU |
| Q-008 | Whether the `documentation/engineering/` directory is wanted, in addition to `documentation/development/`. | Documentation layout |
| Q-010 | When a major reorganization branch is authorised, and its exact move map. | Repository structure |
| Q-011 | Whether the owner's personal guide is committed to the repository. | Documentation |
| Q-012 | Retention period and default path for local diagnostics. | Privacy, storage |
| Q-013 | Clarify the wording in `documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md` that calls the scope both approved/owner direction and “not an owner approval”. | Architecture scope wording |

---

## 13. Superseded summary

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
| CI not building the ISO or running QEMU (open question Q-009) | Settled: CI builds the consolidated ISO and runs the six-entry QEMU suite on Windows and Linux |

[Back to top](#nova-os-project-decisions)
