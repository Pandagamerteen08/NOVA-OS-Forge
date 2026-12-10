# NOVA OS Application Architecture

**Status:** Proposal for owner review. No application code exists.
**Date:** 2026-12-10

This document proposes how NOVA OS applications are built, packaged, launched,
permissioned and updated. It does not name the applications and does not choose
final branding.

Related decisions: D-042 (independent names), D-043 (names unsettled), D-044
(native formats are proposals), D-045 (language ecosystem needs), D-046 to
D-048 (store and publishing).

---

## 1. Principles

1. An application is a process. It does not run inside the shell or the kernel.
2. An application gets what it declares, and nothing else.
3. An application can be written in any supported language, but every
   application speaks the same ABI.
4. Installing, running and removing an application are reversible operations.
5. A failed application must not take the desktop with it.

---

## 2. Naming

- Official applications use independent names. A mandatory "NOVA" prefix is
  not used (D-042).
- Current names are working examples only (D-043). Nothing is renamed in this
  document.
- Package identifiers are separate from display names: a reverse-domain style
  identifier such as `org.example.editor` stays stable if the display name
  changes.
- Reserved names: nothing is reserved yet. A future store policy will define
  which identifiers are protected.

---

## 3. Application model

### Unit of execution

- One process per application instance.
- A window belongs to a process. If the process dies, its windows close.
- Background work uses a helper process, not a thread in the shell.

### Unit of distribution

- A package contains one or more applications, their resources, and a
  manifest.
- A package has a version, a publisher identity, a signature and a permission
  list.

### Unit of identity

- A publisher identity (a key or certificate).
- A package identifier (immutable string).
- A version (ordered, comparable).
- Display name, icon and description (mutable, localized).

---

## 4. Runtime and ABI

| Layer | Proposal |
| --- | --- |
| Native executable format | `.nexe` - **proposal, not a specification** |
| Native library format | `.nlib` - proposal |
| Driver package | `.ndrv` - proposal |
| Application package | `.npkg` - proposal |
| Calling convention | System V AMD64 ABI for the first implementation |
| System interface | A versioned syscall table, plus user-space libraries |
| Stable ABI boundary | A C ABI layer, so C, C++, Rust and others can call it |
| Managed runtimes | User-space only, behind the same ABI |

Nothing here is final. Adopting a format before the ABI stabilises creates
compatibility debt for every application written against it. See decision A-7.

### Language support

| Language | How it runs | Requirement |
| --- | --- | --- |
| Rust | Compiled, `no_std` or std-like library | A NOVA target and standard library subset |
| C | Compiled | A C library and headers |
| C++ | Compiled | A C++ runtime |
| C# | Managed runtime | Runtime, garbage collector, sandbox |
| Lua | Embedded interpreter | Sandbox and a permission boundary |
| Python | Runtime | A port and a standard library subset |
| JavaScript/TypeScript | Engine | A browser or a standalone engine |
| WebAssembly | Runtime | A sandboxed WASM runtime |

No application language is granted kernel access. A managed runtime never runs
in kernel space.

---

## 5. Lifecycle

```text
installed -> launched -> running -> exited
                 |          |
                 |          +-> crashed (reported, restartable)
                 +-> denied (permission or signature failure)
```

Rules:

- Launch checks the signature, the manifest and the permission set before the
  process starts.
- A denied launch produces a message the user can act on, not a silent failure.
- A crash is recorded with a reason code and, if available, a backtrace stored
  locally.
- Exit codes are preserved and visible to the launcher.
- The system never kills a protected process to make room.

---

## 6. Permissions

The permission set is declared in the manifest and shown at install time.

| Permission class | Example | Default |
| --- | --- | --- |
| Files | Read or write a folder the user picks | Denied |
| Files | Read the user's documents folder | Ask |
| Network | Outbound connection | Ask |
| Devices | Camera, microphone, USB | Ask, per device |
| Display | Full-screen capture | Denied |
| System | Start at login, background service | Denied |
| Clipboard | Read or write | Ask |

Rules:

- Least privilege by default.
- A permission the application did not declare cannot be granted at runtime
  without the user's explicit action.
