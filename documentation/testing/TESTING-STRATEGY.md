# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.

## Current automated checks

As of 2026-12-10, after the V0 and K1 milestones:

- Formatting check: available and run.
- Host and freestanding `cargo check`: available and run.
- Host and freestanding Clippy with `-D warnings`: available, run, and in CI.
- Unit tests: 106 in `nova-graphics` and 31 in `nova-memory`, all pass.
- Structure verification: available and run.
- ISO build and QEMU boot test: available and run. A separate CI job runs
  both. The job has not yet run on GitHub.
- Integration tests, benchmarks, screenshot comparison and fuzzing: do not
  exist.

### The previously intermittent graphics failure

Root cause found and fixed on 2026-12-10. It was **not** a rasterizer defect.
`centred_text_reports_measured_size` bound its framebuffer vector to `_`,
which drops the vector immediately, and then drew through the display's raw
pointer. The write went into freed heap memory and corrupted the test heap;
the corrupted 16x16 buffer later produced the impossible count of 59 painted
pixels in `clips_line_crossing_boundaries`.

Evidence: the test binary crashed with `STATUS_HEAP_CORRUPTION` in 41 of 300
runs, and the Windows debug heap reported "Free Heap block modified after it
was freed". Individual tests never failed, which hid the cause.

Fix: keep the storage alive for every test display and assert that drawing
lands in the live buffer. After the fix, 400 consecutive runs passed (300 with
default threads, 100 with two threads). Rule: no test may drop a buffer while
a display still points at it, and a flaky test blocks a merge.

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
