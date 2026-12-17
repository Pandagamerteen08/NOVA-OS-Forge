//! English string catalogue, UTF-8 boundary validation, US English regional
//! formatting and keyboard-layout mapping.

use core::fmt::Write;

use crate::UiError;
use crate::event::{Key, Modifiers, PunctuationKey};

/// Stable externalized string keys for the pre-desktop UI foundation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringKey {
    Ok,
    Cancel,
    Back,
    Next,
    Finish,
    Apply,
    Close,
    Save,
    Delete,
    Retry,
    Continue,
    Recovery,
    SafeMode,
    Diagnostics,
    SignIn,
    Password,
    PasswordPin,
    Search,
    Privacy,
    Accessibility,
    Network,
    Display,
    Audio,
    StartupSlow,
    StartupFailed,
    StartupProgress,
    SetupWelcome,
    SetupComplete,
    SetupStepsCount,
    ItemCount,
    ChimeTest,
    ContinueAnyway,
    PermissionRequest,
    LockedOut,
    StorageUnavailable,
    AudioUnavailable,
    NetworkUnavailable,
    UpdateAvailable,
    UpdateRestart,
    BackupRestore,
    FactoryReset,
    ConfirmDestructive,
    Window,
    Name,
    Remove,
    Keep,
    Error,
    Warning,
}

/// Every key that the English catalogue must provide.
pub const ALL_STRING_KEYS: &[StringKey] = &[
    StringKey::Ok,
    StringKey::Cancel,
    StringKey::Back,
    StringKey::Next,
    StringKey::Finish,
    StringKey::Apply,
    StringKey::Close,
    StringKey::Save,
    StringKey::Delete,
    StringKey::Retry,
    StringKey::Continue,
    StringKey::Recovery,
    StringKey::SafeMode,
    StringKey::Diagnostics,
    StringKey::SignIn,
    StringKey::Password,
    StringKey::PasswordPin,
    StringKey::Search,
    StringKey::Privacy,
    StringKey::Accessibility,
    StringKey::Network,
    StringKey::Display,
    StringKey::Audio,
    StringKey::StartupSlow,
    StringKey::StartupFailed,
    StringKey::StartupProgress,
    StringKey::SetupWelcome,
    StringKey::SetupComplete,
    StringKey::SetupStepsCount,
    StringKey::ItemCount,
    StringKey::ChimeTest,
    StringKey::ContinueAnyway,
    StringKey::PermissionRequest,
    StringKey::LockedOut,
    StringKey::StorageUnavailable,
    StringKey::AudioUnavailable,
    StringKey::NetworkUnavailable,
    StringKey::UpdateAvailable,
    StringKey::UpdateRestart,
    StringKey::BackupRestore,
    StringKey::FactoryReset,
    StringKey::ConfirmDestructive,
    StringKey::Window,
    StringKey::Name,
    StringKey::Remove,
    StringKey::Keep,
    StringKey::Error,
    StringKey::Warning,
];

/// One catalogue entry with context and optional English plural form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogueEntry {
    pub key: StringKey,
    pub context: &'static str,
    pub one: &'static str,
    pub plural: Option<&'static str>,
}

