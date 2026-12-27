# Documentation index

This folder holds the technical documents that are kept current. The repository
root holds the introduction, status, roadmap, changelog and community files.

Dated audit records and the long speculative plans are removed. Git history
keeps them. A removed document is not current guidance.

## Start here

| Document | What it answers |
| --- | --- |
| [README](../README.md) | What NOVA OS is, how to build it and where everything lives |
| [AGENTS](../AGENTS.md) | Durable instructions for AI coding agents and contributors |
| [PROJECT-STATUS](../PROJECT-STATUS.md) | What works today, with evidence and limits |
| [ROADMAP](../ROADMAP.md) | Detailed milestones, dependencies and exit criteria |
| [CHANGELOG](../CHANGELOG.md) | The latest rolling update |
| [CONTRIBUTING](../CONTRIBUTING.md) | How to build, test and send a change |
| [LICENSES](../LICENSES.md) | Software, documentation and artwork licence summary |
| [licenses/README](../licenses/README.md) | Canonical licence texts and their scope |

## Sources of truth

| Topic | Canonical document |
| --- | --- |
| Architecture direction and long-term phases | [MASTER-ARCHITECTURE-AND-ROADMAP](MASTER-ARCHITECTURE-AND-ROADMAP.md) |
| Detailed implementation roadmap | [ROADMAP](../ROADMAP.md) |
| Current status | [PROJECT-STATUS](../PROJECT-STATUS.md) |
| Application runtime log layout, retention and separation from `D:\Nova OS logs` | [APPLICATION-RUNTIME-LOGS](development/APPLICATION-RUNTIME-LOGS.md) |
| Boot path and boot milestones | [BOOT-PLAN](boot/BOOT-PLAN.md) |
| Test levels and evidence rules | [TESTING-STRATEGY](testing/TESTING-STRATEGY.md) |
| Evidence labels and release-readiness terms | [EVIDENCE-LABELS](development/EVIDENCE-LABELS.md) |
| Development commands and review flow | [DEVELOPMENT-WORKFLOW](development/DEVELOPMENT-WORKFLOW.md) |
| AI-assisted roles, review and evidence policy | [AI-ASSISTED-ENGINEERING](development/AI-ASSISTED-ENGINEERING.md) |
| Repository structure and future subsystem layout | [REPOSITORY-STRUCTURE](architecture/REPOSITORY-STRUCTURE.md) |
| ISO artifact layout (`production/`, `testing/`, `known good ISO/`), hashes, promotion and rollback | [ISO-ARTIFACT-MANAGEMENT](development/ISO-ARTIFACT-MANAGEMENT.md) |
| Files inside the current production-format ISO | [ISO-CONTENTS](development/ISO-CONTENTS.md) |
| Historical kernel-image separation analysis and current diagnostic-image design | [ISO-KERNEL-IMAGE-ANALYSIS](development/ISO-KERNEL-IMAGE-ANALYSIS.md) |
| ISO reproducibility findings | [ISO-REPRODUCIBILITY](development/ISO-REPRODUCIBILITY.md) |
| Optional development-container evaluation | [DEV-CONTAINER-EVALUATION](development/DEV-CONTAINER-EVALUATION.md) |
| Enforced repository rules | [REPOSITORY-AND-ENGINEERING-STANDARDS](development/REPOSITORY-AND-ENGINEERING-STANDARDS.md) |
| Approved pre-desktop scope, decisions and completion requirements | [PRE-DESKTOP-MILESTONE-PLAN](development/PRE-DESKTOP-MILESTONE-PLAN.md) |
| Settled decisions and open questions | [NOVA-OS-PROJECT-DECISIONS](development/NOVA-OS-PROJECT-DECISIONS.md) |
| Language roles and toolchain policy | [LANGUAGE-AND-TOOLCHAIN-PLAN](development/LANGUAGE-AND-TOOLCHAIN-PLAN.md) |
| Language index: status, roles and upgrade criteria | [languages/README](languages/README.md) |
| Badge system, inventory, generation and refresh | [assets/badges/README](../assets/badges/README.md) |
| Current evidence index | [reports/EVIDENCE-INDEX](reports/EVIDENCE-INDEX.md) |
| Security model | [SECURITY-BASELINE](security/SECURITY-BASELINE.md) |
| Public security policy | [SECURITY](../SECURITY.md) |
| Visual media layout, provenance and licence | [media/README](../media/README.md) |

