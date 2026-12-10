# NOVA OS Desktop Architecture

**Status:** Proposal for owner review. No desktop code exists.
**Date:** 2026-12-10

NOVA OS is meant to have its own desktop environment, not a framebuffer test
screen. This document proposes how that environment is put together, what must
exist first, and in what order it should be built. It does not choose final
visual branding, application names or themes.

The operating model (one everyday mode, profiles, accessibility defaults) is
in [`../MASTER-ARCHITECTURE-AND-ROADMAP.md`](../MASTER-ARCHITECTURE-AND-ROADMAP.md).
Milestones are in [`../../ROADMAP.md`](../../ROADMAP.md).

---

## 1. What exists today

- A framebuffer that can be drawn into, through `nova-graphics`.
- Verified primitives and 5x7 text.
- One 1024x768 display reported by the firmware.
- No input, no window, no compositor, no session, no process.

That is the whole starting point. Everything below is planned.

---

## 2. Layering

Dependencies point downward. A layer may not reach past one layer.

```text
applications (file manager, system monitor, settings, ...)
        |  application protocol (window, surface, input, notifications)
shell (taskbar, launcher, workspace switcher, notifications, panels)
        |  shell service interfaces
compositor and window manager
        |  surface + damage + present
display abstraction (surfaces, back buffer, formats, outputs)
        |  framebuffer, later GPU
graphics crate (primitives, text)
        |
kernel: memory, mapping, input events, IPC, process
```

Rules:

1. Applications never touch the framebuffer. They draw into a surface that the
   compositor owns.
2. The shell is a client of the compositor, not part of it. If the shell
   crashes, windows survive.
3. The compositor owns damage tracking, z-order, focus and present.
4. The display abstraction is the only layer that knows about pixel formats.

---

## 3. Component inventory

### 3.1 Foundational

These must exist before a desktop is usable.

| Component | Responsibility | Depends on |
| --- | --- | --- |
| Display abstraction | Outputs, modes, surfaces, back buffer, present | Graphics crate, memory |
| Compositor | Compose surfaces, damage tracking, alpha, present | Display abstraction |
| Window manager | Window list, z-order, move, resize, focus, decorations | Compositor |
| Input router | Raw events to the focused window, hotkeys to the shell | Kernel input, window manager |
| Session manager | Start, stop and recover the shell and applications | Process model, IPC |
| Application protocol | Window creation, resize, input delivery, close | IPC, window manager |
| Theme service | One palette, applied to shell and built-in apps | Settings store |
| Settings store | Typed, validated, user-scoped configuration | Filesystem |

### 3.2 Shell

| Component | Responsibility | Can be later? |
| --- | --- | --- |
| Background / wallpaper | Draw the desktop background | Yes |
| Desktop icons | Show files and shortcuts on the desktop | Yes |
| Taskbar or dock | Running windows, pinned applications, clock | Yes |
| Application launcher | Search and start applications | Yes |
| System tray | Status icons for audio, network, battery | Yes |
| Notifications | Toast and notification centre | Yes |
| Workspace switcher | Virtual desktops | Yes |
| Lock screen | Session lock | Yes, but before 1.0 |

### 3.3 Settings and system panels

| Panel | Content |
| --- | --- |
| Appearance | Theme, accent colour, true black, interface scale, text scale |
| Display | Resolution, refresh rate, arrangement, scale per display |
| Input | Pointer speed, cursor size, keyboard layout, repeat rate |
| Sound | Output device, volume, per-application volume |
| Network | Interfaces, connection state, per-application access |
| Accounts | Local accounts, sign-in options, profile selection |
| Privacy | Telemetry categories, diagnostics retention, per-app permissions |
| Accessibility | Screen reader, contrast, reduced motion, keyboard navigation |
| System | Services, updates, storage, logs, recovery entry |

### 3.4 Built-in applications

The file manager, the system monitor and the taskbar are described in
[`DESKTOP-COMPONENTS.md`](DESKTOP-COMPONENTS.md). Their names are working
examples, not final names.

---

## 4. Display and window model

### Surfaces

A surface is:

- width and height in pixels,
- a pixel format,
- a stride in bytes,
- backing storage,
- a clip rectangle,
- an opacity value,
- a damage list.

The first implementation should be 32-bit ARGB, because the graphics crate
already handles 32-bit RGB and alpha can be added without a format change.

### Windows

A window is a surface plus:

- position and size,
- z-order,
- focus state,
- decoration style,
- minimum and maximum size,
- whether it is resizable, movable or fixed,
- an owning process and connection.

Window decorations are drawn by the window manager in the first version. Client
side decorations can come later.

### Presenting

