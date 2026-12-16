# NOVA OS Native Terminal Design and Implementation Plan

**Status:** Design report and staged plan. **No terminal is implemented yet.**
**Date:** 2026-12-16.
**Scope:** The next user-facing milestone after the approved kernel-foundation
closeout. The terminal is a planned user-space application with its own command
language and identity. It is not Bash, PowerShell, Windows CMD, a Linux shell or
a macOS terminal clone.

This report records the current capability boundary, the missing interfaces,
the proposed architecture, the keyboard shortcut recommendation, the staged
implementation plan and the owner questions that must be answered before
implementation begins. The owner has not yet answered those questions.

## 1. Current capability boundary

The kernel foundation is complete for the approved uniprocessor QEMU profile
(commit `6bc19008116324b8854e82af48b2cd521c7b78e5`, CI run `49692611748`).
Physical hardware validation is outstanding. The following facts define what a
terminal can use today.

| Area | What exists now | Limit for a terminal |
| --- | --- | --- |
| Framebuffer and text | `nova-graphics` validates a 32-bit RGB Limine framebuffer, clips primitives, provides a 5x7 bitmap font and text measurement, and draws the kernel boot screen (`kernel/src/main.rs`). | The `Display` value is local to boot and is dropped. No user process can map or draw to the framebuffer. The font folds lowercase to uppercase and defines only `A–Z`, `0–9`, space and `: - . / _`; other characters render as `?`. |
| Keyboard input | `nova-input` decodes PS/2 scan-code set 1, tracks Shift/Ctrl/Alt/Caps Lock and queues up to 64 events. `kernel/src/drivers/keyboard.rs` initializes i8042, routes IRQ1 to vector `0x61` and runs a boot self-test. | The self-test releases its IRQ route and tears down the controller before boot halts. No key event reaches user space. `KeyEvent` has no modifier snapshot, and no blocking input wait exists. F10 is decoded (`0x44` → `KeyCode::F10`), including in host tests. Fn is not a PS/2 scan-code key in this decoder. |
| Processes and ELF | Each process has an isolated address space (64 MiB window, 128 data frames, 40 table frames, fixed 16 KiB stack), a static `ET_EXEC` ELF64 loader and ring-3 execution. `SYS_SPAWN` loads an embedded image up to 16 KiB. | `user_sched` runs bounded test images and then returns to boot. There is no persistent userland process, idle loop, argv/environment, user heap or disk-backed ELF loader. |
| Syscalls | ABI `0x040e`, ten calls: `SYS_PING`, `SYS_ADD`, `SYS_VERSION`, `SYS_EXIT`, `SYS_GETPID`, `SYS_WRITE`, `SYS_YIELD`, `SYS_SPAWN`, `SYS_WAIT`, `SYS_GETPPID`. User ranges are validated before copy-in. | `SYS_WRITE` writes at most 256 bytes to COM1, not to a display. There is no copy-out, display, input, memory/process/time introspection, or power-control call. The ABI has three argument registers. |
| Storage and files | A read-only ATA/GPT/partition/FAT12/FAT16/FAT32 stack with `ReadOnlyFatMount` and eight generation-checked handles exists in the `block-test` build only. | No general VFS, per-process handle table, file syscalls, permissions, cache, write path, or filesystem-backed ELF loader. External commands cannot be loaded or run from disk yet. |
| Time and power | Timer calibration, tick accounting and `crates/time` arithmetic exist kernel-side. | No RTC/CMOS wall-clock or calendar service, no persistent tick service exposed to user space, and no ACPI shutdown/reboot path. The kernel halts (`cli; hlt`) after boot. |
| Security | Ring-3/user isolation, W^X, validated syscall frames, contained user faults and bounded cleanup exist. | Every process has the same syscall rights. There is no capability or permission model beyond ownership checks such as `SYS_WAIT`. |