- Permissions are per user, not per machine.
- Revoking a permission takes effect without reinstalling.
- A permission prompt states what, why and for how long.

---

## 7. Packaging

A package (`.npkg`, proposal) contains:

```text
manifest.toml        identifier, version, publisher, permissions, entry points
signature            publisher signature over the content
bin/                 executables and libraries
resources/           icons, themes, translations
```

Rules:

- The manifest is TOML. It is configuration, not code.
- The signature covers the manifest and every payload file.
- Installation is atomic: either the whole package lands or none of it does.
- Uninstall removes the package and its private data, and offers to keep user
  documents.
- Updates keep the previous version until the new one has started once.

---

## 8. Required services

An application ecosystem cannot exist without these services. Each is a
prerequisite, in dependency order.

| # | Service | Why an application needs it |
| --- | --- | --- |
| 1 | Process and memory model | To run at all |
| 2 | System call interface, versioned | To ask the kernel for anything |
| 3 | IPC (message passing and shared memory) | To talk to the compositor and services |
| 4 | Filesystem with permissions | To store and load data |
| 5 | Settings and configuration store | To remember preferences |
| 6 | Windowing protocol | To show a window and receive input |
| 7 | Notification service | To tell the user something happened |
| 8 | Clipboard and drag and drop | Basic expected behaviour |
| 9 | Application loader and signature check | To start a trusted application |
| 10 | Package manager and store | To install and update |
| 11 | Crash reporting and logs | To diagnose a failure |
| 12 | Sandbox enforcement | To keep a bad application contained |

Services 1 to 5 are kernel and core-service work. Services 6 to 8 belong to the
desktop. Services 9 to 12 belong to the application framework.

---

## 9. Developer experience

Before third-party developers can be useful, the project needs:

- A documented, stable system call and library interface.
- A working native target for at least Rust and C.
- A sample application and a template.
- A debugger path and readable crash reports.
- A local package build and install command.
- Documentation that does not require reading the kernel source.

An SDK that ships before the ABI is stable trains developers to write code that
will break. The SDK should lag the ABI by one release, not lead it.

---

## 10. Store and publishing

| Item | Proposal |
| --- | --- |
| Repositories | Multiple public and private repositories |
| Sources | Official, verified third-party, community, private, external |
| Publishing cost | Free (D-048) |
| Public third-party publishing | Deferred until 1.0 or owner readiness (D-047) |
| Review | Signature check always; human review only for the official repository |
| Removal | A removed package stays installed but stops receiving updates |

---

## 11. Risks

| Risk | Effect | Mitigation |
| --- | --- | --- |
| Final format chosen too early | Every application becomes legacy | Keep `.nexe` a proposal until the ABI is stable |
| Permissions bolted on later | Retrofit across every API | Design the syscall table with permissions from the start |
| Sandbox as a filter, not a boundary | A bug becomes a full compromise | Enforce in the kernel, not in a library |
| No stable C ABI | Only Rust applications are practical | Publish the C ABI early |
| Store before the toolchain | An empty store with broken packages | Store last |
| Managed runtime trusted too much | Kernel-adjacent crashes | Runtime stays in user space |

---

## 12. Build order

| Phase | Work | Exit criterion |
| --- | --- | --- |
| A1 | Minimal native application, statically linked | Prints to a serial or console channel and exits with a code |
| A2 | System call table, versioned | One call per class, each permission-checked |
| A3 | Main library: file, time, memory | The sample application uses it |
| A4 | Manifest and package format | A package installs and launches from a local file |
| A5 | Windowing client library | The sample application opens a window and draws |
| A6 | Signature and permission check | An unsigned or over-privileged package is refused |
| A7 | Package manager | Install, update, remove, rollback |
| A8 | SDK and templates | A new developer builds a working application from the docs |
| A9 | Store | Publishing, review and updates for one repository |

A1 to A3 are application-framework milestones. A5 needs the desktop. A9 is the
last thing built.

---

## 13. What this document does not decide

- Final application names.
- Whether `.nexe`, `.nlib`, `.ndrv` or `.npkg` are adopted.
- The package signature scheme or certificate authority.
- The exact permission list.
- The widget toolkit.
- Whether a store is separate from the system settings.

Each needs an owner decision before implementation.
