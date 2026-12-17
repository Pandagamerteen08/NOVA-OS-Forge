//! Bounded TOML import and export for the settings store.
//!
//! This is a strict, small subset of TOML designed for settings files:
//! tables `[system]`, `[user]`, `[app]`, `[locks]` and `[unknown]`; one
//! `"key" = value` assignment per line; booleans, signed integers, basic
//! quoted strings and string arrays. Unknown tables, duplicate keys,
//! secret-like keys, inline tables, dates, multiline strings, escapes other
//! than `\\`, `\"`, `\n`, `\r` and `\t`, and over-limit input are rejected.
//!
//! Secrets never enter the settings store. Keys whose segments look like
//! passwords, PINs, tokens, keys or recovery data are rejected before parsing
//! the value.

use crate::SettingsError;
use crate::model::{KeyName, Layer, List, Scalar, Text, Value};
use crate::schema::{is_secret_key, validate_key_registered};
use crate::store::SettingsStore;

/// Largest accepted TOML document or export buffer.
pub const MAX_TOML_BYTES: usize = 8192;
/// Largest accepted single line in bytes.
const MAX_LINE_BYTES: usize = 512;
/// Largest number of imported entries, locks and preserved unknowns.
const MAX_IMPORT_ITEMS: usize = crate::MAX_IMPORT_ENTRIES;

/// Result of a transactional TOML import.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImportReport {
    /// Number of assignments applied (entries, locks and preserved unknowns).
    pub applied: u32,
}

struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, len: 0 }
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), SettingsError> {
        if self.len > MAX_TOML_BYTES || bytes.len() > MAX_TOML_BYTES - self.len {
            return Err(SettingsError::Capacity);
        }
        let end = self
            .len
            .checked_add(bytes.len())
            .ok_or(SettingsError::Capacity)?;
        if end > self.out.len() {
            return Err(SettingsError::BufferTooSmall);
        }
        self.out[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    fn byte(&mut self, byte: u8) -> Result<(), SettingsError> {
        self.bytes(&[byte])
    }

    fn display(&mut self, value: i64) -> Result<(), SettingsError> {
        let mut digits = [0u8; 20];
        let mut cursor = digits.len();
        let negative = value < 0;
        let mut magnitude = value.unsigned_abs();
        if magnitude == 0 {
            cursor -= 1;
            digits[cursor] = b'0';
        } else {
            while magnitude > 0 && cursor > 0 {
                cursor -= 1;
                digits[cursor] = b'0' + (magnitude % 10) as u8;
                magnitude /= 10;
            }
        }
        if negative {
            self.byte(b'-')?;
        }
        let start = cursor;
        self.bytes(&digits[start..])
    }

    fn quoted(&mut self, text: &str) -> Result<(), SettingsError> {
        self.byte(b'"')?;
        for &byte in text.as_bytes() {
            match byte {
                b'"' => self.bytes(b"\\\"")?,
                b'\\' => self.bytes(b"\\\\")?,
                _ => self.byte(byte)?,
            }
        }
        self.byte(b'"')
    }

    fn value(&mut self, value: Value) -> Result<(), SettingsError> {
        match value {
            Value::Bool(true) => self.bytes(b"true"),
            Value::Bool(false) => self.bytes(b"false"),
            Value::Integer(integer) => self.display(integer),
            Value::Text(text) => self.quoted(text.as_str()),
            Value::List(list) => {
                self.byte(b'[')?;
                let mut first = true;
                for item in list.as_slice() {
                    if !first {
                        self.bytes(b", ")?;
                    }
                    first = false;
                    match *item {
                        Scalar::Bool(true) => self.bytes(b"true")?,
                        Scalar::Bool(false) => self.bytes(b"false")?,
                        Scalar::Integer(integer) => self.display(integer)?,
                        Scalar::Text(text) => self.quoted(text.as_str())?,
                    }
                }
                self.byte(b']')
            }
        }
    }
}

fn layer_section(layer: Layer) -> Option<&'static str> {
    match layer {
        Layer::SystemPolicy => Some("[system]"),
        Layer::User => Some("[user]"),
        Layer::AppOverride => Some("[app]"),
        Layer::Default => None,
    }
}