The architecture direction in [DESKTOP.md](../desktop/DESKTOP.md) still applies:
the terminal is an application process, not a privileged command interpreter
inside the kernel. Kernel code must not contain ordinary command parsing, help
text, history or command handlers.

## 2. Missing prerequisites

These gaps must be closed before the terminal can be useful. None requires a
new kernel architecture outside the approved scope.

1. **Persistent userland launch.** Keep the timer and scheduler alive after the
   existing self-tests and start one user process that stays running. The boot
   path currently halts with interrupts disabled.
2. **User display mechanism.** Provide a bounded, kernel-validated way for the
   terminal process to draw and present text or pixels without exposing raw
   device registers. Options are a constrained present/draw syscall or a
   user-mapped surface whose geometry, format and bounds the kernel owns.
3. **Input delivery.** Keep i8042/IRQ1 active after the bootstrap self-test,
   attach modifier state to events, provide a bounded per-process input queue
   and a blocking `read`/`wait` path that wakes on input.
4. **Copy-out.** Add a checked `copy_to_user` path with write-permission
   validation so system information, input records and future file data can
   return to user space. ABI changes must bump `SYS_VERSION`.
5. **Read-only system information.** Expose bounded, versioned queries for
   uptime/ticks, memory availability and process summaries. These values exist
   kernel-side today but have no user-facing interface.
6. **Userland build target.** Produce a static ELF64 image for the terminal and
   its libraries, instead of assembling test images in `kernel/src/user_images.rs`.
   The existing ELF loader accepts static `ET_EXEC` images with W^X segments.
7. **Permission decision.** Privileged commands such as reboot or shutdown need
   an explicit boot-owner capability or service check. The present model gives
   all processes the same rights.
8. **Font and punctuation.** Decide whether to extend the 5x7 font for lowercase
   and punctuation, or add a small scalable/raster font asset. The current
   glyph set is too small for quoted arguments, help output and error messages.
9. **Power and wall time (later).** `date` needs a validated RTC/ACPI wall-clock
   source. `reboot`/`shutdown` need an ACPI PM1/S5 or reset path with a safe
   halt fallback. Neither is required for the first terminal milestone.

## 3. Proposed architecture

The terminal is a normal ring-3 process. The kernel owns mechanisms only.

```text
terminal process (ring 3)
  line editor / session state / history / completion
  tokenizer -> command registry -> built-in handlers
  terminal text model and renderer
        |  versioned syscall ABI (copy-in and copy-out)
kernel mechanisms
  display surface/present or bounded draw
  keyboard driver + input queue/wakeup
  process, memory, read-only system info, permission check
        |
framebuffer (now) / compositor surface (later desktop)
```

### 3.1 Kernel responsibilities

- Own framebuffer geometry, pixel format, bounds and clipping.
- Keep the keyboard IRQ route alive and deliver ordered key events with
  modifiers to the focused process.
- Enforce user-range permissions on every copy-in and copy-out.
- Provide bounded read-only system queries and process lifecycle calls.
- Gate privileged requests (power, future process control) through an explicit
  permission decision. Never expose raw MMIO, physical addresses or device
  registers to the terminal.
- Keep command names, parsing, help text, aliases and UI policy out of kernel
  code.

### 3.2 Terminal core

- **Line editor:** editable input buffer with cursor position, insert/delete,
  Enter submission, Ctrl+C cancellation, Up/Down history movement, Home/End,
  Tab completion and bounded scrolling.
- **Parser:** tokenize on whitespace with single and double quoted arguments and
  escaped quote/backslash characters. Reject unterminated quotes, excessive
  tokens and overlong lines with clear messages. Do not copy POSIX syntax
  blindly; define NOVA's rules in the terminal documentation and tests.
- **Command registry:** a fixed descriptor table so a new command is added as
  data plus a handler, without changing the parser. Each descriptor contains
  the command word, aliases, usage line, short description, argument contract,
  privilege class and handler pointer. Completion and `help` read the same
  table.
- **Argument validation:** per-command minimum/maximum argument counts and
  typed options. Errors state the command, the invalid argument and the usage
  line.
