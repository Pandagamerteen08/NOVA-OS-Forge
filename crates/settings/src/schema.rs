//! Settings schema, defaults, validation and secret separation.

use crate::SettingsError;
use crate::model::{
    KeyName, List, ListItemKind, MAX_LIST_ITEMS, MAX_TEXT_BYTES, Scalar, Section, Text, Value,
    ValueKind,
};

/// Current settings schema and migration target version.
pub const SCHEMA_VERSION: u32 = 1;

/// Per-app permission capability suffixes under `apps.<id>.<capability>`.
pub const APP_CAPABILITIES: &[&str] = &[
    "network",
    "internet",
    "local-network",
    "microphone",
    "camera",
    "filesystem",
    "notifications",
    "autostart",
    "clipboard",
    "screenshot",
    "background",
];

/// Metadata for one typed settings key.
#[derive(Clone, Copy, Debug)]
pub struct KeySpec {
    /// Full dotted key.
    pub key: &'static str,
    /// Settings page/section.
    pub section: Section,
    /// Value type.
    pub kind: ValueKind,
    /// Requires restart or an apply/preview cycle to take effect.
    pub restart_required: bool,
    /// Administrator policy lock may be applied to this key.
    pub admin_lockable: bool,
    /// Inclusive minimum for integer values.
    pub min_int: i64,
    /// Inclusive maximum for integer values.
    pub max_int: i64,
    /// Allowed text values; an empty slice means the key-specific text rule.
    pub allowed: &'static [&'static str],
    /// Default text for text keys.
    pub default_text: &'static str,
    /// Default integer for integer keys.
    pub default_int: i64,
    /// Default bool for bool keys.
    pub default_bool: bool,
}

#[allow(clippy::too_many_arguments)]
const fn spec(
    key: &'static str,
    section: Section,
    kind: ValueKind,
    restart_required: bool,
    admin_lockable: bool,
    min_int: i64,
    max_int: i64,
    allowed: &'static [&'static str],
    default_text: &'static str,
    default_int: i64,
    default_bool: bool,
) -> KeySpec {
    KeySpec {
        key,
        section,
        kind,
        restart_required,
        admin_lockable,
        min_int,
        max_int,
        allowed,
        default_text,
        default_int,
        default_bool,
    }
}

