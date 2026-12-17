//! Service identifiers, versions, capabilities and manifest value types.

use core::fmt;

use crate::ServiceError;

/// Maximum stored byte length of a reverse-domain service identifier.
pub const MAX_SERVICE_ID_BYTES: usize = 48;
/// Maximum entries in one dependency list.
pub const MAX_DEPENDENCIES: usize = 6;
/// Maximum entries in one capability list.
pub const MAX_CAPABILITIES: usize = 8;

/// A validated, immutable reverse-domain service identifier.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub struct ServiceId {
    bytes: [u8; MAX_SERVICE_ID_BYTES],
    len: u8,
}

impl ServiceId {
    /// Returns an empty, invalid identifier placeholder.
    pub const fn empty() -> Self {
        Self {
            bytes: [0; MAX_SERVICE_ID_BYTES],
            len: 0,
        }
    }

    /// Parses a lowercase reverse-domain identifier such as `org.nova.storage`.
    ///
    /// An identifier must have at least two dot-separated labels. Each label
    /// must be 1..=32 lowercase ASCII letters, digits or hyphens, start and end
    /// with a letter or digit, and contain no empty label.
    pub fn parse(input: &str) -> Result<Self, ServiceError> {
        let source = input.as_bytes();
        if source.is_empty() || source.len() > MAX_SERVICE_ID_BYTES {
            return Err(ServiceError::InvalidId);
        }

        let mut bytes = [0u8; MAX_SERVICE_ID_BYTES];
        let mut labels = 0usize;
        let mut label_start = 0usize;
        let mut index = 0usize;

        while index < source.len() {
            let byte = source[index];
            let is_dot = byte == b'.';
            if is_dot {
                let label_len = index - label_start;
                if !(1..=32).contains(&label_len) {
                    return Err(ServiceError::InvalidId);
                }
                if !is_label_boundary(source[label_start]) || !is_label_boundary(source[index - 1])
                {
                    return Err(ServiceError::InvalidId);
                }
                labels += 1;
                if labels > 8 {
                    return Err(ServiceError::InvalidId);
                }
                label_start = index + 1;
            } else if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-') {
                return Err(ServiceError::InvalidId);
            }
            bytes[index] = byte;
            index += 1;
        }

        let last_len = source.len() - label_start;
        if !(1..=32).contains(&last_len)
            || !is_label_boundary(source[label_start])
            || !is_label_boundary(source[source.len() - 1])
        {
            return Err(ServiceError::InvalidId);
        }
        labels += 1;
        if labels < 2 {
            return Err(ServiceError::InvalidId);
        }

        Ok(Self {
            bytes,
            len: source.len() as u8,
        })
    }

    /// Returns the identifier text. The stored bytes are always valid ASCII.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }

    /// Returns the stored byte length.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Returns true for the empty placeholder.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

fn is_label_boundary(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

impl fmt::Debug for ServiceId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("ServiceId")
            .field(&self.as_str())
            .finish()
    }
}

/// Semantic version `major.minor.patch` with 16-bit components.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
    pub patch: u16,
}

impl Version {
    /// Creates a version value.
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses exactly three decimal components with no leading zeros.
    pub fn parse(input: &str) -> Result<Self, ServiceError> {
        let mut parts = input.split('.');
        let major = parse_component(parts.next())?;
        let minor = parse_component(parts.next())?;
        let patch = parse_component(parts.next())?;
        if parts.next().is_some() {
            return Err(ServiceError::InvalidVersion);
        }
        Ok(Self::new(major, minor, patch))
    }
}

fn parse_component(component: Option<&str>) -> Result<u16, ServiceError> {
    let text = component.ok_or(ServiceError::InvalidVersion)?;
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 5 || (bytes.len() > 1 && bytes[0] == b'0') {
        return Err(ServiceError::InvalidVersion);
    }
    let mut value = 0u32;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(ServiceError::InvalidVersion);
        }
        value = value
            .checked_mul(10)
            .and_then(|item| item.checked_add(u32::from(*byte - b'0')))
            .ok_or(ServiceError::InvalidVersion)?;
    }
    u16::try_from(value).map_err(|_| ServiceError::InvalidVersion)
}

/// Capability that a service may declare or receive through the broker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    StorageRead,
    StorageWrite,
    NetworkClient,
    NetworkListen,
    AudioOutput,
    AudioCapture,
    DeviceAccess,
    DisplayPresent,
    InputRead,
    ServiceControl,
    SettingsRead,
    SettingsWrite,
    NotificationPost,
    AccessibilityTree,
}

impl Capability {
    /// Parses a manifest capability name.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "storage-read" => Self::StorageRead,
            "storage-write" => Self::StorageWrite,
            "network-client" => Self::NetworkClient,
            "network-listen" => Self::NetworkListen,
            "audio-output" => Self::AudioOutput,
            "audio-capture" => Self::AudioCapture,
            "device-access" => Self::DeviceAccess,
            "display-present" => Self::DisplayPresent,
            "input-read" => Self::InputRead,
            "service-control" => Self::ServiceControl,
            "settings-read" => Self::SettingsRead,
            "settings-write" => Self::SettingsWrite,
            "notification-post" => Self::NotificationPost,
            "accessibility-tree" => Self::AccessibilityTree,
            _ => return None,
        })
    }

    /// Returns the canonical manifest name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StorageRead => "storage-read",
            Self::StorageWrite => "storage-write",
            Self::NetworkClient => "network-client",
            Self::NetworkListen => "network-listen",
            Self::AudioOutput => "audio-output",
            Self::AudioCapture => "audio-capture",
            Self::DeviceAccess => "device-access",
            Self::DisplayPresent => "display-present",
            Self::InputRead => "input-read",
            Self::ServiceControl => "service-control",
            Self::SettingsRead => "settings-read",
            Self::SettingsWrite => "settings-write",
            Self::NotificationPost => "notification-post",
            Self::AccessibilityTree => "accessibility-tree",
        }
    }

    /// Returns true for capabilities that a third-party service cannot obtain.
    pub const fn is_privileged(self) -> bool {
        matches!(
            self,
            Self::StorageWrite
                | Self::NetworkListen
                | Self::AudioCapture
                | Self::DeviceAccess
                | Self::DisplayPresent
                | Self::InputRead
                | Self::ServiceControl
                | Self::AccessibilityTree
        )
    }
}

