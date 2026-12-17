# NOVA OS Desktop and Applications

**Status:** Proposal for desktop/application layers. No desktop, window,
compositor, session, pointer router or shell exists. One native user-space
application, Terminal, exists as a full-screen ring-3 process; see
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).
**Last reviewed:** 2026-12-16

This page merges the former desktop architecture, desktop components and
application architecture documents. It describes the intended user
environment, the application model and the order of work. It does not choose
final branding, themes or application names.

## 1. What exists today

- A firmware framebuffer that `nova-graphics` can draw into.
- Verified drawing primitives and a 5x7 text font.
- One 1024x768 display reported by the firmware.
- Kernel process/user-mode foundations: per-process address spaces, validated
  ELF64 loading, ring-3 execution, seventeen syscalls (`0x0410`), containment of
  user faults and a bounded two-process timer-preemptive test. ABI `0x0410`
  provides the bounded kernel-owned surface/present interface, ordered keyboard
  event delivery and four read-only aggregate queries for system identity,
  memory, process records and uptime (calls 13-16).
- A persistent PS/2 keyboard service that keeps i8042/IRQ1 active after the
  boot self-test and delivers ordered modifier-aware events through a bounded
  queue to the Terminal. The Terminal's current `SYS_KEY_READ` wait keeps its
  task scheduler-`Running` in a `sti; hlt` loop while suppressing scheduler
  mutation, so other ready tasks cannot run during that wait; true event
  blocking is the next scheduling milestone. Ctrl+Alt+T focuses the single
  Terminal instance.
- One native full-screen ring-3 Terminal process with its own NOVA command
  language and ten built-in commands (`about`, `clear`, `echo`, `help`,
  `history`, `memory`, `processes`, `system`, `uptime`, `version`). There is
  still no desktop input router, pointer driver, compositor or window manager.
- A read-only FAT mount/file-handle layer verified in the block-test build;
  there is no VFS or application file syscall.

There is no window manager, compositor, session, display abstraction, shell or
application runtime. Everything below is planned except the single full-screen
Terminal and its kernel mechanisms.

![Conceptual Terminal architecture diagram](../../media/diagrams/architecture/terminal-architecture.svg)

*Conceptual diagram of the current Terminal application and kernel mechanisms. It is not a screenshot.*

![NOVA Terminal startup screenshot under QEMU/OVMF](../../media/screenshots/terminal/terminal-qemu-ovmf.png)

*Genuine QEMU/OVMF framebuffer capture of the current full-screen Terminal startup screen (ABI `0x0410`). The screen is a single full-screen application, not a desktop or compositor.*

## 2. Layering

Dependencies point down. A layer does not reach past the next layer.

```text
applications (file manager, system monitor, settings, ...)
        |  application protocol (window, surface, input, notification)
shell (taskbar, launcher, workspace switcher, notifications, panels)
        |  shell service interfaces
compositor and window manager
        |  surface, damage, present
display abstraction (outputs, surfaces, formats, back buffer)
        |  framebuffer now, GPU later
graphics crate (primitives, text)
        |
kernel: memory, mapping, input events, IPC, processes
```

Rules:

1. Applications never touch the framebuffer. They draw into a surface that the
   compositor owns.
2. The shell is a client of the compositor. If the shell crashes, windows
   survive.
3. The compositor owns damage tracking, z-order, focus and present.
4. The display abstraction is the only layer that knows about pixel formats.
5. A component reports only what it implements and tests.

## 3. Foundational components

These must exist before a desktop is usable.

| Component | Responsibility | Depends on |
| --- | --- | --- |
| Display abstraction | Outputs, modes, surfaces, back buffer, present | Graphics crate, memory |
| Compositor | Compose surfaces, damage tracking, alpha, present | Display abstraction |
| Window manager | Window list, z-order, move, resize, focus, decorations | Compositor |
| Input router | Raw events to the focused window, hotkeys to the shell | Kernel input, window manager |
| Session manager | Start, stop and recover the shell and applications | Process model, IPC |
| Application protocol | Create, resize, focus and close a window | IPC, window manager |

