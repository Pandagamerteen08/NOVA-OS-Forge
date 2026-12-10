# NOVA OS Roadmap

**Status:** Permanent development roadmap. Update it as work lands.
**Last verified against the repository:** 2026-12-10, after the V0 and K1
implementation milestones. The kernel now requests and validates the Limine
memory map and HHDM. The V0 checks, the 137 unit tests, the ISO build and the
QEMU boot test passed locally on this date. Commit SHAs are in section 27.

This is the single detailed roadmap for the whole operating system. The
architecture and operating model are in
[`documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`](documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md).
This file owns per-subsystem status, dependencies, risks, tests and exit
criteria.

## How to use this document

- Every status statement must be true of the code at the commit named above.
- A subsystem moves to the next state only when its exit criteria are met.
- Milestones are ordered by dependency, not by date.
- If a status is unknown, write "unknown". Do not guess.

### Status vocabulary

| Status | Meaning |
| --- | --- |
| Verified | Implemented and confirmed by a check that was run |
| Implemented, untested | Code exists, no test covers it |
| Partial | Some of the subsystem works |
| Scaffold | Compiles, does nothing |
| Planned | Approved direction, no code |
| Deferred | Deliberately postponed |
| Blocked | Cannot proceed without a decision |

### Evidence vocabulary

- **run** - a command was executed and its result inspected.
- **CI** - GitHub Actions ran it on the pushed commit.
- **not run** - not executed in this environment.
- **hardware** - requires a physical machine that is not available.

---

## 1. Phase overview

| Phase | Scope | Status |
| --- | --- | --- |
| 0 | Foundation: workspace, scripts, tracked boot payloads | Verified |
| 1 | First boot: Limine, UEFI, QEMU, serial, framebuffer | Verified |
| 2 | Kernel foundations: memory, CPU, interrupts, timers | Planned |
| 3 | Devices and storage: PCI, drivers, GPT, filesystem | Planned |
| 4 | Core services: process, security, logging, network, input, audio | Planned |
| 5 | Display: abstraction, compositor, window manager, GPU | Partial (framebuffer only) |
| 6 | Desktop environment | Planned |
| 7 | Application framework and SDK | Planned |
| 8 | Installer, updates and recovery | Planned |
| 9 | Additional CPU architectures | Deferred |
| 10 | Foreign application compatibility | Deferred |

---

## 2. Boot and kernel

**Status:** Verified for the current boot path.

Done:

- Limine request region: base revision, bootloader info, framebuffer, memory
  map and the Higher Half Direct Map (HHDM) offset.
- Higher-half linker script with separate request, text, rodata, data and
  stack segments.
- `_start` writes a serial banner, validates the memory map and HHDM offset,
  prints
  their real values, initializes the framebuffer, renders the boot screen and
  halts.
- Panic handler writes a serial message and halts.
- Build produces a validated UEFI ISO; the QEMU boot test passes.

Not done:

- No stack setup beyond what Limine provides.
- No GDT or IDT setup inside the kernel.
- No ACPI table discovery.
- Interrupts are never enabled. `halt()` runs `cli; hlt` in a loop.
- Panic output does not identify the panic location.

Depends on: nothing.
Risks: the kernel relies on Limine's leftover machine state, which is not
documented as stable for a long-running system.
Required tests: a boot test that asserts each new request produced a response;
a panic-path test that asserts the serial output.
Completion criteria: the kernel owns its GDT, IDT, stack and page tables and
receives a validated memory map.
Next milestone: **M1**.

---

## 3. CPU and architecture support

**Status:** Planned (x86-64 only; no CPU setup in the kernel).

Done: the build targets `x86_64-unknown-none` with `code-model=kernel` and
`relocation-model=static`.

Not done: CPU vendor and feature detection (CPUID), MSR access, GDT/TSS, IDT,
exception vector stubs, serial or APIC interrupt controllers, SMP startup,
per-CPU data, context switching.

Depends on: M1.
Risks: SMP and per-CPU data are hard to add later if globals are used now.
Required tests: CPUID feature report on QEMU; deliberate exception tests that
assert the handler ran; an SMP boot test.
Completion criteria: all four rings defined, exceptions caught and reported,
timers delivered, secondary CPUs started or explicitly unsupported.
Next milestone: **M2**.

