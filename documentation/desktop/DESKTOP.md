# NOVA OS Desktop and Applications

**Status:** Proposal for desktop/application layers. The pre-desktop foundation
exists: a neutral session, a ring-3 display service with software compositor,
window management, focus and input routing, a two-window graphics test and the
pre-desktop applications (Terminal, Files, Settings, System Monitor, Package
Manager, Help). No desktop shell, taskbar, launcher, panel or workspace UI
exists. Terminal is not launched automatically; Ctrl+Alt+T requests it from
the neutral session and Ctrl+Alt+Q closes it. See
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md),
[PS2-MOUSE](../input/PS2-MOUSE.md) and
[PRE-DESKTOP-MILESTONE-PLAN](../development/PRE-DESKTOP-MILESTONE-PLAN.md).
**Owner policy (2026-12-21):** The only persistent desktop-facing background
component is the top bar (dock). See
[DESKTOP-BACKGROUND-POLICY.md](DESKTOP-BACKGROUND-POLICY.md) and D-121. The
desktop shell remains deferred.
**Last reviewed:** 2026-12-21

This page merges the former desktop architecture, desktop components and
application architecture documents. It describes the intended user
environment, the application model and the order of work. It does not choose
final branding, themes or application names.

## 1. What exists today

- A firmware framebuffer that `nova-graphics` can draw into, verified drawing
  primitives and a 5x7 text font on one 1024x768 display.
- Kernel process/user-mode foundations: per-process address spaces, validated
  ELF64 loading, ring-3 execution, ABI `0x0410` (calls 0-51), containment of
  user faults and a timer-preemptive user scheduler with per-task x87/SSE state.
- Signed embedded `.nexe` verification at boot against the embedded development
  trust root, plus signed disk-backed `.nexe` loading from the installed system
  through the kernel's bounded read-only GPT/FAT reader (booted slot preferred;
  tampered disk files rejected without fallback). Production/development key
  separation and revocation enforcement are not implemented yet.
- PS/2 keyboard and mouse services over i8042 IRQ1/IRQ12 with bounded queues,
  modifier-aware key events and pointer polling syscalls, plus an xHCI USB HID
  driver for boot keyboards and mice. The `usb` acceptance scenario exercises
  keyboard and pointer input, disconnect and re-attach. There is no keyboard
  layout translation or input-method engine.
- A ring-3 display service that owns the framebuffer surface and input queues,
  maps bounded client graphics shared surfaces, composites windows, presents
  damaged rectangles and routes keyboard and pointer input to the focused
  window. A two-window test application exercises window creation, focus,
  controls, text input, timer updates and clean close; the `window` acceptance
  scenario verifies it.
- A neutral pre-desktop session screen with the NOVA mark, live uptime, real
  input status and shortcut help; it contains no taskbar, dock, launcher, panel,
  window or workspace UI and is not a desktop shell. It requests Terminal on
  Ctrl+Alt+T and can open the two-window test, Files, Settings, System Monitor,
  Package Manager and Help through the display service.
- Six native pre-desktop applications: Terminal (full-screen ring-3 process
  with its own NOVA command language and ten built-in commands), Files,
  Settings, System Monitor, Package Manager and Help. First-run setup and the
  installer are ring-3 services with embedded signed containers; recovery is a
  ring-3 service. The `install` acceptance scenario verifies the installer's
  full write path, 40-file read-back and installed-disk boot. Package
  install/remove/update/rollback transactions are not implemented (Package
  Manager lists packages and history).
- Writable FAT32 and bounded NovaFS runtime volumes through the trusted ring-3
  storage service for runtime logs, settings, accounts, the package database
  and installed system slots, with per-user storage authorization; FAT12/FAT16
  remain read-only. There is no kernel VFS or application file syscall.

There is no desktop shell, taskbar, launcher, panel, workspace UI, GPU
acceleration, runtime display-mode switching, accessibility screen-reader
service or TTS engine. Everything in the shell and desktop sections below is
planned except the compositor, windowing, session and applications listed
above. The desktop architecture review has started with the owner's
background-process policy; the desktop shell is still explicitly out of scope
until the approved pre-desktop work is complete and the owner approves its
architecture.

![Conceptual Terminal architecture diagram](../../media/diagrams/architecture/terminal-architecture.svg)

*Conceptual diagram of the current Terminal application and kernel mechanisms. It is not a screenshot.*

![Neutral pre-desktop session screenshot under QEMU/OVMF](../../media/screenshots/session/neutral-session.png)

*Genuine QEMU/OVMF framebuffer capture of the neutral pre-desktop session with the software cursor and shortcut help. It is not a desktop shell. Terminal is shown only after an explicit Ctrl+Alt+T request.*

## 2. Layering

Dependencies point down. A layer does not reach past the next layer.

```text
applications (file manager, system monitor, settings, ...)
        |  application protocol (window, surface, input, notification)
shell (top bar/dock; launcher, menus and panels on demand)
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

Under the owner's background-process policy (D-121), the desktop shell has one
persistent desktop-facing component: the top bar, also called the dock. It is
one ring-3 client of the compositor. The launcher, menus, popovers,
notification list, quick settings and any workspace overview are transient
views that open on request and exit when dismissed; they are not resident
processes. Planned top-bar behaviour includes position, size, icon size,
themes, auto-hide, multiple displays, clock, grouping, previews, notifications
and a low-resource mode. These are goals, not features. Tray and notification
ownership, crash restart, background-task permissions, idle-service shutdown
and background visibility are open owner questions in
[DESKTOP-BACKGROUND-POLICY.md](DESKTOP-BACKGROUND-POLICY.md).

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