## Design and subsystems

| Document | What it answers |
| --- | --- |
| [MASTER-ARCHITECTURE-AND-ROADMAP](MASTER-ARCHITECTURE-AND-ROADMAP.md) | Operating model, phases, ports, HAL and driver boundaries |
| [architecture/DESIGN-PRINCIPLES](architecture/DESIGN-PRINCIPLES.md) | Rules that shape the kernel and the project |
| [memory/KERNEL-VIRTUAL-LAYOUT](memory/KERNEL-VIRTUAL-LAYOUT.md) | Kernel virtual layout, protection boundaries and bootstrap heap |
| [memory/KERNEL-HEAP](memory/KERNEL-HEAP.md) | Locked bootstrap heap, marker validation, closure access and limits |
| [interrupts/ACPI-MADT](interrupts/ACPI-MADT.md) | ACPI RSDP, MADT parsing and interrupt-controller topology |
| [acpi/ACPI-TABLES](acpi/ACPI-TABLES.md) | Validated FADT, MCFG and DSDT support and the AML boundary |
| [hardware/PCI-ECAM](hardware/PCI-ECAM.md) | PCI Express ECAM address math, bus-window mapping and QEMU reads |
| [hardware/PCI-RESOURCES](hardware/PCI-RESOURCES.md) | BAR decoding, controlled sizing, resource claims and limits |
| [hardware/DEVICE-DRIVERS](hardware/DEVICE-DRIVERS.md) | Driver matching, MSI, constrained DMA, ATA PIO and input driver evidence |
| [input/PS2-KEYBOARD](input/PS2-KEYBOARD.md) | i8042 initialization, IRQ1 routing, scan-code decoding, bounded queue and persistent keyboard service |
| [input/PS2-MOUSE](input/PS2-MOUSE.md) | PS/2 auxiliary-port packet decoding, IRQ12 routing, pointer ownership, neutral-session cursor and explicit Terminal handoff |
| [logging/KERNEL-LOGGING](logging/KERNEL-LOGGING.md) | Log levels, filter, bounded inline buffer and COM1 kernel sink |
| [interrupts/APIC-TIMER-IRQ](interrupts/APIC-TIMER-IRQ.md) | Local APIC timer, PIT source and controlled I/O APIC route |
| [interrupts/IRQ-FRAMEWORK](interrupts/IRQ-FRAMEWORK.md) | General IRQ registration, dispatch rules and acknowledgement |
| [scheduling/SCHEDULER](scheduling/SCHEDULER.md) | Timer calibration, round-robin scheduler policy and boot evidence |
| [scheduling/CONTEXT-SWITCH](scheduling/CONTEXT-SWITCH.md) | Kernel context switch, first frame and two-task test |
| [scheduling/PREEMPTION](scheduling/PREEMPTION.md) | Timer-driven preemption and the two-task test |
| [scheduling/CONCURRENT-USER-PREEMPTION](scheduling/CONCURRENT-USER-PREEMPTION.md) | Concurrent ring-3 processes, timer frame switching, exit/fault paths and limits |
| [syscalls/SYSCALL-ENTRY](syscalls/SYSCALL-ENTRY.md) | `int 0x80` gate, ABI `0x0410` (calls 0-51), call table, versioned records, pointer rules, validation and boot/malformed checks |
| [usermode/USER-MODE](usermode/USER-MODE.md) | Ring-3 segments, user pages, entry and exit |
| [processes/PROCESS-MODEL](processes/PROCESS-MODEL.md) | ELF64 loading, process lifecycle, address spaces, isolation and reclamation |
| [interrupts/PAT-APIC-MMIO](interrupts/PAT-APIC-MMIO.md) | PAT/UC mapping, APIC virtual windows and controller register reads |
| [interrupts/APIC-GROUNDWORK](interrupts/APIC-GROUNDWORK.md) | K4.2 APIC base validation record |
| [graphics/GRAPHICS-ARCHITECTURE](graphics/GRAPHICS-ARCHITECTURE.md) | Framebuffer stack and the vendor-neutral GPU direction |
| [storage/STORAGE-ARCHITECTURE](storage/STORAGE-ARCHITECTURE.md) | Storage layers, trust boundaries, capacity reporting and filesystem plans |
| [storage/BLOCK-DEVICE](storage/BLOCK-DEVICE.md) | Read-only block API, ATA integration and host/QEMU tests |
| [storage/GPT](storage/GPT.md) | Read-only GPT validation, bounded enumeration, recovery policy, CRC, errors, tests and limits |
| [storage/PARTITION-VIEW](storage/PARTITION-VIEW.md) | Validated-entry partition device, generic bounded range, geometry, bounds, errors, tests and limits |
| [storage/FAT-VALIDATION](storage/FAT-VALIDATION.md) | Read-only FAT12, FAT16 and FAT32 metadata validation, capacity, FSInfo, backup boot sector, errors, tests and limits |
| [filesystems/FAT-TABLE-AND-CHAINS](filesystems/FAT-TABLE-AND-CHAINS.md) | Read-only FAT entry decoding, copy selection, bounded cluster chains, errors, tests, QEMU fixture and limits |
| [filesystems/FAT-DIRECTORIES](filesystems/FAT-DIRECTORIES.md) | Read-only FAT12/FAT16/FAT32 root and subdirectory enumeration, short-entry rules, bounded long-name reconstruction, UTF-16 and checksum validation, errors, tests, QEMU fixture and limits |
| [filesystems/FAT-FILE-READING](filesystems/FAT-FILE-READING.md) | Read-only FAT12/FAT16/FAT32 file-content streaming, chain validation policy, bounds, errors, tests, QEMU fixtures and limits |
| [filesystems/FAT-PATH-RESOLUTION](filesystems/FAT-PATH-RESOLUTION.md) | Read-only absolute FAT path resolution, UTF-16 comparison policy, early-stop lookup, bounds, errors, tests, QEMU fixtures and limits |
| [filesystems/FAT-MOUNT](filesystems/FAT-MOUNT.md) | Read-only FAT mount boundary, generation-checked file handles, reads, errors, tests and block-test entry evidence |
| [filesystems/FILESYSTEM-EXPANSION-PLAN](filesystems/FILESYSTEM-EXPANSION-PLAN.md) | Storage freedom, capability levels, candidate formats, Rust libraries, boot/installer architecture, write safety, hardware, encryption and phased plan |
| [hardware/HARDWARE](hardware/HARDWARE.md) | Hardware matrix, development machine and driver order |
| [hardware/HARDWARE-VALIDATION-CHECKLIST](hardware/HARDWARE-VALIDATION-CHECKLIST.md) | Required physical-hardware validation beyond QEMU, with prerequisites, media/serial procedure, evidence template and failure triage |
| [desktop/DESKTOP](desktop/DESKTOP.md) | Desktop layers, components, applications and packaging |
| [desktop/DESKTOP-BACKGROUND-POLICY](desktop/DESKTOP-BACKGROUND-POLICY.md) | Top-bar-only persistent desktop policy, background tasks, idle services, restart and owner questions |
| [terminal/TERMINAL-DESIGN](terminal/TERMINAL-DESIGN.md) | Native Terminal design, owner-approved decisions, prerequisites, architecture and staged plan |
| [terminal/TERMINAL-IMPLEMENTATION](terminal/TERMINAL-IMPLEMENTATION.md) | Implemented Terminal architecture, ABI `0x0410`, ten commands (including `system`, `memory`, `processes` and `uptime`), registry, input/display services, font, build, QEMU tests and limits |
| [FUTURE-DIRECTIONS](FUTURE-DIRECTIONS.md) | Format support levels, foreign compatibility and ports |

