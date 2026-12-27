# PS/2 Mouse Input and Pointer Path

**Status:** The host-tested pointer decoder/queue, the kernel i8042 auxiliary
driver, the `SYS_INPUT_POLL`/`SYS_INPUT_STATUS` syscalls, the neutral-session
cursor and the explicit Terminal handoff are implemented and QEMU/OVMF-tested
on 2026-12-18. Physical hardware and USB HID are **NOT RUN**. USB HID and the
general device manager remain unimplemented. See
[PS2-KEYBOARD](PS2-KEYBOARD.md) and
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).

[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

![Genuine QEMU/OVMF capture of the neutral pre-desktop session with a software pointer cursor](../../media/screenshots/session/neutral-session.png)

*Genuine QEMU/OVMF framebuffer capture of the neutral session after startup. It shows the NOVA mark, real uptime, keyboard and pointer status, the shortcut help and the software cursor. It contains no Terminal, taskbar, dock, launcher, panel or desktop shell. This is QEMU evidence, not physical-hardware validation.*

## 1. Layers

| Layer | Owner | Responsibility |
| --- | --- | --- |
| Pointer core | `crates/input/src/mouse.rs` (`nova-input`) | PS/2 and IntelliMouse packet decoding, signed movement, button and wheel state, overflow/invalid reporting, bounded `PointerQueue<64>` |
| Kernel driver | `kernel/src/drivers/mouse.rs` | i8042 auxiliary-port detection, reset and IntelliMouse wheel negotiation, IRQ12 routing, queue ownership and self-test-free persistent service |
| Interrupts | `kernel/src/arch/x86_64/{idt.rs,interrupts.rs}` | Vector `0x62` gate, ISA IRQ12 to I/O APIC GSI12 route, release helper |
| Syscall ABI | `crates/syscall`, `kernel/src/arch/x86_64/syscall.rs` | `SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29), plus `SHORTCUT_CLOSE_TERMINAL` (`0x0101`) |
| Session | `services/session`, `services/supervisor` | Neutral session UI, cursor renderer, Ctrl+Alt+T exit-status-42 request, Terminal lifecycle and session return |

## 2. Packet decoding and queueing

- The decoder accepts three-byte PS/2 packets and four-byte IntelliMouse
  packets. It validates the sync bit on the first byte, combines the two
  movement bytes into signed 9-bit deltas, applies the X and Y overflow flags,
  and keeps left, right and middle button bits.
- When the auxiliary device reports an IntelliMouse ID during initialization,
  the fourth byte supplies signed wheel movement. Wheel is reported as `-1`,
  `0` or `1`; horizontal scrolling is not decoded.
- Invalid first bytes and incomplete packets do not disturb the next valid
  packet. Queue overflow drops the newest event and increments a counter, so
  the interrupt handler never blocks or grows memory.
- `crates/input` is `no_std`, allocation-free and contains no `unsafe`.

## 3. Kernel driver and routing

1. `drivers::mouse::start_service` waits for the keyboard service, detects the
   i8042 auxiliary port, enables the auxiliary clock, resets the device
   (`0xFF`), verifies the `0xAA` self-test response and device ID, then enables
   data reporting (`0xF4`). If the ID is IntelliMouse-compatible it enables
   four-byte wheel reporting by sampling at 200, 100 and 80 Hz and reading the
   new device ID.
2. It claims vector `0x62` through `interrupts::claim_mouse_vector` and routes
   ISA IRQ12 through I/O APIC GSI12 (from the MADT override when present).
3. The keyboard IRQ1 handler forwards auxiliary-port bytes to the mouse
   handler; IRQ12 drains at most 16 bytes, decodes packets and appends events
   to the bounded pointer queue.
4. If detection or initialization fails, the driver disables the auxiliary
   port, logs `[INPUT] PS/2 mouse absent: ...` (or the IRQ failure) and returns
   an error. Boot and the neutral session continue keyboard-only.
5. `drivers::mouse::set_input_owner` grants the pointer queue to exactly one
   kernel-selected process. The supervisor assigns it to the neutral session;
   when the session exits for Terminal handoff the ownership is released, then
   granted to Terminal, released on Terminal exit and granted to the returned
   session. A syscall cannot grant, transfer or impersonate ownership.

## 4. Syscall ABI

Both calls use the versioned four-argument record convention added with calls
17-27 and keep ABI `0x0410`:

- `SYS_INPUT_POLL` (28): non-blocking pop of at most one keyboard event and one
  pointer event per call. The response contains `INPUT_POLL_KEYBOARD` /
  `INPUT_POLL_POINTER` flags, real readiness flags and the optional event
  records (`dx`, `dy`, buttons, wheel for pointer). The caller must be the live
  keyboard owner; a pointer event is popped only when the caller also owns the
  pointer queue. The neutral session polls in its loop so uptime, cursor and
  input status stay responsive.
- `SYS_INPUT_STATUS` (29): read-only readiness flags for keyboard and pointer
  input for any active ring-3 caller. Device absence is not reported as a fake
  ready state.

The full record layout and error policy are in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).

## 5. Neutral session and explicit Terminal handoff

The supervisor starts the startup overlay, then the neutral session, and never
starts Terminal automatically. The session renders the NOVA mark, a live
uptime clock, real keyboard/pointer readiness and shortcut help. It draws a
software pointer cursor from pointer events and updates it when movement,
button or wheel events arrive.

- **Ctrl+Alt+T:** the session logs the request and exits with status `42`.
  The supervisor observes status `42`, starts the single native Terminal with
  display, keyboard and pointer ownership, waits for it to exit, then starts a
  fresh neutral session with display and input ownership restored. A Terminal
  launch or runtime failure does not stop the supervisor or kernel.
- **Ctrl+Alt+Q:** Terminal receives `SHORTCUT_CLOSE_TERMINAL` (`0x0101`), logs
  the close request and exits cleanly. The supervisor returns to the neutral
  session. Terminal remains a separate full-screen application and does not
  change its command language.
- The session contains no taskbar, dock, launcher, panel, window, workspace
  switcher or desktop shell.

## 6. Tests and QEMU evidence

Host tests in `crates/input` cover decoder sequences, signed movement,
overflow flags, buttons, wheel packets, invalid bytes, partial packets and
queue capacity/overflow. Run `cargo test -p nova-input`.

The normal QEMU/OVMF test in `core/test_boot.py` boots the production entry and
checks:

1. Startup overlay, neutral session, real input status and **no automatic
   Terminal**.
2. After `[SESSION] Neutral session ready`, it injects through the QEMU monitor:
   `mouse_move 40 25`, left press/release, right press/release,
   `mouse_move -25 -15`, and wheel movement `mouse_move 0 0 1`. The harness
   requires at least seven ordered pointer events, including positive and
   negative movement, left/right button press and release, a cursor position
   change and a nonzero wheel event.
3. It presses Ctrl+Alt+T once, requiring the session exit-42 request, one
   Terminal launch, and both the session and focused Terminal to recognize the
   shortcut without a duplicate process.
4. It runs the Terminal command/editing/security checks, presses Ctrl+Alt+Q,
   requires Terminal close markers and a second neutral session ready marker.

The test passed locally on 2026-12-18 with the candidate built from the
pre-desktop mouse/session source tree. Physical hardware remains untested.

## 7. Limits

- This PS/2 path is i8042 auxiliary port only; no serial mouse, touchpad or
  PS/2 hotplug, and no physical hardware validation. QEMU PS/2 injection is
  the only runtime source tested for this path. USB HID mouse input exists
  separately through xHCI, with QEMU disconnect/re-attach in the `usb`
  scenario.
- No general device-manager hotplug model beyond USB HID re-attach, periodic
  PS/2 re-probe, reset/recovery loop or controller write path after
  initialization. A PS/2 mouse that fails at boot is reported absent and
  requires a reboot to retry.
- The legacy pointer path has one global owner and one fixed-capacity queue;
  windowed pointer routing, focus changes and drag capture are handled by the
  ring-3 display service and software compositor, not by the legacy queue.
- No scrollback, horizontal wheel, high-resolution wheel, multi-touch,
  touchpad gestures, pointer acceleration or hardware cursor. The neutral
  session draws a software cursor; Terminal has no mouse editing support.
- A software compositor and window manager exist for windowed applications
  (QEMU `window` scenario); the Terminal itself remains full-screen and
  non-windowed, and no desktop shell exists.
- One processor only; no interrupt affinity or shared IRQ-line handling.

[Back to top](#ps2-mouse-input-and-pointer-path)