Present copies damaged regions only. The first version copies row by row into
the framebuffer. A later version may use a page flip when a GPU driver exists.

### Multiple displays

The model is a list of outputs, each with a rectangle in a global coordinate
space. The first version supports one output. The data structures must not
assume one, or the second output becomes a rewrite.

### Resolution and refresh rate

Read from the firmware framebuffer at boot. Changing modes requires a display
driver. Until then, the desktop adapts to the mode it was given and says so in
Display settings.

---

## 5. Input model

- The kernel delivers raw events: key code, press or release, pointer
  position, button, scroll.
- The input router maps key codes to a layout, then to a character or action.
- Pointer events go to the window under the cursor, subject to grab state.
- Hotkeys go to the shell first, then to the focused window.
- Text input to an application is a separate stream from raw key events, so
  input methods and accessibility tools can sit between them.
- Repeat, dead keys and modifiers are handled in one place, not per
  application.

---

## 6. Theming and accessibility

Rules that must hold from the first shell:

1. Every colour comes from the theme. No hard-coded colours in widgets.
2. Light, dark, high-contrast and automatic are the same theme with different
   values, not separate code paths.
3. Text scale and interface scale are separate values. Either can change at
   runtime without a restart.
4. Reduced motion is a global flag that removes animation, not a per-app
   setting.
5. Every control is reachable by keyboard. Focus is always visible.
6. The screen reader interface is defined before the first widget is written.
   A widget tree that cannot describe itself cannot be read aloud.
7. Colour is never the only signal. High contrast mode must remain usable.
8. Settings that a user needs to log in (contrast, text scale, screen reader)
   apply on the lock and sign-in screens too.

---

## 7. Sessions and recovery

- A session belongs to one user account.
- The session manager owns the shell process. If the shell exits, it restarts
  or reports, and the compositor keeps running so windows are not lost.
- A failed compositor falls back to a text console with a recovery entry. The
  firmware framebuffer is the last resort and must never be the only path.
- A recovery environment can start without the desktop. It is a separate
  environment, not a mode of the desktop.

---

## 8. What must exist before the desktop

| Requirement | Why |
| --- | --- |
| Heap and frame allocator | Surfaces need memory |
| Page tables and mapping | Buffers must be shared safely with a process |
| Process model and IPC | The shell and applications are separate processes |
| Input events from the kernel | Without them, windows cannot be used |
| Timers | Animation, repeat rate, clocks |
| Filesystem | Settings, themes, icons, applications |
| Application loader | The shell is itself an application |
| Graphics back buffer | The compositor cannot work on the visible buffer alone |

That list is why the roadmap puts the desktop at **M15**. A desktop built
before those exist would be a demo that cannot be extended.

---

## 9. Build order

| Phase | Work | Exit criterion |
| --- | --- | --- |
| D1 | Display abstraction and back buffer | A surface is drawn off-screen and presented |
| D2 | Compositor with damage tracking | Two surfaces overlap and only damage areas update |
| D3 | Window manager | Two windows move, resize, overlap, take focus |
| D4 | Input router | Keyboard and pointer events reach the focused window |
| D5 | Application protocol | A test client creates a window and receives events |
| D6 | Shell: background, taskbar, launcher | A window can be started and closed from the shell |
| D7 | Notifications and tray | A notification appears and can be dismissed |
| D8 | Settings panels | Theme, display, input and accessibility settings apply live |
| D9 | Session manager and lock screen | The shell recovers after a crash; the session locks |
| D10 | Multi-monitor | Two outputs with independent modes and arrangement |

D1 and D2 need memory management. D3 and D4 need input. D5 needs IPC.

---

## 10. Risks

| Risk | Effect | Mitigation |
| --- | --- | --- |
| Compositor written before the surface abstraction settles | Rewrite | Do D1 fully, with tests, before D2 |
| Drawing into the visible buffer | Tearing, flicker | Back buffer from the start |
| Widgets with hard-coded colours | Themes and contrast modes break | Theme lookup only, enforced in review |
| Screen reader added after the widget tree exists | Accessibility retrofit | Define the tree and its roles before widgets |
| One-display assumptions | Multi-monitor rewrite | Global coordinate space from the start |
| Shell coupled to the compositor | A shell crash loses every window | Separate processes |
| Desktop built before memory and input | Demo that cannot grow | Keep the M15 gate |

---

## 11. What this document does not decide

- Final product name or branding.
- Final application names.
- The widget toolkit implementation.
- Whether the UI is described declaratively or drawn imperatively.
- The icon set or visual style.
- Whether the taskbar is a taskbar or a dock.

Each is an owner decision or a later design document.
