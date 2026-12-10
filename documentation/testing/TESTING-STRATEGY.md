# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.

## Current automated checks

As of 2026-12-10, at commit `9e492e6`:

- Formatting check: available and run.
- Host and freestanding `cargo check`: available and run.
- Host and freestanding Clippy with `-D warnings`: available and run, not in CI.
- Unit tests: 106 in `nova-graphics`, none elsewhere.
- Structure verification: available and run.
- ISO build and QEMU boot test: available and run, not in CI.
- Integration tests, benchmarks, screenshot comparison and fuzzing: do not
  exist.

One graphics test failed once and did not reproduce in 23 later runs. The
suite is therefore not proven deterministic. Status and the open defect are
tracked in [`../../ROADMAP.md`](../../ROADMAP.md) section 21.

## Test layers

- Unit tests for portable logic.
- Integration tests for subsystem boundaries.
- Emulator tests for boot and hardware behavior.
- Fault-injection tests for failure handling.
- Regression tests for previously fixed bugs.
- Physical hardware tests for validated device combinations.

## Storage test priorities

- Capacity conversion and integer overflow.
- GPT and MBR parsing.
- Large disks above 2 TB.
- Filesystem metadata validation.
- Interrupted writes.
- External-device removal.
- Read-only media.
- Recovery behavior.

## Architecture test priorities

Each CPU port must test boot, memory management, exceptions, interrupts,
timers, atomic operations, and context switching on its own target.

## Compatibility test priorities

Record the exact application version, runtime dependencies, hardware,
configuration, and observed result. Do not generalize one successful
application test into full format compatibility.