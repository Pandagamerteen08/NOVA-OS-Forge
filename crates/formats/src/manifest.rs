//! Small strict manifest parser for NOVA format schemas.
//!
//! Supported subset of TOML syntax:
//! - comments beginning with `#` outside strings;
//! - `key = "string"`, unsigned integer, `true`/`false`, and single-line arrays
//!   of quoted strings;
//! - `[section]` single tables and repeated `[[section]]` array tables.
//!
//! Escape sequences and multi-line strings are rejected so every parsed slice
//! points directly into the original input. Unknown keys are checked by the
//! format-specific validators, not silently accepted.

use crate::FormatError;

/// Hard limit on parsed entries in one manifest.
pub const MAX_MANIFEST_ENTRIES: usize = 128;
/// Hard limit on distinct section names in one manifest.
pub const MAX_MANIFEST_SECTIONS: usize = 32;
/// Maximum section name length.
pub const MAX_SECTION_LEN: usize = 24;
/// Maximum key name length.
pub const MAX_KEY_LEN: usize = 32;
/// Maximum single string value length.
pub const MAX_STRING_LEN: usize = 256;
/// Maximum array elements returned by [`parse_string_array`].
pub const MAX_ARRAY_ITEMS: usize = 32;

/// A parsed scalar or inline-array value. Array values keep the raw inner text
/// so parsing remains allocation-free; use [`parse_string_array`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManifestValue<'a> {
    /// Quoted string without escape sequences.
    String(&'a str),
    /// Unsigned integer.
    Integer(u64),
    /// Boolean.
    Bool(bool),
    /// Raw contents of a single-line array of strings.
    Array(&'a str),
}

impl<'a> ManifestValue<'a> {
    /// Returns the string when this value is a string.
    pub const fn as_str(self) -> Option<&'a str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the integer when this value is an integer.
    pub const fn as_u64(self) -> Option<u64> {
        match self {
            Self::Integer(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the boolean when this value is a boolean.
    pub const fn as_bool(self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }
}

/// One parsed manifest entry. `occurrence` identifies an array-table instance
/// (`[[files]]` uses 0, 1, 2, ...) or is zero for a normal table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManifestEntry<'a> {
    pub section: &'a str,
    pub occurrence: u16,
    pub key: &'a str,
    pub value: ManifestValue<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SectionState<'a> {
    name: &'a str,
    occurrences: u16,
    single_seen: bool,
}

/// Bounded parsed manifest.
#[derive(Clone, Copy, Debug)]
pub struct Manifest<'a> {
    entries: [Option<ManifestEntry<'a>>; MAX_MANIFEST_ENTRIES],
    len: usize,
    sections: [Option<SectionState<'a>>; MAX_MANIFEST_SECTIONS],
    section_len: usize,
}

impl<'a> Manifest<'a> {
    const fn empty() -> Self {
        Self {
            entries: [None; MAX_MANIFEST_ENTRIES],
            len: 0,
            sections: [None; MAX_MANIFEST_SECTIONS],
            section_len: 0,
        }
    }

    /// Returns the number of parsed entries.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no entries were parsed.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the first value for `(section, key)`. Root entries use `""`.
    pub fn get(&self, section: &str, key: &str) -> Option<ManifestValue<'a>> {
        self.get_in(section, 0, key)
    }

    /// Returns the value for a specific table occurrence.
    pub fn get_in(&self, section: &str, occurrence: u16, key: &str) -> Option<ManifestValue<'a>> {
        for entry in self.entries.iter().flatten() {
            if entry.section == section && entry.occurrence == occurrence && entry.key == key {
                return Some(entry.value);
            }
        }
        None
    }

    /// Returns the number of occurrences recorded for a section.
    pub fn section_occurrences(&self, section: &str) -> usize {
        if section.is_empty() {
            return 1;
        }
        for state in self.sections.iter().flatten() {
            if state.name == section {
                return usize::from(state.occurrences);
            }
        }
        0
    }

    /// Iterates over all parsed entries.
    pub fn entries(&self) -> impl Iterator<Item = &ManifestEntry<'a>> {
        self.entries.iter().flatten()
    }

    /// Requires a string field.
    pub fn require_string(&self, section: &str, key: &str) -> Result<&'a str, FormatError> {
        match self.get(section, key) {
            Some(ManifestValue::String(value)) => Ok(value),
            Some(_) => Err(FormatError::InvalidField),
            None => Err(FormatError::MissingField),
        }
    }

    /// Requires a string field in a specific table occurrence.
    pub fn require_string_in(
        &self,
        section: &str,
        occurrence: u16,
        key: &str,
    ) -> Result<&'a str, FormatError> {
        match self.get_in(section, occurrence, key) {
            Some(ManifestValue::String(value)) => Ok(value),
            Some(_) => Err(FormatError::InvalidField),
            None => Err(FormatError::MissingField),
        }
    }

    /// Requires an integer field.
    pub fn require_u64(&self, section: &str, key: &str) -> Result<u64, FormatError> {
        match self.get(section, key) {
            Some(ManifestValue::Integer(value)) => Ok(value),
            Some(_) => Err(FormatError::InvalidField),
            None => Err(FormatError::MissingField),
        }
    }

    /// Requires a boolean field.
    pub fn require_bool(&self, section: &str, key: &str) -> Result<bool, FormatError> {
        match self.get(section, key) {
            Some(ManifestValue::Bool(value)) => Ok(value),
            Some(_) => Err(FormatError::InvalidField),
            None => Err(FormatError::MissingField),
        }
    }

    /// Parses an optional string-array field into a caller-provided buffer.
    /// Returns zero items when the field is absent.
    pub fn string_array_into(
        &self,
        section: &str,
        key: &str,
        out: &mut [&'a str],
    ) -> Result<usize, FormatError> {
        match self.get(section, key) {
            None => Ok(0),
            Some(ManifestValue::Array(raw)) => parse_string_array(raw, out),
            Some(_) => Err(FormatError::InvalidField),
        }
    }

    /// Rejects every entry whose `(section, key)` pair is not allowed.
    pub fn reject_unknown(&self, allowed: &[(&str, &[&str])]) -> Result<(), FormatError> {
        for entry in self.entries.iter().flatten() {
            let mut known_section = false;
            let mut key_allowed = false;
            for (section, keys) in allowed {
                if *section == entry.section {
                    known_section = true;
                    if keys.contains(&entry.key) {
                        key_allowed = true;
                        break;
                    }
                }
            }
            if !known_section || !key_allowed {
                return Err(FormatError::UnknownField);
            }
        }
        Ok(())
    }
}

