#![no_std]

//! Bounded kernel logging core.
//!
//! This crate provides the allocation-free pieces of a kernel logger: a
//! severity level, a level filter, a fixed inline record buffer and a one-call
//! sink contract. It holds no global state and performs no I/O itself. The
//! kernel owns the sink (for example COM1) and the caller owns the buffer.
//!
//! A formatted record has the form `[LEVEL] message`. The level tag is one of
//! `ERROR`, `WARN`, `INFO` or `DEBUG`. If the buffer is too small, the record
//! is truncated on a UTF-8 character boundary and the buffer reports that it
//! was truncated. Formatting never panics and never allocates.

use core::fmt;

/// Historic module name kept for tooling and documentation indexes.
pub const MODULE_NAME: &str = "logging";

/// Severity of one log record.
///
/// Lower numeric values are more severe. A filter configured at a level
/// enables that level and every more severe level.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum Level {
    /// A failure that needs immediate attention.
    Error = 1,
    /// A recoverable problem or unexpected condition.
    Warn = 2,
    /// A normal milestone or state change.
    Info = 3,
    /// Detailed diagnostic information.
    Debug = 4,
}

impl Level {
    /// Returns the short uppercase label used in a record.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }

    /// Returns the numeric severity value.
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

impl fmt::Display for Level {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// Returns whether `record` passes a filter configured at `configured`.
///
/// The configured level is the most verbose record that is enabled. For
/// example, a filter at [`Level::Info`] enables `Error`, `Warn` and `Info` and
/// rejects `Debug`.
pub const fn enabled(configured: Level, record: Level) -> bool {
    record.as_u8() <= configured.as_u8()
}

/// A maximum-verbosity threshold for log records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LevelFilter {
    level: Level,
}

impl LevelFilter {
    /// Creates a filter that enables `level` and every more severe level.
    pub const fn new(level: Level) -> Self {
        Self { level }
    }

    /// Returns the configured threshold.
    pub const fn level(self) -> Level {
        self.level
    }

    /// Returns whether `record` should be emitted.
    pub const fn allows(self, record: Level) -> bool {
        enabled(self.level, record)
    }
}

/// Error returned by a [`Sink`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SinkError {
    /// The sink could not accept the record. The record is not retried.
    Rejected,
}

impl SinkError {
    /// Returns a short diagnostic for the error.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Rejected => "the log sink rejected the record",
        }
    }
}

/// Destination for one complete formatted log record.
///
/// The caller writes one record with exactly one call to [`Sink::write`]. The
/// byte slice is valid UTF-8, contains no NUL byte and may be empty only when
/// the caller formatted into a zero-capacity buffer. The sink must not retain
/// the slice after the call returns.
pub trait Sink {
    /// Writes one complete record.
    fn write(&mut self, record: &[u8]) -> Result<(), SinkError>;
}

impl<S: Sink + ?Sized> Sink for &mut S {
    fn write(&mut self, record: &[u8]) -> Result<(), SinkError> {
        (**self).write(record)
    }
}

/// A fixed-capacity inline buffer for one formatted log record.
///
/// The buffer stores valid UTF-8 only. When a write does not fit, the largest
/// prefix that fits on a character boundary is kept and [`truncated`] returns
/// `true`. Further writes are ignored until [`clear`] is called.
///
/// [`truncated`]: LogBuffer::truncated
/// [`clear`]: LogBuffer::clear
pub struct LogBuffer<const N: usize> {
    bytes: [u8; N],
    len: usize,
    truncated: bool,
}

