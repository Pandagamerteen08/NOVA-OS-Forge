# Kernel Logging Core

**Status:** The bounded logging core is implemented and host-tested. An early
kernel diagnostic channel is wired to COM1 through the core and verified by
QEMU. Most existing boot messages still use direct serial helpers, so this is
not yet a universal runtime logger.

## 1. Logging core (`nova-logging`)

`crates/logging` is `no_std`, allocation-free and contains no `unsafe`:

- `Level`: `Error`, `Warn`, `Info`, `Debug` with uppercase labels.
- `LevelFilter`: enables the configured level and every more severe level.
- `Sink` trait: one call delivers one complete formatted record; a rejected
  write is not retried.
- `LogBuffer<N>`: fixed inline UTF-8 buffer formatted as `[LEVEL] message`.
  Overlong records are truncated on a UTF-8 character boundary and report
  `truncated()`; formatting never panics or allocates.
- `write_record` formats into the buffer and calls the sink exactly once.
- `write_filtered_record` applies a `LevelFilter` and skips the sink when the
  record is filtered out.

## 2. Kernel wiring (`kernel/src/logging.rs`)

The kernel owns the destination:

- `SerialSink` implements `Sink` by writing each formatted record through the
  initialized COM1 serial driver.
- `emit(level, args)` uses `LogBuffer<160>` and `write_filtered_record` with an
  `Info` threshold.
- `report()` runs during early boot: an `Info` record must reach COM1 and a
  `Debug` record must be filtered out. It prints the channel status marker and
  returns whether both behaviors were observed.

Local QEMU normal-boot output on 2026-12-15:

```text
[INFO] [BOOT] Kernel diagnostics channel active.
[LOG] Kernel logging core active: emitted=1 filtered=1.
```

The first line is produced by `nova-logging::write_filtered_record` and the
`SerialSink`; the second reports the self-check. Both markers are required by
the normal boot manifest for the production normal entry and the normal-prefix
diagnostic checks that use it.

## 3. Tests

- `cargo test -p nova-logging`: 23 passed, covering level ordering and labels,
  filter boundaries, record formatting, truncation on UTF-8 boundaries, sink
  call counts and rejected sinks, empty buffers and error descriptions.
- QEMU normal boot verifies the kernel sink path and filter behavior through
  the two observable serial markers.

## 4. Limits

- Only the early boot diagnostic channel uses the logging core. Existing boot,
  driver, storage, input and scheduler messages still call the serial helpers
  directly; migration is incomplete.
- No global persisted log ring, no runtime log-level control, no per-subsystem
  categories, no timestamps, no buffered asynchronous writer and no lock around
  a shared buffer. `emit` uses a stack-local inline buffer.
- Records are truncated at 160 bytes by the kernel helper without a separate
  truncation indicator on serial.
- Serial output is COM1 only; no framebuffer console, network log sink or file
  log sink exists.
- Application and service runtime logs have a separate owner-approved layout
  and retention policy in
  [APPLICATION-RUNTIME-LOGS](../development/APPLICATION-RUNTIME-LOGS.md). That
  policy is not a live file sink: applications do not yet write persisted
  runtime logs to the NOVA system volume.
- Early logs require the COM1 UART to be initialized; no pre-serial logging.
- Physical hardware was not tested.

## 5. Code

- `crates/logging/src/lib.rs`: levels, filter, buffer, sink contract and tests.
- `kernel/src/logging.rs`: COM1 sink, filtered emission and boot self-check.
- `kernel/src/main.rs`: logging module and early boot call.
- `kernel/Cargo.toml`: `nova-logging` dependency.

[Back to top](#kernel-logging-core)