/// The complete approved static settings schema.
pub const SCHEMA: &[KeySpec] = &[
    spec(
        "startup.mode",
        Section::Startup,
        ValueKind::Text,
        true,
        true,
        0,
        0,
        &[
            "normal",
            "installer",
            "first-run",
            "recovery",
            "safe",
            "diagnostic",
        ],
        "normal",
        0,
        false,
    ),
    spec(
        "startup.motion",
        Section::Startup,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["full", "reduced"],
        "full",
        0,
        false,
    ),
    spec(
        "startup.slow_warning_seconds",
        Section::Startup,
        ValueKind::Integer,
        false,
        true,
        5,
        300,
        &[],
        "",
        25,
        false,
    ),
    spec(
        "display.scale",
        Section::Display,
        ValueKind::Integer,
        true,
        true,
        100,
        200,
        &[],
        "",
        100,
        false,
    ),
    spec(
        "display.text_scale",
        Section::Display,
        ValueKind::Integer,
        false,
        true,
        75,
        200,
        &[],
        "",
        100,
        false,
    ),
    spec(
        "display.linked_scaling",
        Section::Display,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "display.theme",
        Section::Display,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["light", "dark", "high-contrast", "oled"],
        "dark",
        0,
        false,
    ),
    spec(
        "display.accent",
        Section::Display,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["nova-blue", "amber", "teal", "violet"],
        "nova-blue",
        0,
        false,
    ),
    spec(
        "audio.device",
        Section::Audio,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "auto",
        0,
        false,
    ),
    spec(
        "audio.volume",
        Section::Audio,
        ValueKind::Integer,
        false,
        true,
        0,
        100,
        &[],
        "",
        50,
        false,
    ),
    spec(
        "audio.muted",
        Section::Audio,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "audio.safe_max",
        Section::Audio,
        ValueKind::Integer,
        false,
        true,
        0,
        100,
        &[],
        "",
        90,
        false,
    ),
    spec(
        "audio.startup_sound",
        Section::Audio,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "audio.startup_sound_volume",
        Section::Audio,
        ValueKind::Integer,
        false,
        true,
        0,
        100,
        &[],
        "",
        40,
        false,
    ),
    spec(
        "audio.sink_auto_select",
        Section::Audio,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "input.layout",
        Section::Input,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["us"],
        "us",
        0,
        false,
    ),
    spec(
        "input.pointer_speed",
        Section::Input,
        ValueKind::Integer,
        false,
        true,
        0,
        100,
        &[],
        "",
        50,
        false,
    ),
    spec(
        "locale.language",
        Section::Locale,
        ValueKind::Text,
        true,
        true,
        0,
        0,
        &["en"],
        "en",
        0,
        false,
    ),
    spec(
        "locale.region",
        Section::Locale,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["US"],
        "US",
        0,
        false,
    ),
    spec(
        "locale.timezone",
        Section::Locale,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "UTC",
        0,
        false,
    ),
    spec(
        "locale.time_format",
        Section::Locale,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["12h", "24h"],
        "12h",
        0,
        false,
    ),
    spec(
        "locale.measurement",
        Section::Locale,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["imperial", "metric"],
        "imperial",
        0,
        false,
    ),
    spec(
        "network.mode",
        Section::Network,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["dhcp", "static"],
        "dhcp",
        0,
        false,
    ),
    spec(
        "network.hostname",
        Section::Network,
        ValueKind::Text,
        true,
        true,
        0,
        0,
        &[],
        "nova-pc",
        0,
        false,
    ),
    spec(
        "network.static_ip",
        Section::Network,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "network.gateway",
        Section::Network,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "network.dns",
        Section::Network,
        ValueKind::TextList,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "network.auto_connect",
        Section::Network,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "network.discovery_enabled",
        Section::Network,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "storage.removable_policy",
        Section::Storage,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["user-action", "read-only-offer"],
        "user-action",
        0,
        false,
    ),
    spec(
        "storage.temp_quota_mb",
        Section::Storage,
        ValueKind::Integer,
        false,
        true,
        1,
        4096,
        &[],
        "",
        128,
        false,
    ),
    spec(
        "storage.encryption",
        Section::Storage,
        ValueKind::Text,
        true,
        true,
        0,
        0,
        &["off", "system", "system-and-user"],
        "off",
        0,
        false,
    ),
    spec(
        "accounts.sign_in_required",
        Section::Accounts,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "accounts.passwordless_single",
        Section::Accounts,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "accounts.idle_lock_minutes",
        Section::Accounts,
        ValueKind::Integer,
        false,
        true,
        1,
        240,
        &[],
        "",
        15,
        false,
    ),
    spec(
        "accounts.pin_enabled",
        Section::Accounts,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "accounts.guest_enabled",
        Section::Accounts,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.telemetry_crash",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.telemetry_hardware",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.telemetry_usage",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.telemetry_update",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.diagnostics_enabled",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "privacy.diagnostics_retention_days",
        Section::Privacy,
        ValueKind::Integer,
        false,
        true,
        1,
        30,
        &[],
        "",
        7,
        false,
    ),
    spec(
        "privacy.diagnostics_location",
        Section::Privacy,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["system", "user"],
        "system",
        0,
        false,
    ),
    spec(
        "privacy.diagnostics_path",
        Section::Privacy,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "/system/diagnostics",
        0,
        false,
    ),
    spec(
        "diagnostics.runtime_log_level",
        Section::Privacy,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["Error", "Warning", "Info", "Debug"],
        "Info",
        0,
        false,
    ),
    spec(
        "privacy.export_requires_confirmation",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "privacy.update_check_metadata_only",
        Section::Privacy,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "accessibility.reduced_motion",
        Section::Accessibility,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "accessibility.screen_reader",
        Section::Accessibility,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "accessibility.tts_enabled",
        Section::Accessibility,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "accessibility.tts_voice",
        Section::Accessibility,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &[],
        "en-us-local",
        0,
        false,
    ),
    spec(
        "accessibility.captions",
        Section::Accessibility,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "notifications.enabled",
        Section::Notifications,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "notifications.dnd",
        Section::Notifications,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "updates.channel",
        Section::Updates,
        ValueKind::Text,
        true,
        true,
        0,
        0,
        &["stable", "development"],
        "stable",
        0,
        false,
    ),
    spec(
        "updates.policy",
        Section::Updates,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["notify", "auto-security", "manual"],
        "notify",
        0,
        false,
    ),
    spec(
        "updates.repo",
        Section::Updates,
        ValueKind::Text,
        false,
        true,
        0,
        0,
        &["official", "local"],
        "official",
        0,
        false,
    ),
    spec(
        "recovery.backups_enabled",
        Section::Recovery,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        false,
    ),
    spec(
        "recovery.rollback_snapshots",
        Section::Recovery,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "recovery.media_reminder",
        Section::Recovery,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "power.dim_timeout_minutes",
        Section::Power,
        ValueKind::Integer,
        false,
        true,
        1,
        60,
        &[],
        "",
        5,
        false,
    ),
    spec(
        "power.blank_timeout_minutes",
        Section::Power,
        ValueKind::Integer,
        false,
        true,
        1,
        120,
        &[],
        "",
        10,
        false,
    ),
    spec(
        "power.battery_reporting",
        Section::Power,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
    spec(
        "power.thermal_reporting",
        Section::Power,
        ValueKind::Bool,
        false,
        true,
        0,
        0,
        &[],
        "",
        0,
        true,
    ),
];

fn is_banned_segment(segment: &str) -> bool {
    matches!(
        segment,
        "password"
            | "passwords"
            | "passwd"
            | "passphrase"
            | "passphrases"
            | "secret"
            | "secrets"
            | "token"
            | "tokens"
            | "pin"
            | "pins"
            | "key"
            | "keys"
            | "credential"
            | "credentials"
    ) || segment.ends_with("_key")
        || segment.ends_with("_password")
        || segment.ends_with("_passwd")
        || segment.ends_with("_secret")
        || segment.ends_with("_token")
}

/// Returns true for secret-like key names that must never enter this store.
///
/// This includes exact secret segments such as `accounts.password` and
/// `apps.org.example.api_key`, and case variants of those segments.
pub fn is_secret_key(text: &str) -> bool {
    let mut start = 0usize;
    let bytes = text.as_bytes();
    for (index, &byte) in bytes.iter().enumerate() {
        if byte == b'.' {
            if segment_is_secret(&bytes[start..index]) {
                return true;
            }
            start = index + 1;
        }
    }
    segment_is_secret(&bytes[start..])
}

fn segment_is_secret(bytes: &[u8]) -> bool {
    let len = bytes.len().min(64);
    let mut lower = [0u8; 64];
    for (index, &byte) in bytes[..len].iter().enumerate() {
        lower[index] = byte.to_ascii_lowercase();
    }
    if let Ok(text) = core::str::from_utf8(&lower[..len]) {
        is_banned_segment(text)
    } else {
        false
    }
}

/// Returns true when `text` is a valid reverse-domain application identifier.
pub fn valid_app_id(text: &str) -> bool {
    if text.is_empty() || text.len() > 64 || !text.contains('.') {
        return false;
    }
    let mut labels = 0usize;
    for label in text.split('.') {
        labels += 1;
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 32 {
            return false;
        }
        if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
            return false;
        }
        if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit()
        {
            return false;
        }
        for &byte in bytes {
            if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') {
                return false;
            }
        }
    }
    labels >= 2
}