impl<const N: usize> LogBuffer<N> {
    /// Creates an empty buffer.
    pub const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
            truncated: false,
        }
    }

    /// Clears the buffer and its truncation flag.
    pub fn clear(&mut self) {
        self.len = 0;
        self.truncated = false;
    }

    /// Returns the number of stored bytes.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns whether the buffer holds no bytes.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns whether any bytes of the record were dropped.
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// Returns the stored bytes. They are always valid UTF-8.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// Returns the stored record as text. They are always valid UTF-8.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }

    /// Formats one `[LEVEL] message` record into the buffer.
    ///
    /// The buffer is cleared first. Returns `true` when the whole record fit
    /// and `false` when it was truncated.
    pub fn write_record(&mut self, level: Level, args: fmt::Arguments<'_>) -> bool {
        self.clear();

        // The custom `fmt::Write` implementation never returns an error.
        let _ = fmt::Write::write_fmt(self, format_args!("[{}] {}", level.label(), args));

        !self.truncated
    }

    /// Creates a buffer holding one formatted record.
    pub fn format_record(level: Level, args: fmt::Arguments<'_>) -> Self {
        let mut buffer = Self::new();
        buffer.write_record(level, args);
        buffer
    }

    /// Appends one string fragment, keeping only complete characters.
    fn append(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }

        if self.truncated {
            return;
        }

        let remaining = N - self.len;

        if text.len() <= remaining {
            let end = self.len + text.len();
            self.bytes[self.len..end].copy_from_slice(text.as_bytes());
            self.len = end;
            return;
        }

        self.truncated = true;

        let mut accepted = 0;

        for character in text.chars() {
            let width = character.len_utf8();

            if width > remaining - accepted {
                break;
            }

            accepted += width;
        }

        let end = self.len + accepted;
        self.bytes[self.len..end].copy_from_slice(&text.as_bytes()[..accepted]);
        self.len = end;
    }
}

impl<const N: usize> Default for LogBuffer<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Write for LogBuffer<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.append(text);
        Ok(())
    }
}

/// Formats one record into `buffer` and writes it to `sink` with one call.
///
/// Returns the number of bytes written. The sink always receives exactly one
/// call for this helper, even when the buffer has zero capacity and the slice
/// is empty.
pub fn write_record<S: Sink + ?Sized, const N: usize>(
    sink: &mut S,
    level: Level,
    args: fmt::Arguments<'_>,
    buffer: &mut LogBuffer<N>,
) -> Result<usize, SinkError> {
    buffer.write_record(level, args);
    let bytes = buffer.as_bytes();
    sink.write(bytes)?;
    Ok(bytes.len())
}