---

## 4. Memory management

**Status:** Partial. K1 validates and reports the Limine memory map and the
Higher Half Direct Map (HHDM). No allocator, paging or heap exists.

Terminology used in this section:

- A **physical address** identifies a location in RAM.
- A **virtual address** is the address the CPU uses after paging is enabled.
- The **HHDM offset** is the value Limine returns in the HHDM response.
- The **direct-map address** of a physical address is `physical + offset`.
- The HHDM covers the regions that Limine actually maps. The response proves
  the offset arithmetic, not that every physical page is present or safe. Check
  the memory map and the response before any access.

Done (K1, verified in QEMU):

- Limine memory map and HHDM request and response types in
  `nova-boot-protocol`, matching the Limine protocol layout (24-byte entries).
- Pure validation in `nova-memory` with 31 tests: null responses, empty maps,
  null entries, unknown entry types, zero-length regions, address and usable
  size overflow, the entry-count limit, entry layout and HHDM alignment.
- The kernel prints the entry count, usable bytes, usable regions and HHDM
  base on COM1 and keeps booting. QEMU reported 36 entries, 463 MiB usable
  and HHDM offset `0xffff800000000000`.

Not done: physical frame allocator, virtual address space, page-table
management, kernel heap, MMIO mapping, guard pages, copy-on-write, swapping.
Depends on: M1 (memory map, done) and M2 (paging structures).
Risks: the graphics crate writes to a raw framebuffer pointer that is only
valid while the bootloader mapping exists. A page-table switch without mapping
the framebuffer will fault.
Required tests: allocator exhaustion, double free detection, mapping overlap
rejection, frame leak checks, and a test that a write to an unmapped address
raises a handled page fault.
Completion criteria: a process address space can be created, filled, and
destroyed with zero leaked frames.
Next milestone: **M3**.

---

## 5. Interrupts, exceptions and scheduling

**Status:** Planned.

Done: none.
Not done: IDT, exception handlers, IRQ routing, timer, scheduler, threads,
context switch, system calls.
Depends on: M2, M3.
Risks: timer and scheduler work is where most early kernels stall. Keep the
first scheduler single-core and round-robin.
Required tests: an exception test per vector class; a timer tick count test; a
two-thread context-switch test; a syscall round-trip test.
Completion criteria: two kernel threads alternate under a timer, and a syscall
returns to the caller with a checked argument.
Next milestone: **M4**.

---

## 6. Hardware discovery

**Status:** Planned.

Done: none. The build is x86-64 and QEMU is the test platform.
Not done: PCI configuration space access (legacy ports and ECAM), PCIe
enumeration, ACPI table parsing (RSDP, XSDT, MADT, MCFG, FACP), device tree,
bus driver registration, resource allocation.
Depends on: M3 (mapping), M4 (interrupt routing).
Risks: firmware-assigned BARs may conflict with a simple allocator; inheriting
them is safer for the first step.
Required tests: QEMU device inventory must match `-device` options; a BAR can
be sized and read back; an unknown device is reported, not crashed on.
Completion criteria: every PCI function in QEMU is listed with vendor, device,
class, revision and its BAR ranges.
Next milestone: **M5**.

---

## 7. Device drivers

**Status:** Scaffold (`nova-drivers`, `nova-device-manager`).

Done: none.
Not done: driver model, probe and bind, resource ownership, error recovery,
reset, power states, driver signing.
Depends on: M5, M6 (DMA and interrupts).
Risks: a driver model designed before PCI exists usually needs rewriting.
Required tests: a stub driver that binds, fails probe cleanly, and unloads; a
resource conflict test.
Completion criteria: a stub driver binds to a real QEMU device, claims its
resources, and reports a capability state.
Next milestone: **M6**.

---

## 8. Storage and filesystems

**Status:** Scaffold (`nova-storage`, `nova-filesystem`).