/// Complete English baseline catalogue. No other translations are claimed.
pub const ENGLISH_CATALOGUE: &[CatalogueEntry] = &[
    CatalogueEntry {
        key: StringKey::Ok,
        context: "button",
        one: "OK",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Cancel,
        context: "button",
        one: "Cancel",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Back,
        context: "wizard",
        one: "Back",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Next,
        context: "wizard",
        one: "Next",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Finish,
        context: "wizard",
        one: "Finish",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Apply,
        context: "button",
        one: "Apply",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Close,
        context: "button",
        one: "Close",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Save,
        context: "button",
        one: "Save",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Delete,
        context: "button",
        one: "Delete",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Retry,
        context: "startup",
        one: "Retry",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Continue,
        context: "startup",
        one: "Continue",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Recovery,
        context: "startup",
        one: "Recovery",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::SafeMode,
        context: "startup",
        one: "Safe mode",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Diagnostics,
        context: "startup",
        one: "Diagnostics",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::SignIn,
        context: "account",
        one: "Sign in",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Password,
        context: "account",
        one: "Password",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::PasswordPin,
        context: "account",
        one: "Password or PIN",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Search,
        context: "search",
        one: "Search",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Privacy,
        context: "settings",
        one: "Privacy",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Accessibility,
        context: "settings",
        one: "Accessibility",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Network,
        context: "settings",
        one: "Network",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Display,
        context: "settings",
        one: "Display",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Audio,
        context: "settings",
        one: "Audio",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::StartupSlow,
        context: "startup",
        one: "Still starting. You can wait, view details, or open recovery options.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::StartupFailed,
        context: "startup",
        one: "A required component failed to start.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::StartupProgress,
        context: "startup",
        one: "Starting NOVA OS",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::SetupWelcome,
        context: "setup",
        one: "Welcome to NOVA OS",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::SetupComplete,
        context: "setup",
        one: "Setup is complete",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::SetupStepsCount,
        context: "setup progress",
        one: "{count} setup step remaining",
        plural: Some("{count} setup steps remaining"),
    },
    CatalogueEntry {
        key: StringKey::ItemCount,
        context: "list count",
        one: "{count} item",
        plural: Some("{count} items"),
    },
    CatalogueEntry {
        key: StringKey::ChimeTest,
        context: "audio",
        one: "Startup sound test",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::ContinueAnyway,
        context: "startup",
        one: "Continue anyway",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::PermissionRequest,
        context: "security prompt",
        one: "{app} requests {permission}.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::LockedOut,
        context: "account",
        one: "{account} is temporarily locked. Try again in {seconds} seconds.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::StorageUnavailable,
        context: "storage",
        one: "Storage is unavailable. Boot stopped to protect your data.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::AudioUnavailable,
        context: "audio",
        one: "Audio unavailable.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::NetworkUnavailable,
        context: "network",
        one: "Network unavailable.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::UpdateAvailable,
        context: "updates",
        one: "Update {version} is available.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::UpdateRestart,
        context: "updates",
        one: "Restart to finish installing update {version}.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::BackupRestore,
        context: "recovery",
        one: "Restore backup",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::FactoryReset,
        context: "recovery",
        one: "Factory reset",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::ConfirmDestructive,
        context: "confirmation",
        one: "This will erase {target}. Type {phrase} to confirm.",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Window,
        context: "window",
        one: "Window",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Name,
        context: "account",
        one: "Name",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Remove,
        context: "button",
        one: "Remove",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Keep,
        context: "button",
        one: "Keep",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Error,
        context: "status",
        one: "Error",
        plural: None,
    },
    CatalogueEntry {
        key: StringKey::Warning,
        context: "status",
        one: "Warning",
        plural: None,
    },
];

const MAX_PLACEHOLDERS: usize = 16;
const MAX_PLACEHOLDER_LEN: usize = 31;

fn placeholder_names<'a>(
    template: &'a str,
    out: &mut [&'a str; MAX_PLACEHOLDERS],
) -> Result<usize, UiError> {
    let bytes = template.as_bytes();
    let mut count = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => {
                if count >= MAX_PLACEHOLDERS {
                    return Err(UiError::InvalidTemplate);
                }
                let start = index + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'}' {
                    let byte = bytes[end];
                    if byte == b'{'
                        || !(byte.is_ascii_alphanumeric() || byte == b'_')
                        || end - start >= MAX_PLACEHOLDER_LEN
                    {
                        return Err(UiError::InvalidTemplate);
                    }
                    end += 1;
                }
                if end >= bytes.len() || end == start {
                    return Err(UiError::InvalidTemplate);
                }
                out[count] = &template[start..end];
                count += 1;
                index = end + 1;
            }
            b'}' => return Err(UiError::InvalidTemplate),
            _ => index += 1,
        }
    }
    Ok(count)
}

/// Validates template brace syntax and placeholder names.
pub fn validate_template(template: &str) -> Result<usize, UiError> {
    let mut placeholders = [""; MAX_PLACEHOLDERS];
    placeholder_names(template, &mut placeholders)
}

/// Validates the catalogue structure, unique keys, coverage and templates.
pub fn validate_catalogue() -> Result<(), UiError> {
    for (index, key) in ALL_STRING_KEYS.iter().enumerate() {
        if ALL_STRING_KEYS[..index].contains(key) {
            return Err(UiError::InvalidArgument);
        }
        let mut matches = 0usize;
        for entry in ENGLISH_CATALOGUE {
            if entry.key == *key {
                matches += 1;
                if entry.context.is_empty() || entry.one.is_empty() {
                    return Err(UiError::InvalidArgument);
                }
                let mut first = [""; MAX_PLACEHOLDERS];
                let first_count = placeholder_names(entry.one, &mut first)?;
                if let Some(plural) = entry.plural {
                    let mut second = [""; MAX_PLACEHOLDERS];
                    let second_count = placeholder_names(plural, &mut second)?;
                    if first_count != second_count || first[..first_count] != second[..second_count]
                    {
                        return Err(UiError::InvalidTemplate);
                    }
                }
            }
        }
        if matches != 1 {
            return Err(UiError::MissingString);
        }
    }
    for (index, entry) in ENGLISH_CATALOGUE.iter().enumerate() {
        if ENGLISH_CATALOGUE[..index]
            .iter()
            .any(|other| other.key == entry.key)
        {
            return Err(UiError::InvalidArgument);
        }
        if !ALL_STRING_KEYS.contains(&entry.key) {
            return Err(UiError::InvalidArgument);
        }
        if entry.plural.is_some() && entry.one.is_empty() {
            return Err(UiError::InvalidArgument);
        }
    }
    Ok(())
}

