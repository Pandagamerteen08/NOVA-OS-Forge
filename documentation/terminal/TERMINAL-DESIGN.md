# NOVA OS Native Terminal Design and Implementation Plan

**Status:** Owner-approved design decisions and staged plan. The MVP Terminal
(full-screen ring-3 process, ten built-in commands, Ctrl+Alt+T focus shortcut)
is implemented, host-tested and QEMU/OVMF-verified as of 2026-12-16. The
read-only `system`, `memory`, `processes` and `uptime` commands are implemented
with ABI `0x0410`; deferred power/time commands (`date`, `reboot`, `shutdown`)
are not implemented. See [TERMINAL-IMPLEMENTATION](TERMINAL-IMPLEMENTATION.md)
for the implemented architecture, ABI, commands, tests and limits.
**Date:** 2026-12-16.
**Scope:** The next user-facing milestone after the approved kernel-foundation
closeout. The terminal is a native user-space application with its own command
language and identity. It is not Bash, PowerShell, Windows CMD, a Linux shell or
a macOS terminal clone.

This report records the baseline capability boundary, the owner-approved
product decisions, the architecture and the staged plan. Sections 1 to 4 and 6
are retained as design history and baseline analysis where they describe the
pre-implementation state; the implemented result is in
[TERMINAL-IMPLEMENTATION](TERMINAL-IMPLEMENTATION.md).

## 1. Historical capability boundary

This section records the baseline capability boundary at design time, before
the Terminal milestone. It is kept as design history; the implemented state is
ABI `0x0410` with 17 syscalls (`0`-`16`), ten registered Terminal commands and
the display, input and read-only information interfaces in
[TERMINAL-IMPLEMENTATION](TERMINAL-IMPLEMENTATION.md). Physical hardware
validation is still outstanding.

The kernel foundation was complete for the approved uniprocessor QEMU profile
(commit `6bc19008116324b8854e82af48b2cd521c7b78e5`, CI run `49692611748`).

**Historical snapshot (2026-12-16 Kernel v1 baseline; superseded by later
milestones).** The table below records what existed before FS-1 and the
pre-desktop runtime work; it is not the current state. See
[TERMINAL-IMPLEMENTATION.md](TERMINAL-IMPLEMENTATION.md) and
[PROJECT-STATUS.md](../../PROJECT-STATUS.md) for persistent services, ABI
`0x0410`, writable storage and the signed disk-backed `.nexe` loader.

| Area | What existed at this snapshot | Limit for a terminal at this snapshot |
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

## 2. Missing prerequisites (historical)

These were the gaps identified before implementation. Prerequisites 1-8 were
closed by the Terminal milestone; prerequisite 9 (`date`, `reboot`, `shutdown`)
remains future work. None required a new kernel architecture outside the
approved scope.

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
| `system` | Show system information | Implemented in ABI `0x0410` via `SYS_SYSTEM_INFO` | Copy-out, versioned system info |
| `memory` | Show available memory information | Implemented in ABI `0x0410` via `SYS_MEMORY_INFO` | Copy-out, aggregate frame/heap summary with availability flags |
| `processes` | Show process information | Implemented in ABI `0x0410` via `SYS_PROCESS_INFO` | Copy-out, bounded four-record process snapshot |
| `uptime` | Show uptime | Implemented in ABI `0x0410` via `SYS_UPTIME_INFO` | Monotonic TSC-based elapsed time with unavailable state |
| `date` | Show date and time | Later | Validated RTC/ACPI wall-clock service and timezone policy |
| `reboot` | Request controlled reboot | Later, privileged | ACPI reset path, permission check, halt fallback |
| `shutdown` | Request controlled shutdown | Later, privileged | ACPI S5 path, permission check, halt fallback |

Alias policy, command naming style and the final initial set are owner
questions in section 7. Piping, redirection, background jobs and scripting are
outside the first milestones.

## 5. Keyboard shortcut

**Owner decision:** **Ctrl+Alt+T** is the primary NOVA-level shortcut to open
or focus Terminal. It is detected through NOVA's own PS/2 keyboard input path
and is independent of any host operating system. F10 is not the primary
shortcut.

- The kernel keyboard IRQ handler tracks Ctrl, Alt and T together and emits a
  single kernel-generated `KEY_SHORTCUT_FOCUS_TERMINAL` (`0x0100`) event. A
  latch suppresses repeated presses from holding or typematic repeat until the
  chord is released.
- Because the MVP has one persistent Terminal process, the shortcut focuses the
existing Terminal, emits no second process, and logs
  `[TERMINAL] Ctrl+Alt+T received; Terminal already focused, single instance retained.`
- The QEMU harness injects `ctrl-alt-t` through the monitor and requires
  exactly one kernel shortcut event, exactly one Terminal acknowledgement, and
  exactly one Terminal launch/PID/prompt.
- After a desktop exists, the desktop input router owns shortcut routing before
  application delivery, as stated in [DESKTOP.md](../desktop/DESKTOP.md). The
  terminal registers as a normal client.

## 6. Staged implementation plan

The stages are ordered by dependency. Each stage ends with host tests and,
where relevant, QEMU markers and genuine evidence. For the current Terminal
milestone, stages 1-4, keyboard/editing/completion, bounded surface/input
ownership and QEMU/security verification are implemented; stage 8 (future
desktop integration) and deferred `date`/`reboot`/`shutdown` work remain future.
The table below is retained as the staged plan.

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

