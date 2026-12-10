# NOVA OS Master Architecture and Roadmap

**Status:** Draft for owner review. This is the canonical architecture
document. It replaces the phase list in `PROJECT-ROADMAP.md` and the separate
portability and hardware-abstraction notes, which now point here.

The per-subsystem roadmap - status, dependencies, risks, required tests, exit
criteria and the next milestone for each area - is in
[`../ROADMAP.md`](../ROADMAP.md). That file is updated as work lands; this one
changes only when the architecture changes.

**Last updated:** 2026-12-10

This document describes the approved direction of the project. It separates
three things that are easy to confuse:

- **Implemented** - code exists and has been run.
- **Planned** - approved direction, no implementation yet.
- **Deferred** - considered and deliberately postponed.

Nothing here is a compatibility claim. See
[`../PROJECT-STATUS.md`](../PROJECT-STATUS.md) for the current
implemented-versus-missing state.

---

## 1. Product identity

- NOVA OS is an independent operating system. It is not based on Linux, Unix
  or Windows, and it does not aim to be a distribution or a derivative.
- "NOVA OS" is a working product name. Final branding is not settled.
- The project targets x86-64 first, with UEFI firmware and Limine as the
  current boot path.
- The kernel is a modular monolithic kernel. This is the current direction and
  remains subject to review as subsystems appear.
- The project makes no claim of universal hardware compatibility. Support is
  reported per device and per validated configuration.

### Current implementation

At commit `3eeb6a7` the repository contains:

- A Rust `no_std` kernel that boots through Limine on UEFI, renders a boot
  screen into the firmware framebuffer, reports the framebuffer geometry on
  COM1 and halts.
- A graphics crate with validated framebuffer setup, drawing primitives, 5x7
  text and 106 unit tests. One of those tests failed once and did not
  reproduce; see [`../ROADMAP.md`](../ROADMAP.md) section 21.
- A boot-protocol crate with the Limine request and response types in use.
- Thirteen workspace crates that are compile-only scaffolds.

There is no memory manager, no paging, no interrupt handling, no driver, no
scheduler, no filesystem and no user space. NOVA OS is not a usable operating
system.

---

## 2. Language policy

Rust is the primary implementation language by current practice. Every
component's language is justified on its own merits. No language has a quota
or a promise of exclusivity, and configuration formats are not programming
languages.

**Programming languages in use or planned:**

| Language | Intended use |
| --- | --- |
| Rust | Current kernel and crate language; systems code where `no_std` suits it |
| Assembly | Boot entry, CPU startup, interrupt entry, context switching |
| C | Selected low-level interfaces and interoperability where justified |
| C++ | Selected components with a clear technical reason |
| C# | Development utilities, SDK tools and selected applications after a runtime exists |
| Python | Host-side automation and tooling |
| Lua | Planned scripting surface, if a sandbox and runtime are approved |
| GLSL | Shader source, if and when a graphics backend exists |

**Configuration and data formats are not programming languages:**

| Format | Use |
| --- | --- |
| TOML | Project and build configuration |
| JSON | Machine-readable data and interchange |
| CFG | Simple key-value system configuration, if adopted |

Rust is the current kernel language because it fits the existing code and the
`no_std` target. That is a present fact, not a rule for future components. The
kernel must not depend on a managed runtime.

---

## 3. Operating model

### One everyday mode

NOVA OS has **one everyday operating mode**. It is the desktop experience a
normal user gets after sign-in. There is no separate "Core Mode" and "Desktop
Mode". A headless or server role is a configuration of the same system, not a
second product mode.

This replaces the earlier two-mode description, which is retained only as
development history.

### Profiles

First-run setup offers several profiles. A profile is a configuration bundle,
not a separate operating system. Profiles can be combined and changed later.

Initial profile set:

| Profile | Focus |
| --- | --- |
| Everyday | Balanced default for general use |
| Gaming | Performance, controller and store defaults |
| School | Focus aids, note tools, stricter app permissions |
| Work | Productivity defaults, device management |
| Creative | Media tools, colour and display defaults |
| Development | Toolchains, diagnostics, developer control centre |
| Privacy | Minimal telemetry, hardened defaults |
| Accessibility | Screen reader, scaling, keyboard navigation |

Every profile screen must explain:

- What gets installed, and each component it adds.
- Which services start, and whether they start automatically.
- Estimated storage and RAM use.
- Power and performance implications.
- Permissions granted.
- How to reverse the change.

Hardware-based profile suggestions are optional. NOVA never installs a profile
or a component without explicit user consent.