/// Exports stored overrides, admin locks and preserved unknown keys as bounded
/// TOML into `out`.
///
/// Returns the number of bytes written. When `out` is too small the function
/// returns [`SettingsError::BufferTooSmall`] and writes nothing observable to
/// the caller. Defaults are not exported; an empty store exports zero bytes.
pub fn export_toml(store: &SettingsStore, out: &mut [u8]) -> Result<usize, SettingsError> {
    if out.len() < MAX_TOML_BYTES {
        // A smaller caller buffer is allowed; writing reports BufferTooSmall
        // only if the document does not fit.
    }
    let mut writer = Writer::new(out);

    for layer in [Layer::SystemPolicy, Layer::User, Layer::AppOverride] {
        let header = layer_section(layer).ok_or(SettingsError::InvalidLayer)?;
        let mut started = false;
        for (key, entry_layer, value) in store.iter_entries() {
            if entry_layer != layer {
                continue;
            }
            if !started {
                writer.bytes(header.as_bytes())?;
                writer.byte(b'\n')?;
                started = true;
            }
            writer.byte(b'"')?;
            writer.bytes(key.as_str().as_bytes())?;
            writer.bytes(b"\" = ")?;
            writer.value(value)?;
            writer.byte(b'\n')?;
        }
        if started {
            writer.byte(b'\n')?;
        }
    }

    let mut locks_started = false;
    for (key, reason) in store.iter_locks() {
        if !locks_started {
            writer.bytes(b"[locks]\n")?;
            locks_started = true;
        }
        writer.byte(b'"')?;
        writer.bytes(key.as_str().as_bytes())?;
        writer.bytes(b"\" = ")?;
        writer.quoted(reason.as_str())?;
        writer.byte(b'\n')?;
    }
    if locks_started {
        writer.byte(b'\n')?;
    }

    let mut unknown_started = false;
    for (key, value) in store.iter_unknown() {
        if !unknown_started {
            writer.bytes(b"[unknown]\n")?;
            unknown_started = true;
        }
        writer.byte(b'"')?;
        writer.bytes(key.as_str().as_bytes())?;
        writer.bytes(b"\" = ")?;
        writer.value(value)?;
        writer.byte(b'\n')?;
    }

    Ok(writer.len)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    System,
    User,
    App,
    Locks,
    Unknown,
}

impl Section {
    fn parse(text: &str) -> Result<Self, SettingsError> {
        match text {
            "system" => Ok(Self::System),
            "user" => Ok(Self::User),
            "app" => Ok(Self::App),
            "locks" => Ok(Self::Locks),
            "unknown" => Ok(Self::Unknown),
            _ => Err(SettingsError::ParseError),
        }
    }