fn is_ascii_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r')
}

fn trim_ascii(input: &str) -> &str {
    let bytes = input.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_ascii_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_ascii_space(bytes[end - 1]) {
        end -= 1;
    }
    &input[start..end]
}

fn valid_name(name: &str, max_len: usize) -> bool {
    !name.is_empty()
        && name.len() <= max_len
        && name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
        })
}

fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut quoted = false;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => quoted = !quoted,
            b'#' if !quoted => return &line[..index],
            b'\\' => return line, // Invalid escape is rejected by the value parser.
            _ => {}
        }
        index += 1;
    }
    line
}

fn parse_string_token(token: &str) -> Result<&str, FormatError> {
    let bytes = token.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
        return Err(FormatError::InvalidManifest);
    }
    if bytes.len() - 2 > MAX_STRING_LEN {
        return Err(FormatError::NameTooLong);
    }
    let mut index = 1;
    while index + 1 < bytes.len() {
        let byte = bytes[index];
        if byte == b'"' || byte == b'\\' || byte == b'\n' || byte == b'\r' || byte == 0 {
            return Err(FormatError::InvalidManifest);
        }
        index += 1;
    }
    Ok(&token[1..bytes.len() - 1])
}

fn parse_value(raw: &str) -> Result<ManifestValue<'_>, FormatError> {
    let value = trim_ascii(raw);
    if value.is_empty() {
        return Err(FormatError::InvalidManifest);
    }
    if value.starts_with('"') {
        return parse_string_token(value).map(ManifestValue::String);
    }
    if value == "true" {
        return Ok(ManifestValue::Bool(true));
    }
    if value == "false" {
        return Ok(ManifestValue::Bool(false));
    }
    if value.starts_with('[') {
        if !value.ends_with(']') {
            return Err(FormatError::InvalidManifest);
        }
        let inner = trim_ascii(&value[1..value.len() - 1]);
        // Validate the contents now, including quoted strings and commas.
        let mut scratch = [""; MAX_ARRAY_ITEMS];
        parse_string_array(inner, &mut scratch)?;
        return Ok(ManifestValue::Array(inner));
    }
    if value.bytes().all(|b| b.is_ascii_digit()) {
        let integer = value
            .parse::<u64>()
            .map_err(|_| FormatError::InvalidField)?;
        return Ok(ManifestValue::Integer(integer));
    }
    Err(FormatError::InvalidManifest)
}