/// Looks up one entry in a supplied catalogue slice. The slice is explicit so
/// callers and tests can exercise missing-entry handling.
pub fn lookup_in(
    catalogue: &[CatalogueEntry],
    key: StringKey,
    count: u32,
) -> Result<&'static str, UiError> {
    let entry = catalogue
        .iter()
        .find(|entry| entry.key == key)
        .ok_or(UiError::MissingString)?;
    if count == 1 {
        Ok(entry.one)
    } else if let Some(plural) = entry.plural {
        Ok(plural)
    } else {
        Ok(entry.one)
    }
}

/// Looks up an English baseline string, selecting the plural form for `count`.
pub fn lookup_text(key: StringKey, count: u32) -> Result<&'static str, UiError> {
    lookup_in(ENGLISH_CATALOGUE, key, count)
}

/// Formats a string key with named parameters into `out`.
pub fn format_text_into(
    key: StringKey,
    count: u32,
    params: &[(&str, &str)],
    out: &mut [u8],
) -> Result<usize, UiError> {
    let template = lookup_text(key, count)?;
    format_template_into(template, params, out)
}

/// Formats a template with named parameters into `out`.
pub fn format_template_into(
    template: &str,
    params: &[(&str, &str)],
    out: &mut [u8],
) -> Result<usize, UiError> {
    if params.len() > MAX_PLACEHOLDERS || params.len() > 32 {
        return Err(UiError::InvalidArgument);
    }
    for (index, (name, _)) in params.iter().enumerate() {
        if name.is_empty() || params[..index].iter().any(|(other, _)| other == name) {
            return Err(UiError::InvalidArgument);
        }
    }
    let mut used = 0u32;
    let mut writer = SliceWriter::new(out);
    let bytes = template.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        match bytes[index] {
            b'{' => {
                let start = index + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != b'}' {
                    end += 1;
                }
                if end >= bytes.len() || end == start {
                    return Err(UiError::InvalidTemplate);
                }
                let name = &template[start..end];
                let Some(position) = params.iter().position(|(candidate, _)| *candidate == name)
                else {
                    return Err(UiError::MissingPlaceholder);
                };
                used |= 1u32 << position;
                writer.write_bytes(params[position].1.as_bytes())?;
                index = end + 1;
            }
            b'}' => return Err(UiError::InvalidTemplate),
            _ => {
                writer.write_bytes(&bytes[index..index + 1])?;
                index += 1;
            }
        }
    }
    let required = (1u32 << params.len()) - 1;
    if used != required {
        return Err(UiError::UnusedPlaceholder);
    }
    Ok(writer.len)
}

/// Strict UTF-8 boundary wrapper used before text enters UI buffers or
/// resource tables. It rejects C0/C1 controls (except tab/newline/CR), NUL and
/// Unicode bidi formatting controls that have no supported BiDi pipeline yet.
/// It does not perform Unicode NFC normalization; future non-English text must
/// pass an owner-approved normalization step before this boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NormalizedBoundary<'a>(&'a str);

impl<'a> NormalizedBoundary<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, UiError> {
        validate_utf8_boundary(bytes).map(Self)
    }

    pub const fn as_str(self) -> &'a str {
        self.0
    }
}

/// Validates strict UTF-8 and rejects unsupported control and bidi-format
/// characters. Returns the original slice, without normalization.
pub fn validate_utf8_boundary(bytes: &[u8]) -> Result<&str, UiError> {
    let text = core::str::from_utf8(bytes).map_err(|_| UiError::InvalidUtf8)?;
    for character in text.chars() {
        if character == '\0'
            || (character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
            || matches!(
                character,
                '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
            )
        {
            return Err(UiError::InvalidArgument);
        }
    }
    Ok(text)
}

struct SliceWriter<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl<'a> SliceWriter<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, len: 0 }
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), UiError> {
        let end = self
            .len
            .checked_add(bytes.len())
            .ok_or(UiError::BufferTooSmall)?;
        if end > self.out.len() {
            return Err(UiError::BufferTooSmall);
        }
        self.out[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

impl Write for SliceWriter<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.write_bytes(text.as_bytes())
            .map_err(|_| core::fmt::Error)
    }
}

fn write_unsigned_grouped(writer: &mut SliceWriter<'_>, mut value: u64) -> Result<(), UiError> {
    let mut digits = [0u8; 24];
    let mut count = 0usize;
    if value == 0 {
        digits[0] = b'0';
        count = 1;
    } else {
        while value > 0 {
            digits[count] = b'0' + (value % 10) as u8;
            value /= 10;
            count += 1;
        }
    }
    let mut written = 0usize;
    while written < count {
        if written > 0 && (count - written).is_multiple_of(3) {
            writer.write_bytes(b",")?;
        }
        let index = count - 1 - written;
        writer.write_bytes(&digits[index..=index])?;
        written += 1;
    }
    Ok(())
}