### Specialized environments and utilities

These are tools and environments, not everyday modes:

- **Recovery environment** - repair, rollback, diagnostics and offline access.
- **Installer** - disk selection, partitioning, filesystem creation, install
  and boot configuration.
- **Diagnostics** - hardware inventory, self-tests, log collection.
- **Development tools** - toolchains, debuggers, kernel logs, driver and
  device inspection, experimental controls.

### Development and production builds

Two separate build configurations exist:

| Aspect | Development build | Production build |
| --- | --- | --- |
| Developer tools | Available and installed by default | Curated set only; optional install |
| Services | Essential services start automatically | Essential services only |
| Credentials | Development keys | Production signing keys, held separately |
| Developer control centre | Available | Restricted and auditable |
| First-run simulation | Supported, safely resettable | Not exposed |

Developer tools do not all run continuously. They launch on demand. Only
essential services start automatically by default.

The developer control centre includes build tools, kernel logs, diagnostics,
driver and device information, testing and experimental controls. It is a
control panel, not a console, and it is restricted in production builds.

A first-run simulation or development reset must be safe: it must not destroy
user data without confirmation, and it must be reversible.

---

## 4. Service manager

NOVA has a built-in service manager. For every service it shows:

- Purpose and description.
- Dependencies, in both directions.
- Current state and reason for that state.
- CPU and RAM use.
- Startup behaviour: automatic, manual, triggered by an event, or disabled.
- Permissions and the account it runs as.
- Essential, optional or third-party origin.
- Diagnostic history and recent failures.

**Administrators** may override practically all service settings, including
advanced and low-level services, with safeguards.

**Ordinary users** get protected controls. They cannot disable services whose
absence breaks boot, security or data integrity.

**Safeguards apply to administrators too:**

- Explain the risk in plain language before a change.
- Require an explicit confirmation for high-risk changes.
- Prevent unrecoverable boot states where technically possible.
- Log every service change with who, when and what.
- Provide a recovery and repair path that does not depend on the system
  booting normally.

---

## 5. Privacy, diagnostics and telemetry

- No mandatory account. Local-only use is a complete, supported experience.
- Personal data is local-first. No automatic cloud synchronisation.
- One central privacy area lists every telemetry category and its state.
- Per-application permission controls and overrides may exist.
- These four things are separate and must be labelled separately:
  1. Local diagnostics - stored on the machine, never sent.
  2. Telemetry measurement - counts and events, sent only if enabled.
  3. User export - a file the user creates deliberately.
  4. Network transmission - anything that leaves the machine.
- There is no undisclosed telemetry upload. If a feature sends data, it states
  what, where, why and how to turn it off.
- Local diagnostics are compact, structured, rotated, compressed and
  retention-controlled. The user chooses the path and the retention period.
- Network features explain what is sent and why before they are enabled.

---

## 6. Appearance and accessibility

- System-wide light, dark, high-contrast and automatic themes.
- Accent colour selection.
- OLED true-black option for dark themes.
- Text scaling and interface scaling are separate settings, with an optional
  linked toggle.
- Cursor size, colour and behaviour settings.
- Reduced motion setting that also covers built-in animations.
- Full keyboard navigation.
- Screen reader support.
- Colour-vision support, including palette alternatives.
- Context menus, dialogs and built-in utilities follow the global theme.
  Third-party applications are asked to follow it, not forced to.

Accessibility settings apply before sign-in where technically possible, so a
user who needs them is not locked out by the login screen.

---

## 7. Applications and ecosystem

- Official applications have independent names. A mandatory "NOVA" prefix is
  not used. Final names are not settled; current names are working examples.
- Future native formats are **proposals only**, not specifications:

| Extension | Proposed meaning | Status |
| --- | --- | --- |
| `.nexe` | Native executable | Proposal |
| `.nlib` | Native library | Proposal |
| `.ndrv` | Driver package | Proposal |
| `.npkg` | Application package | Proposal |

- A broad language ecosystem needs toolchains, a stable ABI, runtimes,
  documented APIs, debugging support and a sandbox. NOVA does not promise that
  literally every language will run.
- The future store supports official, verified third-party, community, private
  and external installs, across multiple public and private repositories.
- Public third-party publishing is deferred until NOVA 1.0 or until the owner
  declares readiness.
- Publishing is intended to be free. A studio website and accounts are future
  work.
- The browser direction is Chromium first, behind an engine abstraction so the
  project is not permanently locked to one engine. No browser work is planned
  before a working user space exists.
- Network Hub and rich cross-device services are future product work, not
  kernel work.

