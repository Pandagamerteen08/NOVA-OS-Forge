//! Bounded supervisor-to-startup message protocol for the ring-3 startup app.
//!
//! Supervisor messages are small UTF-8 lines carried in one IPC payload, up to
//! `MAX_IPC_PAYLOAD_BYTES`. Supported lines:
//!
//! - `PROGRESS:<stage>|<starting|ready|failed|pending>|<detail>`
//! - `READY`
//! - `ERROR:<component>|<cause>`
//! - `CONTINUE`
//! - `MODE:<normal|installer|firstrun|recovery|safe|diagnostic>`
//! - `REDUCED_MOTION`
//!
//! An optional trailing `\r`, `\n` or NUL is ignored. Unknown or malformed
//! lines are reported as [`StartupMessage::Unknown`] and never panic.

/// Number of fixed startup stages shown by the startup experience.
pub const STAGE_COUNT: usize = 5;

/// Fixed display-safe text capacity for one label, detail or error field.
pub const TEXT_CAP: usize = 88;

/// Stable lowercase stage names sent by the supervisor.
pub const STAGE_NAMES: [&str; STAGE_COUNT] = ["storage", "display", "input", "network", "audio"];

/// Human-readable stage labels for the English baseline.
pub const STAGE_LABELS: [&str; STAGE_COUNT] = ["Storage", "Display", "Input", "Network", "Audio"];

/// True when a stage is a required startup dependency.
pub const STAGE_REQUIRED: [bool; STAGE_COUNT] = [true, true, true, false, false];

/// Returns the fixed stage index for a case-insensitive stage name.
pub fn stage_index(name: &str) -> Option<usize> {
    STAGE_NAMES
        .iter()
        .position(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// A bounded, display-safe ASCII text field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Text {
    bytes: [u8; TEXT_CAP],
    len: u8,
}

impl Text {
    /// Empty text.
    pub const fn empty() -> Self {
        Self {
            bytes: [0; TEXT_CAP],
            len: 0,
        }
    }

    /// Replaces the text with a sanitized, bounded copy of `source`.
    ///
    /// Printable ASCII is kept. Other bytes become `?` to keep the English
    /// bitmap renderer safe without allocation. The copy is truncated to
    /// `TEXT_CAP - 1` bytes.
    pub fn set(&mut self, source: &[u8]) {
        let limit = TEXT_CAP - 1;
        let count = source.len().min(limit);
        for (slot, byte) in self.bytes[..count].iter_mut().zip(source.iter()) {
            *slot = if (0x20..=0x7e).contains(byte) {
                *byte
            } else {
                b'?'
            };
        }
        for slot in self.bytes[count..].iter_mut() {
            *slot = 0;
        }
        self.len = count as u8;
    }

    /// Clears the text.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Returns true when no characters are stored.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the stored display-safe bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

/// Parsed progress state for one service stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageProgress {
    Starting,
    Ready,
    Failed,
    Pending,
}

/// One parsed supervisor message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupMessage<'a> {
    Mode(&'a str),
    Progress {
        name: &'a str,
        state: StageProgress,
        detail: &'a str,
    },
    Error {
        component: &'a str,
        cause: &'a str,
    },
    Ready,
    Continue,
    ReducedMotion,
    Unknown,
}

fn trim_line(text: &str) -> &str {
    text.split('\0')
        .next()
        .unwrap_or("")
        .trim_matches(|character: char| {
            character == '\r' || character == '\n' || character == ' ' || character == '\t'
        })
}

fn parse_state(text: &str) -> Option<StageProgress> {
    if text.trim().eq_ignore_ascii_case("starting") {
        Some(StageProgress::Starting)
    } else if text.trim().eq_ignore_ascii_case("ready") {
        Some(StageProgress::Ready)
    } else if text.trim().eq_ignore_ascii_case("failed") {
        Some(StageProgress::Failed)
    } else if text.trim().eq_ignore_ascii_case("pending") {
        Some(StageProgress::Pending)
    } else {
        None
    }
}

/// Parses one supervisor payload. Invalid UTF-8 or malformed syntax is
/// reported as [`StartupMessage::Unknown`].
pub fn parse_message(payload: &[u8]) -> StartupMessage<'_> {
    let Ok(raw) = core::str::from_utf8(payload) else {
        return StartupMessage::Unknown;
    };
    let text = trim_line(raw);

    if text.eq_ignore_ascii_case("READY") {
        return StartupMessage::Ready;
    }
    if text.eq_ignore_ascii_case("CONTINUE") {
        return StartupMessage::Continue;
    }
    if text.eq_ignore_ascii_case("REDUCED_MOTION") {
        return StartupMessage::ReducedMotion;
    }

    if let Some(rest) = text.strip_prefix("MODE:") {
        let mode = rest.trim();
        if !mode.is_empty() && mode.len() <= 16 {
            return StartupMessage::Mode(mode);
        }
        return StartupMessage::Unknown;
    }

    if let Some(rest) = text.strip_prefix("PROGRESS:") {
        let mut parts = rest.splitn(3, '|');
        let name = parts.next().unwrap_or("").trim();
        let state_text = parts.next().unwrap_or("").trim();
        let detail = parts.next().unwrap_or("").trim();
        if name.is_empty() || name.len() > 32 {
            return StartupMessage::Unknown;
        }
        let Some(state) = parse_state(state_text) else {
            return StartupMessage::Unknown;
        };
        if detail.len() > TEXT_CAP * 2 {
            return StartupMessage::Unknown;
        }
        return StartupMessage::Progress {
            name,
            state,
            detail,
        };
    }

    if let Some(rest) = text.strip_prefix("ERROR:") {
        let (component, cause) = match rest.split_once('|') {
            Some((component, cause)) => (component.trim(), cause.trim()),
            None => ("", rest.trim()),
        };
        if component.len() > 64 || cause.len() > TEXT_CAP * 2 {
            return StartupMessage::Unknown;
        }
        return StartupMessage::Error { component, cause };
    }

    StartupMessage::Unknown
}