fn finish_str(out: &mut [u8], len: usize) -> Result<&str, UiError> {
    core::str::from_utf8(&out[..len]).map_err(|_| UiError::InvalidArgument)
}

/// Supported regional baseline. Only US English is approved for this milestone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    UsEnglish,
}

/// Civil date validated against the Gregorian calendar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Date {
    year: u16,
    month: u8,
    day: u8,
}

impl Date {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, UiError> {
        if year == 0 || year > 9999 || !(1..=12).contains(&month) {
            return Err(UiError::InvalidDateTime);
        }
        let days = days_in_month(year, month);
        if day == 0 || day > days {
            return Err(UiError::InvalidDateTime);
        }
        Ok(Self { year, month, day })
    }

    pub const fn year(self) -> u16 {
        self.year
    }

    pub const fn month(self) -> u8 {
        self.month
    }

    pub const fn day(self) -> u8 {
        self.day
    }

    /// Day of week, 0 = Sunday through 6 = Saturday.
    pub fn weekday(self) -> u8 {
        const TABLE: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let mut year = i32::from(self.year);
        let month = usize::from(self.month);
        if self.month < 3 {
            year -= 1;
        }
        let value =
            year + year / 4 - year / 100 + year / 400 + TABLE[month - 1] + i32::from(self.day);
        value.rem_euclid(7) as u8
    }
}

fn is_leap_year(year: u16) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Civil time of day.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Time {
    hour: u8,
    minute: u8,
    second: u8,
}

impl Time {
    pub fn new(hour: u8, minute: u8, second: u8) -> Result<Self, UiError> {
        if hour > 23 || minute > 59 || second > 59 {
            return Err(UiError::InvalidDateTime);
        }
        Ok(Self {
            hour,
            minute,
            second,
        })
    }

    pub const fn hour(self) -> u8 {
        self.hour
    }

    pub const fn minute(self) -> u8 {
        self.minute
    }

    pub const fn second(self) -> u8 {
        self.second
    }
}

/// Formats a date for the supported region into `out`.
pub fn format_date(date: Date, region: Region, out: &mut [u8]) -> Result<&str, UiError> {
    let len = {
        let mut writer = SliceWriter::new(out);
        match region {
            Region::UsEnglish => {
                write!(writer, "{:02}/{:02}/{:04}", date.month, date.day, date.year)
                    .map_err(|_| UiError::BufferTooSmall)?
            }
        }
        writer.len
    };
    finish_str(out, len)
}

/// Formats a 12-hour time with seconds for the supported region.
pub fn format_time(time: Time, region: Region, out: &mut [u8]) -> Result<&str, UiError> {
    let len = {
        let mut writer = SliceWriter::new(out);
        match region {
            Region::UsEnglish => {
                let suffix = if time.hour < 12 { "AM" } else { "PM" };
                let mut hour = time.hour % 12;
                if hour == 0 {
                    hour = 12;
                }
                write!(
                    writer,
                    "{}:{:02}:{:02} {}",
                    hour, time.minute, time.second, suffix
                )
                .map_err(|_| UiError::BufferTooSmall)?;
            }
        }
        writer.len
    };
    finish_str(out, len)
}

/// Formats an integer with US English comma grouping.
pub fn format_number(value: i64, out: &mut [u8]) -> Result<&str, UiError> {
    let len = {
        let mut writer = SliceWriter::new(out);
        if value < 0 {
            writer.write_bytes(b"-")?;
        }
        write_unsigned_grouped(&mut writer, value.unsigned_abs())?;
        writer.len
    };
    finish_str(out, len)
}

/// Formats US cents as US dollars with grouping.
pub fn format_currency_usd(cents: i64, out: &mut [u8]) -> Result<&str, UiError> {
    let len = {
        let mut writer = SliceWriter::new(out);
        let magnitude = cents.unsigned_abs();
        if cents < 0 {
            writer.write_bytes(b"-")?;
        }
        writer.write_bytes(b"$")?;
        write_unsigned_grouped(&mut writer, magnitude / 100)?;
        write!(writer, ".{:02}", magnitude % 100).map_err(|_| UiError::BufferTooSmall)?;
        writer.len
    };
    finish_str(out, len)
}

/// Converts kilometres (in tenths) to US miles with one decimal place.
pub fn format_distance_miles(kilometers_tenths: u32, out: &mut [u8]) -> Result<&str, UiError> {
    let miles_tenths = (u64::from(kilometers_tenths) * 621_371 + 500_000) / 1_000_000;
    let len = {
        let mut writer = SliceWriter::new(out);
        write!(writer, "{}.{} mi", miles_tenths / 10, miles_tenths % 10)
            .map_err(|_| UiError::BufferTooSmall)?;
        writer.len
    };
    finish_str(out, len)
}