/// Formats one filtered record and writes it only when the filter allows it.
///
/// Returns `Ok(None)` when the level is filtered out and the sink is not
/// called. Otherwise returns `Ok(Some(bytes))` after one sink call.
pub fn write_filtered_record<S: Sink + ?Sized, const N: usize>(
    sink: &mut S,
    filter: LevelFilter,
    level: Level,
    args: fmt::Arguments<'_>,
    buffer: &mut LogBuffer<N>,
) -> Result<Option<usize>, SinkError> {
    if !filter.allows(level) {
        buffer.clear();
        return Ok(None);
    }

    write_record(sink, level, args, buffer).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct RecordingSink {
        calls: usize,
        length: usize,
        bytes: [u8; 64],
        reject: bool,
    }

    impl RecordingSink {
        const fn new() -> Self {
            Self {
                calls: 0,
                length: 0,
                bytes: [0; 64],
                reject: false,
            }
        }

        const fn rejecting() -> Self {
            Self {
                calls: 0,
                length: 0,
                bytes: [0; 64],
                reject: true,
            }
        }

        fn text(&self) -> &str {
            core::str::from_utf8(&self.bytes[..self.length]).unwrap_or("")
        }
    }

    impl Sink for RecordingSink {
        fn write(&mut self, record: &[u8]) -> Result<(), SinkError> {
            self.calls += 1;

            if self.reject {
                return Err(SinkError::Rejected);
            }

            let count = record.len().min(self.bytes.len());
            self.bytes[..count].copy_from_slice(&record[..count]);
            self.length = count;
            Ok(())
        }
    }

    #[test]
    fn level_labels_are_short_and_uppercase() {
        assert_eq!(Level::Error.label(), "ERROR");
        assert_eq!(Level::Warn.label(), "WARN");
        assert_eq!(Level::Info.label(), "INFO");
        assert_eq!(Level::Debug.label(), "DEBUG");
        let displayed =
            LogBuffer::<16>::format_record(Level::Info, format_args!("{}", Level::Info));
        assert_eq!(displayed.as_str(), "[INFO] INFO");
    }

    #[test]
    fn level_order_places_error_first() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
        assert_eq!(Level::Error.as_u8(), 1);
        assert_eq!(Level::Debug.as_u8(), 4);
    }

    #[test]
    fn filter_enables_the_configured_level_and_more_severe() {
        assert!(enabled(Level::Info, Level::Error));
        assert!(enabled(Level::Info, Level::Warn));
        assert!(enabled(Level::Info, Level::Info));
        assert!(!enabled(Level::Info, Level::Debug));
        assert!(enabled(Level::Debug, Level::Debug));
        assert!(enabled(Level::Error, Level::Error));
        assert!(!enabled(Level::Error, Level::Warn));
    }

    #[test]
    fn level_filter_wraps_the_enabled_rule() {
        let filter = LevelFilter::new(Level::Warn);
        assert_eq!(filter.level(), Level::Warn);
        assert!(filter.allows(Level::Error));
        assert!(filter.allows(Level::Warn));
        assert!(!filter.allows(Level::Info));
        assert!(!filter.allows(Level::Debug));
    }

    #[test]
    fn formats_a_level_tag_and_message() {
        let record = LogBuffer::<32>::format_record(Level::Info, format_args!("boot complete"));
        assert_eq!(record.as_str(), "[INFO] boot complete");
        assert_eq!(record.len(), 20);
        assert!(!record.truncated());
        assert!(!record.is_empty());
    }

    #[test]
    fn formats_strings_and_numbers() {
        let name = "ata";
        let count = 42u32;
        let record =
            LogBuffer::<48>::format_record(Level::Warn, format_args!("{name}: {count} sectors"));
        assert_eq!(record.as_str(), "[WARN] ata: 42 sectors");
        assert!(!record.truncated());
    }

    #[test]
    fn formats_debug_values() {
        let pair = (7u8, "ok");
        let record = LogBuffer::<32>::format_record(Level::Debug, format_args!("{pair:?}"));
        assert_eq!(record.as_str(), "[DEBUG] (7, \"ok\")");
        assert!(!record.truncated());
    }

    #[test]
    fn empty_message_still_has_a_tag() {
        let record = LogBuffer::<16>::format_record(Level::Error, format_args!(""));
        assert_eq!(record.as_str(), "[ERROR] ");
        assert_eq!(record.len(), 8);
        assert!(!record.truncated());
    }

    #[test]
    fn exact_capacity_is_not_truncated() {
        let record = LogBuffer::<12>::format_record(Level::Info, format_args!("hello"));
        assert_eq!(record.as_str(), "[INFO] hello");
        assert_eq!(record.len(), 12);
        assert!(!record.truncated());
    }

    #[test]
    fn ascii_truncation_keeps_the_prefix() {
        let record = LogBuffer::<12>::format_record(Level::Info, format_args!("hello world"));
        assert_eq!(record.as_str(), "[INFO] hello");
        assert_eq!(record.len(), 12);
        assert!(record.truncated());
    }

    #[test]
    fn multi_byte_character_is_not_split() {
        let record = LogBuffer::<8>::format_record(Level::Info, format_args!("é"));
        assert_eq!(record.as_str(), "[INFO] ");
        assert_eq!(record.len(), 7);
        assert!(record.truncated());
        assert!(core::str::from_utf8(record.as_bytes()).is_ok());
    }

    #[test]
    fn multi_byte_character_fits_at_the_boundary() {
        let record = LogBuffer::<9>::format_record(Level::Info, format_args!("é"));
        assert_eq!(record.as_str(), "[INFO] é");
        assert_eq!(record.len(), 9);
        assert!(!record.truncated());
    }

    #[test]
    fn truncation_stops_before_a_partial_character() {
        let record = LogBuffer::<9>::format_record(Level::Info, format_args!("aé"));
        assert_eq!(record.as_str(), "[INFO] a");
        assert_eq!(record.len(), 8);
        assert!(record.truncated());
        assert!(core::str::from_utf8(record.as_bytes()).is_ok());
    }

    #[test]
    fn zero_capacity_buffer_is_safe() {
        let record = LogBuffer::<0>::format_record(Level::Warn, format_args!("message"));
        assert!(record.is_empty());
        assert_eq!(record.len(), 0);
        assert!(record.truncated());
        assert_eq!(record.as_str(), "");
    }

    fn small_buffer_record<const N: usize>() -> LogBuffer<N> {
        let record = LogBuffer::<N>::format_record(Level::Info, format_args!("abcdefgh"));
        assert!(record.len() <= N);
        assert!(record.truncated());
        assert!(core::str::from_utf8(record.as_bytes()).is_ok());
        record
    }

    #[test]
    fn very_small_buffers_never_panic() {
        assert_eq!(small_buffer_record::<1>().as_str(), "[");
        assert_eq!(small_buffer_record::<2>().as_str(), "[I");
        assert_eq!(small_buffer_record::<3>().as_str(), "[IN");
        assert_eq!(small_buffer_record::<4>().as_str(), "[INF");
        assert_eq!(small_buffer_record::<5>().as_str(), "[INFO");
        assert_eq!(small_buffer_record::<6>().as_str(), "[INFO]");
        assert_eq!(small_buffer_record::<7>().as_str(), "[INFO] ");
        assert_eq!(small_buffer_record::<8>().as_str(), "[INFO] a");
    }

    #[test]
    fn oversized_message_is_truncated_without_panic() {
        let message =
            "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ repeated text";
        let record = LogBuffer::<24>::format_record(Level::Error, format_args!("{message}"));
        assert_eq!(record.len(), 24);
        assert!(record.truncated());
        assert!(record.as_str().starts_with("[ERROR] "));
        assert!(core::str::from_utf8(record.as_bytes()).is_ok());
    }

    #[test]
    fn clear_resets_the_buffer_and_the_flag() {
        let mut record = LogBuffer::<8>::format_record(Level::Info, format_args!("long message"));
        assert!(record.truncated());
        record.clear();
        assert!(record.is_empty());
        assert!(!record.truncated());
        assert_eq!(record.as_str(), "");
        assert!(record.write_record(Level::Info, format_args!("x")));
        assert_eq!(record.as_str(), "[INFO] x");
    }

    #[test]
    fn sink_receives_the_record_in_one_call() {
        let mut sink = RecordingSink::new();
        let mut buffer = LogBuffer::<32>::new();
        let written = write_record(&mut sink, Level::Info, format_args!("hello"), &mut buffer)
            .expect("the recording sink accepts records");

        assert_eq!(written, 12);
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.text(), "[INFO] hello");
    }

    #[test]
    fn sink_receives_an_empty_slice_for_a_zero_capacity_buffer() {
        let mut sink = RecordingSink::new();
        let mut buffer = LogBuffer::<0>::new();
        let written = write_record(&mut sink, Level::Info, format_args!("hidden"), &mut buffer)
            .expect("the recording sink accepts empty slices");

        assert_eq!(written, 0);
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.text(), "");
    }

    #[test]
    fn sink_error_is_propagated() {
        let mut sink = RecordingSink::rejecting();
        let mut buffer = LogBuffer::<32>::new();
        let error = write_record(&mut sink, Level::Error, format_args!("boom"), &mut buffer)
            .expect_err("the rejecting sink must fail");

        assert_eq!(error, SinkError::Rejected);
        assert_eq!(error.description(), "the log sink rejected the record");
        assert_eq!(sink.calls, 1);
    }

    #[test]
    fn filtered_record_is_not_sent_when_disabled() {
        let mut sink = RecordingSink::new();
        let mut buffer = LogBuffer::<32>::new();
        let filter = LevelFilter::new(Level::Warn);
        let result = write_filtered_record(
            &mut sink,
            filter,
            Level::Debug,
            format_args!("noise"),
            &mut buffer,
        )
        .expect("filtering does not fail");

        assert_eq!(result, None);
        assert_eq!(sink.calls, 0);
        assert!(buffer.is_empty());
    }

    #[test]
    fn filtered_record_is_sent_when_enabled() {
        let mut sink = RecordingSink::new();
        let mut buffer = LogBuffer::<32>::new();
        let filter = LevelFilter::new(Level::Warn);
        let result = write_filtered_record(
            &mut sink,
            filter,
            Level::Warn,
            format_args!("careful"),
            &mut buffer,
        )
        .expect("recording does not fail");

        assert_eq!(result, Some(14));
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.text(), "[WARN] careful");
    }

    #[test]
    fn mutable_reference_sink_forwards_to_the_inner_sink() {
        let mut inner = RecordingSink::new();
        let mut buffer = LogBuffer::<32>::new();
        let mut forward = &mut inner;
        write_record(&mut forward, Level::Info, format_args!("x"), &mut buffer)
            .expect("the forwarding sink accepts the record");
        assert_eq!(inner.calls, 1);
        assert_eq!(inner.text(), "[INFO] x");
    }
}