## 4. Shell and built-in applications

The shell is a set of clients: taskbar, launcher, workspace switcher,
notification area and settings panels. Planned taskbar behaviour includes
position, size, icon size, themes, auto-hide, multiple displays, clock,
grouping, previews, notifications and a low-resource mode. These are goals,
not features.

Working names for built-in applications are examples only. Final names are not
settled, and no mandatory "NOVA" prefix is required.

| Application | Planned purpose |
| --- | --- |
| File manager | Tabs, panes, search, metadata, preview, safe copy and conflict handling |
| System monitor | Process tree, CPU, memory, disk, network, permissions, performance history |
| Settings | Display, input, appearance, applications, storage and privacy |
| Terminal | Native NOVA terminal application with its own command language; implemented as a full-screen ring-3 process with ten built-in commands (including read-only `system`, `memory`, `processes` and `uptime`) and Ctrl+Alt+T focus; see [TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md). Desktop-launchable and tabbed versions are future work |

Shared metric services must feed the monitor, taskbar and settings. Each
component must not poll the same hardware on its own.

## 5. Display, window and input model

- An output is one display with a mode and a refresh rate.
- A surface is a pixel buffer with a format and a damage region.
- A window owns one or more surfaces and belongs to a process.
- The compositor presents completed frames; applications do not present.
- Multiple displays get per-output configuration. A window can move between
  outputs only when the compositor supports it.
- The input router sends keyboard and pointer events to the focused window.
  Shell hotkeys are handled before application delivery.
- Touch, accessibility and keyboard layout are part of the input model, not an
  application concern.

## 6. Application model

Principles:

1. An application is a process. It does not run inside the shell or kernel.
2. An application gets the permissions it declares, and nothing else.
3. Every application uses one ABI, whatever language it is written in.
4. Install, run and remove are reversible operations.
5. A failed application must not take the desktop down.

Identity and packaging:

- A package has an immutable identifier, a version, a publisher key or
  certificate, a signature and a permission list.
- Display name, icon and description can change without changing the identity.
- The package manifest is TOML. It is configuration, not code.
- Installation is atomic. The previous version stays until the new one starts
  once.
- Proposed names, not specifications: `.nexe` for an executable, `.nlib` for a
  library and `.npkg` for a package.

Required services, in dependency order:

| # | Service | Why an application needs it |
| --- | --- | --- |
| 1 | Process and memory model | To run at all |
| 2 | Versioned system call interface | To ask the kernel for anything |
| 3 | IPC and shared memory | To talk to the compositor and services |
| 4 | Filesystem with permissions | To load and store data |
| 5 | Settings store | To remember preferences |
| 6 | Windowing protocol | To show a window and receive input |
| 7 | Notification service | To tell the user something happened |
| 8 | Clipboard and drag and drop | Basic expected behaviour |
| 9 | Loader and signature check | To start a trusted application |
| 10 | Package manager and store | To install and update |
| 11 | Crash reporting and logs | To diagnose a failure |
| 12 | Sandbox enforcement | To contain a bad application |

Services 1 to 5 are kernel and core-service work. Services 6 to 8 belong to
the desktop. Services 9 to 12 belong to the application framework.

## 7. Security

- Applications declare permissions. The loader grants nothing else.
- Packages are signed, and the signature covers every payload file.
- An application cannot terminate a protected process or write a disk without
  the required permission.
- File parsers run out of process with memory, time and recursion limits.
  Untrusted files are not parsed until a process model exists.
- The SDK follows the ABI by one release. It does not lead it.

## 8. Build order

1. Process and memory model, system calls, IPC.
2. Filesystem with permissions.
3. Display abstraction and compositor.
4. Window manager, input router and session manager.
5. Shell and the first built-in applications.
6. Package manager, SDK and third-party applications.

No step starts before its dependencies pass their tests. A desktop that draws
before processes exist is a demonstration, not a desktop.

[Back to top](#nova-os-desktop-and-applications)
