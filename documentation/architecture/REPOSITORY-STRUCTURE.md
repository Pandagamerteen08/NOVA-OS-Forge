# NOVA OS Repository Structure

**Status:** Owner-approved cleanup applied; future layout changes remain proposals.
**Assessment:** Current working tree on 2026-12-17 at the capability, IPC and
read-only storage-service milestone (based on `68f3677`; the historical
`2080ca0` candidate and `1e72a6b`/`1af5432` CI records remain unchanged).
**Last updated:** 2026-12-17
**Owner decisions applied:** all placeholder trees removed, `media/` made
visual-only, empty root trees removed and Terminal location deferred.

This document compares the tracked repository structure with the architecture
that actually exists today. The owner approved and applied the placeholder,
media and root-tree cleanup recorded below. Future moves and new directories
remain proposals that need separate owner approval and a move map; no empty
directory is reserved.

## 1. Verified current structure

The repository has removed all 372 tracked `.gitkeep` files and their empty
placeholder directories, including the 21 placeholder-only top-level trees and
nested placeholders under real trees. The removal was owner-approved and
included empty placeholders under protected `tools/` and `boot/`. No empty
placeholder directories remain; create a directory with its first real file.
The deleted architecture document remains removed and is not recreated under
another name. Six conceptual SVG diagrams for implemented boundaries live under
`media/diagrams/architecture/`, `media/diagrams/graphics/`,
`media/diagrams/kernel/`, `media/diagrams/memory/` and
`media/diagrams/processes/`; they are labeled conceptual, not screenshots or
physical-hardware evidence. Architecture text documents remain authoritative.

| Path | Tracked content in the assessed tree | State |
| --- | --- | --- |
| `kernel/` | `kernel/src/main.rs`, `lib.rs`, `arch/x86_64/` modules, `src/drivers/` (`ata`, `edu`, `keyboard`, `pci`), scheduler, user scheduler, syscall handlers (ABI `0x0410`), user images, heap, logging, `kernel/linker.ld`, feature flags for test kernels | Implemented, QEMU-tested |
| `crates/` | 23 workspace libraries (24 workspace members with `kernel/`): 19 with real implementations (`acpi`, `apic`, `boot-protocol`, `cpu`, `drivers`, `elf`, `filesystem`, `graphics`, `input`, `irq`, `logging`, `memory`, `process`, `sched`, `security`, `storage`, `syscall`, `terminal`, `time`) and 4 four-line scaffolds (`audio`, `networking`, `hal`, `device-manager`) | Mixed: real libraries and scaffolds |
| `core/` | Shared Python modules (`build.py`, `test_boot.py`, `verify.py`, `links.py`, `media.py`, `badges.py`, `capture_evidence.py`, `cli.py`, `project.py`, ...) and tests (`test_badges.py`, `test_language_classification.py`, `test_links.py`, `test_media.py`, `test_reporting.py`, `test_boot.py`, `test_build.py`, ...), plus `boot_markers.json` and `README.md`; the redundant `report` command, `report_toolchains.py`, `test_report_toolchains.py` and `test_repository.py` were removed | Implemented host tooling |
| `scripts/` | `unix/` POSIX launchers and `windows/` PowerShell launchers; all delegate to `core/cli.py` (`nova.ps1` plus task-script wrappers) | Implemented |
| `userland/` | `terminal/`, `terminal-security/`, `supervisor/`, `storage-service/` and `storage-probe/` sources, embedded into the kernel at build time | Implemented, QEMU-tested (probe and Terminal lifecycle) |
| `boot/limine/` | `limine.conf` | Implemented |
| `tools/` | Protected tracked Limine and OVMF payloads plus `README.md`; empty category folders removed | Payloads real; no empty placeholders |
| `documentation/` | Architecture, subsystem, development, testing, report and language documents, including `languages/README.md` with 18 per-language pages and `reports/KERNEL-ARCHITECTURE-SCOPE.md`; the architecture diagram document remains removed | Implemented |
| `assets/` | Temporary branding mark; custom badge system under `assets/badges/` (`README.md`, `data.json`, 15 static SVGs under `static/`, 15 generated badges and the generated `languages.svg` panel under `generated/`); Spleen font under `assets/fonts/spleen/`; empty category placeholders removed | Branding, badges, language panel and font real |
| `media/` | Visual-only media: four genuine QEMU/OVMF captures under `media/screenshots/`, six conceptual SVG diagrams under `media/diagrams/`, `media/README.md`; `media/evidence/` retired and empty placeholders removed | Visual media only |
| `licenses/` | Canonical licence texts and notes | Implemented |
| `third-party/` | `INVENTORY.md`; empty `licenses/` placeholder removed | Implemented inventory |
| `.github/` | Validation workflow, custom badge refresh workflow, issue templates, pull request template, CODEOWNERS | Implemented |
| `.vscode/` | Tasks, settings and extension recommendations | Implemented |
| `build/`, `target/` | Local ignored build output and retained artifacts | Untracked and ignored |