/// Parses `apps.<app-id>.<capability>` into its two parts.
pub fn parse_app_key(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("apps.")?;
    let split = rest.rfind('.')?;
    let app_id = &rest[..split];
    let capability = &rest[split + 1..];
    if !valid_app_id(app_id) || !APP_CAPABILITIES.contains(&capability) {
        return None;
    }
    Some((app_id, capability))
}

/// Returns the schema specification for a static key.
pub fn key_spec(key: &str) -> Option<&'static KeySpec> {
    SCHEMA.iter().find(|spec| spec.key == key)
}

/// Returns the section for a registered static or dynamic key.
pub fn section_for_key(key: &KeyName) -> Option<Section> {
    if let Some(spec) = key_spec(key.as_str()) {
        Some(spec.section)
    } else if parse_app_key(key.as_str()).is_some() {
        Some(Section::Applications)
    } else {
        None
    }
}

/// Validates that a key is safe and registered in the schema.
pub fn validate_key_registered(text: &str) -> Result<KeyName, SettingsError> {
    if is_secret_key(text) {
        return Err(SettingsError::SecretRejected);
    }
    let key = KeyName::new(text)?;
    if key_spec(text).is_some() || parse_app_key(text).is_some() {
        Ok(key)
    } else {
        Err(SettingsError::UnknownKey)
    }
}

/// Returns the default value for a registered key.
pub fn default_value(key: &str) -> Option<Value> {
    if parse_app_key(key).is_some() {
        return Some(Value::Bool(false));
    }
    let spec = key_spec(key)?;
    match spec.kind {
        ValueKind::Bool => Some(Value::Bool(spec.default_bool)),
        ValueKind::Integer => Some(Value::Integer(spec.default_int)),
        ValueKind::Text => Text::new(spec.default_text).ok().map(Value::Text),
        ValueKind::TextList => Some(Value::List(List::empty())),
    }
}

/// Returns true when a key requires restart or preview/apply to take effect.
pub fn requires_restart(key: &str) -> bool {
    key_spec(key).is_some_and(|spec| spec.restart_required)
}

fn valid_ipv4(text: &str) -> bool {
    if text.is_empty() || text.len() > 15 {
        return false;
    }
    let mut parts = 0usize;
    for part in text.split('.') {
        parts += 1;
        if parts > 4 || part.is_empty() || part.len() > 3 {
            return false;
        }
        if part.len() > 1 && part.starts_with('0') {
            return false;
        }
        let mut value = 0u16;
        for &byte in part.as_bytes() {
            if !byte.is_ascii_digit() {
                return false;
            }
            value = value * 10 + u16::from(byte - b'0');
        }
        if value > 255 {
            return false;
        }
    }
    parts == 4
}