This proved the complete path from kernel mechanisms to a ring-3 terminal
without pretending that files, wall-clock time or power control existed at that
first milestone. The subsequent read-only information milestone now adds
`system`, `memory`, `processes` and `uptime` through ABI `0x0410`; files,
wall-clock time and power control remain absent.

### 6.2 Input-wait behavior (implemented 2026-12-16)

`SYS_KEY_READ` uses scheduler blocking. When the queue is empty, the Terminal
task saves its 22-word frame and `FxSaveArea`, stores a fixed `KeyboardInput`
wait descriptor, becomes `Blocked` and yields the processor. The scheduler runs
another ready task or the dedicated idle stack. The keyboard IRQ only queues
the event and wakes the exact blocked owner PID; the resumed syscall path
revalidates ownership, process and address-space state and the writable
destination, copies one event in scheduler/resume context and pops it only on
success. A copy fault returns `ERROR_FAULT` and keeps the event queued; revoked
ownership returns `ERROR_PERMISSION`. Cleanup of an exiting or faulting task
cancels waits before releasing slots. Bounded QEMU tests cover blocked input
with a survivor task, copy fault, ownership revocation, blocked-frame and
MXCSR rejection, timed sleep, idle scheduling and cleanup of a sleeping
descendant; ABI `0x0410` and the Terminal command set are unchanged.

## 7. Owner-approved decisions (2026-12-16)

The owner approved the following decisions; they replace the original open
questions and are authoritative for implementation.

1. **Identity:** One native **Terminal** application with its own NOVA command
   language and prompt; not Bash, PowerShell, CMD or a POSIX shell clone. No
   desktop icon yet.
2. **Launch:** Terminal starts full-screen immediately after the existing boot
   self-tests complete, as the first persistent ring-3 process. There is no
   command interpreter in the kernel. **(Superseded on 2026-12-17/18:** the
   approved pre-desktop plan (P-01, D-08) requires a neutral session and a
   non-automatic Terminal. Normal boot now shows the neutral session; Ctrl+Alt+T
   requests explicit Terminal launch, and Ctrl+Alt+Q closes Terminal and returns
   to the session. See [PS2-MOUSE](../input/PS2-MOUSE.md).**)
3. **Shortcut:** **Ctrl+Alt+T** is the primary NOVA-level shortcut. It focuses
   the existing single Terminal instance, creates no duplicate, and does not
   depend on the host OS. F10 is not primary.
4. **Sessions:** Exactly one active session in the MVP. Session state is kept
   separate from the parser, registry and renderer so future tabs or sessions
   can be added without rewriting them. Tabs are not implemented.
5. **MVP commands:** `help`, `clear`, `version`, `about`, `echo`, `history`.
   `help` uses the same registry as parsing and Tab completion and lists every
   registered command with description and usage. No fake commands.
6. **Information commands (now implemented):** `system`, `memory`, `processes`
   and `uptime` are registered once real read-only kernel interfaces exist.
   ABI `0x0410` provides syscalls 13-16 for this; commands distinguish
   unavailable information from a real zero.
7. **Deferred commands:** `date`, `reboot`, `shutdown`. Power commands require
   real ACPI support and a permission boundary that ordinary user processes do
   not have.
8. **Parser:** Reusable whitespace tokenizer with single/double quotes,
   escaped quote and backslash rules, invalid/unterminated quote errors,
   argument-count validation, line/token limits, bounded history and no POSIX
   pipes, redirection, scripting or external command loading.
9. **Distribution:** MVP commands are built into the Terminal ELF. External
   disk-backed command loading is deferred until filesystem and executable
   interfaces exist.
10. **Appearance:** High-contrast dark NOVA background, accent colours,
    monospace text grid, conventional vertical insertion caret. Font: Spleen
    8x16 2.3.0 (BSD-2-Clause, Copyright 2018-2026 Frederic Cambus), stored with
    licence and attribution under `assets/fonts/spleen/` and converted by a
    reproducible script to an ASCII 32..126 bitmap glyph table.
11. **Display:** A generic, bounded kernel-owned surface/present interface with
    Terminal as its first client; no terminal-only framebuffer escape hatch and
    no user access to framebuffer memory or device registers. The future
    compositor can reuse the surface boundary.
12. **Input:** Persistent keyboard service with ordered events, modifier
    snapshots, a bounded queue, blocking read with interrupt wake (no busy
    waiting), safe overflow handling and kernel-only device access. No mouse
    claim or pointer support.
13. **Storage/path presentation:** Use NOVA's native drive-letter storage
    convention. Do not add fake filesystem commands, fake current directory or
    Linux path compatibility in the MVP. Keep path presentation separable for a
    possible future Windows-like or Unix/Linux-like preference.

## 8. Relationship to existing plans

- [Desktop and applications](../desktop/DESKTOP.md) lists the terminal as a
  planned application and defines compositor/input-router layering.
- [Graphics architecture](../graphics/GRAPHICS-ARCHITECTURE.md) records the
  framebuffer-only current state and the surface/compositor direction.
- [Syscall entry and ABI](../syscalls/SYSCALL-ENTRY.md) defines the current
  17-call ABI `0x0410` that must be extended carefully.
- [PS/2 keyboard input](../input/PS2-KEYBOARD.md) records the decoder, driver,
  self-test and teardown limits.
- [Process model](../processes/PROCESS-MODEL.md) records the process, ELF and
  memory boundaries.
- [Kernel completion report](../reports/KERNEL-COMPLETION-REPORT.md) records
  the approved uniprocessor scope and deferred features.

[Back to top](#nova-os-native-terminal-design-and-implementation-plan)