All remaining top-level directories contain real tracked content. The 21
placeholder-only top-level trees and nested placeholder directories were
removed, while every real file stayed in place. Tests remain colocated with
Rust crates and in `core/test_*.py`; there is no empty `tests/` root. `media/`
now follows the visual-only policy: it holds four genuine QEMU/OVMF screenshots,
six conceptual diagrams and `media/README.md`, with no logs, evidence tree or
empty category placeholders. See [`media/README.md`](../../media/README.md).

### What is sound today

- `kernel/` is the single freestanding binary and keeps architecture-specific
  code in `kernel/src/arch/x86_64/`.
- `crates/` separates host-testable `no_std` libraries from the kernel image.
- `core/` holds one shared host-tooling implementation; `scripts/` holds thin
  platform launchers.
- Boot payloads (`tools/limine/`, `tools/ovmf/`) and `boot/limine/limine.conf`
  are tracked inputs, so a clean clone can build and boot-test.
- Unit tests live next to Rust code. Shared Python tests live in
  `core/test_*.py`, and the six-test QEMU harness lives in `core/test_boot.py`
  with one marker manifest.
- `build/` and `target/` are untracked, while local ISOs and retained artifacts
  are preserved outside Git.

### Problems found

1. **Placeholder inflation — resolved.** All 372 `.gitkeep` files and their
   empty directories were removed with owner approval; no empty placeholder
   trees remain.
2. **Duplicated subsystem names — resolved for empty roots.** Root `drivers/`,
   `graphics/`, `storage/`, `input/`, `networking/`, `audio/` and
   `architecture/` placeholders were removed; real code stays in `crates/*`,
   `kernel/src/arch/` and `kernel/src/drivers/`.
3. **Over-specified future trees — resolved.** The empty `applications/`,
   `desktop/`, `engines/`, `formats/`, `compatibility/`, `runtime/`,
   `recovery/`, `installer/`, `configuration/`, `benchmarks/`, `examples/`,
   `formats/`, `graphics/`, `input/`, `networking/`, `storage/`, `system/`
   and `sdk/` directories were removed. New directories appear with their first
   real component.
4. **`tools/` boundary — clarified.** `tools/` holds protected third-party
   boot payloads and their note only. Future NOVA-owned tools belong in
   `devtools/`, not `tools/`.
5. **Empty `tests/` root — resolved.** Host and QEMU tests stay colocated in
   crates and `core/`; create `tests/` only for cross-component fixtures with a
   real owner.
6. **Scaffold Cargo members — reduced.** Four workspace crates (`audio`,
   `networking`, `hal`, `device-manager`) contain only a `MODULE_NAME`
   constant and remain for a later owner-approved decision. `security` is now a
   real implementation: the generation-tagged handle table, object types,
   rights masks and privilege-nonincreasing transfer policy.

## 2. Principles for the future structure

- A directory exists because a real component needs an owner and a dependency
  rule, not to reserve a name.
- `kernel/` never depends on services, userland, applications, developer tools
  or host tooling.
- Portable, host-testable logic belongs in `crates/` where both unit tests and
  the freestanding kernel can use it.
- Architecture and firmware details stay behind HAL or architecture modules;
  policy does not move into the HAL.
- OS services, userland libraries, applications and development tools have
  different lifetime, privilege and release expectations, so they must not be
  mixed into one directory.
- Create a directory only when its first real file lands. Do not create empty
  category trees or `.gitkeep` placeholders for planned subsystems.
- Broad moves need a separate owner-approved change with a move map. They must
  not be mixed into feature work.

## 3. Recommended future layout

The current real trees stay where they are. New top-level directories appear
only when their first real component is added.