fn looks_hardware_derived(hostname: &str) -> bool {
    let lowered = hostname;
    if lowered.starts_with("serial") || lowered.starts_with("mac-") || lowered.starts_with("uuid-")
    {
        return true;
    }
    let mut compact_hex = 0usize;
    for byte in lowered.bytes() {
        if byte.is_ascii_hexdigit() {
            compact_hex += 1;
        } else if byte == b'-' || byte == b':' {
            continue;
        } else {
            return false;
        }
    }
    compact_hex == 12
}

fn valid_hostname(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return false;
    }
    for &byte in bytes {
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') {
            return false;
        }
    }
    !looks_hardware_derived(text)
}

fn valid_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 2 || bytes.len() > MAX_TEXT_BYTES || bytes[0] != b'/' {
        return false;
    }
    if text.contains("..") {
        return false;
    }
    for &byte in bytes {
        if byte < 0x20 || byte == 0x7f {
            return false;
        }
    }
    true
}

fn valid_timezone(text: &str) -> bool {
    if text.is_empty() || text.len() > 48 || text.starts_with('/') || text.contains("..") {
        return false;
    }
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'+' | b'-'))
}

fn valid_voice(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

/// Validates a value against the registered key and the approved constraints.
pub fn validate_value(key: &str, value: &Value) -> Result<(), SettingsError> {
    let _ = validate_key_registered(key)?;
    if parse_app_key(key).is_some() {
        return match value {
            Value::Bool(_) => Ok(()),
            _ => Err(SettingsError::InvalidValue),
        };
    }
    let spec = key_spec(key).ok_or(SettingsError::UnknownKey)?;
    if !value.matches_kind(spec.kind) {
        return Err(SettingsError::InvalidValue);
    }
    match value {
        Value::Bool(_) => Ok(()),
        Value::Integer(integer) => {
            if *integer < spec.min_int || *integer > spec.max_int {
                Err(SettingsError::InvalidValue)
            } else {
                Ok(())
            }
        }
        Value::Text(text) => {
            let text = text.as_str();
            if !spec.allowed.is_empty() && !spec.allowed.contains(&text) {
                return Err(SettingsError::InvalidValue);
            }
            match key {
                "network.hostname" => {
                    if !valid_hostname(text) {
                        return Err(SettingsError::InvalidValue);
                    }
                }
                "network.static_ip" | "network.gateway" => {
                    if !text.is_empty() && !valid_ipv4(text) {
                        return Err(SettingsError::InvalidValue);
                    }
                }
                "privacy.diagnostics_path" => {
                    if !valid_path(text) {
                        return Err(SettingsError::InvalidValue);
                    }
                }
                "locale.timezone" => {
                    if !valid_timezone(text) {
                        return Err(SettingsError::InvalidValue);
                    }
                }
                "audio.device" => {
                    if text.is_empty() {
                        return Err(SettingsError::InvalidValue);
                    }
                }
                "accessibility.tts_voice" if !valid_voice(text) => {
                    return Err(SettingsError::InvalidValue);
                }
                _ => {}
            }
            Ok(())
        }
        Value::List(list) => {
            if list.len() > MAX_LIST_ITEMS {
                return Err(SettingsError::Capacity);
            }
            for item in list.as_slice() {
                if item.kind() != ListItemKind::Text {
                    return Err(SettingsError::InvalidValue);
                }
                if key == "network.dns"
                    && matches!(item, Scalar::Text(text) if !valid_ipv4(text.as_str()))
                {
                    return Err(SettingsError::InvalidValue);
                }
            }
            Ok(())
        }
    }
}

/// A label that points to one entry in the separate protected secret store.
///
/// It stores no secret bytes: only the key identifier and the owning service
/// scope. Passwords, PINs, tokens and recovery keys must never be placed in
/// the settings store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecretReference {
    key_id: Text,
    store_scope: Text,
}

impl SecretReference {
    /// Creates a secret reference label from a non-empty key ID and scope.
    pub fn new(key_id: &str, scope: &str) -> Result<Self, SettingsError> {
        if key_id.is_empty() || scope.is_empty() {
            return Err(SettingsError::InvalidValue);
        }
        if key_id.len() > MAX_TEXT_BYTES || scope.len() > MAX_TEXT_BYTES {
            return Err(SettingsError::Capacity);
        }
        Ok(Self {
            key_id: Text::new(key_id)?,
            store_scope: Text::new(scope)?,
        })
    }

    /// Returns the key identifier as bounded text.
    pub fn key_id_text(self) -> Text {
        self.key_id
    }

    /// Returns the owning service scope as bounded text.
    pub fn store_scope(self) -> Text {
        self.store_scope
    }
}