Done: none.
Not done: AHCI, NVMe, USB mass storage, GPT and MBR parsing, FAT read/write, a
NOVA filesystem, capacity reporting, power-loss behaviour.
Depends on: M5, M6.
Risks: writing a real disk can destroy data. All early work must use a
disposable image file.
Required tests: GPT parse of known images, corrupt-table rejection, read-only
mount, write and re-read, capacity conversion at 32-bit boundaries.
Completion criteria: mount a FAT image, list it, read a file, and report
capacity in decimal and binary units correctly.
Next milestone: **M7**.

---

## 9. Graphics and display

**Status:** Partial. Framebuffer rendering is verified; nothing above it
exists.

Done:

- Framebuffer validation: dimensions, pitch, 32 bpp, RGB model, masks,
  alignment, size overflow.
- Checked pixel offsets; every write is bounds-checked.
- Pixel, clear, filled and outlined rectangle, horizontal, vertical and
  arbitrary line, circle outline, filled circle.
- 5x7 bitmap text: uppercase glyphs, lowercase folded, digits, a few
  punctuation marks, spaces, newlines, carriage returns, scaling, clipping,
  fallback glyph, measurement, centred text.
- 106 unit tests.

Not done:

- Surface abstraction, back buffer, double buffering, damage tracking.
- Alpha blending, pixel format conversion beyond 32-bit RGB.
- Multiple framebuffers or displays.
- Window surfaces, compositing, window manager.
- Display mode enumeration or refresh-rate changes.
- Any GPU discovery, driver, acceleration or graphics API.
- Raster font larger than 5x7; no bold, italic or anti-aliasing.
- Glyph coverage is limited: letters, digits, `:`, `-`, `.`, `/`, `_`, space,
  and a fallback. No `!`, `,`, `(`, `)`, `+`, `=`, `@`, brands or symbols.

Depends on: M3 (stable mapping), M5 and M6 for anything beyond the firmware
framebuffer.
Risks: the framebuffer address may not survive a page-table switch or a BAR
re-assignment.
Required tests: pixel-exact unit tests (present), a boot screenshot comparison,
and a test that a second `Display` on the same region is rejected.
Completion criteria: a compositor draws two overlapping windows with alpha and
damage tracking into a back buffer, and only changed regions are copied.
Next milestone: **M8**.

See [`documentation/graphics/GRAPHICS-ARCHITECTURE.md`](documentation/graphics/GRAPHICS-ARCHITECTURE.md)
and the graphics section of the subsystem audit.

---

## 10. Input

**Status:** Scaffold (`nova-input`).

Done: none.
Not done: PS/2 controller, USB HID, keyboard layout tables, pointer, touch,
event queue, repeat handling, hotplug.
Depends on: M4 (IRQ), M6 (USB host controller) for USB devices.
Risks: PS/2 is easy but disappears on modern laptops; USB HID needs a USB
stack.
Required tests: a synthetic scancode stream maps to the expected key events; a
pointer move is delivered with the right delta.
Completion criteria: a key press and a pointer move reach a user-space client.
Next milestone: **M9**.

---

## 11. Audio

**Status:** Scaffold (`nova-audio`).

Done: none.
Not done: HDA controller, codec discovery, PCM output, mixing, volume,
USB audio.
Depends on: M5, M6, M4.
Risks: HDA codec handling is vendor-quirky.
Required tests: a sine tone rendered to a buffer and verified sample by sample;
a null device path that never panics.
Completion criteria: one HDA codec plays a tone without glitches on QEMU or
real hardware.
Next milestone: **M10**.

---

## 12. Networking

**Status:** Scaffold (`nova-networking`).

Done: none.
Not done: NIC drivers, Ethernet, ARP, IPv4 and IPv6, ICMP, UDP, TCP, DHCP, DNS,
sockets, firewall, Wi-Fi.
Depends on: M5, M6.
Risks: a TCP stack written too early is a rewrite later. Start with loopback
and a virtual NIC.
Required tests: checksum tests with known vectors; a loopback echo; a DHCP
lease against a QEMU user-mode network.
Completion criteria: a userspace program opens a socket and exchanges bytes
over IPv4.
Next milestone: **M11**.

---

## 13. Security and permissions

**Status:** Planned. Goals are in
[`documentation/security/SECURITY-BASELINE.md`](documentation/security/SECURITY-BASELINE.md).

