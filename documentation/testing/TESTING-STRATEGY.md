# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.

## Current automated checks

As of 2026-12-11, after the physical-memory milestone:

- Formatting check: available and run.
- Host and freestanding `cargo check`: available and run.
- Host and freestanding Clippy with `-D warnings`: available, run, and in CI.
- Unit tests: 159 in total. 106 are in `nova-graphics` and 53 in
  `nova-memory`. All pass.
- Structure verification: available and run.
- ISO build and QEMU boot test: available and run. Two CI jobs run both, one
  on Windows and one on Linux. The boot test checks the memory-map, frame
  allocator and PCI markers in the serial log.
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

## Continuous integration

The workflow `.github/workflows/rust-check.yml` runs on every push to `main`.
On 2026-12-11 the whole workflow passed at commit `84197ed` (run 71): host
checks on Windows, macOS and Linux, Clippy on both the host and the
freestanding target, the ISO build and QEMU boot on Windows and Linux, and the
advisory FreeBSD tooling check.

A green run is evidence for the commit it ran on, not for later commits.
Re-read the run for the commit you are reviewing.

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