## Language documentation

The [language documentation index](languages/README.md) links a dedicated page
for every language that NOVA uses or formally considers. A `.gitattributes`
rule only records GitHub Linguist classification; it does not mean support.
Only the status on each page describes adoption. The
[language and toolchain plan](development/LANGUAGE-AND-TOOLCHAIN-PLAN.md) keeps
the policy rules and adoption gates, and GitHub Linguist supplies
repository-wide language statistics.

| Status | Language pages |
| --- | --- |
| Implemented and supported | [Rust](languages/RUST.md), [x86-64 Assembly](languages/X86-64-ASSEMBLY.md) (inside Rust `asm!`/`global_asm!`), [Python](languages/PYTHON.md), [PowerShell](languages/POWERSHELL.md), [Shell](languages/SHELL.md) |
| Under evaluation | [C](languages/C.md), [C++](languages/CPP.md) |
| Not adopted | [C#](languages/CSHARP.md), [Go](languages/GO.md), [Kotlin](languages/KOTLIN.md), [Java](languages/JAVA.md), [JavaScript](languages/JAVASCRIPT.md), [TypeScript](languages/TYPESCRIPT.md), [Lua](languages/LUA.md), [WebAssembly](languages/WEBASSEMBLY.md), [GLSL](languages/GLSL.md), [HLSL](languages/HLSL.md), [WGSL](languages/WGSL.md) |

ASL and Batchfile are classification-only entries in the index. Linker scripts,
Makefiles, TOML, JSON, YAML, INI, Markdown, SPIR-V, AML and image or font data
are formats, build descriptors, intermediate representations or data, not
programming languages.

[Back to top](#documentation-index)

## Development

| Document | What it answers |
| --- | --- |
| [development/DEVELOPMENT-WORKFLOW](development/DEVELOPMENT-WORKFLOW.md) | Day-to-day commands and review flow |
| [development/AI-ASSISTED-ENGINEERING](development/AI-ASSISTED-ENGINEERING.md) | AI-assisted roles, parallel work, review, approval gates and evidence rules |
| [development/DEV-CONTAINER-EVALUATION](development/DEV-CONTAINER-EVALUATION.md) | Optional Linux Dev Container analysis, recommendation and approval questions |
| [development/ISO-ARTIFACT-MANAGEMENT](development/ISO-ARTIFACT-MANAGEMENT.md) | Local ISO artifact paths, verification, promotion, rollback and protection |
| [architecture/REPOSITORY-STRUCTURE](architecture/REPOSITORY-STRUCTURE.md) | Current repository assessment and proposed future subsystem boundaries |
| [development/LINKER-SCRIPT](development/LINKER-SCRIPT.md) | Linker script location, build wiring, visibility fix and layout contract |
| [development/REPOSITORY-AND-ENGINEERING-STANDARDS](development/REPOSITORY-AND-ENGINEERING-STANDARDS.md) | Enforced repository and engineering rules |
| [development/LANGUAGE-AND-TOOLCHAIN-PLAN](development/LANGUAGE-AND-TOOLCHAIN-PLAN.md) | Language roles, statuses and adoption gates; links to the per-language pages |
| [development/CROSS-PLATFORM-TOOLING](development/CROSS-PLATFORM-TOOLING.md) | The shared host tooling design |
| [development/NOVA-OS-PROJECT-DECISIONS](development/NOVA-OS-PROJECT-DECISIONS.md) | Settled decisions and open questions |
| [development/ARCHITECTURE-EXPANSION-ASSESSMENT](development/ARCHITECTURE-EXPANSION-ASSESSMENT.md) | Historical 2026-12-21 architecture expansion assessment, resolved owner question rationale, language/Python policy, kernel boundary and installer/boot/hardware/encryption requirements |
| [testing/TESTING-STRATEGY](testing/TESTING-STRATEGY.md) | Test levels, evidence and QEMU policy |

## Reports

| Document | What it answers |
| --- | --- |
| [reports/KERNEL-COMPLETION-REPORT](reports/KERNEL-COMPLETION-REPORT.md) | Kernel foundation completion decision and historical 2026-12-16 evidence and owner decisions |
| [reports/KERNEL-COMPLETION-CRITERIA](reports/KERNEL-COMPLETION-CRITERIA.md) | Kernel foundation capability inventory, boundary and criteria |
| [reports/KERNEL-ARCHITECTURE-SCOPE](reports/KERNEL-ARCHITECTURE-SCOPE.md) | Approved uniprocessor foundation scope, deferred features and scope direction |
| [reports/FS-1-ACCEPTANCE-REPORT](reports/FS-1-ACCEPTANCE-REPORT.md) | FS-1 identity, runtime authorization, validation, audit findings and acceptance verdict |
| [reports/EVIDENCE-INDEX](reports/EVIDENCE-INDEX.md) | Genuine QEMU/OVMF framebuffer captures (boot and Terminal), conceptual diagrams, validation provenance and historical notes |
| [reports/KERNEL-V1-READINESS](reports/KERNEL-V1-READINESS.md) | Kernel v1 target, subsystem inventory, evidence, gaps and conclusion |
| [reports/PHASE-3-CLOSEOUT](reports/PHASE-3-CLOSEOUT.md) | Phase 3 review findings, evidence and limits |
| [reports/LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT](reports/LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md) | Linker, build, K4 and graphics validation evidence |
| [reports/ASSET-MEDIA-ORGANIZATION-REPORT](reports/ASSET-MEDIA-ORGANIZATION-REPORT.md) | Historical asset/media pass and current visual-only provenance |

## Licensing

NOVA-authored documentation is licensed under Creative Commons Attribution
4.0 International (CC BY 4.0). The exact text is in
[`licenses/CC-BY-4.0.txt`](../licenses/CC-BY-4.0.txt). Original NOVA artwork,
including the README mark, uses the same licence. Software is licensed under
GPL-3.0-or-later; the exact text is [`LICENSE`](../LICENSE). Third-party
components keep their own notices.

The temporary NOVA mark is in [`assets/branding/`](../assets/branding/README.md).
The custom NOVA badge system, including its static and generated SVGs, data
snapshot and refresh workflow, is documented in
[`assets/badges/README.md`](../assets/badges/README.md). The ISO build validates
an exact boot-file allowlist, so documentation, branding and badge assets stay
out of the bootable image.

See [`LICENSES.md`](../LICENSES.md) for the scope and
[`licenses/README.md`](../licenses/README.md) for the canonical file guide.

## What was removed

These were deleted because they repeated another document, described an old
state, or planned far-future work in too much detail:

- The dated audit records under `documentation/audit/`.
- `PROJECT-ROADMAP.md`, a superseded roadmap pointer.
- The separate application, desktop-component and file-format catalogues.
- The separate capacity, performance, compatibility and architecture-port
  notes. Their live rules are in the documents above.
- The redundant generated language summary page, generator, CLI command, shell
  wrapper and CI check. GitHub Linguist supplies repository language
  statistics; per-language status lives in the language documentation and plan.
- The nonvisual `media/evidence/` tree and all placeholder-only directory trees.
  `media/` is visual-only; genuine screenshots and diagrams remain, while
  historical records stay in Git history and CI.
- `CI-REPAIR-REPORT.md` and `K4-COMPLETION-REPORT.md` (owner decision,
  2026-12-20). `KERNEL-HARDWARE-VALIDATION-PLAN.md` was merged into the active
  [hardware validation checklist](hardware/HARDWARE-VALIDATION-CHECKLIST.md) and
  removed (owner decision, 2026-12-20). Git history keeps all three.

Git history keeps every removed file. Do not restore one as current guidance
without a review.

## Keeping this list correct

When you add, move or remove a document, update this index and the document map
in the root README in the same change. A stale index is worse than no index.

[Back to top](#documentation-index)
