//! Fixed-capacity value and key types for the settings core.

use crate::SettingsError;

/// Largest settings key in bytes.
pub const MAX_KEY_BYTES: usize = 96;
/// Largest text setting or reason in bytes.
pub const MAX_TEXT_BYTES: usize = 64;
/// Largest list setting in items.
pub const MAX_LIST_ITEMS: usize = 4;

/// A bounded settings key such as `display.scale` or
/// `apps.org.nova.terminal.network`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct KeyName {
    bytes: [u8; MAX_KEY_BYTES],
    len: u16,
}

impl KeyName {
    /// Validates and copies a settings key.
    ///
    /// Keys are ASCII lowercase letters, digits, `.`, `_` and `-`; they must
    /// not start or end with `.` and must not contain `..`.
    pub fn new(text: &str) -> Result<Self, SettingsError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_KEY_BYTES {
            return Err(SettingsError::InvalidKey);
        }
        if bytes[0] == b'.' || bytes[bytes.len() - 1] == b'.' {
            return Err(SettingsError::InvalidKey);
        }
        let mut previous_dot = false;
        for &byte in bytes {
            let valid = byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || byte == b'.'
                || byte == b'_'
                || byte == b'-';
            if !valid {
                return Err(SettingsError::InvalidKey);
            }
            if byte == b'.' && previous_dot {
                return Err(SettingsError::InvalidKey);
            }
            previous_dot = byte == b'.';
        }
        let mut stored = [0u8; MAX_KEY_BYTES];
        stored[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            bytes: stored,
            len: bytes.len() as u16,
        })
    }

    /// Returns the key as a string slice.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }

    /// Returns the number of stored bytes.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the key has no bytes.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl core::fmt::Display for KeyName {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let slice = &self.bytes[..self.len as usize];
        match core::str::from_utf8(slice) {
            Ok(text) => formatter.write_str(text),
            Err(_) => formatter.write_str("<invalid-key>"),
        }
    }
}

/// A bounded UTF-8 text value with no control characters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Text {
    bytes: [u8; MAX_TEXT_BYTES],
    len: u16,
}

impl Text {
    /// Copies a string into a bounded text value.
    ///
    /// Rejects overlong text and ASCII control characters, including NUL.
    pub fn new(text: &str) -> Result<Self, SettingsError> {
        let bytes = text.as_bytes();
        if bytes.len() > MAX_TEXT_BYTES {
            return Err(SettingsError::Capacity);
        }
        for &byte in bytes {
            if byte < 0x20 || byte == 0x7f {
                return Err(SettingsError::InvalidValue);
            }
        }
        let mut stored = [0u8; MAX_TEXT_BYTES];
        stored[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            bytes: stored,
            len: bytes.len() as u16,
        })
    }

    /// Creates a text value from validated bytes from external input.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SettingsError> {
        let text = core::str::from_utf8(bytes).map_err(|_| SettingsError::InvalidValue)?;
        Self::new(text)
    }

    /// Returns the text as a string slice.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }

    /// Returns the number of stored bytes.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the text is empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl core::fmt::Display for Text {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Scalar item allowed inside a list setting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scalar {
    /// Boolean scalar.
    Bool(bool),
    /// Signed integer scalar.
    Integer(i64),
    /// Text scalar.
    Text(Text),
}

/// Kind of a scalar item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListItemKind {
    /// Boolean list items.
    Bool,
    /// Integer list items.
    Integer,
    /// Text list items.
    Text,
}

impl Scalar {
    /// Returns the scalar kind.
    pub const fn kind(self) -> ListItemKind {
        match self {
            Self::Bool(_) => ListItemKind::Bool,
            Self::Integer(_) => ListItemKind::Integer,
            Self::Text(_) => ListItemKind::Text,
        }
    }
}

/// A bounded homogeneous scalar list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct List {
    items: [Scalar; MAX_LIST_ITEMS],
    /// Number of valid items.
    len: u8,
    /// Kind of the items, or `None` for an empty list.
    kind: Option<ListItemKind>,
}

impl List {
    /// Returns an empty list with no item kind yet.
    pub const fn empty() -> Self {
        Self {
            items: [Scalar::Bool(false); MAX_LIST_ITEMS],
            len: 0,
            kind: None,
        }
    }

    /// Creates a list from a slice of homogeneous scalars.
    pub fn from_slice(items: &[Scalar]) -> Result<Self, SettingsError> {
        if items.len() > MAX_LIST_ITEMS {
            return Err(SettingsError::Capacity);
        }
        let mut list = Self::empty();
        for &item in items {
            list.push(item)?;
        }
        Ok(list)
    }