Done: the graphics crate validates its input and uses checked arithmetic.
Not done: privilege levels, user accounts, capability model, permissions,
sandboxing, secure boot chain, update signing, audit log.
Depends on: M3, M4, M7.
Risks: retrofitting least privilege after applications exist is expensive.
Required tests: a user process cannot read kernel memory; a denied capability
returns an error, not a crash.
Completion criteria: a process runs with a declared capability set and cannot
exceed it.
Next milestone: **M12**.

---

## 14. System services

**Status:** Scaffold (`nova-logging`, `nova-time`, plus the service manager
described in the architecture document).

Done: none. The kernel writes to COM1 with a local helper.
Not done: logging service, time and clock sources, service manager,
configuration store, notification service.
Depends on: M4, M7.
Risks: services are where policy creep starts. Keep each service small.
Required tests: log rotation and retention; a clock that survives a tick
wraparound.
Completion criteria: the service manager lists, starts and stops a service and
records the change.
Next milestone: **M13**.

---

## 15. Application framework and SDK

**Status:** Planned.

Done: none.
Not done: native executable format, loader, ABI, system call interface,
libraries, packaging, permissions, application lifecycle, SDK, debugger.
Depends on: M3, M4, M12.
Risks: committing to a binary format before the ABI stabilises creates
compatibility debt.
Required tests: an application loads, runs, exits with a code, and is cleaned
up; a permission violation is rejected.
Completion criteria: a minimal native application prints to stdout and exits.
Next milestone: **M14**.

See
[`documentation/applications/APPLICATION-ARCHITECTURE.md`](documentation/applications/APPLICATION-ARCHITECTURE.md).

---

## 16. Desktop environment

**Status:** Planned. No desktop shell, window manager or compositor exists.

Done: none.
Not done: window manager, focus, taskbar, launcher, settings, notifications,
file manager, desktop icons, wallpaper, display settings, audio and network
controls, sessions, themes, accessibility, multi-monitor.
Depends on: M8, M9, M14.
Risks: a compositor designed before the graphics abstraction is settled will
be rewritten.
Required tests: window create, move, resize, focus and close; a theme switch
applied to a dialog; a screen-reader path over a test widget tree.
Completion criteria: two windows move, resize, overlap and receive input
correctly on one display.
Next milestone: **M15**.

See
[`documentation/desktop/DESKTOP-ARCHITECTURE.md`](documentation/desktop/DESKTOP-ARCHITECTURE.md).

---

## 17. Native applications

**Status:** Planned. Names are working examples only; see decision D-042 and
D-043.

Not done: file manager, system monitor, taskbar, terminal, text editor,
settings application, calculator, media viewer.
Depends on: M14, M15.
Risks: building applications before the toolchain and API settle wastes work.
Required tests: each application starts, performs its primary action, and
exits without leaking handles.
Completion criteria: one application is usable end to end by a person who did
not write it.
Next milestone: **M16**.

---

## 18. Scripting and managed runtimes

**Status:** Deferred (planned direction).

Done: none.
Not done: Lua embedding, sandbox, permission model for scripts; C# or other
managed runtime; JavaScript engine; WebAssembly.
Depends on: M12, M14.
Risks: a scripting engine in the kernel would be a security and maintenance
problem. Scripting belongs in user space.
Required tests: a script cannot call a forbidden API; runaway scripts can be
stopped.
Completion criteria: a sandboxed script runs a permitted action and is denied a
forbidden one.
Next milestone: after M16.

---

## 19. Developer tools

**Status:** Partial. Host tools exist; in-system tools do not.

Done: build, test, check, format, clean and boot-test scripts. `Verify-Project`
checks structure. CI runs checks and tests.
Not done: kernel debugger, in-system shell, trace and log viewer, crash dump
analysis, profiler, driver inspection, build tool in the system, first-run
simulation.
Depends on: M4, M13.
Risks: debug tooling is much cheaper before the system is complex.
Required tests: a serial or debug-console command that dumps state.
Completion criteria: a developer can read kernel logs and inspect a device from
inside the system.
Next milestone: alongside M4.

---

## 20. Installation, updates and recovery

**Status:** Planned. The boot ISO is a test image, not an installer.

