# NOVA OS Repository Structure

**Status:** Evaluation and recommendation for owner review.
**Assessment:** Current working tree on 2026-12-16, starting from `main` at
`1af5432f6aa6b4a5372efe6d13533295a985ce08` (`226c515` was the previous verified
baseline).
**Last updated:** 2026-12-16

This document compares the tracked repository structure with the architecture
that actually exists today. It proposes a future layout based on subsystem
boundaries and dependency direction. It does not move, delete or create
directories. No empty directory is reserved by this proposal.

## 1. Verified current structure

The repository has removed redundant `.gitkeep` markers from populated tracked
subtrees using the rule: remove a `.gitkeep` only when its tracked subtree has
another meaningful tracked file other than `.gitkeep` or `.gitignore`; ignored
files do not count, and `.gitignore` is never removed.
Empty placeholder categories keep their `.gitkeep`. Many speculative top-level
directories still contain only placeholders. The deleted architecture document
remains removed and is not recreated under another name. Six conceptual SVG
diagrams for implemented boundaries live under `media/diagrams/architecture/`,
`media/diagrams/graphics/`, `media/diagrams/kernel/`, `media/diagrams/memory/`
and `media/diagrams/processes/`; they are labeled conceptual, not screenshots
or physical-hardware evidence. Architecture text documents remain authoritative.

| Path | Tracked content in the assessed tree | State |
| --- | --- | --- |
| `kernel/` | `kernel/src/main.rs`, `lib.rs`, `arch/x86_64/` modules, `src/drivers/` (`ata`, `edu`, `keyboard`, `pci`), scheduler, user scheduler, syscall handlers (ABI `0x0410`), user images, heap, logging, `kernel/linker.ld`, feature flags for test kernels | Implemented, QEMU-tested |
| `crates/` | 23 workspace libraries (24 workspace members with `kernel/`): 18 with real implementations (`acpi`, `apic`, `boot-protocol`, `cpu`, `drivers`, `elf`, `filesystem`, `graphics`, `input`, `irq`, `logging`, `memory`, `process`, `sched`, `storage`, `syscall`, `terminal`, `time`) and 5 four-line scaffolds (`audio`, `networking`, `hal`, `device-manager`, `security`) | Mixed: real libraries and scaffolds |
| `core/` | Shared Python modules (`build.py`, `test_boot.py`, `verify.py`, `links.py`, `badges.py`, `line_counts.py`, `capture_evidence.py`, `cli.py`, `project.py`, ...) and tests (`test_badges.py`, `test_language_classification.py`, `test_links.py`, `test_line_counts.py`, `test_boot.py`, `test_build.py`, ...), plus `boot_markers.json` and `README.md` | Implemented host tooling |
| `scripts/` | `unix/` POSIX launchers and `windows/` PowerShell launchers; both delegate to `core/cli.py` | Implemented |
| `boot/limine/` | `limine.conf` | Implemented |
| `tools/` | Protected tracked Limine and OVMF payloads plus notes; other category folders contain only `.gitkeep` files | Payloads real; tool categories empty |
| `documentation/` | Architecture, subsystem, development, testing, report and language documents, including `languages/README.md` with 18 per-language pages and `reports/KERNEL-ARCHITECTURE-SCOPE.md`; the architecture diagram document remains removed | Implemented |
| `assets/` | Temporary branding mark; custom badge system under `assets/badges/` (`README.md`, `data.json`, 15 static SVGs under `static/` and 15 generated SVGs under `generated/`); category notes; cursor, font, icon, sound, theme and wallpaper folders contain only `.gitkeep` files | Branding and custom badges real; runtime asset categories empty |
| `media/` | Canonical screenshots/videos/diagrams/evidence tree: genuine QEMU/OVMF boot and Terminal captures, six conceptual SVG diagrams under `media/diagrams/`, labeled log and test-result excerpts under `media/evidence/`, category placeholders, `media/README.md` | Organized evidence tree |
| `licenses/` | Canonical licence texts and notes | Implemented |
| `third-party/` | `INVENTORY.md`; `licenses/` contains `.gitkeep` only | Implemented inventory |
| `.github/` | Validation workflow, custom badge refresh workflow, issue templates, pull request template, CODEOWNERS | Implemented |
| `.vscode/` | Tasks, settings and extension recommendations | Implemented |
| `build/`, `target/` | Local build artifacts and reports | Untracked and ignored |
| `tests/` | `.gitkeep` files only | Empty scaffold; tests are colocated in crates and `core/test_*.py` |

Many top-level directories still contain only placeholder `.gitkeep` files,
for example `applications/`, `architecture/`, `audio/`, `benchmarks/`,
`compatibility/`, `configuration/`, `desktop/`, `drivers/`, `engines/`,
`examples/`, `formats/`, `graphics/`, `input/`, `installer/`, `networking/`,
`recovery/`, `runtime/`, `sdk/`, `storage/`, `system/` and `tests/`. They
contain no implementation. The repository still has many placeholders; the
cleanup did not remove meaningful files. `media/` follows the canonical
screenshots, videos, diagrams and evidence layout; it holds genuine QEMU/OVMF
screenshots (boot and Terminal), six conceptual diagrams, labeled log/test
excerpts and placeholders for empty categories. See
[`media/README.md`](../../media/README.md).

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
- `build/` and `target/` are untracked, while local ISOs and reports are
  preserved outside Git.