/// Service lifecycle trigger bits.
pub mod trigger {
    pub const BOOT: u16 = 1 << 0;
    pub const ON_DEMAND: u16 = 1 << 1;
    pub const IPC_ENDPOINT: u16 = 1 << 2;
    pub const DEVICE: u16 = 1 << 3;
    pub const USER_SESSION: u16 = 1 << 4;
    pub const ALL: u16 = BOOT | ON_DEMAND | IPC_ENDPOINT | DEVICE | USER_SESSION;
}

/// Parses one manifest trigger name into its bit.
pub fn parse_trigger(text: &str) -> Option<u16> {
    Some(match text {
        "boot" => trigger::BOOT,
        "on-demand" => trigger::ON_DEMAND,
        "ipc" => trigger::IPC_ENDPOINT,
        "device" => trigger::DEVICE,
        "user-session" | "session" => trigger::USER_SESSION,
        _ => return None,
    })
}

/// Service class that determines startup ordering and protection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceClass {
    BuiltinCritical,
    OptionalSystem,
    UserSession,
}

/// Where a service definition originates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceOrigin {
    Builtin,
    SignedOfficial,
    ThirdParty,
}

/// How many instances a service may run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstanceMode {
    SingleSystem,
    PerUserSession,
}

/// A fixed-capacity list of dependency identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceIdList {
    items: [ServiceId; MAX_DEPENDENCIES],
    len: u8,
}

impl ServiceIdList {
    pub const fn empty() -> Self {
        Self {
            items: [ServiceId::empty(); MAX_DEPENDENCIES],
            len: 0,
        }
    }

    pub fn push(&mut self, id: ServiceId) -> Result<(), ServiceError> {
        let len = self.len as usize;
        if len >= MAX_DEPENDENCIES {
            return Err(ServiceError::Capacity);
        }
        if self.items[..len].contains(&id) {
            return Err(ServiceError::DuplicateDependency);
        }
        self.items[len] = id;
        self.len += 1;
        Ok(())
    }

    pub fn iter(&self) -> core::slice::Iter<'_, ServiceId> {
        self.items[..self.len as usize].iter()
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A fixed-capacity list of capabilities.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapabilityList {
    items: [Option<Capability>; MAX_CAPABILITIES],
    len: u8,
}

impl CapabilityList {
    pub const fn empty() -> Self {
        Self {
            items: [None; MAX_CAPABILITIES],
            len: 0,
        }
    }

    pub fn push(&mut self, capability: Capability) -> Result<(), ServiceError> {
        let len = self.len as usize;
        if len >= MAX_CAPABILITIES {
            return Err(ServiceError::Capacity);
        }
        if self.contains(capability) {
            return Ok(());
        }
        self.items[len] = Some(capability);
        self.len += 1;
        Ok(())
    }

    pub fn contains(&self, capability: Capability) -> bool {
        self.items[..self.len as usize].contains(&Some(capability))
    }

    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.items[..self.len as usize]
            .iter()
            .filter_map(|item| *item)
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Complete validated service definition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceDefinition {
    pub id: ServiceId,
    pub version: Version,
    pub class: ServiceClass,
    pub origin: ServiceOrigin,
    pub triggers: u16,
    pub requires: ServiceIdList,
    pub wants: ServiceIdList,
    pub capabilities: CapabilityList,
    pub autostart: bool,
    pub instance: InstanceMode,
}

impl ServiceDefinition {
    /// Builds a definition with empty dependency and capability lists.
    pub fn new(
        id: ServiceId,
        version: Version,
        class: ServiceClass,
        origin: ServiceOrigin,
    ) -> Self {
        let default_trigger = match class {
            ServiceClass::UserSession => trigger::USER_SESSION,
            ServiceClass::BuiltinCritical => trigger::BOOT,
            ServiceClass::OptionalSystem => trigger::ON_DEMAND,
        };
        Self {
            id,
            version,
            class,
            origin,
            triggers: default_trigger,
            requires: ServiceIdList::empty(),
            wants: ServiceIdList::empty(),
            capabilities: CapabilityList::empty(),
            autostart: matches!(class, ServiceClass::BuiltinCritical),
            instance: match class {
                ServiceClass::UserSession => InstanceMode::PerUserSession,
                _ => InstanceMode::SingleSystem,
            },
        }
    }

    /// Returns true when this definition has a given trigger bit.
    pub const fn has_trigger(&self, bit: u16) -> bool {
        self.triggers & bit != 0
    }

    /// Returns true when this definition is a boot service.
    pub const fn is_boot_service(&self) -> bool {
        !matches!(self.class, ServiceClass::UserSession)
            && (self.has_trigger(trigger::BOOT) || self.autostart)
    }
}