    const fn tag(self) -> u8 {
        match self {
            Self::System => 1,
            Self::User => 2,
            Self::App => 3,
            Self::Locks => 4,
            Self::Unknown => 5,
        }
    }
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some((first, rest)) = bytes.split_first() {
        if *first == b' ' || *first == b'\t' || *first == b'\r' {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((last, rest)) = bytes.split_last() {
        if *last == b' ' || *last == b'\t' || *last == b'\r' {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn parse_string(input: &[u8]) -> Result<Text, SettingsError> {
    if input.len() < 2 || input[0] != b'"' {
        return Err(SettingsError::ParseError);
    }
    let mut out = [0u8; crate::model::MAX_TEXT_BYTES];
    let mut len = 0usize;
    let mut index = 1usize;
    let mut closed = false;
    while index < input.len() {
        let byte = input[index];
        if byte == b'"' {
            if index + 1 != input.len() {
                return Err(SettingsError::ParseError);
            }
            closed = true;
            break;
        }
        if byte == b'\\' {
            index += 1;
            if index >= input.len() {
                return Err(SettingsError::ParseError);
            }
            let escaped = match input[index] {
                b'"' => b'"',
                b'\\' => b'\\',
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                _ => return Err(SettingsError::ParseError),
            };
            if len >= out.len() {
                return Err(SettingsError::Capacity);
            }
            out[len] = escaped;
            len += 1;
            index += 1;
            continue;
        }
        if byte < 0x20 && byte != b'\t' || byte == 0x7f {
            return Err(SettingsError::ParseError);
        }
        if len >= out.len() {
            return Err(SettingsError::Capacity);
        }
        out[len] = byte;
        len += 1;
        index += 1;
    }
    if !closed {
        return Err(SettingsError::ParseError);
    }
    Text::from_bytes(&out[..len])
}

fn parse_list(input: &[u8]) -> Result<Value, SettingsError> {
    if input.len() < 2 || input[0] != b'[' || input[input.len() - 1] != b']' {
        return Err(SettingsError::ParseError);
    }
    let inner = trim_ascii(&input[1..input.len() - 1]);
    let mut items = [Scalar::Bool(false); crate::model::MAX_LIST_ITEMS];
    let mut count = 0usize;
    if inner.is_empty() {
        return Ok(Value::List(List::empty()));
    }
    let mut index = 0usize;
    loop {
        while index < inner.len() && (inner[index] == b' ' || inner[index] == b'\t') {
            index += 1;
        }
        if index >= inner.len() || inner[index] != b'"' {
            return Err(SettingsError::ParseError);
        }
        let start = index;
        index += 1;
        let mut escaped = false;
        let mut closed = false;
        while index < inner.len() {
            let byte = inner[index];
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                closed = true;
                index += 1;
                break;
            }
            index += 1;
        }
        if !closed {
            return Err(SettingsError::ParseError);
        }
        let text = parse_string(&inner[start..index])?;
        if count >= crate::model::MAX_LIST_ITEMS {
            return Err(SettingsError::Capacity);
        }
        items[count] = Scalar::Text(text);
        count += 1;
        while index < inner.len() && (inner[index] == b' ' || inner[index] == b'\t') {
            index += 1;
        }
        if index == inner.len() {
            break;
        }
        if inner[index] != b',' {
            return Err(SettingsError::ParseError);
        }
        index += 1;
        if index == inner.len() {
            return Err(SettingsError::ParseError);
        }
    }
    List::from_slice(&items[..count]).map(Value::List)
}

fn parse_integer(input: &[u8]) -> Result<i64, SettingsError> {
    if input.is_empty() {
        return Err(SettingsError::ParseError);
    }
    let (negative, digits) = if input[0] == b'-' {
        (true, &input[1..])
    } else {
        (false, input)
    };
    if digits.is_empty() {
        return Err(SettingsError::ParseError);
    }
    let mut value: i64 = 0;
    for &byte in digits {
        if !byte.is_ascii_digit() {
            return Err(SettingsError::ParseError);
        }
        let digit = i64::from(byte - b'0');
        value = value
            .checked_mul(10)
            .and_then(|current| current.checked_sub(digit))
            .ok_or(SettingsError::ParseError)?;
    }
    if negative {
        Ok(value)
    } else {
        value.checked_neg().ok_or(SettingsError::ParseError)
    }
}

fn parse_value(input: &[u8]) -> Result<Value, SettingsError> {
    let input = trim_ascii(input);
    if input.is_empty() {
        return Err(SettingsError::ParseError);
    }
    if input == b"true" {
        return Ok(Value::Bool(true));
    }
    if input == b"false" {
        return Ok(Value::Bool(false));
    }
    if input[0] == b'"' {
        return parse_string(input).map(Value::Text);
    }
    if input[0] == b'[' {
        return parse_list(input);
    }
    if input[0] == b'-' || input[0].is_ascii_digit() {
        return parse_integer(input).map(Value::Integer);
    }
    Err(SettingsError::ParseError)
}

fn parse_key(input: &[u8]) -> Result<KeyName, SettingsError> {
    let input = trim_ascii(input);
    let text = if input.len() >= 2 && input[0] == b'"' && input[input.len() - 1] == b'"' {
        let inner = &input[1..input.len() - 1];
        if inner.contains(&b'"') || inner.contains(&b'\\') {
            return Err(SettingsError::ParseError);
        }
        core::str::from_utf8(inner).map_err(|_| SettingsError::ParseError)?
    } else {
        if input.contains(&b'"') || input.contains(&b'\\') {
            return Err(SettingsError::ParseError);
        }
        core::str::from_utf8(input).map_err(|_| SettingsError::ParseError)?
    };
    KeyName::new(text)
}

fn split_assignment(line: &[u8]) -> Result<(&[u8], &[u8]), SettingsError> {
    let mut in_quotes = false;
    let mut escaped = false;
    let mut index = 0usize;
    while index < line.len() {
        let byte = line[index];
        if in_quotes {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_quotes = false;
            }
        } else if byte == b'"' {
            in_quotes = true;
        } else if byte == b'=' {
            let key = trim_ascii(&line[..index]);
            let value = trim_ascii(&line[index + 1..]);
            if key.is_empty() || value.is_empty() {
                return Err(SettingsError::ParseError);
            }
            return Ok((key, value));
        }
        index += 1;
    }
    Err(SettingsError::ParseError)
}

#[derive(Clone, Copy)]
struct Seen {
    section: u8,
    key: KeyName,
}

/// Imports a bounded TOML document into a store transactionally.
///
/// All syntax, validation and permission checks complete on a draft before the
/// committed store changes. Invalid input leaves the store unchanged.
pub fn import_toml(
    store: &mut SettingsStore,
    input: &str,
    admin: bool,
) -> Result<ImportReport, SettingsError> {
    if input.len() > MAX_TOML_BYTES {
        return Err(SettingsError::Capacity);
    }
    if input.as_bytes().contains(&0) {
        return Err(SettingsError::ParseError);
    }
    let mut draft = store.begin_draft()?;
    let mut section: Option<Section> = None;
    let placeholder = KeyName::new("placeholder.key")?;
    let mut seen = [Seen {
        section: 0,
        key: placeholder,
    }; MAX_IMPORT_ITEMS];
    let mut seen_len = 0usize;
    let mut applied = 0u32;

    for raw_line in input.as_bytes().split(|byte| *byte == b'\n') {
        if raw_line.len() > MAX_LINE_BYTES {
            return Err(SettingsError::Capacity);
        }
        let line = trim_ascii(raw_line);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        if line[0] == b'[' {
            if line.len() < 3 || line[line.len() - 1] != b']' {
                return Err(SettingsError::ParseError);
            }
            let name = trim_ascii(&line[1..line.len() - 1]);
            let parsed = core::str::from_utf8(name).map_err(|_| SettingsError::ParseError)?;
            section = Some(Section::parse(parsed)?);
            continue;
        }
        let current = section.ok_or(SettingsError::ParseError)?;
        let (key_bytes, value_bytes) = split_assignment(line)?;
        let key = parse_key(key_bytes)?;
        if is_secret_key(key.as_str()) {
            return Err(SettingsError::SecretRejected);
        }
        if seen[..seen_len]
            .iter()
            .any(|item| item.section == current.tag() && item.key == key)
        {
            return Err(SettingsError::DuplicateKey);
        }
        if seen_len >= MAX_IMPORT_ITEMS {
            return Err(SettingsError::Capacity);
        }
        seen[seen_len] = Seen {
            section: current.tag(),
            key,
        };
        seen_len += 1;

        match current {
            Section::System | Section::User | Section::App => {
                validate_key_registered(key.as_str())?;
                let value = parse_value(value_bytes)?;
                let layer = match current {
                    Section::System => Layer::SystemPolicy,
                    Section::User => Layer::User,
                    Section::App => Layer::AppOverride,
                    _ => return Err(SettingsError::ParseError),
                };
                draft.set(layer, key.as_str(), value, admin)?;
            }
            Section::Locks => {
                let reason = parse_string(value_bytes)?;
                if reason.is_empty() {
                    return Err(SettingsError::InvalidValue);
                }
                draft.lock(admin, key.as_str(), reason.as_str())?;
            }
            Section::Unknown => {
                if validate_key_registered(key.as_str()).is_ok() {
                    return Err(SettingsError::DuplicateKey);
                }
                let value = parse_value(value_bytes)?;
                draft.preserve_unknown_key(key.as_str(), value)?;
            }
        }
        applied = applied.saturating_add(1);
    }

    if applied == 0 {
        return Ok(ImportReport { applied: 0 });
    }
    let preview = store.preview(&draft)?;
    let _ = store.apply_draft(draft, preview)?;
    Ok(ImportReport { applied })
}