```text
kernel/                      Freestanding kernel image and linker script
  src/arch/<arch>/           Architecture entry, CPU, MMU, interrupts, context
  src/platform/              Firmware/boot/platform glue (add when needed)
  src/drivers/               Minimal ring-0 drivers only
  src/{mm,sched,process,...}/ Kernel core modules when splitting warrants it
  linker.ld
crates/                      Reusable no_std libraries, host-testable
  hal/                       Hardware abstraction traits and capability types
  cpu/ memory/ acpi/ apic/ irq/ time/ sched/ process/ elf/ syscall/
  boot-protocol/
  drivers/                   Driver framework, bus and protocol engines
  storage/ filesystem/ input/ logging/ graphics/
  networking/ audio/         Only when real implementations replace scaffolds
services/                    OS services and privileged/user-space daemons
  device-manager/            Device discovery, matching and driver lifecycle
  storage/                   Volume management, VFS boundary, filesystem services
  input/                     Input router, keymaps and event delivery
  display/                   Modesetting, compositor and window management
  network/                   Network stack and configuration services
  audio/                     Audio mixing and routing service
  system/                    Logging, configuration, session and security services
userland/                    Current Terminal sources stay in userland/terminal/ until a separate approved move; future libs/runtime/shell appear with real content
applications/                Future native end-user applications (applications/<app>/ only when real; no category skeleton)
sdk/                         Future public SDK headers, templates, tools and in-SDK examples (no separate empty examples/ root)
devtools/                    Future NOVA-owned debug, trace, symbol and image tools
tests/                       Cross-component integration fixtures and harnesses
core/                        Shared Python host build/test/project tooling
scripts/                     Thin platform launchers in unix/ and windows/
boot/                        Limine configuration and boot resources
tools/                       Protected third-party payloads (Limine, OVMF)
documentation/               Technical and process documentation
assets/                      Real runtime assets and the branding mark only
media/                       Visual media only (screenshots and diagrams); no logs or text evidence
licenses/ third-party/       Licence texts and third-party inventory
```

### Why each future directory exists

| Need | Owning location | Boundary and dependency rule |
| --- | --- | --- |
| Hardware abstraction and platform support | `crates/hal/` for traits; `kernel/src/arch/x86_64/` for CPU specifics; `crates/acpi`, `apic`, `boot-protocol`, `cpu` for reusable platform logic; future `kernel/src/platform/` for board/firmware glue | Drivers and kernel code depend on HAL traits. HAL does not depend on drivers, services or policy. Architecture code stays out of portable crates. |
| Device drivers | `crates/drivers/` for portable driver logic, bus frameworks and protocol state machines; `kernel/src/drivers/` only for code that must run in ring 0 today | Driver cores depend on HAL and bus crates, never on UI or applications. Keep one home per driver. Add a top-level `drivers/` only if loadable or user-space driver packages exist later; do not keep the empty placeholder. |
| Input and event handling | `crates/input/` for decoding and event models; `kernel/src/drivers/keyboard.rs` for early PS/2 input; future `services/input/` for device aggregation, keymaps and event routing | Kernel drivers deliver bounded raw events. Services own policy, focus and keymaps. Applications consume events through userland APIs. |
| Display and graphics | `crates/graphics/` for geometry, surfaces, clipping and backend-neutral models; framebuffer boot output remains in the kernel; future `services/display/` for modesetting, compositor and window management; `crates/drivers/` for GPU transport | Applications never map the framebuffer directly. The compositor owns policy; graphics crates stay testable on the host. `assets/fonts/`, `assets/icons/` and similar folders appear only with real assets. |
| Networking | `crates/networking/` for packet formats, checksums and protocol state machines; future `services/network/` for the stack and configuration; NIC drivers in `crates/drivers/` | The kernel provides packet transport only. Protocol and configuration policy stay out of kernel core and out of HAL. |
| Audio | `crates/audio/` for sample, buffer and mixer models; future `services/audio/` for device routing and mixing; audio drivers via HAL | Applications use an audio API, not device registers. Audio is absent from the kernel image until implemented. |
| System services | `services/<area>/` | Services own system policy and long-running state. They use documented kernel/userland interfaces, never kernel internals. Services can be privileged or unprivileged; privilege is explicit per service. |
| Userland | Current `userland/terminal/` and `userland/terminal-security/`; future `userland/libs/`, `userland/runtime/`, `userland/shell/` | Current Terminal code stays in place during the scheduling milestone; a separate owner-approved move to `applications/terminal/` is deferred. Libraries and shells depend on the stable kernel ABI and SDK, not private service internals. |
| Native applications | `applications/<app>/` created per real application; the existing Terminal move is deferred | Applications depend on userland libraries and the SDK only. Do not pre-create application category trees. |
| SDK and examples | `sdk/` created with real public headers, templates or examples; examples live inside `sdk/` when real | SDK content is external-facing and versioned with the ABI. Examples must build against the SDK, not against internal kernel paths. |
| Development and debugging tools | `devtools/` for NOVA-owned debuggers, tracers, symbolizers and image inspectors; `core/` for shared build/test tooling; `scripts/` for launchers | Developer tools are host programs and are not linked into the kernel. Keep `tools/` limited to protected third-party payloads. |
| Tests and benchmarks | Unit tests stay colocated in `crates/*/src`; QEMU integration stays in `core/test_boot.py`; `tests/` gets only cross-component fixtures without a natural crate home; `benchmarks/` appears only with tracked measurement definitions | Do not create empty test or benchmark trees. A passing build is not runtime evidence. |