Done: an ISO that boots in QEMU.
Not done: disk detection, partitioning, filesystem creation, installation,
boot configuration, updates, rollback, recovery environment, factory reset.
Depends on: M7, M12, M14.
Risks: an installer is the fastest way to destroy a user's data. It must
confirm the target disk explicitly.
Required tests: install into a disposable image, boot it, update it, roll it
back.
Completion criteria: a clean install boots, updates once, and recovers from a
deliberately broken update.
Next milestone: after M15.

---

## 21. Testing and validation

**Status:** Partial.

Available and run today:

- `cargo fmt --all -- --check` - run, pass.
- `cargo test --workspace --exclude nova-kernel` - run, pass. 137 tests: 106
  in `nova-graphics`, 31 in `nova-memory`.
- The graphic suite ran 400 consecutive times after the V0 fix (300 with
  default threads, 100 with two threads) with zero failures.
- `cargo check` host and freestanding - run, pass.
- `cargo clippy` host and freestanding with `-D warnings` - run, pass.
- `scripts/Verify-Project.ps1` - run, pass.
- `scripts/Check-Environment.ps1` - run, pass.
- `scripts/Build-NOVA.ps1` - run, pass. ISO SHA-256
  `1ab1684335203d3dc5c716000622448e232e19941c8957a5078b25a2a8f17436`.
- `scripts/Test-NOVA.ps1` - run, pass. Serial markers include memory map
  discovery and validation; resolution 1024x768, pitch 4096, 32 bpp. A QEMU
  screen capture showed the unchanged NOVA boot screen.

In CI: formatting, both checks, both Clippy runs, workspace tests and
`Verify-Project`. A separate boot job installs xorriso and QEMU, builds the
ISO and runs the QEMU test. The workflow change has not yet run on GitHub.
Not possible here: physical hardware tests, screenshot comparison, performance
benchmarks, fault injection, fuzzing of input parsers.

Required next steps: confirm the new boot job on the first CI run; add a
screenshot regression check.
Completion criteria: every check that can run unattended runs on every pull
request.
Next milestone: **M0 complete; continue with K2**.

---

## 22. Documentation

**Status:** Verified at commit `9e492e6`, with known gaps.

Done: architecture, operating model, decisions, engineering standards, driver
research, third-party inventory, audit, per-topic documents.
Not done: no document yet covers the desktop architecture, the application
architecture or this roadmap's per-subsystem detail (this file closes two of
those three); no user guide.
Depends on: nothing.
Risks: documentation that outruns the code becomes fiction. Every status here
must be re-checked each milestone.
Required checks: link check, `Verify-Project`, and an honest status review.
Completion criteria: every claimed capability in every document maps to a
passing check.
Next milestone: continuous.

---

## 23. Hardware support roadmap

Status is per device class. "Detected" never means "supported".

| Class | Status | Depends on | Next step |
| --- | --- | --- | --- |
| UEFI firmware | Verified in QEMU (OVMF) | - | Keep OVMF as the test firmware |
| Limine boot | Verified in QEMU | - | Keep as the only boot path |
| Serial (COM1) | Verified in QEMU | - | Keep as the diagnostic path |
| Kernel memory map and HHDM offset | Verified in QEMU (K1) | - | Use it as the source for K3 |
| Framebuffer output | Verified in QEMU | - | Keep as the fallback display |
| CPU identification | Not implemented | M2 | CPUID report on COM1 |
| PCI/PCIe bus | Not implemented | M5 | Enumerate QEMU devices |
| Storage controller | Not implemented | M7 | AHCI first, then NVMe |
| USB controller | Not implemented | M6, M7 | xHCI after PCI works |
| Keyboard and pointer | Not implemented | M9 | PS/2, then USB HID |
| Audio (HDA) | Not implemented | M10 | One codec on QEMU |
| Networking | Not implemented | M11 | Virtual NIC |
| Wi-Fi | Deferred | M11 | Out of scope for now |
| NVIDIA GPU | Research only | M6, M8 | PCI identity only |
| AMD GPU | Research only | M6, M8 | Evaluate after NVIDIA |
| Intel GPU | Research only | M6, M8 | Evaluate after NVIDIA |
| Laptop hardware | Not tested | M16 | After QEMU milestones |
| Desktop hardware | Not tested | M16 | After QEMU milestones |
| External monitor 2560x1440 @ 144 Hz | Not tested | M8 | After a display mode API exists |