---

## 8. Hardware, drivers and the graphics boundary

### Hardware abstraction

The HAL defines narrow interfaces for CPU identification, memory operations,
interrupt control, timers, atomics, device discovery, DMA mapping, power and
reset, and firmware-provided platform information. Shared policy stays out of
the HAL.

### Capability states

A device is reported in exactly one of these states, and the states are never
conflated:

1. **Detected** - enumeration found it.
2. **Recognized** - a driver or device description is known.
3. **Initialized** - a driver initialized it.
4. **Functional** - basic operational checks passed.
5. **Validated** - the relevant test suite passed on real hardware.

### Driver model

Drivers have explicit lifecycle, resource ownership, error handling and
permission boundaries. A missing specialized driver must not be reported as
partial support. A fallback driver may provide limited function, such as the
firmware framebuffer, when that is safe.

### GPU direction

- The architecture is vendor-neutral across NVIDIA, AMD and Intel.
- NVIDIA is the first research target because the development machine has an
  RTX 4060 Laptop GPU with 8 GB VRAM.
- No GPU driver is implemented, and none is authorised by this document.
- NVIDIA's Linux open kernel modules are Linux-specific in the parts that
  matter. They are not assumed to compile into NOVA.
- The bootloader framebuffer remains the display path and the fallback.

Full detail, sources and open questions:
[`NOVA-OS-Hardware-and-Driver-Research.md`](hardware/NOVA-OS-Hardware-and-Driver-Research.md).

### Driver progression

1. PCI enumeration and device identity.
2. Resource mapping (BARs, MMIO).
3. Interrupts.
4. DMA and IOMMU.
5. Driver model and device manager.
6. Vendor-neutral GPU interface.
7. Vendor-specific feasibility and prototype.
8. GPU memory and command submission.
9. Acceleration and graphics APIs.

### Architecture ports

x86-64 is the only target. Future candidates are 32-bit x86, AArch64, ARMv7,
RISC-V 32-bit and RISC-V 64-bit. A port is not supported until it:

1. Builds with a documented toolchain.
2. Boots on a named emulator or physical reference platform.
3. Initializes memory management.
4. Handles exceptions and timer interrupts.
5. Provides a working scheduler foundation.
6. Discovers and initializes required platform devices.
7. Passes architecture-specific tests.
8. Has a documented recovery and debugging workflow.

### Physical target

The intended first physical target is the owner's Lenovo LOQ 15ARP9
(Ryzen 7 7435HS, RTX 4060 Laptop GPU, 16 GB DDR5). It is a development target,
not a compatibility claim. Each device must be validated separately.

---

## 9. Storage principles

- Report decimal units (TB, GB) and binary units (TiB, GiB) with explicit
  labels. Never relabel a binary quantity as decimal.
- Distinguish device capacity, partitioned capacity, filesystem capacity and
  available user space.
- Do not silently reserve arbitrary amounts of storage. Any reservation must
  have a stated purpose and a visible size.
- Make system, application, recovery, cache and user-data use visible.
- Support devices beyond 2 TB without 32-bit assumptions.
- Avoid duplicate update payloads and uncontrolled caches.
- Use 64-bit or wider byte counters and checked arithmetic.

A 4 TB drive holds 4,000,000,000,000 bytes, which is 4.00 TB or about
3.64 TiB. Formatting does not create capacity.

---

## 10. Compatibility direction

- Native NOVA applications are the primary target.
- Future research may include PE, ELF, WebAssembly, Java and Python runtimes.
- Recognizing a file format does not make an application compatible. Loaders,
  APIs, runtimes, libraries and security boundaries are required.
- Windows kernel drivers are not assumed to work on NOVA OS.
- Compatibility is tested application by application, with versions recorded.

---

## 11. Roadmap

Phases are ordered by dependency, not by date. Status is honest as of
2026-12-10. This section gives the phase shape only. The detailed roadmap,
with per-subsystem status, dependencies, risks, required tests and exit
criteria, is [`../ROADMAP.md`](../ROADMAP.md).

### Phase 0 - Development foundation: **complete**

- Repository structure and Rust workspace.
- Toolchain verification.
- Documentation baseline.
- Reproducible host and freestanding checks.
- Tracked Limine and OVMF payloads.

### Phase 1 - First boot: **complete**

- Limine integration, x86-64 entry, QEMU with OVMF.
- Serial output and boot markers.
- Framebuffer handoff, validated and rendered.
- Boot information validation for the framebuffer request.

Still open from this phase: CPU feature discovery and panic diagnostics beyond
a fixed message.