    /// Appends one scalar, enforcing homogeneity and capacity.
    pub fn push(&mut self, item: Scalar) -> Result<(), SettingsError> {
        if self.len as usize >= MAX_LIST_ITEMS {
            return Err(SettingsError::Capacity);
        }
        match self.kind {
            None => self.kind = Some(item.kind()),
            Some(kind) if kind != item.kind() => return Err(SettingsError::InvalidValue),
            Some(_) => {}
        }
        self.items[self.len as usize] = item;
        self.len += 1;
        Ok(())
    }

    /// Returns the valid items.
    pub fn as_slice(&self) -> &[Scalar] {
        &self.items[..self.len as usize]
    }

    /// Returns the number of items.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true when the list has no items.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the item kind, or `None` for an empty list.
    pub const fn kind(&self) -> Option<ListItemKind> {
        self.kind
    }
}

/// Typed setting value.
///
/// `List` is larger than the scalar variants; the enum is kept by value so
/// parsing and storing stay allocation-free.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Value {
    /// Boolean setting.
    Bool(bool),
    /// Signed integer setting.
    Integer(i64),
    /// Bounded text setting.
    Text(Text),
    /// Bounded homogeneous scalar list setting.
    List(List),
}

/// Schema type of a setting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueKind {
    /// Boolean.
    Bool,
    /// Signed integer with optional range.
    Integer,
    /// Bounded text.
    Text,
    /// Bounded list of text items.
    TextList,
}

impl Value {
    /// Returns true when the value matches a schema kind.
    pub fn matches_kind(&self, kind: ValueKind) -> bool {
        match (self, kind) {
            (Self::Bool(_), ValueKind::Bool) => true,
            (Self::Integer(_), ValueKind::Integer) => true,
            (Self::Text(_), ValueKind::Text) => true,
            (Self::List(list), ValueKind::TextList) => {
                list.is_empty() || list.kind() == Some(ListItemKind::Text)
            }
            _ => false,
        }
    }

    /// Returns the boolean value, if this is a boolean.
    pub const fn as_bool(self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the integer value, if this is an integer.
    pub const fn as_integer(self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the text value, if this is text.
    pub const fn as_text(self) -> Option<Text> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the list value, if this is a list.
    pub const fn as_list(self) -> Option<List> {
        match self {
            Self::List(value) => Some(value),
            _ => None,
        }
    }
}

/// Configuration source layer, from lowest to highest precedence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Layer {
    /// Built-in schema defaults (never stored as an override).
    Default = 0,
    /// Administrator system policy.
    SystemPolicy = 1,
    /// Per-user preferences.
    User = 2,
    /// Per-app or session override on top of user preferences.
    AppOverride = 3,
}

/// Settings page/section metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    /// Startup presentation and mode.
    Startup,
    /// Display, scaling and theme.
    Display,
    /// Audio devices and volumes.
    Audio,
    /// Keyboard, layout and pointer.
    Input,
    /// Language, region, time and measurements.
    Locale,
    /// Network profiles and privacy-preserving hostname.
    Network,
    /// Storage policy and encryption.
    Storage,
    /// Accounts, sign-in and lockout.
    Accounts,
    /// Privacy, telemetry, diagnostics and export.
    Privacy,
    /// Accessibility preferences.
    Accessibility,
    /// Notification banners and Do Not Disturb.
    Notifications,
    /// Per-application permissions.
    Applications,
    /// Update channel and policy.
    Updates,
    /// Backup and rollback snapshots.
    Recovery,
    /// Display blanking and read-only power reporting.
    Power,
}

impl Section {
    /// Stable section identifier used by pages and reset scopes.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Display => "display",
            Self::Audio => "audio",
            Self::Input => "input",
            Self::Locale => "locale",
            Self::Network => "network",
            Self::Storage => "storage",
            Self::Accounts => "accounts",
            Self::Privacy => "privacy",
            Self::Accessibility => "accessibility",
            Self::Notifications => "notifications",
            Self::Applications => "applications",
            Self::Updates => "updates",
            Self::Recovery => "recovery",
            Self::Power => "power",
        }
    }

    /// Human-readable page title for the English baseline.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Startup => "Startup",
            Self::Display => "Display",
            Self::Audio => "Audio",
            Self::Input => "Keyboard and pointer",
            Self::Locale => "Language and region",
            Self::Network => "Network",
            Self::Storage => "Storage",
            Self::Accounts => "Accounts",
            Self::Privacy => "Privacy and diagnostics",
            Self::Accessibility => "Accessibility",
            Self::Notifications => "Notifications",
            Self::Applications => "Application permissions",
            Self::Updates => "Updates",
            Self::Recovery => "Recovery and backups",
            Self::Power => "Power",
        }
    }
}