The GPU progression is in
[`documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md`](documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md).
No GPU driver work is authorised.

---

## 24. Milestone sequence

| ID | Milestone | Entry criteria | Exit criteria |
| --- | --- | --- | --- |
| M0 | Restore a fully green verification chain | Current tree | 106/106 tests pass on 100 consecutive runs; Clippy and boot test in CI |
| M1 | Kernel owns its machine state | M0 | Own GDT, IDT, stack, memory map request parsed and validated |
| M2 | CPU and exception handling | M1 | CPUID report, all exception classes handled and reported |
| M3 | Physical and virtual memory | M2 | Frame allocator, page tables, mapping API, kernel heap |
| M4 | Interrupts, timer and scheduler | M3 | Timer ticks, two threads switch, first syscall |
| M5 | PCI enumeration | M3, M4 | Full device inventory with BAR ranges |
| M6 | Driver model, DMA and interrupts for devices | M5 | Stub driver binds, MSI works, DMA buffer round-trip |
| M7 | Storage and a read-only filesystem | M6 | GPT parsed, FAT image mounted and read |
| M8 | Display abstraction and compositor | M3, M7 | Back buffer, alpha, damage tracking, two windows |
| M9 | Keyboard and pointer input | M4 | Key and pointer events reach user space |
| M10 | Audio playback | M6 | One codec plays a tone |
| M11 | Networking | M6 | IPv4 socket exchange |
| M12 | Security and permissions | M4, M14 | Capability set enforced |
| M13 | System services | M4, M7 | Service manager starts and stops a service |
| M14 | Application framework and SDK | M3, M4, M12 | Minimal native application runs |
| M15 | Desktop environment | M8, M9, M14 | Two windows usable with input |
| M16 | Installer, updates, recovery | M7, M14 | Clean install, update, rollback |

Milestone status: **M0 is complete.** The M1 memory-map half is complete
(K1); the CPU-state half (GDT, IDT, TSS, owned stack, exception handlers) is
next.

---

## 25. Next milestones, prioritised

1. **K2 - CPU and exception handling.** Own GDT, IDT, TSS, stack and exception
   handlers. Why: a fault you cannot see is a bug you cannot fix, and K3 needs
   controlled page faults. Expected result: a deliberate breakpoint prints a
   readable report.
2. **K3 - Physical and virtual memory.** Frame allocator, page tables, MMIO
   mapping and kernel heap. Why: mapping, drivers and user space all need it.
   Expected result: a validated frame allocator and page-table API.
3. **H1 - ACPI and PCI enumeration.** Why: it unblocks every device, including
   the GPU research target. Expected result: a printed device inventory on
   COM1.
4. **H2 - Driver framework, DMA, MSI/MSI-X.** Why: a device needs owned
   resources and interrupts before a driver can bind. Expected result: a stub
   driver binds to a QEMU device.
5. **G1 - Vendor-neutral GPU discovery.** Why: identity before
   initialization. Expected result: vendor, device, revision and BARs for the
   RTX 4060 are reported, with no reset and no firmware load.

---

## 26. Decisions that need your approval

These are recorded as open. None is decided here.

| ID | Decision | Why it matters |
| --- | --- | --- |
| A-1 | Language policy wording | **Resolved 2026-12-10.** D-010 now reads: Rust is primary by current practice, every component's language is justified on its own merits, no language is mandated by quota. Applied to the README, design principles and master document. |
| A-2 | Roadmap location | This file is at the root. The master architecture document now points here. Confirm, or fold it back. |
| A-3 | GitHub language statistics | Excluding `tools/` and `documentation/` from Linguist would show NOVA-authored code only. It changes `.gitattributes`. Needs approval. |
| A-4 | OVMF licence text | The repository ships EDK II firmware with no licence file. Adding one is a licensing change. |
| A-5 | Test failure policy | **Resolved 2026-12-10.** The intermittent graphics failure was a use-after-free in the test harness, not the rasterizer. Fixed; 400 consecutive runs passed. Policy: a flaky test blocks a merge. |
| A-6 | CI scope | **Resolved 2026-12-10.** Clippy and a separate ISO/QEMU boot job were added at owner direction. Confirm the boot job on its first GitHub run. |
| A-7 | Native executable format | `.nexe` is a proposal. Committing to it blocks other choices. |
| A-8 | Installer and recovery sequencing | Both are risky. Confirm they stay after the desktop. |

