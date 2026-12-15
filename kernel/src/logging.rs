//! Kernel logging sink wired to the bounded `nova-logging` core.
//!
//! This module is the kernel-side owner of the log destination. It implements
//! the `Sink` contract on top of the COM1 serial driver and provides one
//! filtered emission helper. Records are formatted into a fixed inline buffer
//! by `nova-logging`; no allocation or global mutable state is used here.
//!
//! Existing boot diagnostics still call the serial helpers directly. This
//! channel proves the logging core is wired into the real kernel boot path and
//! is the entry point for moving further diagnostics onto the logging API.

use core::fmt;

use nova_logging::{Level, LevelFilter, LogBuffer, Sink, SinkError, write_filtered_record};

/// Inline record buffer size for one kernel log record.
const LOG_BUFFER_BYTES: usize = 160;

/// Most verbose level enabled by the kernel diagnostic channel.
const DIAGNOSTIC_FILTER: LevelFilter = LevelFilter::new(Level::Info);

/// Log sink that writes one complete record to COM1.
struct SerialSink;

impl Sink for SerialSink {
    fn write(&mut self, record: &[u8]) -> Result<(), SinkError> {
        let Ok(text) = core::str::from_utf8(record) else {
            return Err(SinkError::Rejected);
        };

        // Safety: COM1 is initialized before any sink call and the logger is
        // only called from the boot context while serial output is valid.
        unsafe {
            crate::serial::write_line(text);
        }

        Ok(())
    }
}

/// Emits one filtered kernel diagnostic record to COM1.
///
/// Returns `Ok(None)` when the level is filtered out. The caller's arguments
/// are formatted through `nova-logging` into a bounded inline buffer.
pub fn emit(level: Level, args: fmt::Arguments<'_>) -> Result<Option<usize>, SinkError> {
    let mut sink = SerialSink;
    let mut buffer = LogBuffer::<LOG_BUFFER_BYTES>::new();
    write_filtered_record(&mut sink, DIAGNOSTIC_FILTER, level, args, &mut buffer)
}

/// Emits the early boot diagnostic record and verifies the level filter.
///
/// An INFO record must reach COM1 through the sink and a DEBUG record must be
/// filtered out. Returns true only when both behaviors are observed.
pub fn report() -> bool {
    let emitted = emit(
        Level::Info,
        format_args!("[BOOT] Kernel diagnostics channel active."),
    );
    let filtered = emit(
        Level::Debug,
        format_args!("[BOOT] This debug record is filtered."),
    );
    let passed = matches!(emitted, Ok(Some(_))) && matches!(filtered, Ok(None));

    // Safety: COM1 is initialized before this function can run.
    unsafe {
        if passed {
            crate::serial::write_line("[LOG] Kernel logging core active: emitted=1 filtered=1.");
        } else {
            crate::serial::write_line("[LOG] Kernel logging core self-test FAILED.");
        }
    }

    passed
}
