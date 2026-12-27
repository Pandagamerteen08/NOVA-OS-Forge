# Rust

## Language name

Rust.

## Current status

Implemented and supported. Rust is the primary implementation language for the
NOVA OS kernel, shared crates, user-space Terminal and host-tested libraries.

## Intended role in NOVA

Rust provides the kernel logic, memory and process subsystems, architecture
abstractions, drivers and hardware interfaces, system services, the native
Terminal core and user-space application, and host-testable library crates. It
also carries the unit and integration tests for those components. Inline and
global x86-64 assembly inside Rust covers low-level operations that normal
functions cannot express; see [X86-64-ASSEMBLY.md](X86-64-ASSEMBLY.md).

## Required or optional

Required for the current kernel, workspace crates and user-space build. Rust is
not optional for a standard NOVA build.

## Toolchain and compiler requirements

The workspace uses Rust with Cargo and the repository's pinned toolchain files
(`rust-toolchain.toml` and `rustfmt.toml`). The freestanding target is
`x86_64-unknown-none`. Host tests use the development host's standard Rust test
harness. Formatting and lint checks use `rustfmt` and Clippy. The exact
supported version and components are defined by the repository toolchain
configuration and continuous integration.

## Build integration

Cargo builds the workspace, the host-testable crates and the freestanding
kernel. `.cargo/config.toml` and the linker scripts define the target and link
layout, and the kernel build script builds the static ring-3 user-space images
(Terminal, trusted services, applications and probes) from their sources and
shared crates. Host checks and tests exclude the freestanding
kernel where required; the freestanding check covers the kernel target. No
external package manager or managed runtime is part of the kernel build.

## Runtime requirements

The kernel and freestanding crates use `no_std` where required and have no
managed runtime, garbage collector or dynamic loader. The Terminal is a static
ring-3 ELF64 process built from the same Rust source and talks to the kernel
through the bounded syscall ABI. Host-side Rust tooling uses the normal host
runtime only on the development machine.

## Interoperability with other languages

NOVA uses `#[repr(C)]` records and a stable integer-based syscall interface for
the kernel/user boundary. Inline and global assembly is embedded in Rust source.
There is no linked C or C++ code in a NOVA kernel today; vendored Limine C is
third-party material and is not a NOVA language integration. Any future foreign
function boundary must be narrow, documented and tested.

## Plugin integration

There is no general plugin system or loadable native extension ABI. Rust
plugins are not applicable today.

## Testing and validation

Rust changes are covered by workspace host tests, freestanding target checks,
formatting, all required Clippy configurations, repository verification, and
the eight-test QEMU/OVMF suite (with isolated temporary diagnostic images).
Kernel, syscall, process, Terminal and security
work also has dedicated host and QEMU tests. See the
[testing strategy](../testing/TESTING-STRATEGY.md) and
[language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).

## Current limitations

Rust is implemented, but NOVA is still an experimental pre-1.0 OS. There is no
stable ABI guarantee across releases; the current ABI `0x0410` is versioned and
additive with 52 calls (0-51). There is no stable kernel programming
interface, no dynamic loading
for native applications, no general application runtime, and no SMP support.
Unsafe Rust is limited to documented low-level operations, but no formal proof
or complete memory-safety verification exists.

## Upgrade criteria

Rust is already supported; no status upgrade is required. Expanding Rust's role
(for example a new subsystem, target, or stable ABI) requires the normal owner
approval, a documented design and security boundary, host tests, freestanding
checks, Clippy configuration coverage, and QEMU/OVMF evidence before release
claims are made.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