---

## 27. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created. Records the state at `aa9147c`, the one open test failure, the verification results, the milestone sequence and the open decisions. |
| 2026-12-10 | Consolidated onto `main` at `9e492e6`. The temporary documentation branch was fast-forwarded; no content changed. |
| 2026-12-10 | Added section 28 and the language plan. No kernel or build change. |
| 2026-12-10 | Section 28 corrected after owner review: L0 to L7 reclassified, C no longer described as the driver foundation, file-format plan added as section 28.1. No code change. |
| 2026-12-10 | **V0 complete.** Root cause of the intermittent graphics failure: a test dropped its framebuffer vector while the display still wrote through the raw pointer, corrupting the test heap. Fixed in `crates/graphics/src/tests.rs`; 400 consecutive runs clean. Clippy and an ISO/QEMU boot job added to CI. |
| 2026-12-10 | **K1 complete.** Limine memory map and HHDM requests, protocol types, validation in `nova-memory`, kernel reporting, 31 tests, and QEMU markers. Boot shows 36 entries, 463 MiB usable, HHDM offset `0xffff800000000000`; graphics unchanged. |

---

## 28. Language and toolchain support

The detailed plan is
[`documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).
That file owns the inventory, the four support levels, the per-language
findings, the security and licence analysis and the acceptance test for the
first integration.

Current state: Rust is the only language that reaches in-kernel code. The
repository has no C compiler configured, no external crates, no allocator, no
syscalls and no user space. PowerShell is host-only.

Four support levels, in order: host tool, freestanding object, in-kernel code,
NOVA process. No language skips a level.

| ID | Milestone | Depends on | Class | Exit criteria |
| --- | --- | --- | --- | --- |
| L0 | Repeatable toolchain inventory | none | **foundational, done** | The script lists every compiler and interpreter with a version or "missing" |
| L1 | One C link test in the kernel | M0, a C front end | next, small, needs approval | One freestanding C call prints a serial marker and the boot test passes |
| L2 | C++ subset in the kernel | L1 | premature | No component needs it yet |
| L3 | External assembly routine | L1 | premature | Inline assembly covers current needs |
| L4 | Kernel allocator and `alloc` | M1, M3 | **foundational** | `Box`, `Vec` and `String` work in the kernel |
| L5 | WebAssembly sandbox | L4, M2, M4 | long-term | A bounded module runs with a fuel limit |
| L6 | Lua scripting surface | L4, L5, M7 | long-term | A script reads configuration through a host ABI |
| L7 | User-space runtime host | M4, M8, M14 | long-term | One interpreted language runs in its own process |

Corrections after owner review:

- C is not the foundation of every driver. Language choice is per component.
  See section 9 of the plan.
- L2 and L3 are premature, not foundational. Do them when a real component
  needs them.
- L1 is one link test, not the start of a C kernel. It is not approved.
- L5 and L6 moved later: they need memory management, and L6 needs a file
  system.
- L7 moved behind the application framework, because a runtime host with no
  application model has nothing to run.

No completion time is promised for any milestone.

### 28.1 File formats

File-format compatibility is planned separately in
[`documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md).
That document defines six capability levels, from recognising a file type (F0)
to full editing (F5), and a format service so applications do not each write a
parser.

The format inventory is in
[`documentation/formats/NOVA-OS-FILE-FORMAT-CATALOG.md`](documentation/formats/NOVA-OS-FILE-FORMAT-CATALOG.md).
It lists native and established formats, handling classes, collision gaps and
implementation priorities.

The first format work needs a file system (M7). Only design and test corpora
can happen before that. The plan stages are FF0 to FF9, and none is approved.