- **Session state:** terminal version/build identity, session identifier,
  capability set, current working context when a file service exists, and a
  bounded in-memory history ring. Environment variables are not assumed.
- **Rendering:** a bounded fixed-grid text model (columns/rows derived from
  framebuffer geometry and glyph cell size) with cursor, scrollback and a
  clear operation. The renderer draws through the kernel display mechanism.
- **Extensibility:** future pipes and redirection are deferred until a stream
  and process-spawn design is justified. Command handlers may later return
  structured output, but the first milestone prints through one terminal API.

### 3.3 Identity

The terminal has its own NOVA name, prompt, help format, error style and
command language. Command names are NOVA's choices, not a promise of POSIX
compatibility. The initial prompt and product name are owner decisions.

## 4. Command evaluation

The suggested command set is evaluated against real interfaces. No command may
claim a capability that has no safe supporting interface.

| Command | Purpose | Can the first MVP do it? | Required supporting interface |
| --- | --- | --- | --- |
| `help` | List commands and usage | Yes, from the registry | None beyond display |
| `clear` | Clear the terminal display | Yes | Display clear/present |
| `version` | Show NOVA version and build information | Yes, compiled into the terminal image | None; build identity must be embedded |
| `about` | Explain NOVA OS | Yes, static text | None |
| `echo` | Print supplied text | Yes | None |
| `history` | Show previous commands | Yes, bounded in-memory history | None |
| `system` | Show system information | After read-only info query | Copy-out, versioned system info |
| `memory` | Show available memory information | After read-only info query | Copy-out, allocator summary |
| `processes` | Show process information | After read-only info query | Copy-out, bounded process snapshot |
| `uptime` | Show uptime | After tick exposure | Continuous timer tick counter, copy-out |
| `date` | Show date and time | Later | Validated RTC/ACPI wall-clock service and timezone policy |
| `reboot` | Request controlled reboot | Later, privileged | ACPI reset path, permission check, halt fallback |
| `shutdown` | Request controlled shutdown | Later, privileged | ACPI S5 path, permission check, halt fallback |

Alias policy, command naming style and the final initial set are owner
questions in section 7. Piping, redirection, background jobs and scripting are
outside the first milestones.

## 5. Keyboard shortcut

**Recommendation:** make **F10** the primary global shortcut to open or focus
the NOVA terminal, with **Ctrl+Alt+T** as an optional configurable alternative
that is enabled by default only if the owner approves it.

- The current PS/2 decoder maps scan code set 1 `0x44` to `KeyCode::F10`, so the
  kernel stack can distinguish F10. The QEMU harness does not test F10 yet; it
  must add an injected F10 check.
- On common laptops, **Fn is handled by keyboard firmware**, not delivered as a
  separate PS/2 key. Depending on the function-row mode or Fn lock, pressing
  F10 may send F10 or a media/hardware key. NOVA cannot detect or synthesize
  Fn. The user instruction must stay conditional:

  > If your keyboard uses the function row for media or hardware controls, hold
  > Fn while pressing F10 to send the F10 key.

  Do not claim that Fn is always required.
- Ctrl+Alt+T is feasible with the current decoder because Ctrl, Alt and T are
  already decoded. Modifier state must be carried with events or read from the
  input layer, and the shortcut must not fire when the terminal is already
  focused unless it is defined as a focus toggle.
- Before a graphical desktop exists, the kernel input layer (or the tiny boot
  launcher/session component) must own the global shortcut and start or focus
  the terminal process. If the initial mode is a full-screen terminal, F10 acts
  as a focus/reopen key and prints a short status hint if the terminal is
  already active.
- After a desktop exists, the desktop input router owns shortcut routing before
  application delivery, as stated in [DESKTOP.md](../desktop/DESKTOP.md). The
  terminal registers as a normal client.
- The shortcut must not depend on a host OS such as Windows, Linux or macOS.
  After boot, NOVA receives keyboard events and applies its own policy.

