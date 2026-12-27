# NOVA OS Native Terminal Implementation

**Status:** Stages 1-4 and the editing, completion and security-hardening work
are implemented and QEMU-tested. The command registry has ten built-in
commands: `about`, `clear`, `echo`, `help`, `history`, `memory`, `processes`,
`system`, `uptime` and `version`. ABI `0x0410` adds the four bounded read-only
information syscalls needed by `system`, `memory`, `processes` and `uptime`,
plus `SYS_INPUT_POLL`/`SYS_INPUT_STATUS` and the close shortcut. Since
2026-12-18 Terminal is **not** launched automatically: normal boot reaches the
neutral pre-desktop session, Ctrl+Alt+T requests Terminal, and Ctrl+Alt+Q
closes Terminal and returns to the session. The deferred commands (`date`,
`reboot`, `shutdown`) are not implemented. The Terminal is a ring-3 NOVA
application, not a kernel command interpreter.

**Date:** 2026-12-18 (original 2026-12-16).

**Scope boundary:** This document describes the Terminal as implemented in the
source tree and exercised by the QEMU harness. The Terminal itself is a
full-screen application and does not implement or claim window integration,
external command loading or physical-hardware validation. The system's
compositor, window manager, xHCI USB HID input and signed disk-backed `.nexe`
loading exist separately and are documented elsewhere; there is no desktop
shell or taskbar. The owner-approved product decisions are recorded in
[TERMINAL-DESIGN.md](TERMINAL-DESIGN.md).