### Problems found

1. **Placeholder inflation.** Redundant `.gitkeep` markers in populated
   subtrees were removed, but many speculative placeholder-only directories
   remain. Empty folders can make the project look more complete than it is.
2. **Duplicated subsystem names.** Root `drivers/`, `graphics/`, `storage/`,
   `input/`, `networking/`, `audio/` and `architecture/` overlap real
   `crates/*`, `kernel/src/arch/` and `kernel/src/drivers/` locations. There is
   no rule that says which copy owns future code.
3. **Over-specified future trees.** `applications/`, `desktop/`, `engines/`,
   `formats/`, `compatibility/`, `runtime/`, `recovery/`, `installer/` and
   `sdk/` contain many nested category folders without owners, interfaces or
   code. They are proposals presented as directories.
4. **`tools/` protects the wrong boundary for future NOVA tools.** `tools/` is
   a protected path for third-party boot payloads. Putting future NOVA-owned
   debuggers or image tools there would mix project tools with protected
   inputs and require lifting the protection rule.
5. **Empty `tests/` root.** All current host tests are colocated in crates and
   the QEMU harness is in `core/`. A separate `tests/` tree has no current
   owner.
6. **Scaffold Cargo members.** Five workspace crates contain only a
   `MODULE_NAME` constant. They are included in workspace checks without
   implementing a boundary yet.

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
userland/                    System libraries, runtime and shells
  libs/                      Native system and UI libraries for applications
  runtime/                   Loader/runtime support when dynamic loading exists
  shell/                     Command shell and recovery shell
applications/                Native end-user applications (no category skeleton)
sdk/                         Public SDK headers, templates, examples and tools
devtools/                    NOVA-owned debug, trace, symbol and image tools
tests/                       Cross-component integration fixtures and harnesses
core/                        Shared Python host build/test/project tooling
scripts/                     Thin platform launchers in unix/ and windows/
boot/                        Limine configuration and boot resources
tools/                       Protected third-party payloads (Limine, OVMF)
documentation/               Technical and process documentation
assets/                      Real runtime assets and the branding mark only
media/                       Evidence media, created only when there is media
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
| Userland | `userland/libs/`, `userland/runtime/`, `userland/shell/` | System libraries and shells depend on the stable kernel ABI and SDK. They do not depend on kernel source or private service internals. |
| Native applications | `applications/<app>/` created per real application | Applications depend on userland libraries and the SDK only. Do not pre-create application category trees. |
| SDK and examples | `sdk/` and `examples/` created with real public headers, templates or examples | SDK content is external-facing and versioned with the ABI. Examples must build against the SDK, not against internal kernel paths. |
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

### Justified now

- Keep this document as the target structure and dependency rule.
- Stop adding placeholder directories or `.gitkeep` markers for future
  subsystems. Create a directory with its first real file.
- Remove redundant `.gitkeep` markers when a tracked subtree gains meaningful
  content; never count ignored files and never remove `.gitignore`.
- Keep all real code where it is. No path moves are needed to finish Kernel v1
  closeout.
- Point new documents at this structure instead of inventing another layout.
- Keep the deleted architecture document removed and do not recreate it under
  another name. Keep the conceptual subsystem diagrams under `media/diagrams/`
  clearly labeled as conceptual and not as screenshots or proof; do not add
  placeholder diagrams.

### Not done here: requires owner approval and a move map

- Removing the remaining placeholder-only top-level trees and nested
  `.gitkeep` structures.
- Retiring or relocating scaffold-only workspace crates (`audio`,
  `networking`, `hal`, `device-manager`, `security`) when their first real
  implementations or interfaces are designed.
- Moving any real kernel driver out of `kernel/src/drivers/` or any tooling out
  of `core/` and `scripts/`.
- Adding `services/`, `userland/` or `devtools/`.
- Renumbering or merging redundant roots such as `architecture/`, `system/`,
  `desktop/`, `runtime/`, `engines/`, `formats/`, `compatibility/`, `recovery/`
  and `installer/`.

Before deleting placeholder trees, review references in
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](../development/REPOSITORY-AND-ENGINEERING-STANDARDS.md),
the asset and badge READMEs under `assets/` (the custom badge system remains
under `assets/badges/`), `documentation/reports/ASSET-MEDIA-ORGANIZATION-REPORT.md`,
`core/verify.py`, `core/line_counts.py` and the language documentation index
under `documentation/languages/`. A cleanup change must update those references in the
same commit and must not remove any real file.

[Back to top](#nova-os-repository-structure)