## 6. Staged implementation plan

The stages are ordered by dependency. Each stage ends with host tests and,
where relevant, QEMU markers and genuine evidence.

| Stage | Scope | Main work | Exit evidence |
| --- | --- | --- | --- |
| 1. Userland prerequisites | Persistent boot-launched process, idle/wait loop, copy-out, userland static ELF build | Extend boot flow and scheduler to keep a ring-3 process alive; add checked `copy_to_user`; bump `SYS_VERSION`; produce a deterministic user ELF image | Host tests for copy-out validation; QEMU shows a ring-3 process stays alive after existing self-tests; faults still contained and frames reclaimed |
| 2. Display and text-input integration | Bounded terminal display, live keyboard, input read/wait, modifiers, F10/Ctrl+Alt+T | Add display present/draw or bounded surface mechanism; keep IRQ1 active; add input queue and blocking read; carry modifiers; add F10 to harness injection; extend font coverage | QEMU markers show a user process draws text and receives injected text/F10/Ctrl+Alt+T events; no raw framebuffer/device exposure |
| 3. Terminal core and parser | User-space terminal crate/module with line buffer, quote-aware tokenizer, registry, argument validation, error format, render loop | Implement in user space with host-testable core separated from syscall/display glue | Host unit tests for parsing, quoting, escaping, limits and errors; QEMU interactive smoke test |
| 4. Built-in NOVA commands | Registry handlers: `help`, `clear`, `version`, `about`, `echo`, `history`; then read-only `system`, `memory`, `processes`, `uptime`; later gated `date`, `reboot`, `shutdown` | Implement first six in MVP; add read-only info queries and power/time only with real interfaces | Host tests plus QEMU marker outputs; unsupported commands return explicit errors rather than fake data |
| 5. Keyboard navigation and history | Cursor/edit keys, Backspace/Delete, Up/Down history, Home/End, Tab completion, scrolling | Extend decoder for missing keys (Home/End/Delete); add editor state; completion reads registry metadata | Host editor and completion tests; QEMU interactive sequence and screenshot |
| 6. Security and permission boundaries | Privilege classes, boot-owner capability or trusted service check, strict bounds | Define command privilege metadata; review new syscalls, display/input paths and copy-out; bound queues and output; reject malformed pointers | Independent security review; negative tests for pointers, caps, unauthorized privileged commands and protected processes |
| 7. Testing and genuine screenshots | Automated terminal coverage and evidence | Add a QEMU terminal scenario, markers and host tests; capture real framebuffer PNG with `core/capture_evidence.py`; record ISO hash/commit | Recorded logs and genuine QEMU screenshot clearly labeled QEMU/OVMF evidence; no fabricated images |
| 8. Future desktop integration | Terminal as a desktop application | Use compositor surface, input router focus, hotkey service, session manager and IPC; add multiple sessions/tabs only if approved | Later desktop milestone; not part of the terminal MVP |

### 6.1 Smallest useful first milestone

The smallest useful first milestone is a **boot-launched, full-screen,
user-space NOVA terminal smoke milestone**:

1. the existing boot self-tests finish and one ring-3 terminal process stays
   alive with the timer and scheduler running;
2. the terminal owns one bounded full-screen text grid through a kernel display
   mechanism and receives keyboard events through a kernel input mechanism;
3. the terminal draws a NOVA prompt, accepts typed lines and supports a
   registry-based parser with `help`, `clear`, `version`, `about`, `echo` and
   `history` (all built into the terminal image);
4. the QEMU suite proves injected input reaches the terminal, command output
   appears, and a genuine framebuffer screenshot records it.

This proves the complete path from kernel mechanisms to a ring-3 terminal
without pretending that files, process listing, memory queries, wall-clock time
or power control exist. Stage 1 and the display/input parts of Stage 2 are the
prerequisite kernel mechanisms inside this milestone.

## 7. Questions for the owner

Implementation must not begin until the essential questions are answered. The
recommendation follows each question.