[![NOVA Terminal: 10 native commands](../../assets/badges/static/terminal-native.svg)](TERMINAL-IMPLEMENTATION.md)
[![NOVA OS security: validated syscall boundary](../../assets/badges/static/security-boundary.svg)](../syscalls/SYSCALL-ENTRY.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

## 1. Architecture

The Terminal is one persistent full-screen ring-3 process loaded from a static
ELF image embedded in the normal kernel build. The host-testable terminal core
is a separate `no_std`, allocation-free crate. Kernel code provides mechanisms
only: process loading and execution, a bounded display surface, persistent
keyboard input, copy-out, and process lifecycle cleanup. No command parsing,
help text, history, or command handlers exist in the kernel.

```text
Normal boot (kernel/src/main.rs)
  existing kernel self-tests and scheduler tests
  PCI discovery, graphics init (boot screen), keyboard self-test
  display_service::initialize(display)
  keyboard::start_service()  (persistent i8042/IRQ1 service)
  user_sched::run_terminal(TERMINAL_ELF)
        |
        v
Ring-3 Terminal process (applications/terminal/src/main.rs)
  nova_terminal::Session (screen, editor, history, parser, registry)
  Spleen 8x16 glyph renderer -> XRGB8888 dirty bands
        |  int 0x80, ABI 0x0410
        v
Kernel mechanisms
  display_service  -> nova_graphics::Display::present_xrgb8888
  keyboard service -> ordered events, modifiers, Ctrl+Alt+T focus event
  user_sched       -> Task slot, frame/FPU save, HLT wait, wake, cleanup
  process/address space -> validated copy-in and copy-to-user
```

![Conceptual Terminal architecture diagram](../../media/diagrams/architecture/terminal-architecture.svg)

*Conceptual diagram of the implemented ring-3 Terminal, text/band renderer and kernel display/keyboard mechanisms. It is not a screenshot.*

### 1.1 Source map

| Path | Responsibility |
| --- | --- |
| `crates/terminal/src/lib.rs` | `no_std` core crate exports, version string, bounded constants. |
| `crates/terminal/src/info.rs` | Bounded `Copy` snapshots for system, memory, process and uptime data with explicit availability flags. |
| `crates/terminal/src/parser.rs` | Whitespace tokenizer, quoting, escapes, limits, `ParseError`. |
| `crates/terminal/src/registry.rs` | `COMMANDS` table, dispatch, `help` output, completion candidates, ten handlers. |
| `crates/terminal/src/history.rs` | 32-entry bounded history ring with persistent one-based numbering. |
| `crates/terminal/src/editor.rs` | Bounded 256-byte line editor with UTF-8 cursor movement, insert, delete, Home/End. |
| `crates/terminal/src/screen.rs` | 128x48 text grid, attributes, wrapping, scrolling, 256-line scrollback ring. |
| `crates/terminal/src/session.rs` | One session: prompt, editing, history recall, completion, submit and display. |
| `crates/terminal/src/font.rs` | Spleen 8x16 ASCII glyph table (`GLYPHS`, `glyph`). |
| `applications/terminal/src/main.rs` | Ring-3 entry point, syscall wrappers, key mapping, renderer, surface presents, console diagnostics. |
| `applications/terminal/linker.ld` | User-space static ELF layout at `0x6000000000` with separate text, rodata and data PHDRs. |
| `kernel/build.rs` | Reproducible build of the core/syscall rlibs and the Terminal ELF into `OUT_DIR/terminal.elf`. |
| `kernel/src/terminal_image.rs` | `include_bytes!` embedding of `OUT_DIR/terminal.elf`. |
| `kernel/src/display_service.rs` | Kernel-owned bounded full-screen surface geometry, rectangle validation and present. |
| `kernel/src/drivers/keyboard.rs` | Boot self-test, persistent keyboard service, modifier snapshot, shortcut detection, queue. |
| `kernel/src/arch/x86_64/syscall.rs` | ABI gate/dispatch, new syscall handling, bounded copies, key blocking entry. |
| `kernel/src/arch/x86_64/process.rs` | `copy_to_user` alongside existing range validation and `copy_from_user`. |
| `kernel/src/process.rs` | Frame-allocator statistics and bounded process-snapshot helpers for read-only info calls. |
| `kernel/src/heap.rs` | Interrupt-safe kernel heap statistics helper. |
| `kernel/src/arch/x86_64/interrupts.rs` | Timer calibration, early boot TSC snapshot and elapsed uptime helper. |
| `kernel/src/user_sched.rs` | Persistent `run_terminal`, blocking `input_wait` wait scheduling, idle stack, lifecycle and frame cleanup. |
| `kernel/src/sched.rs` | Existing boot self-tests; delegates timer ticks to `user_sched` while active. |
| `crates/syscall/src/lib.rs` | ABI numbers, version, surface/input/info record layouts, key code and modifier constants, pure table. |
| `crates/input/src/lib.rs` | PS/2 scan-code set 1 decoder, modifiers, Home/End/Delete and punctuation keys. |
| `crates/graphics/src/lib.rs` | Existing framebuffer `Display` plus `present_xrgb8888` bounded blit. |
| `assets/fonts/spleen/` | Spleen 8x16 BDF, `LICENSE`, `AUTHORS` and conversion notes. |
| `core/boot_markers.json` | Shared serial markers, including the `terminal` section. |
| `core/test_boot.py` | QEMU boot harness, Terminal input sequence and Terminal checks. |

## 2. Boot and Terminal lifecycle

1. Existing kernel initialization and boot self-tests run first, including the
   scheduler tests, concurrent user tests, spawn/wait/orphan tests, controlled
   user-fault containment, PCI discovery and the PS/2 keyboard boot self-test.
2. The graphics initialization draws the boot screen and hands the validated
   `Display` to `display_service::initialize`. The raw framebuffer address,
   pitch and channel masks are not exposed to user space.
3. After the liveness marker, the normal product build starts the persistent
   keyboard service (`keyboard::start_service`) and then the additive PS/2
   mouse service (`drivers::mouse::start_service`). The services reinitialize
   the i8042 controller and retain the keyboard vector and IRQ12 mouse vector
   after the self-tests released their temporary routes.
4. Before launching the product session, the normal build runs bounded ring-3
   security self-tests (`user_sched::run_security_probe`,
   `run_terminal_exit_test`, `run_terminal_fault_test` and two survivor runs).
   The probe runs with no capability and proves malformed and unauthorized
   syscalls are rejected; the lifecycle variants receive ownership through the
   controlled launch path, then exit intentionally (status 23) or raise one
   contained vector-0xe user page fault, after which a separate survivor
   process runs. The kernel then starts the embedded ring-3 supervisor.
5. The supervisor starts the startup overlay, the trusted storage service and
   then the **neutral session** (`services/session`). It never starts Terminal
   automatically. The startup overlay renders real progress, exits cleanly, and
   releases display/input ownership before the neutral session is launched.
6. The neutral session renders the NOVA mark, live uptime, real keyboard and
   pointer readiness, shortcut help and a software cursor from real PS/2
   pointer events. Ctrl+Alt+T logs the request and exits with status `42`; the
   supervisor interprets status `42` as an explicit Terminal request and loads
   `terminal_image::TERMINAL_ELF` through the normal W^X ELF loader, granting
   display, keyboard and pointer ownership at the controlled launch point.
7. The Terminal requests its PID, verifies `SYS_VERSION == 0x0410`, reads the
   surface geometry, requires at least 1024x768 and the XRGB8888 format, starts
   its single `Session`, renders the full screen and waits in `SYS_KEY_READ`.
   Ctrl+Alt+Q delivers `SHORTCUT_CLOSE_TERMINAL` (`0x0101`); Terminal logs the
   event and exits cleanly, and the supervisor restarts the neutral session.
   When the Terminal keyboard queue is empty, `SYS_KEY_READ` saves the frame
   and FPU state and parks the task `Blocked` with a fixed `KeyboardInput`
   wait. The scheduler runs other ready tasks or the dedicated idle loop; the
   keyboard IRQ only queues an event and wakes the exact blocked owner. In
   resume context the kernel revalidates ownership, process state, address
   space and the writable user range before peeking, copying and popping the
   event. There is no busy-wait loop and no scheduler-mutation suppression.

The normal build gate is a compile-time configuration:
`kernel/src/main.rs` launches the service and Terminal only when none of
`exception-test`, `page-fault-test` or `block-test` is enabled. Those
dedicated test builds preserve their existing controlled-fault and block
behavior. Driver and DMA tests boot the normal kernel but stop checking at
their existing markers; they do not require Terminal interaction markers.

When a user process exits, faults or panics, the contained exit/fault path
(`exit_current`/`fault_current` -> `finish_to_boot`) restores the kernel page
tables, marks the process exited/faulted, detaches its task and releases every
capability held by that PID (`release_process_capabilities`: surface owner,
keyboard input owner and pointer input owner). The scheduler destroys the
process, checks task release, kernel-root activity, frame reclamation and
owner release. The supervisor observes the exit status:

- status `0` from Terminal logs `[SVC] Terminal closed cleanly; returning to
  neutral session.` and restarts the neutral session;
- status `42` from the neutral session requests Terminal launch;
- any Terminal failure, fault or unexpected exit is logged honestly and the
  supervisor restarts the neutral session instead of stopping the kernel.

Dedicated QEMU coverage still intentionally terminates and faults lifecycle-test
variants and runs an ordinary survivor process after each failure. The normal
boot path stays in the supervisor/session loop; it does not halt after
Terminal exit.

## 3. Syscall ABI `0x0410`

The ABI keeps the existing entry mechanism: `int 0x80` with number in `rax`,
up to three arguments in `rdi`, `rsi`, `rdx`, result in `rax`, and the top five
`u64` values reserved as errors (`ERROR_INVALID`, `ERROR_FAULT`,
`ERROR_ARGUMENT`, `ERROR_STATE`, `ERROR_PERMISSION`). `SYS_VERSION` returns
`0x0410`. Syscall handling validates user ranges page-by-page before copying
and never dereferences a user pointer directly.

![Conceptual Terminal syscall boundary diagram](../../media/diagrams/architecture/terminal-syscall-boundary.svg)

*Conceptual diagram of the ring-3 Terminal to kernel syscall boundary. It shows validation order and implemented service groups, not a screenshot.*

Existing calls 0 through 9 are unchanged:

| Number | Name | Status |
| --- | --- | --- |
| 0 | `SYS_PING` | Existing |
| 1 | `SYS_ADD` | Existing |
| 2 | `SYS_VERSION` | Returns `0x0410` |
| 3 | `SYS_EXIT` | Existing |
| 4 | `SYS_GETPID` | Existing |
| 5 | `SYS_WRITE` | Existing, serial only, maximum 256 bytes |
| 6 | `SYS_YIELD` | Existing |
| 7 | `SYS_SPAWN` | Existing |
| 8 | `SYS_WAIT` | Existing |
| 9 | `SYS_GETPPID` | Existing |

Display and input calls introduced in ABI `0x040f` and retained in `0x0410`:

| Number | Name | Arguments (`rdi`, `rsi`, `rdx`) | Success result |
| --- | --- | --- | --- |
| 10 | `SYS_SURFACE_INFO` | User pointer, byte count | `0`; writes one `SurfaceInfo` |
| 11 | `SYS_SURFACE_PRESENT` | User pointer to `SurfacePresent`, byte count | `0` |
| 12 | `SYS_KEY_READ` | User pointer, byte count | `8` (`KEY_EVENT_BYTES`); blocks when empty |

Read-only information calls added in ABI `0x0410`:

| Number | Name | Arguments (`rdi`, `rsi`, `rdx`) | Success result |
| --- | --- | --- | --- |
| 13 | `SYS_SYSTEM_INFO` | User pointer, byte count (160) | `0`; writes one `SystemInfo` |
| 14 | `SYS_MEMORY_INFO` | User pointer, byte count (104) | `0`; writes one `MemoryInfo` |
| 15 | `SYS_PROCESS_INFO` | User pointer, byte count (176) | `0`; writes one `ProcessSnapshot` |
| 16 | `SYS_UPTIME_INFO` | User pointer, byte count (40) | `0`; writes one `UptimeInfo` |

Calls 10-12 require a ring-3 caller with the matching surface or input
ownership. Argument and pointer validation run before the ownership check:
malformed lengths, zero dimensions, invalid flags, nonzero reserved fields,
out-of-surface rectangles, pixel-count overflow and requests exceeding the
16,384-pixel maximum return `ERROR_ARGUMENT`; null, unmapped, kernel-space,
noncanonical or unwritable user ranges return `ERROR_FAULT`; a valid request
from a process that does not own the surface (`SYS_SURFACE_INFO`,
`SYS_SURFACE_PRESENT`) or keyboard input (`SYS_KEY_READ`) returns
`ERROR_PERMISSION`; missing process/display state returns `ERROR_STATE`.

Calls 13-16 are read-only aggregate information interfaces. Any active
ring-3 process with a live process record and address space may call them; no
surface or keyboard ownership is required. Kernel-mode `int 0x80` calls return
`ERROR_STATE`. `rdi` is the user output pointer and `rsi` must equal the exact
record size above. The kernel checks the length first (`ERROR_ARGUMENT`), then
the active running ring-3 process and address space (`ERROR_STATE`), then the
complete writable user range (`ERROR_FAULT`), then takes a bounded snapshot and
copies it with checked `copy_to_user`. Null, unmapped, kernel-space,
noncanonical and read-only user ranges are rejected. No record contains a
kernel pointer, frame address, page-table entry, address-space handle or
arbitrary memory.

### 3.1 Record layouts

All records are little-endian, `#[repr(C)]`, with reserved fields required to
be zero where applicable.

`SurfaceInfo` (32 bytes, `SURFACE_INFO_BYTES`):

| Offset | Size | Field | Value |
| --- | --- | --- | --- |
| 0 | 4 | `width` | Visible width in pixels |
| 4 | 4 | `height` | Visible height in pixels |
| 8 | 4 | `format` | `SURFACE_FORMAT_XRGB8888` = `1` |
| 12 | 4 | `bytes_per_pixel` | `4` |
| 16 | 4 | `max_present_pixels` | `16384` |
| 20 | 12 | `reserved` | `[0; 3]` |

`SurfacePresent` (32 bytes, `SURFACE_PRESENT_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 4 | `x` | Destination left edge |
| 4 | 4 | `y` | Destination top edge |
| 8 | 4 | `width` | Rectangle width |
| 12 | 4 | `height` | Rectangle height |
| 16 | 8 | `pixels` | User pointer to tightly packed `width * height` XRGB8888 `u32` values |
| 24 | 4 | `flags` | Must be zero |
| 28 | 4 | `reserved` | Must be zero |

`KeyEventRecord` (8 bytes, `KEY_EVENT_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 2 | `code` | Stable key code (`nova_syscall::key`) |
| 2 | 1 | `pressed` | `1` press, `0` release |
| 3 | 1 | `modifiers` | Bit snapshot after the event |
| 4 | 4 | `reserved` | Zero |

Modifier bits: `MODIFIER_SHIFT = 1`, `MODIFIER_CTRL = 2`, `MODIFIER_ALT = 4`,
`MODIFIER_CAPS_LOCK = 8`.

Key code ranges: letters `A..Z` are `1..=26`; digits `0..9` are `32..=41`;
named keys are contiguous (`ENTER = 48`, `ESCAPE = 49`, `BACKSPACE = 50`,
`TAB = 51`, `SPACE = 52`, left/right Shift, Control, Alt, Caps Lock, arrows,
Home/End/Delete, Pause, F1..F12, punctuation `MINUS = 80` through `SLASH = 90`);
unknown base/extended codes are `OTHER_BASE`/`OTHER_EXTENDED`; the
kernel-generated focus event is `SHORTCUT_FOCUS_TERMINAL = 0x0100`.

### 3.1.1 Read-only information records (`0x0410`)

All text fields are fixed-size NUL-padded ASCII copies of compiled identity
strings or bounded kernel labels. They are not pointers. Unused trailing bytes
are zero. Little-endian byte order matches the rest of the ABI.

`SystemInfo` (160 bytes, `SYSTEM_INFO_BYTES`):

| Offset | Size | Field | Value |
| --- | --- | --- | --- |
| 0 | 4 | `abi_version` | `VERSION_VALUE` = `0x0410` |
| 4 | 4 | `reserved0` | `0` |
| 8 | 32 | `kernel_name` | `NOVA OS` |
| 40 | 16 | `os_release` | `0.1` |
| 56 | 16 | `kernel_version` | Kernel package version, `0.0.1` |
| 72 | 16 | `architecture` | `x86-64` |
| 88 | 32 | `stage` | `Early Development` |
| 120 | 16 | `bootloader` | `Limine` (compiled identity string) |
| 136 | 16 | `firmware` | `UEFI` (compiled identity string) |
| 152 | 8 | `reserved1` | `[0; 2]` |

`bootloader` and `firmware` report the compiled boot path identity, not a
runtime firmware query. `system` reports both the OS release `0.1` and kernel
package version `0.0.1` so the two version labels are not conflated.

`MemoryInfo` (104 bytes, `MEMORY_INFO_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 4 | `flags` | `MEMORY_FLAG_FRAMES = 1`, `MEMORY_FLAG_HEAP = 2` |
| 4 | 4 | `reserved0` | `0` |
| 8 | 8 | `total_frames` | Total managed physical frames |
| 16 | 8 | `allocated_frames` | Allocated physical frames |
| 24 | 8 | `available_frames` | Available physical frames |
| 32 | 8 | `region_count` | Managed physical memory regions |
| 40 | 8 | `page_size_bytes` | Bytes per frame (`4096`) |
| 48 | 8 | `total_bytes` | Total managed physical bytes |
| 56 | 8 | `allocated_bytes` | Allocated physical bytes |
| 64 | 8 | `available_bytes` | Available physical bytes |
| 72 | 8 | `heap_total_bytes` | Kernel heap window bytes |
| 80 | 8 | `heap_used_bytes` | Kernel heap allocated bytes |
| 88 | 8 | `heap_free_bytes` | Kernel heap free bytes |
| 96 | 8 | `reserved1` | `0` |

Frame statistics come from the initialized frame allocator. Heap statistics
come from the interrupt-safe heap guard. If the heap has not been initialized,
the kernel clears `MEMORY_FLAG_HEAP` and zeroes the heap fields rather than
reporting a fake zero; the `memory` command prints `Kernel heap: unavailable`.
If frame statistics are unavailable, `MEMORY_FLAG_FRAMES` is clear and the
command prints `Physical memory: unavailable`. A missing active caller state or
unsafe allocator state returns `ERROR_STATE`.

`ProcessInfo` (40 bytes, `PROCESS_INFO_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 8 | `pid` | Process identifier |
| 8 | 8 | `parent_pid` | Parent PID, or `0` for a root process |
| 16 | 8 | `exit_code` | Exit status or fault status; `0` if not exited/faulted |
| 24 | 8 | `fault_vector` | Fault vector for a faulted process, else `0` |
| 32 | 4 | `state` | Stable state code `PROCESS_STATE_*` |
| 36 | 4 | `task_id` | Scheduler task id, or `0` when detached |

State codes: `0` empty (never included in a snapshot), `1` created, `2`
ready, `3` running, `4` exited, `5` faulted. Exited and faulted records are
included until reaped, so `processes` shows real lifecycle records rather than
hiding zombies.

`ProcessSnapshot` (176 bytes, `PROCESS_SNAPSHOT_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 4 | `count` | Valid entries in `processes` (`0..=4`) |
| 4 | 4 | `capacity` | `MAX_PROCESS_SNAPSHOT = 4` |
| 8 | 8 | `reserved` | `0` |
| 16 | 160 | `processes` | Four 40-byte `ProcessInfo` records; entries after `count` are zero |

The snapshot contains only live process records in table-slot order, bounded by
the fixed four-slot process table. It never exposes task frames, address-space
handles, page tables or kernel pointers.

`UptimeInfo` (40 bytes, `UPTIME_INFO_BYTES`):

| Offset | Size | Field | Meaning |
| --- | --- | --- | --- |
| 0 | 4 | `available` | `1` when TSC calibration and boot snapshot are valid; else `0` |
| 4 | 4 | `reserved0` | `0` |
| 8 | 8 | `seconds` | Whole elapsed seconds |
| 16 | 4 | `subsecond_millis` | Remaining milliseconds in the current second (`0..999`) |
| 20 | 4 | `reserved1` | `0` |
| 24 | 8 | `tsc_hz` | Calibrated timestamp-counter frequency, or `0` |
| 32 | 8 | `reserved2` | `0` |

Uptime uses a boot TSC snapshot and the calibrated `TSC_HZ`, with checked
128-bit arithmetic. It deliberately does not use `TIMER_TICKS` or scheduler
`TICK_COUNT`, which controlled tests reset and which stop when the scheduler
tick is paused. If TSC calibration failed, `SYS_UPTIME_INFO` still succeeds
but returns `available = 0` and zero time fields; `uptime` prints
`uptime: unavailable (time source not calibrated)` instead of reporting zero
uptime.

## 4. Display surface interface

![Conceptual display ownership diagram](../../media/diagrams/graphics/display-ownership.svg)

*Conceptual diagram of kernel-owned display geometry, single-owner present and the `SYS_SURFACE_PRESENT` boundary. It is not a screenshot.*

`kernel/src/display_service.rs` owns the single validated `Display` from
`nova_graphics`. `SYS_SURFACE_INFO` returns only geometry and format;
`SYS_SURFACE_PRESENT` accepts a `SurfacePresent` descriptor and validated
user pixel buffer.

### 4.1 Surface ownership and validation

- `SurfaceState` stores `owner_pid`, initially `0` (unowned).
  `display_service::grant_owner(pid)` is called only by the controlled
  `user_sched::run_single_process` launch path for the Terminal role and the
  two Terminal lifecycle-test roles; no syscall can claim, change or transfer
  ownership. `release_owner(pid)` runs on every exit, fault and cleanup path.
- `SYS_SURFACE_INFO` and `SYS_SURFACE_PRESENT` check the active ring-3 PID
  against `owner_pid` via `require_owner(pid)`. `surface_present_user` also
  rechecks ownership inside `display_service::present`. A process that knows
  the syscall numbers but does not own the surface receives
  `ERROR_PERMISSION` and cannot draw over the Terminal. Kernel-side isolation
  is also checked while a lifecycle-test owner is live: the active owner is
  accepted and a different PID is rejected before ring-3 entry. In addition,
  the exit-test Terminal embeds and spawns the ring-3 probe as a child while
  its own PID still owns both services; the child's valid surface and keyboard
  requests return `ERROR_PERMISSION` and the child exits with status 0.
- Geometry, format, pixel format, visible bounds, maximum present size,
  framebuffer address/pitch/channel masks and pixel conversion stay entirely
  kernel-controlled. The ownership key follows the kernel process record and
  launch role rather than a hardcoded PID value; PID reuse is safe because a
  finishing process releases its capability before its record is destroyed.
  This single-owner capability boundary can be extended later to one surface
  record per compositor client.

Kernel rules in `validate_rect` and `surface_present_user`:

- Width and height must be non-zero and `width * height` must not exceed
  `MAX_PRESENT_PIXELS = 16_384` (64 KiB of XRGB8888 pixels), with checked
  arithmetic so pixel-count overflow is rejected.
- Flags and reserved fields must be zero (checked before ownership).
- `x + width` and `y + height` must stay inside the visible surface.
- The descriptor length must be 32; flags and reserved must be zero.
- The descriptor page range must be user-readable; the pixel range must be
  user-readable; every page is validated before the copy.
- Pixels are copied into a kernel static buffer with bounded `copy_from_user`,
  then converted from canonical `0x00RRGGBB` into the framebuffer's native
  channel layout by `Display::present_xrgb8888` (`crates/graphics/src/lib.rs`).
  The method rechecks bounds and pixel count; a failed check writes nothing.
- The framebuffer address, pitch, channel masks and device registers remain
  kernel-only. This surface boundary is generic and can be reused by a future
  compositor.

Terminal rendering in `applications/terminal/src/main.rs`:

- The text model is 128 columns x 48 rows, rendered with Spleen 8x16 into
  1024x768 pixels. The Terminal requires surface dimensions at least that size
  and `max_present_pixels >= 16384`; otherwise it logs a diagnostic and exits
  with status 5.
- Each presentation band is 1024x16 pixels (one text row, 16,384 pixels),
  so a full redraw uses 48 present calls. The Terminal compares the current
  cell grid and cursor row against previous cells and presents only dirty
  rows; typing normally updates the active prompt row only.
- Palette (XRGB8888): background `0x00090e1c`, primary text `0x00f0f5ff`, NOVA
  accent `0x0037a0ff`, dim/secondary `0x0091a5c3`, error `0x00ff6e6e`.
- The caret is a visible two-pixel-wide vertical accent bar at the insert
  position. It is steady while typing; timer-driven blinking is not
  implemented in this milestone because the blocking keyboard read does not
  expose a timed wait. The Terminal itself has no mouse cursor or mouse-driven
  editing; the neutral session has a software pointer cursor, and Terminal
  receives pointer ownership without using it for editing yet.

## 5. Persistent keyboard input service

`crates/input/src/lib.rs` remains host-testable and owns PS/2 scan-code set 1
decoding and modifier tracking; `crates/input/src/mouse.rs` owns pointer packet
decoding and the bounded pointer queue. The keyboard decoder also maps extended Home
(`E0 47`), End (`E0 4F`) and Delete (`E0 53`), plus punctuation base scan codes
for minus, equal, left bracket, right bracket, backslash, semicolon, apostrophe,
grave/backtick, comma, period and slash. The kernel driver (`kernel/src/drivers/keyboard.rs`)
keeps the existing boot self-test (`a`, `b`, `shift-x` with 2 s first-byte and
5 s total windows) and then `start_service` initializes i8042 again and claims
the keyboard vector permanently.

Service behavior:

- The IRQ handler drains at most 16 bytes per interrupt, decodes them and
  builds `ServiceEvent { code, pressed, modifiers }` using the decoder's
  modifier state after applying the key event. Unicode/character translation
  is not done in the kernel.
- A 64-entry bounded ring queue delivers events in order. When full, the
  newest event is dropped and the overflow counter increments; existing queued
  events stay intact. Queue and decoder state are accessed only with
  interrupts disabled, and device ports remain kernel-only.
- The persistent service stores an `owner_pid` input focus/recipient distinct
  from the queue data. It starts at `0` and is set through
  `keyboard::set_input_owner(pid)` only in the controlled kernel launch path
  for the Terminal role and the Terminal lifecycle-test roles. No syscall can
  set, impersonate or transfer input ownership. `release_input_owner(pid)`
  runs on every exit, fault and cleanup path. `SYS_KEY_READ` and
  `user_sched::input_wait` require `input_owner() == calling_pid`; otherwise
  they return `ERROR_PERMISSION` without dequeuing an event or arming a wait.
  `deliver_key_event(pid)` also consumes only for the recorded waiting owner,
  preserving ordered delivery and blocking without busy-waiting. Queued events
  are cleared when ownership is granted and when it is released, so keys typed
  before a session starts or during an owner transition cannot cross the focus
  boundary into the next owner.
- `Ctrl+Alt+T` is detected in the keyboard service on a T make when Ctrl and
  Alt are active. A latch suppresses typematic repeats and the T press/release
  pair is not delivered as normal text. The service queues one
  `KEY_SHORTCUT_FOCUS_TERMINAL` event and logs
  `[INPUT] Shortcut Ctrl+Alt+T: Terminal focus requested (single instance).`
  There is no process-spawn path in the shortcut handler, so the shortcut
  cannot create a duplicate Terminal.
- `SYS_KEY_READ` copies a queued `KeyEventRecord` to the user buffer. If the
  queue is empty, `user_sched::input_wait` saves the task's 22-word frame and
  FPU state, stores a `KeyboardInput` wait descriptor, restores the kernel CR3
  and marks the task `Blocked`. The scheduler then runs another ready user task
  or the dedicated idle stack. The keyboard IRQ only queues the event and
  wakes the exact blocked owner; `complete_wait_on_resume` revalidates owner,
  process, address space and destination, copies the event and pops it only
  after a successful copy, the saved `rax` receives `8` (or an error), and the
  saved ring-3 frame resumes. A copy fault keeps the event queued and returns
  `ERROR_FAULT`; revoked ownership returns `ERROR_PERMISSION`.
  Earlier boot timer tests are unchanged.

The Terminal receives the focus event, logs
`[TERMINAL] Ctrl+Alt+T received; Terminal already focused, single instance retained.`
and shows the accent notice `[NOVA] Terminal focused (Ctrl+Alt+T).` while
preserving the current input line. Since the MVP has one full-screen Terminal
that is already focused, this is the predictable focused behavior: focus/notice,
no second instance, no duplicate process.

## 6. Terminal core and session

`crates/terminal` (`nova-terminal`) is `no_std` and allocation-free. It is
compiled once for host tests and once as an rlib for the userland ELF. Its
components:

- **`Session`** owns one `Screen`, one `History`, one `LineEditor`, prompt state,
  history navigation state, draft input, the last submitted line and a bounded
  `TerminalInfo` snapshot set with `Session::set_info` before a submission. A
  future tab could own another `Session` without rewriting the parser, registry
  or handlers. The MVP uses exactly one session and one ring-3 process.
- **`Screen`** is a fixed 128x48 grid of `Cell { ch: u8, attr: u8 }` with
  attributes `ATTR_DEFAULT=0`, `ATTR_ACCENT=1`, `ATTR_DIM=2`, `ATTR_ERROR=3`.
  It wraps at 128 columns, scrolls at the bottom into a 256-line scrollback
  ring, clears the visible grid while retaining scrollback for `clear`, and
  renders non-ASCII printable characters as `?`. There is no scrollback
  viewport navigation UI yet.
- **`LineEditor`** is bounded to `MAX_LINE_LEN = 256` bytes and supports
  UTF-8-safe cursor movement, insert, Backspace, Delete, Home and End.
- **`History`** has `HISTORY_CAPACITY = 32` entries. Every non-empty submitted
  line is added (including lines that later fail parsing or name an unknown
  command); consecutive duplicates are kept; old entries are overwritten from
  the oldest end while display numbering continues increasing from one.
- **`ScreenSink`** implements `OutputSink`; command handlers write text pieces
  and end lines without allocating.
- **`TerminalInfo`** is a bounded `Copy` snapshot of system, memory, process and
  uptime data with explicit per-section availability flags. The terminal crate
  contains no syscall access; `applications/terminal/src/main.rs` queries syscalls
  13-16 on Enter, converts the records and calls `Session::set_info`. Any failed
  query stays unavailable and is never replaced by a fabricated zero. Host
  contexts default to a static unavailable snapshot unless tests inject data.

The prompt is `nova>` in the accent colour followed by one space. Startup banner:

```text
NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x0410)
Type 'help' for available commands.
```

## 7. NOVA command language

The parser (`crates/terminal/src/parser.rs`) is separate from handlers and is
shared by dispatch, `help` and Tab completion. It is deliberately not POSIX
shell syntax.

### 7.1 Syntax and limits

- Whitespace (`space`, `\t`, `\n`, `\r`) separates unquoted tokens.
- Single quotes preserve every character literally; there are no escapes
  inside single quotes.
- Double quotes preserve whitespace and text. Inside double quotes, `\"`,
  `\\` and `\n` are recognized as quote, backslash and newline respectively;
  any other backslash pair keeps both characters.
- Outside quotes, backslash escapes the next character, including whitespace,
  quotes and backslash; a trailing backslash is an error.
- Adjacent quoted and unquoted pieces form one token (`"no"va` -> `nova`).
- Empty quoted arguments (`""`, `''`) are valid empty tokens.
- Limits: `MAX_COMMAND_LEN = 256` bytes, `MAX_TOKENS = 16` tokens including
  the command name, `MAX_TOKEN_LEN = 64` bytes. Escaped expansion counts
  toward the token limit.
- Empty/whitespace-only input produces no command and shows a fresh prompt.
- The parser does not implement pipes, redirection, variables, globbing,
  scripting, background jobs or external loading.

Parse errors are displayed in error color as `nova: <message>`:

| Error | Message |
| --- | --- |
| `CommandTooLong` | `command line is too long (maximum 256 bytes)` |
| `TokenTooLong` | `argument is too long (maximum 64 bytes)` |
| `TooManyTokens` | `too many arguments (maximum 16 tokens)` |
| `UnterminatedSingleQuote` | `unterminated single quote` |
| `UnterminatedDoubleQuote` | `unterminated double quote` |
| `TrailingBackslash` | `trailing backslash` |

Unknown command: `nova: unknown command: <name>`. Commands with unexpected
arguments write `nova: <name>: unexpected arguments` followed by
`usage: <usage>`.

### 7.2 Command registry and available commands

`COMMANDS` is the single fixed table used by `help`, dispatch and completion.
Exactly these ten commands are registered in this build in alphabetical order;
`date`, `reboot`, `shutdown` and aliases are not registered.

| Command | Usage | Behavior |
| --- | --- | --- |
| `about` | `about` | Prints three lines describing NOVA OS as an experimental independently built OS and this Terminal as a native NOVA user-space application using its own command language, not Bash, PowerShell, or a Linux shell. Rejects arguments. |
| `clear` | `clear` | Returns `CommandAction::Clear`; the session clears the visible grid and shows a new prompt. History is retained. Rejects arguments. |
| `echo` | `echo [text ...]` | Joins parsed argument tokens with one space (empty argument prints an empty line). Arguments follow the parser's quoting/escaping rules. |
| `help` | `help` | Prints `NOVA Terminal commands:` then every registered command with its summary and a `usage:` line, using the same table as parsing and completion. Rejects arguments. |
| `history` | `history` | Prints each stored entry as two leading spaces, its number, two spaces and the line text, oldest to newest; the current `history` command is added before execution. Rejects arguments. |
| `memory` | `memory` | Prints real aggregate kernel memory data: `Physical frames:` and `Physical bytes:` totals/allocated/available, `Page size: <n> bytes; regions: <n>`, and `Kernel heap: <total> total, <used> used, <free> free bytes`. If the frame flag is clear it prints `Physical memory: unavailable`; if the heap flag is clear it prints `Kernel heap: unavailable`; if the syscall failed it prints `memory: unavailable (kernel query failed)`. Rejects arguments. |
| `processes` | `processes` | Prints `Processes (<count> records):` then one bounded row per live record, prefixed by two spaces: `PID <pid> PPID <ppid> STATE <state> TASK <task>`; state is lowercase `empty`/`created`/`ready`/`running`/`exited`/`faulted`/`unknown`, task is `-` when zero, and exited/faulted rows append `EXIT <exit_code>` or `FAULT <fault_vector>`. At most four records are shown. If unavailable it prints `processes: unavailable (kernel query failed)`. Rejects arguments. |
| `system` | `system` | Prints `NOVA OS 0.1 (kernel 0.0.1)`, `Architecture: x86-64; stage: Early Development`, and `Boot: UEFI + Limine; ABI: 0x0410`. If unavailable it prints `system: unavailable (kernel query failed)`. Rejects arguments. |
| `uptime` | `uptime` | Prints `Uptime: <seconds>.<three-digit millis> seconds (TSC <hz> Hz)`. If the time source is unavailable it prints `uptime: unavailable (time source not calibrated)`. Rejects arguments. |
| `version` | `version` | Prints the compiled-in line `NOVA Terminal 0.1 (NOVA OS 0.1, ABI 0x0410)`. Rejects arguments. |

`help` output for the current registry lists exactly: `about`, `clear`,
`echo`, `help`, `history`, `memory`, `processes`, `system`, `uptime`,
`version`. All four information commands reject unexpected arguments with the
same error and usage lines as the existing commands, and output stays within
the bounded screen/scrollback model. None of the commands fabricates a value
when its syscall or availability flag says the data is unavailable.

## 8. Keyboard mapping, editing and completion

`applications/terminal/src/main.rs` maps ABI key records to `nova_terminal::EditKey`:

- Letters `A..Z` produce lowercase unless Shift and Caps Lock differ; digits
  `0..9` produce shifted symbols with Shift; printable US punctuation
  (`- = [ ] \ ; ' \` , . /` and their shifted forms) is supported.
- Enter submits, Backspace deletes before the caret, Delete deletes at the
  caret, arrows move Left/Right and navigate Up/Down history, Home/End move
  within the line, Tab completes the command name from the registry, Space
  inserts a space.
- Ctrl and Alt combinations other than the kernel-handled Ctrl+Alt+T are
  ignored by the Terminal in this MVP; there is no Ctrl+C, Ctrl+L or paste
  binding.
- Tab completion: unique prefix completes the command name and appends a
  space; multiple matches print the candidate names and restore the input
  line. No arguments are completed.
- History Up/Down restores a saved draft when returning past the newest entry.
- Long lines are bounded by the 256-byte editor and wrap visually in the
  128-column grid. The display geometry is fixed at 1024x768; there is no
  resize protocol, so resize-safe layout is deferred.

## 9. Font, licence and conversion

The kernel's old 5x7 uppercase-only font is not used by the Terminal. The
Terminal uses **Spleen 8x16** by Frederic Cambus:

- Upstream: `https://github.com/fcambus/spleen`
- Version: 2.3.0 (`spleen-8x16.bdf`, updated 2026-11-30)
- Licence: BSD-2-Clause; `LICENSE` and `AUTHORS` are preserved in
  `assets/fonts/spleen/`.
- Attribution: Copyright (c) 2018-2026, Frederic Cambus.
- BDF SHA-256: `f74bbf03d508791629f3b0ba37926851a7c5cd78f4fc069e7a270447d82c48dd`.

`crates/terminal/src/font.rs` stores `GLYPHS: [[u8; 16]; 95]` for printable
ASCII U+0020..U+007E. Each glyph is 8 pixels wide by 16 pixels high; each row
is one byte, most significant bit leftmost, rows top to bottom. Conversion is
reproducible without a rasterizer: parse each BDF `STARTCHAR` with `ENCODING`
32..126, read its 16 `BITMAP` hex rows, convert each two-digit row to one byte
and store in ascending encoding order. Non-printable/non-ASCII bytes fall back
to the `?` glyph. The conversion and provenance are documented in
`assets/fonts/spleen/README.md`; `crates/terminal/src/font.rs` includes host
tests for ASCII coverage, lowercase/uppercase distinction, digits,
punctuation, quotes, brackets and symbols.

At 1024x768 the glyph cell yields a 128x48 character grid with no scaling and
no anti-aliasing or external rendering dependency.

## 10. Reproducible userland build

`kernel/build.rs` builds the embedded ELF before compiling the kernel:

1. Compiles `crates/syscall/src/lib.rs` to `libnova_syscall.rlib` and
   `crates/terminal/src/lib.rs` to `libnova_terminal.rlib` with the toolchain's
   `rustc` for the fixed `x86_64-unknown-none` target, edition 2024,
   `opt-level=2`, `debuginfo=0`, `panic=abort`, `codegen-units=1`, and a
   `--remap-path-prefix` from the repository root to `/nova`. The build script
   rejects any Cargo `TARGET` other than `x86_64-unknown-none`.
2. Compiles `applications/terminal/src/main.rs` against those rlibs as a static
   ELF at `OUT_DIR/terminal.elf` with `relocation-model=static`,
   `code-model=large` (required for the `0x6000000000` user window),
   `-C linker=rust-lld` (GNU flavor from the target specification),
   `-nostdlib`, `-C link-arg=-T<absolute path to
   applications/terminal/linker.ld>`, debug info suppressed and symbols stripped.
3. Checks that the image is an ELF64 x86-64 executable, non-empty and no
   larger than 512 KiB (the loader limit is `MAX_IMAGE_BYTES = 512 * 1024`).
4. `kernel/src/terminal_image.rs` embeds the bytes with `include_bytes!`; no
   filesystem-backed executable loader is involved.

`applications/terminal/linker.ld` starts at `0x6000000000` and emits four PHDRs:
`.text` (`FLAGS(5)`, R+X; includes `.text*` and `.ltext*`), `.rodata`
(`FLAGS(4)`, R; includes `.rodata*`, `.lrodata*`, `.srodata*`), writable
`.data`/`.bss` (`FLAGS(6)`, R+W; includes `.data*`, `.ldata*`, `.sdata*`,
`.got*`, `.bss*`, `.lbss*`, `.sbss*`, `COMMON`), and a non-executable
`PT_GNU_STACK` marker (`FLAGS(6)`). The loader maps the three load segments
with W^X permissions and a 4-page 16 KiB stack. The ELF has no dynamic
interpreter, heap allocator or external dependencies. The build is run from
`kernel/build.rs` on every kernel rebuild and is therefore also exercised by
the freestanding `cargo check`/Clippy configurations.

## 11. QEMU and OVMF verification

The normal boot test in `core/test_boot.py` uses the single-entry production
candidate ISO (`NOVA OS`, Limine `timeout: 0`) and OVMF firmware; it auto-boots
without a menu. It injects keyboard self-test keys (`a`, `b`, `shift-x`) after
`[INPUT] PS/2 keyboard ready.` and checks the startup overlay. It then verifies
the neutral session, real input status and the absence of automatic Terminal.
After `[SESSION] Neutral session ready` it injects PS/2 mouse movement, buttons
and wheel, checks ordered pointer events and cursor repaint, and presses
Ctrl+Alt+T to request explicit Terminal launch. After `[TERMINAL] Prompt ready.`
it types the following through the QEMU monitor (including shifted punctuation
keys):

1. `help`
2. `echo "Hello, NOVA!"`
3. `echo 'quoted [42]'`
4. `version`
5. `about`
6. `history`
7. `nosuch` (unknown command)
8. `echo "unterminated` (parse error)
9. `clear`
10. `sendkey ctrl-alt-t 50` (global focus shortcut)
11. `echo "After clear [OK]"`
12. `system`
13. `memory`
14. `processes`
15. `uptime`
16. `history`

The harness waits for each command marker, checks the Terminal output and
requires the `terminal` marker section from `core/boot_markers.json`:

- `[INPUT] Persistent keyboard service started.`
- `[TERMINAL] Launching native user-space Terminal, PID` (followed by the PID)
- `[TERMINAL] User-space Terminal ready, PID` (followed by PID and ABI)
- `[TERMINAL] Prompt ready.`
- `[TERMINAL] Help registry: about clear echo help history memory processes system uptime version`
- `[TERMINAL] Echo displayed.`, `Version displayed.`, `About displayed.`,
  `History displayed.`, `System displayed.`, `Memory displayed.`,
  `Processes displayed.`, `Uptime displayed.`
- `[TERMINAL] Screen cleared.`
- `[TERMINAL] Unknown command handled safely.`
- `[TERMINAL] Invalid input rejected safely.`
- `[INPUT] Shortcut Ctrl+Alt+T: Terminal focus requested (single instance).`
- `[TERMINAL] Ctrl+Alt+T received; Terminal already focused, single instance retained.`

`_check_terminal` additionally verifies one launch and one ready process with
the same PID and ABI `0x0410`, one prompt, exactly one shortcut recognition,
echo screen lines (`Hello, NOVA!`, `quoted [42]`, `After clear [OK]`), all ten
`help` usage entries, the four new command markers and output (`NOVA OS 0.1
(kernel 0.0.1)`, `Physical frames:`, `Kernel heap:`, `Processes (`, `STATE
running`, `Uptime:`, `seconds (TSC`), expected history rows including entries
11-14 for `system`, `memory`, `processes` and `uptime`, and the absence of
Terminal panic/end markers.

Security self-test markers are also required in the normal entry:

- Two `[SEC] Security probe passed: <n> checks, 0 failed.` summaries (one
  standalone unowned run and one live-owner child run), each matching the exact
  check count required by `core/test_boot.py` with zero failures, plus two
  `[SEC] Unauthorized surface present denied: ERROR_PERMISSION.` and two
  `[SEC] Unauthorized keyboard read denied: ERROR_PERMISSION.` markers.
- `[SEC] Cross-process ownership check passed: PID <n> owns display and keyboard; different PID denied.`
- `[TERMINAL-TEST] Live-owner child probe passed: different PID denied surface and keyboard.`
- `[TERMINAL-TEST] Exit test cleanup verified: kernel state intact, frames reclaimed, ownership released.`
- `[SEC] Survivor after exit cleanup verified: kernel state intact and frames reclaimed.`
- `[TERMINAL-TEST] Fault test cleanup verified: contained fault count 1, kernel state intact, frames reclaimed, ownership released.`
- `[SEC] Survivor after fault cleanup verified: kernel state intact and frames reclaimed.`
- Two `[SEC] Survivor process ran after failed Terminal.` markers and
  `[SEC] Security self-tests passed.`; no probe failure or cleanup failure.

The ring-3 probe (`tests/probes/terminal-security`) exercises the exact bounded
check set required by `core/test_boot.py` from ring 3: `SYS_SURFACE_INFO`,
`SYS_SURFACE_PRESENT` and `SYS_KEY_READ` with incorrect lengths,
null/unmapped/kernel-space/noncanonical pointers, invalid flags, nonzero
reserved fields, zero-sized and out-of-bounds rectangles, pixel-count overflow
and maximum-size plus one-row-over-limit requests, and valid unauthorized
surface and keyboard requests. It also checks the new read-only information
calls 13-16 with malformed lengths and null or kernel pointers, requiring
`ERROR_ARGUMENT` and `ERROR_FAULT` respectively. It runs twice: standalone while
the services are unowned, and as a child spawned by the exit-test Terminal via
`SYS_SPAWN`/`SYS_WAIT` while that parent PID still owns the surface and
keyboard. The exit/fault variants verify they receive authorized
`SYS_SURFACE_INFO`; the exit variant waits for the live-owner child probe and
requires exit status 0, then exits with status 23, while the fault variant
raises one intentional vector-0xe user page fault (write at unmapped
`0x6002000000`, error `0x6`). The kernel checks process state, task release,
frame reclamation and ownership release; the survivor process shows the
scheduler continues. The existing two concurrent-user vector-0xd checks remain
exact, and on the normal entry the harness expects exactly one additional
explicit vector-0xe Terminal fault with the matching fault-test exit status.

Run the checks with the existing tooling:

```text
python core/cli.py build
python core/cli.py boot-test --timeout 160
python core/cli.py boot-test --all
```

The eight-test suite requires `normal`, `storage_probe`, `storage_write`,
`exception`, `page_fault`, `block`, `driver` and `dma` to pass sequentially. Terminal
interaction markers are added only to the normal production entry and the
storage-probe diagnostic's normal-prefix flow; driver, DMA, exception,
page-fault and block tests retain their existing contracts. Diagnostic images
are built temporarily outside the repository. Physical hardware is **NOT RUN**;
all claims here are QEMU/OVMF emulation evidence.

### 11.1 Genuine screenshot evidence

The canonical Terminal screenshots are genuine QEMU framebuffer captures made
with `core/capture_evidence.py` and the QEMU monitor `screendump` command from
the clean candidate ISO built from `1af5432` (23,191,552 bytes, SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`). The old
ABI `0x040f` Terminal image in the boot category was removed after the new
capture replaced it. All three Terminal images are labeled **QEMU/OVMF
evidence**, not physical-hardware evidence. The boot screenshot at
`media/screenshots/boot/boot-normal.png` is a genuine capture of the completed
NOVA startup overlay from the stabilization candidate, not the earlier kernel
early-boot screen. Routine boot-test serials are temporary and cleaned after
each run, with failure diagnostics printed to the terminal; use explicit
`--report-dir` or `--show-serial` for deliberate local copies.
`capture_evidence.py` keeps a serial log only when `--serial-log` is explicitly
given. The eight-test validation record is
`build/testing/nova-os-uefi-candidate.validation.json`. Exact image hashes,
sizes, capture commands and provenance are recorded in
[`media/README.md`](../../media/README.md) and
[`EVIDENCE-INDEX.md`](../reports/EVIDENCE-INDEX.md).

![Terminal startup screenshot under QEMU/OVMF](../../media/screenshots/terminal/terminal-qemu-ovmf.png)

*Genuine QEMU/OVMF framebuffer capture of the NOVA Terminal screen with its `nova>` prompt, vertical caret and ABI `0x0410` (shown after explicit Ctrl+Alt+T launch from the neutral session).*

![Terminal help output screenshot under QEMU/OVMF](../../media/screenshots/terminal/terminal-help-qemu-ovmf.png)

*Genuine QEMU/OVMF capture of `help` listing all ten registered commands. The harness asserts the same registry, summaries and usage entries.*

![Terminal information command screenshots under QEMU/OVMF](../../media/screenshots/terminal/terminal-commands-qemu-ovmf.png)

*Genuine QEMU/OVMF capture of the four read-only information commands (`system`, `memory`, `processes`, `uptime`) exercised by the normal-entry harness.*

## 12. Storage convention and deferred path presentation

NOVA's intended native storage convention uses **drive letters** (for example
a future `NOVA:` volume convention), not Linux-style paths as the native
model. The MVP has no file syscalls, VFS, handle table in user space,
filesystem-backed command loading, or current-directory state. Therefore the
Terminal implements no filesystem commands, no `cd`, no fake current
directory, and no fake volume access. `echo` treats its arguments as opaque
text after parsing; the parser contains no path syntax and does not adopt
POSIX path/quoting semantics.

The storage presentation preference is deliberately separable from the
underlying storage model: a future NOVA storage interface may expose the
native drive-letter convention while optionally offering a user-facing
Windows-like or Unix/Linux-like path presentation preference. That preference
is not implemented in this MVP and would not change the NOVA command language
into Bash, PowerShell, CMD or a Linux shell. No storage command exists until
the filesystem and executable-loading interfaces exist.

## 13. Current limitations and deferred functionality

- **Deferred commands:** `system`, `memory`, `processes` and `uptime` are now
  registered through ABI `0x0410` calls 13-16. `date` requires a validated
  RTC/ACPI wall clock; `reboot`/`shutdown` require an ACPI reset/S5 path and an
  explicit permission boundary. No fake command, fake cwd or raw power access
  is exposed.
- **Information scope:** `system` reports compiled identity strings (`NOVA OS
  0.1`, kernel `0.0.1`, `x86-64`, `Early Development`, `Limine`, `UEFI`, ABI
  `0x0410`); bootloader and firmware are not runtime firmware queries. `memory`
  reports aggregate frame-allocator and kernel-heap statistics only, with no
  per-process memory accounting, addresses or page-table contents. `processes`
  is bounded to the fixed four-record process table and exposes only stable
  identifiers and lifecycle fields. `uptime` derives elapsed time from the
  calibrated TSC and reports unavailable rather than zero when calibration is
  absent.
- **Single session:** one active session and one persistent Terminal process.
  Session state is separate so future tabs/multiple sessions can be added
  without rewriting the parser or registry, but tabs and multi-session UI do
  not exist. Ctrl+Alt+T focuses/notices the existing session rather than
  toggling or creating tabs.
- **No external commands:** all commands are built into the Terminal ELF; the
  Terminal has no external-command loader, pipes, redirection, scripting,
  background jobs, variables or globbing. Signed disk-backed `.nexe` loading
  exists for system components and applications, not for Terminal commands.
- **No desktop integration:** the Terminal remains full-screen on its own
  kernel surface outside the compositor window mode; no desktop shell,
  taskbar, launcher or workspace exists. The display service and software
  compositor/window manager serve windowed applications and focus routing.
- **Input scope:** the Terminal consumes the single-owner keyboard service
  (PS/2 scan-code set 1 i8042 and xHCI USB HID keyboard on the system input
  path); US ASCII layout mapping in the Terminal; one-process keyboard
  consumption; no keyboard repeat generation in the driver (typematic T
  repeats are suppressed for the shortcut); Ctrl+C/L, paste, clipboard,
  Terminal mouse editing, non-ASCII input and layout translation are absent.
  Queue overflow drops the newest event safely; ownership provides single-owner
  filtering only, with no multiple per-process queues or per-event backpressure
  in the MVP.
- **Blocking input scheduling:** `SYS_KEY_READ` blocks the Terminal task with a
  fixed `KeyboardInput` wait after saving its frame and FPU state. The scheduler
  runs another ready task or the dedicated idle stack; the keyboard IRQ only
  queues the event and wakes the exact blocked owner; user-memory copy and pop
  run in scheduler/resume context after owner, process, address-space and
  range revalidation. A copy fault returns `ERROR_FAULT` and keeps the event
  queued; revoked ownership returns `ERROR_PERMISSION`. Parent-exit cleanup
  cancels descendant waits before releasing slots, and stale wakes cannot target
  a cleaned slot. Bounded QEMU tests cover these paths, plus a 250-tick
  manual-boot fallback marker that the QEMU harness rejects.
- **Display scope:** fixed 1024x768 full-screen XRGB8888 surface; max 16,384
  pixels per present call; no resize/geometry-change notification, hardware
  cursor, GPU acceleration or double buffering. The caret is steady, not
  blinking. The scrollback ring is retained by the screen model but has no
  scrollback viewport navigation yet.
- **Lifecycle and recovery:** the ring-3 supervisor runs startup, storage
  service, neutral session and on-request Terminal. Terminal is launched only
  when the neutral session exits with status `42` on Ctrl+Alt+T; Ctrl+Alt+Q
  exits Terminal cleanly and the supervisor restarts the neutral session.
  Terminal failure does not stop the supervisor or kernel. There is no
  launcher grid, desktop shell or Terminal power action yet. The service
  manager, persistent FAT32/NovaFS storage, installer, setup, accounts, update
  and recovery services exist; a separately bootable recovery environment
  remains future approved work. Block/exception/page-fault test builds do not
  launch the session or Terminal.
- **Security boundary:** syscall user pointers are range-validated and copied
  through page tables; surface bounds and input queue sizes are kernel-owned;
  a single-owner surface, keyboard and pointer capability is bound to the
  active process record and checked on every relevant syscall. The system
  compositor and display service own a separate bounded shared-surface table,
  window focus and input routing and IPC handle transfer. `SYS_WRITE` remains a
  bounded raw serial diagnostic call, not a terminal device. No kernel command
  interpreter exists.
- **Validation scope:** QEMU/OVMF TCG only; physical hardware, SMP and other
  display modes are not validated. The xHCI USB HID input path and focused
  window input are verified by the separate `usb` and `window` QEMU acceptance
  scenarios. The neutral-session cursor and explicit Terminal handoff are local
  QEMU results, not physical-hardware evidence.