fn copy_join(left: &mut Text, middle: &str, right: &str) {
    let mut buffer = [0u8; TEXT_CAP];
    let mut length = 0usize;
    for part in [middle.as_bytes(), b": ", right.as_bytes()] {
        for &byte in part {
            if length < buffer.len() {
                buffer[length] = byte;
                length += 1;
            }
        }
    }
    left.set(&buffer[..length]);
}

impl Text {
    /// Builds a bounded status line `"<name>: <detail>"` or `"<name> <state>"`.
    pub fn set_progress(&mut self, name: &str, state: StageProgress, detail: &str) {
        if detail.is_empty() {
            let label = match state {
                StageProgress::Starting => "starting",
                StageProgress::Ready => "ready",
                StageProgress::Failed => "failed",
                StageProgress::Pending => "pending",
            };
            copy_join(self, name, label);
        } else {
            copy_join(self, name, detail);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_messages() {
        assert_eq!(parse_message(b"READY\r\n"), StartupMessage::Ready);
        assert_eq!(parse_message(b"CONTINUE"), StartupMessage::Continue);
        assert_eq!(
            parse_message(b"REDUCED_MOTION"),
            StartupMessage::ReducedMotion
        );
        assert_eq!(
            parse_message(b"MODE:safe"),
            StartupMessage::Mode("safe")
        );
        assert_eq!(
            parse_message(b"PROGRESS:storage|starting|Opening volumes"),
            StartupMessage::Progress {
                name: "storage",
                state: StageProgress::Starting,
                detail: "Opening volumes",
            }
        );
        assert_eq!(
            parse_message(b"ERROR:storage|device did not respond"),
            StartupMessage::Error {
                component: "storage",
                cause: "device did not respond",
            }
        );
        assert_eq!(
            parse_message(b"ERROR:broken cause only"),
            StartupMessage::Error {
                component: "",
                cause: "broken cause only",
            }
        );
    }

    #[test]
    fn malformed_or_unknown_input_is_safe() {
        let bad: [&[u8]; 5] = [
            b"",
            b"HELLO",
            b"PROGRESS:storage|unknown|detail",
            b"PROGRESS:|ready|",
            &[0xff, 0xfe],
        ];
        for payload in bad {
            assert_eq!(parse_message(payload), StartupMessage::Unknown);
        }
        assert_eq!(
            parse_message(b"PROGRESS:storage|ready|detail\0ignored"),
            StartupMessage::Progress {
                name: "storage",
                state: StageProgress::Ready,
                detail: "detail",
            }
        );
        assert_eq!(parse_message(b"READY\0junk"), StartupMessage::Ready);
    }

    #[test]
    fn stage_lookup_is_case_insensitive() {
        assert_eq!(stage_index("storage"), Some(0));
        assert_eq!(stage_index("DISPLAY"), Some(1));
        assert_eq!(stage_index("audio"), Some(4));
        assert_eq!(stage_index("unknown"), None);
        assert_eq!(STAGE_NAMES.len(), STAGE_COUNT);
        assert_eq!(STAGE_LABELS.len(), STAGE_COUNT);
        assert_eq!(STAGE_REQUIRED.len(), STAGE_COUNT);
    }

    #[test]
    fn text_sanitizes_and_truncates() {
        let mut text = Text::empty();
        text.set(b"hello\nworld");
        assert_eq!(text.as_bytes(), b"hello?world");
        let long = [b'x'; TEXT_CAP * 2];
        text.set(&long);
        assert_eq!(text.as_bytes().len(), TEXT_CAP - 1);
        assert!(text.as_bytes().iter().all(|byte| *byte == b'x'));

        let mut status = Text::empty();
        status.set_progress("storage", StageProgress::Ready, "");
        assert_eq!(status.as_bytes(), b"storage: ready");
        status.set_progress("storage", StageProgress::Ready, "Mounted");
        assert_eq!(status.as_bytes(), b"storage: Mounted");
    }
}