### Dependency direction

```text
applications  ->  userland/libs, sdk  ->  syscall ABI / services API
services      ->  userland/libs, crates/*  (never kernel internals)
kernel        ->  crates/* (no_std), kernel/src/arch, kernel/src/platform
drivers       ->  hal, bus/protocol crates  (not services, UI or apps)
devtools/core ->  artifact formats and host OS only (not linked into kernel)
```

`services/device-manager` owns driver policy and lifetime. `services/storage`
owns VFS and volume policy. `services/display` owns compositor policy.
`services/input`, `services/network` and `services/audio` own their domains.
The kernel exposes mechanisms (memory, scheduling, interrupts, syscalls, basic
IPC) and never imports service policy.

## 4. What changes now, and what needs approval

### Applied with owner approval

- Removed all 372 `.gitkeep` files and empty placeholder directories,
  including the 21 placeholder-only top-level trees and empty placeholders
  under protected `tools/` and `boot/`; every real file stayed in place.
- Removed the empty root trees `applications/`, `architecture/`, `audio/`,
  `benchmarks/`, `compatibility/`, `configuration/`, `desktop/`, `drivers/`,
  `engines/`, `examples/`, `formats/`, `graphics/`, `input/`, `installer/`,
  `networking/`, `recovery/`, `runtime/`, `sdk/`, `storage/`, `system/` and
  `tests/`; new top-level directories appear only with their first real
  component.
- Made `media/` visual-only and retired `media/evidence/`; genuine screenshots
  and diagrams remain, and historical records stay in Git history/CI.
- Kept Terminal in `userland/terminal/` during scheduling work; a separate
  owner-approved move to `applications/terminal/` is deferred, with the
  security probe moving to a test/tooling path then.
- Keep all other real code where it is. No path moves are needed to finish
  Kernel v1 closeout.
- Keep the deleted architecture document removed. Keep conceptual diagrams
  under `media/diagrams/` labeled conceptual; do not add placeholder diagrams.

### Next-stage structure (2026-12-17)

The current milestone adds real ring-3 services without moving existing trees:
`userland/supervisor/`, `userland/storage-service/` and
`userland/storage-probe/` are built by `kernel/build.rs` beside Terminal and
share the validated loader. The kernel-side service registry and block
capability boundary live in `kernel/src/service.rs`; the portable handle policy
is in `crates/security`; IPC records are in `crates/syscall`.

The smallest safe next-stage rule is to use existing real crates as homes for
portable policy before creating new trees:

- device policy → `crates/device-manager` when its first real implementation
  lands;
- display, input, network and audio policy → the existing `graphics`, `input`,
  `networking` and `audio` crates;
- service request/reply records → `crates/syscall` (as with
  `crates/syscall/src/storage.rs`);
- privileged ring-3 services stay under `userland/<service>/` until an
  owner-approved move map exists.

Do not create empty `services/`, `applications/`, `sdk/`, `devtools/`,
`settings/`, `file-manager/`, `system-monitor/`, `text-editor/`, `installer/`
or `recovery/` directories. The following choices need owner decisions before
implementation: (1) whether trusted services move to a `services/` tree or stay
under `userland/`; (2) whether scaffold crates are filled in place or retired;
(3) whether native applications use `applications/<app>/` or stay under
`userland/`.

### Deferred — requires owner approval and a move map

- Moving Terminal to `applications/terminal/` and deciding the probe path.
- Retiring or relocating scaffold-only workspace crates (`audio`,
  `networking`, `hal`, `device-manager`) when their first real
  implementations or interfaces are designed.
- Moving real kernel drivers out of `kernel/src/drivers/` or real tooling out
  of `core/` and `scripts/`.
- Adding `services/`, future `userland/libs`, `userland/runtime`,
  `userland/shell`, `devtools/`, or `sdk/` content before real code exists.

References were updated in
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](../development/REPOSITORY-AND-ENGINEERING-STANDARDS.md),
the asset and badge READMEs under `assets/`, `media/README.md`,
`documentation/reports/ASSET-MEDIA-ORGANIZATION-REPORT.md`, `core/verify.py`,
`core/media.py` and the language documentation index under
`documentation/languages/`. A cleanup change must update those references in
the same commit and must not remove any real file.

[Back to top](#nova-os-repository-structure)