1. **Initial presentation:** Should the terminal be full-screen immediately
   after boot, or open through another first interface?
   *Recommendation: full-screen terminal immediately after boot for the first
   milestone; add a launcher/desktop entry later.*
2. **Primary shortcut:** Should F10 be the primary shortcut with optional
   Ctrl+Alt+T?
   *Recommendation: yes. F10 is primary, Ctrl+Alt+T is configurable and
   disabled by default until the owner wants it enabled.*
3. **Multiple sessions or tabs:** Should the first design already separate
   session state for multiple terminal sessions/tabs, or start with one?
   *Recommendation: keep one active session in the MVP, but keep session state
   separate from the process and display surface so multiple sessions can be
   added without a parser or command rewrite.*
4. **Essential first commands:** Which commands and system-management features
   are essential? Confirm the suggested set or trim it.
   *Recommendation: `help`, `clear`, `version`, `about`, `echo`, `history` in
   the MVP; `system`, `memory`, `processes`, `uptime` as soon as read-only
   queries and copy-out exist; `date`, `reboot`, `shutdown` later with real
   time/power interfaces and permission checks.*
5. **Command naming style:** Short names, descriptive names, or a mixture, and
   should aliases exist?
   *Recommendation: descriptive one-word names where natural (`help`, `clear`,
   `version`, `about`, `system`, `memory`, `processes`, `uptime`, `date`,
   `history`, `echo`, `reboot`, `shutdown`), with a small explicit alias table
   (for example `ver` for `version`) only for frequently used forms.*
6. **Visual direction:** What colours, prompt style, font policy, cursor and
   layout should the terminal use?
   *Recommendation: high-contrast dark background with NOVA palette accents,
   monospace 5x7-derived grid initially, visible block cursor, and a decision
   on extending the font for lowercase and punctuation before implementation.
   Do not copy another OS terminal's visual identity.*

Additional architectural decisions that need an owner answer:

- **MVP distribution:** All MVP commands built into the terminal ELF, or
  invest first in a disk-backed loader and file ABI for external commands?
  *Recommendation: built-ins in the terminal ELF for the MVP; keep external
  command loading for later after the service/file boundary exists.*
- **Privileged commands:** Defer `reboot`/`shutdown` until ACPI power support
  and a permission boundary exist, or define a boot-owner capability now?
  *Recommendation: defer the commands; add the capability model with the ACPI
  power path rather than granting raw power access to an ordinary process.*
- **Display mechanism:** A kernel-owned full-screen text surface dedicated to
  the terminal, a generic surface API designed for the future compositor, or
  bounded draw/present syscalls?
  *Recommendation: a generic bounded surface/present boundary owned by the
  kernel, with the terminal as its first client; this avoids a second display
  design when the compositor arrives.*
- **Terminal name and prompt identity:** What should the terminal itself be
  called, and what should the prompt show?
  *Recommendation: settle the name and prompt separately from application
  names; use a clear NOVA prompt with a version/build hint and avoid claiming
  POSIX compatibility.*

## 8. Relationship to existing plans

- [Desktop and applications](../desktop/DESKTOP.md) lists the terminal as a
  planned application and defines compositor/input-router layering.
- [Graphics architecture](../graphics/GRAPHICS-ARCHITECTURE.md) records the
  framebuffer-only current state and the surface/compositor direction.
- [Syscall entry and ABI](../syscalls/SYSCALL-ENTRY.md) defines the current
  ten-call ABI that must be extended carefully.
- [PS/2 keyboard input](../input/PS2-KEYBOARD.md) records the decoder, driver,
  self-test and teardown limits.
- [Process model](../processes/PROCESS-MODEL.md) records the process, ELF and
  memory boundaries.
- [Kernel completion report](../reports/KERNEL-COMPLETION-REPORT.md) records
  the approved uniprocessor scope and deferred features.

[Back to top](#nova-os-native-terminal-design-and-implementation-plan)