fn nth_weekday(year: u16, month: u8, weekday: u8, nth: u8) -> u8 {
    let first = Date::new(year, month, 1)
        .map(|date| date.weekday())
        .unwrap_or(0);
    let offset = (weekday + 7 - first) % 7;
    1 + offset + (nth.saturating_sub(1)) * 7
}

fn us_dst(date: Date, hour: u8) -> bool {
    match date.month {
        1 | 2 | 12 => false,
        4..=10 => true,
        3 => {
            let start = nth_weekday(date.year, 3, 0, 2);
            date.day > start || (date.day == start && hour >= 2)
        }
        11 => {
            let end = nth_weekday(date.year, 11, 0, 1);
            date.day < end || (date.day == end && hour < 2)
        }
        _ => false,
    }
}

/// Fixed US time-zone table used by the English baseline. This is not a
/// general IANA time-zone database.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeZone {
    Utc,
    UsEastern,
    UsPacific,
}

impl TimeZone {
    pub fn offset_minutes(self, date: Date, time: Time) -> i32 {
        match self {
            Self::Utc => 0,
            Self::UsEastern => {
                if us_dst(date, time.hour) {
                    -4 * 60
                } else {
                    -5 * 60
                }
            }
            Self::UsPacific => {
                if us_dst(date, time.hour) {
                    -7 * 60
                } else {
                    -8 * 60
                }
            }
        }
    }

    pub fn abbreviation(self, date: Date, time: Time) -> &'static str {
        match self {
            Self::Utc => "UTC",
            Self::UsEastern => {
                if us_dst(date, time.hour) {
                    "EDT"
                } else {
                    "EST"
                }
            }
            Self::UsPacific => {
                if us_dst(date, time.hour) {
                    "PDT"
                } else {
                    "PST"
                }
            }
        }
    }
}

/// Formats a civil time in a fixed US zone. Day rollover is not shown; the
/// displayed clock time wraps within the day. Use a full calendar library when
/// general zones are approved.
pub fn format_zoned_time(
    date: Date,
    time: Time,
    zone: TimeZone,
    out: &mut [u8],
) -> Result<&str, UiError> {
    let offset = zone.offset_minutes(date, time);
    let total_minutes =
        (i32::from(time.hour) * 60 + i32::from(time.minute) + offset).rem_euclid(24 * 60);
    let local_hour = (total_minutes / 60) as u8;
    let local_minute = (total_minutes % 60) as u8;
    let local = Time::new(local_hour, local_minute, time.second)?;
    let mut time_buffer = [0u8; 24];
    let formatted = format_time(local, Region::UsEnglish, &mut time_buffer)?;
    let len = {
        let mut writer = SliceWriter::new(out);
        writer.write_bytes(formatted.as_bytes())?;
        writer.write_bytes(b" ")?;
        writer.write_bytes(zone.abbreviation(date, time).as_bytes())?;
        writer.len
    };
    finish_str(out, len)
}

/// Maps a physical key and modifier state to a Unicode scalar value.
pub type KeyMapper = fn(Key, Modifiers) -> Option<char>;