### Phase 2 - Kernel foundations: **next**

- Physical and virtual memory management.
- CPU and feature discovery.
- Exception and interrupt handling.
- Timer support.
- Scheduler and system-call design.
- Basic keyboard and pointer input.

### Phase 3 - Devices and storage: **planned**

- PCI/PCIe enumeration and the device manager.
- USB, SATA/AHCI and NVMe research and implementation.
- GPT parsing and partitions.
- Initial filesystem support.

### Phase 4 - Core services: **planned**

- Process model, security and permissions.
- Logging, networking, input, audio, power management.

### Phase 5 - Display and graphics: **partly complete**

- Firmware framebuffer: **complete**.
- Display abstraction: partial (the graphics crate).
- Software rendering and compositor: planned.
- Window manager: planned.
- GPU driver architecture and acceleration: research only.

The phase order in this list differs from the original roadmap, which placed
all graphics work after storage. The framebuffer path shipped early because it
was the smallest useful step after boot. This document records what happened.

### Phase 6 - Desktop: **planned**

Desktop shell, the file manager, the system monitor, the taskbar (all working
names), settings, notifications and accessibility.

### Phase 7 - Applications and SDK: **planned**

Native application format, SDK, developer tools, application permissions,
package management.

### Phase 8 - Installer and recovery: **planned**

Hardware detection, disk selection, partitioning, filesystem creation,
installation, boot configuration, recovery and repair.

### Phase 9 - Additional architectures: **deferred**

Evaluate AArch64, ARMv7 and RISC-V individually after the x86-64 foundations
are stable.

### Phase 10 - Compatibility research: **deferred**

Selected foreign application formats and runtimes, after the native platform
is established.

### Profile and service work

The profile system, service manager, privacy centre and accessibility settings
are product-layer work. They depend on a working user space and are not
scheduled into a kernel phase.

---

## 12. Documentation map

| Topic | Document |
| --- | --- |
| This architecture and roadmap | `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md` |
| Repository and engineering rules | [`development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](development/REPOSITORY-AND-ENGINEERING-STANDARDS.md) |
| Decision record | [`development/NOVA-OS-PROJECT-DECISIONS.md`](development/NOVA-OS-PROJECT-DECISIONS.md) |
| Driver feasibility research | [`hardware/NOVA-OS-Hardware-and-Driver-Research.md`](hardware/NOVA-OS-Hardware-and-Driver-Research.md) |
| Current state | [`../PROJECT-STATUS.md`](../PROJECT-STATUS.md) |
| Design principles | [`architecture/DESIGN-PRINCIPLES.md`](architecture/DESIGN-PRINCIPLES.md) |
| Boot plan | [`boot/BOOT-PLAN.md`](boot/BOOT-PLAN.md) |
| Graphics crate | [`../crates/graphics/README.md`](../crates/graphics/README.md) |
| Security baseline | [`security/SECURITY-BASELINE.md`](security/SECURITY-BASELINE.md) |
| Storage | [`storage/STORAGE-ARCHITECTURE.md`](storage/STORAGE-ARCHITECTURE.md) |
| Testing | [`testing/TESTING-STRATEGY.md`](testing/TESTING-STRATEGY.md) |
| Detailed per-subsystem roadmap | [`../ROADMAP.md`](../ROADMAP.md) |
| Desktop architecture | [`desktop/DESKTOP-ARCHITECTURE.md`](desktop/DESKTOP-ARCHITECTURE.md) |
| Application architecture | [`applications/APPLICATION-ARCHITECTURE.md`](applications/APPLICATION-ARCHITECTURE.md) |
| Language and licence report | [`audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md`](audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md) |
| Third-party inventory | [`../third-party/INVENTORY.md`](../third-party/INVENTORY.md) |
| Audit that produced this set | [`audit/REPOSITORY-AUDIT-2026-12-10.md`](audit/REPOSITORY-AUDIT-2026-12-10.md) |

---

## 13. Development history

The project was described earlier as having "Core Mode" and "Desktop Mode",
with a Rust-first language policy and application names treated as settled.
Those statements were superseded by the decisions recorded in
[`development/NOVA-OS-PROJECT-DECISIONS.md`](development/NOVA-OS-PROJECT-DECISIONS.md).
They are kept here so the earlier reasoning is not lost.

Early repository commits also included generic messages ("Refactor code
structure for improved readability and maintainability") and one directory
rename (`tools/limine-binary` to `tools/limine`). Later commits follow the
conventional-commit style that the engineering standards now require.