/// Parses a manifest into a bounded view borrowing the input text.
pub fn parse_manifest(input: &str) -> Result<Manifest<'_>, FormatError> {
    if input.len() > 32 * 1024 {
        return Err(FormatError::TooLarge);
    }
    let mut manifest = Manifest::empty();
    let mut current_section = "";
    let mut current_occurrence = 0u16;

    for raw_line in input.split('\n') {
        let without_comment = strip_comment(raw_line);
        let line = trim_ascii(without_comment);
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            if !line.ends_with("]]") || line.len() < 5 {
                return Err(FormatError::InvalidManifest);
            }
            let name = trim_ascii(&line[2..line.len() - 2]);
            if !valid_name(name, MAX_SECTION_LEN) {
                return Err(FormatError::InvalidManifest);
            }
            let state_index = find_or_add_section(&mut manifest, name)?;
            let state = manifest.sections[state_index]
                .as_mut()
                .ok_or(FormatError::InvalidManifest)?;
            if state.single_seen {
                return Err(FormatError::Duplicate);
            }
            if state.occurrences == u16::MAX {
                return Err(FormatError::TooLarge);
            }
            current_occurrence = state.occurrences;
            state.occurrences = state.occurrences.saturating_add(1);
            current_section = state.name;
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 || line.starts_with("[[") {
                return Err(FormatError::InvalidManifest);
            }
            let name = trim_ascii(&line[1..line.len() - 1]);
            if !valid_name(name, MAX_SECTION_LEN) {
                return Err(FormatError::InvalidManifest);
            }
            let state_index = find_or_add_section(&mut manifest, name)?;
            let state = manifest.sections[state_index]
                .as_mut()
                .ok_or(FormatError::InvalidManifest)?;
            if state.single_seen || state.occurrences > 0 {
                return Err(FormatError::Duplicate);
            }
            state.single_seen = true;
            state.occurrences = 1;
            current_occurrence = 0;
            current_section = state.name;
            continue;
        }

        let Some(equals) = line.find('=') else {
            return Err(FormatError::InvalidManifest);
        };
        let key = trim_ascii(&line[..equals]);
        if !valid_name(key, MAX_KEY_LEN) {
            return Err(FormatError::InvalidManifest);
        }
        let value_text = trim_ascii(&line[equals + 1..]);
        let value = parse_value(value_text)?;
        if manifest.len >= MAX_MANIFEST_ENTRIES {
            return Err(FormatError::TooLarge);
        }
        for entry in manifest.entries.iter().flatten() {
            if entry.section == current_section
                && entry.occurrence == current_occurrence
                && entry.key == key
            {
                return Err(FormatError::Duplicate);
            }
        }
        manifest.entries[manifest.len] = Some(ManifestEntry {
            section: current_section,
            occurrence: current_occurrence,
            key,
            value,
        });
        manifest.len += 1;
    }

    Ok(manifest)
}

fn find_or_add_section<'a>(
    manifest: &mut Manifest<'a>,
    name: &'a str,
) -> Result<usize, FormatError> {
    for (index, state) in manifest.sections.iter().enumerate() {
        if let Some(state) = state
            && state.name == name
        {
            return Ok(index);
        }
    }
    if manifest.section_len >= MAX_MANIFEST_SECTIONS {
        return Err(FormatError::TooLarge);
    }
    let index = manifest.section_len;
    manifest.sections[index] = Some(SectionState {
        name,
        occurrences: 0,
        single_seen: false,
    });
    manifest.section_len += 1;
    Ok(index)
}

/// Parses a single-line comma-separated list of quoted strings.
pub fn parse_string_array<'a>(raw: &'a str, out: &mut [&'a str]) -> Result<usize, FormatError> {
    let inner = trim_ascii(raw);
    if inner.is_empty() {
        return Ok(0);
    }
    let bytes = inner.as_bytes();
    let mut index = 0usize;
    let mut count = 0usize;
    loop {
        while index < bytes.len() && is_ascii_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        if bytes[index] != b'"' {
            return Err(FormatError::InvalidManifest);
        }
        let start = index;
        index += 1;
        while index < bytes.len() && bytes[index] != b'"' {
            let byte = bytes[index];
            if byte == b'\\' || byte == b'\n' || byte == b'\r' || byte == 0 {
                return Err(FormatError::InvalidManifest);
            }
            index += 1;
        }
        if index >= bytes.len() {
            return Err(FormatError::InvalidManifest);
        }
        index += 1;
        let token = &inner[start..index];
        let value = parse_string_token(token)?;
        if count >= out.len() || count >= MAX_ARRAY_ITEMS {
            return Err(FormatError::TooLarge);
        }
        out[count] = value;
        count += 1;
        while index < bytes.len() && is_ascii_space(bytes[index]) {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        if bytes[index] != b',' {
            return Err(FormatError::InvalidManifest);
        }
        index += 1;
    }
    Ok(count)
}