fn us_english_key_map(key: Key, modifiers: Modifiers) -> Option<char> {
    match key {
        Key::Letter(index) if index < 26 => {
            let base = b'A' + index;
            let upper = modifiers.shift ^ modifiers.caps_lock;
            let letter = if upper { base } else { base + 32 };
            Some(letter as char)
        }
        Key::Digit(index) => {
            const UNSHIFTED: &[u8; 10] = b"0123456789";
            const SHIFTED: &[u8; 10] = b")!@#$%^&*(";
            if modifiers.shift {
                Some(SHIFTED[usize::from(index)] as char)
            } else {
                Some(UNSHIFTED[usize::from(index)] as char)
            }
        }
        Key::Punctuation(punctuation) => {
            let pair = match punctuation {
                PunctuationKey::Minus => ('-', '_'),
                PunctuationKey::Equal => ('=', '+'),
                PunctuationKey::LeftBracket => ('[', '{'),
                PunctuationKey::RightBracket => (']', '}'),
                PunctuationKey::Backslash => ('\\', '|'),
                PunctuationKey::Semicolon => (';', ':'),
                PunctuationKey::Apostrophe => ('\'', '"'),
                PunctuationKey::Grave => ('`', '~'),
                PunctuationKey::Comma => (',', '<'),
                PunctuationKey::Period => ('.', '>'),
                PunctuationKey::Slash => ('/', '?'),
            };
            Some(if modifiers.shift { pair.1 } else { pair.0 })
        }
        Key::Space => Some(' '),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct LayoutBinding {
    id: u16,
    name: &'static str,
    mapper: KeyMapper,
}

/// Fixed-capacity keyboard-layout registry. Only US English is built in;
/// additional layouts require explicit registration after owner approval.
#[derive(Clone, Copy)]
pub struct LayoutManager {
    layouts: [Option<LayoutBinding>; 4],
    active: Option<u16>,
}

impl Default for LayoutManager {
    fn default() -> Self {
        Self::with_us_english()
    }
}

impl LayoutManager {
    pub const fn new() -> Self {
        Self {
            layouts: [None; 4],
            active: None,
        }
    }

    pub fn with_us_english() -> Self {
        let mut manager = Self::new();
        let _ = manager.register(1, "us-english", us_english_key_map);
        manager.active = Some(1);
        manager
    }

    pub fn register(
        &mut self,
        id: u16,
        name: &'static str,
        mapper: KeyMapper,
    ) -> Result<(), UiError> {
        if id == 0 || name.is_empty() {
            return Err(UiError::InvalidArgument);
        }
        if self
            .layouts
            .iter()
            .flatten()
            .any(|binding| binding.id == id || binding.name == name)
        {
            return Err(UiError::InvalidArgument);
        }
        let Some(slot) = self.layouts.iter_mut().find(|slot| slot.is_none()) else {
            return Err(UiError::Capacity);
        };
        *slot = Some(LayoutBinding { id, name, mapper });
        Ok(())
    }

    pub fn active_id(&self) -> Option<u16> {
        self.active
    }

    pub fn active_name(&self) -> Option<&'static str> {
        self.active.and_then(|id| {
            self.layouts
                .iter()
                .flatten()
                .find(|binding| binding.id == id)
                .map(|binding| binding.name)
        })
    }

    pub fn layout_count(&self) -> usize {
        self.layouts.iter().flatten().count()
    }

    pub fn switch_to(&mut self, id: u16) -> Result<(), UiError> {
        if self
            .layouts
            .iter()
            .flatten()
            .any(|binding| binding.id == id)
        {
            self.active = Some(id);
            Ok(())
        } else {
            Err(UiError::UnsupportedLayout)
        }
    }

    pub fn switch_next(&mut self) -> Result<Option<u16>, UiError> {
        let mut ids = [0u16; 4];
        let mut count = 0usize;
        for binding in self.layouts.iter().flatten() {
            if count < ids.len() {
                ids[count] = binding.id;
                count += 1;
            }
        }
        if count == 0 {
            return Err(UiError::UnsupportedLayout);
        }
        let current = self
            .active
            .and_then(|active| ids[..count].iter().position(|&id| id == active));
        let next_index = match current {
            Some(index) => (index + 1) % count,
            None => 0,
        };
        self.active = Some(ids[next_index]);
        Ok(self.active)
    }

    pub fn map_key(&self, key: Key, modifiers: Modifiers) -> Option<char> {
        let active = self.active?;
        self.layouts
            .iter()
            .flatten()
            .find(|binding| binding.id == active)
            .and_then(|binding| (binding.mapper)(key, modifiers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_alternate(key: Key, modifiers: Modifiers) -> Option<char> {
        match key {
            Key::Letter(0) if !modifiers.shift => Some('x'),
            _ => us_english_key_map(key, modifiers),
        }
    }

    #[test]
    fn english_catalogue_is_complete_and_valid() {
        assert_eq!(validate_catalogue(), Ok(()));
        assert_eq!(ALL_STRING_KEYS.len(), ENGLISH_CATALOGUE.len());
        assert!(!lookup_text(StringKey::Ok, 1).unwrap().is_empty());
        assert_eq!(
            lookup_text(StringKey::SetupStepsCount, 1).unwrap(),
            "{count} setup step remaining"
        );
        assert_eq!(
            lookup_text(StringKey::SetupStepsCount, 2).unwrap(),
            "{count} setup steps remaining"
        );
        assert_eq!(lookup_text(StringKey::Ok, 5).unwrap(), "OK");
    }

    #[test]
    fn missing_catalogue_entries_report_missing_string() {
        assert_eq!(
            lookup_in(&[], StringKey::Ok, 1),
            Err(UiError::MissingString)
        );
    }

    #[test]
    fn template_validation_detects_bad_braces_and_placeholders() {
        assert_eq!(validate_template("Hello {name}."), Ok(1));
        assert_eq!(validate_template("No placeholders"), Ok(0));
        assert_eq!(validate_template("Broken {"), Err(UiError::InvalidTemplate));
        assert_eq!(validate_template("Broken }"), Err(UiError::InvalidTemplate));
        assert_eq!(
            validate_template("Broken {}"),
            Err(UiError::InvalidTemplate)
        );
        assert_eq!(
            validate_template("Broken {bad-name}"),
            Err(UiError::InvalidTemplate)
        );
        assert_eq!(
            validate_template("Broken {nested{x}}"),
            Err(UiError::InvalidTemplate)
        );
    }

    #[test]
    fn formatting_substitutes_and_validates_parameters() {
        let mut out = [0u8; 96];
        let written = format_text_into(
            StringKey::ConfirmDestructive,
            1,
            &[("target", "disk N:"), ("phrase", "ERASE")],
            &mut out,
        )
        .unwrap();
        assert_eq!(
            core::str::from_utf8(&out[..written]).unwrap(),
            "This will erase disk N:. Type ERASE to confirm."
        );
        assert_eq!(
            format_text_into(
                StringKey::PermissionRequest,
                1,
                &[("app", "Terminal")],
                &mut out
            ),
            Err(UiError::MissingPlaceholder)
        );
        assert_eq!(
            format_text_into(
                StringKey::PermissionRequest,
                1,
                &[
                    ("app", "Terminal"),
                    ("permission", "network"),
                    ("extra", "x")
                ],
                &mut out
            ),
            Err(UiError::UnusedPlaceholder)
        );
        let mut tiny = [0u8; 4];
        assert_eq!(
            format_text_into(StringKey::StartupProgress, 1, &[], &mut tiny),
            Err(UiError::BufferTooSmall)
        );
    }

    #[test]
    fn plural_selection_uses_english_rules() {
        assert_eq!(
            lookup_text(StringKey::ItemCount, 0).unwrap(),
            "{count} items"
        );
        assert_eq!(
            lookup_text(StringKey::ItemCount, 1).unwrap(),
            "{count} item"
        );
        let mut out = [0u8; 32];
        let written =
            format_text_into(StringKey::ItemCount, 3, &[("count", "3")], &mut out).unwrap();
        assert_eq!(core::str::from_utf8(&out[..written]).unwrap(), "3 items");
    }

    #[test]
    fn utf8_boundary_accepts_valid_text_and_rejects_bad_bytes() {
        assert_eq!(
            validate_utf8_boundary("NOVA café".as_bytes()),
            Ok("NOVA café")
        );
        assert_eq!(
            validate_utf8_boundary(&[0xff, 0xfe]),
            Err(UiError::InvalidUtf8)
        );
        assert_eq!(
            validate_utf8_boundary(b"bad\0text"),
            Err(UiError::InvalidArgument)
        );
        assert_eq!(
            validate_utf8_boundary("bad\u{202e}text".as_bytes()),
            Err(UiError::InvalidArgument)
        );
        assert_eq!(
            validate_utf8_boundary("line\nbreak\tok\n".as_bytes()),
            Ok("line\nbreak\tok\n")
        );
        let parsed = NormalizedBoundary::parse("ok".as_bytes()).unwrap();
        assert_eq!(parsed.as_str(), "ok");
    }

    #[test]
    fn date_validation_and_us_formatting_work() {
        let date = Date::new(2026, 12, 17).unwrap();
        let mut out = [0u8; 24];
        assert_eq!(
            format_date(date, Region::UsEnglish, &mut out).unwrap(),
            "12/17/2026"
        );
        assert!(Date::new(2026, 2, 29).is_err());
        assert!(Date::new(2024, 2, 29).is_ok());
        assert!(Date::new(2026, 13, 1).is_err());
        assert!(Date::new(2026, 4, 31).is_err());
    }

    #[test]
    fn time_formatting_uses_twelve_hour_clock() {
        let mut out = [0u8; 24];
        let afternoon = Time::new(14, 5, 9).unwrap();
        assert_eq!(
            format_time(afternoon, Region::UsEnglish, &mut out).unwrap(),
            "2:05:09 PM"
        );
        let midnight = Time::new(0, 0, 0).unwrap();
        assert_eq!(
            format_time(midnight, Region::UsEnglish, &mut out).unwrap(),
            "12:00:00 AM"
        );
        let noon = Time::new(12, 30, 0).unwrap();
        assert_eq!(
            format_time(noon, Region::UsEnglish, &mut out).unwrap(),
            "12:30:00 PM"
        );
        assert!(Time::new(24, 0, 0).is_err());
    }

    #[test]
    fn number_currency_and_measurement_formatting_work() {
        let mut out = [0u8; 48];
        assert_eq!(format_number(1_234_567, &mut out).unwrap(), "1,234,567");
        assert_eq!(format_number(-42, &mut out).unwrap(), "-42");
        assert_eq!(format_number(0, &mut out).unwrap(), "0");
        assert_eq!(format_currency_usd(123_450, &mut out).unwrap(), "$1,234.50");
        assert_eq!(format_currency_usd(-5, &mut out).unwrap(), "-$0.05");
        assert_eq!(format_distance_miles(100, &mut out).unwrap(), "6.2 mi");
        let mut tiny = [0u8; 2];
        assert_eq!(
            format_number(1_000, &mut tiny),
            Err(UiError::BufferTooSmall)
        );
    }

    #[test]
    fn us_dst_boundaries_and_abbreviations_are_correct() {
        let winter = Date::new(2026, 1, 15).unwrap();
        let summer = Date::new(2026, 7, 15).unwrap();
        let start = Date::new(2026, 3, 8).unwrap();
        let end = Date::new(2026, 11, 1).unwrap();
        let before = Time::new(1, 59, 0).unwrap();
        let after = Time::new(2, 0, 0).unwrap();
        assert_eq!(TimeZone::UsEastern.offset_minutes(winter, before), -300);
        assert_eq!(TimeZone::UsEastern.offset_minutes(summer, before), -240);
        assert_eq!(TimeZone::UsEastern.offset_minutes(start, before), -300);
        assert_eq!(TimeZone::UsEastern.offset_minutes(start, after), -240);
        assert_eq!(TimeZone::UsEastern.offset_minutes(end, before), -240);
        assert_eq!(TimeZone::UsEastern.offset_minutes(end, after), -300);
        assert_eq!(TimeZone::UsPacific.offset_minutes(summer, after), -420);
        assert_eq!(TimeZone::UsEastern.abbreviation(winter, before), "EST");
        assert_eq!(TimeZone::UsEastern.abbreviation(summer, before), "EDT");
        assert_eq!(TimeZone::UsPacific.abbreviation(summer, before), "PDT");
        assert_eq!(TimeZone::Utc.offset_minutes(summer, before), 0);
    }

    #[test]
    fn zoned_time_formatting_adjusts_clock_and_appends_zone() {
        let summer = Date::new(2026, 7, 15).unwrap();
        let time = Time::new(14, 5, 0).unwrap();
        let mut out = [0u8; 32];
        assert_eq!(
            format_zoned_time(summer, time, TimeZone::UsEastern, &mut out).unwrap(),
            "10:05:00 AM EDT"
        );
        assert_eq!(
            format_zoned_time(summer, time, TimeZone::UsPacific, &mut out).unwrap(),
            "7:05:00 AM PDT"
        );
        assert_eq!(
            format_zoned_time(summer, time, TimeZone::Utc, &mut out).unwrap(),
            "2:05:00 PM UTC"
        );
    }

    #[test]
    fn us_english_keyboard_mapping_handles_letters_digits_and_symbols() {
        let manager = LayoutManager::with_us_english();
        assert_eq!(manager.active_id(), Some(1));
        assert_eq!(manager.active_name(), Some("us-english"));
        assert_eq!(
            manager.map_key(Key::Letter(0), Modifiers::none()),
            Some('a')
        );
        assert_eq!(
            manager.map_key(Key::Letter(0), Modifiers::shift()),
            Some('A')
        );
        let caps = Modifiers {
            caps_lock: true,
            ..Modifiers::none()
        };
        assert_eq!(manager.map_key(Key::Letter(25), caps), Some('Z'));
        assert_eq!(manager.map_key(Key::Digit(1), Modifiers::none()), Some('1'));
        assert_eq!(
            manager.map_key(Key::Digit(1), Modifiers::shift()),
            Some('!')
        );
        assert_eq!(
            manager.map_key(Key::Digit(0), Modifiers::shift()),
            Some(')')
        );
        assert_eq!(
            manager.map_key(Key::Punctuation(PunctuationKey::Slash), Modifiers::none()),
            Some('/')
        );
        assert_eq!(
            manager.map_key(Key::Punctuation(PunctuationKey::Slash), Modifiers::shift()),
            Some('?')
        );
        assert_eq!(manager.map_key(Key::Space, Modifiers::none()), Some(' '));
        assert_eq!(manager.map_key(Key::Enter, Modifiers::none()), None);
        assert_eq!(manager.map_key(Key::Letter(26), Modifiers::none()), None);
    }

    #[test]
    fn layout_registry_supports_switching_and_rejects_unknown_ids() {
        let mut manager = LayoutManager::with_us_english();
        assert_eq!(manager.register(2, "test-alt", test_alternate), Ok(()));
        assert_eq!(
            manager.register(2, "duplicate", test_alternate),
            Err(UiError::InvalidArgument)
        );
        assert_eq!(manager.layout_count(), 2);
        assert_eq!(
            manager.map_key(Key::Letter(0), Modifiers::none()),
            Some('a')
        );
        assert_eq!(manager.switch_to(2), Ok(()));
        assert_eq!(
            manager.map_key(Key::Letter(0), Modifiers::none()),
            Some('x')
        );
        assert_eq!(
            manager.map_key(Key::Letter(1), Modifiers::none()),
            Some('b')
        );
        assert_eq!(manager.switch_next(), Ok(Some(1)));
        assert_eq!(
            manager.map_key(Key::Letter(0), Modifiers::none()),
            Some('a')
        );
        assert_eq!(manager.switch_to(99), Err(UiError::UnsupportedLayout));
        assert_eq!(manager.active_id(), Some(1));
    }
}
