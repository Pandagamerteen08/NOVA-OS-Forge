//! Bounded package identifiers, semantic versions, permissions and metadata.

use core::cmp::Ordering;
use core::fmt;

use nova_formats::Digest32;

use crate::error::PackageError;

/// Maximum byte length of a package identifier.
pub const MAX_ID_BYTES: usize = 64;
/// Maximum byte length of a local user label.
pub const MAX_USER_BYTES: usize = 32;
/// Maximum byte length of a path stored in package metadata.
pub const MAX_PATH_BYTES: usize = 128;
/// Maximum length of a rendered semantic version.
pub const MAX_VERSION_TEXT_BYTES: usize = 64;
/// Maximum files tracked in one package or snapshot.
pub const MAX_PACKAGE_FILES: usize = 16;
/// Maximum dependencies declared by one package.
pub const MAX_PACKAGE_DEPS: usize = 8;
/// Maximum declared conflicts for one catalog entry.
pub const MAX_PACKAGE_CONFLICTS: usize = 4;
/// Maximum installed packages tracked in the bounded database.
pub const MAX_PACKAGES: usize = 8;
/// Maximum entries in the bounded history ring.
pub const MAX_HISTORY: usize = 32;
/// Maximum candidate packages in a catalog.
pub const MAX_CATALOG: usize = 16;
/// Maximum packages in one resolution plan.
pub const MAX_PLAN: usize = 12;
/// Maximum constraints collected for one package identifier.
pub const MAX_CONSTRAINTS_PER_ID: usize = 4;
/// Maximum byte length of an installed full path.
pub const MAX_INSTALL_PATH_BYTES: usize = 256;

fn validate_dotted_id(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_ID_BYTES {
        return false;
    }
    for segment in value.split('.') {
        if segment.is_empty() || segment.len() > 32 {
            return false;
        }
        if !segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        {
            return false;
        }
    }
    true
}

/// A validated reverse-domain style package identifier.
#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub struct PackageId {
    bytes: [u8; MAX_ID_BYTES],
    len: u8,
}

impl PackageId {
    /// Parses and validates a package identifier.
    pub fn parse(value: &str) -> Result<Self, PackageError> {
        if !validate_dotted_id(value) {
            return Err(PackageError::InvalidId);
        }
        let mut id = Self {
            bytes: [0u8; MAX_ID_BYTES],
            len: value.len() as u8,
        };
        id.bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(id)
    }

    /// Returns the identifier text.
    pub fn as_str(&self) -> &str {
        // Safety: bytes are copied only from a validated `&str`.
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns the raw validated bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

impl fmt::Debug for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PackageId").field(&self.as_str()).finish()
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Ord for PackageId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl PartialOrd for PackageId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A validated local user name used for per-user install paths.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct UserLabel {
    bytes: [u8; MAX_USER_BYTES],
    len: u8,
}

impl UserLabel {
    /// An empty label, used for system-scope packages.
    pub const EMPTY: Self = Self {
        bytes: [0u8; MAX_USER_BYTES],
        len: 0,
    };

    /// Validates a local user label using the namespace naming rules.
    pub fn parse(value: &str) -> Result<Self, PackageError> {
        let bytes = value.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_USER_BYTES {
            return Err(PackageError::InvalidUser);
        }
        if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
            return Err(PackageError::InvalidUser);
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        {
            return Err(PackageError::InvalidUser);
        }
        let mut label = Self::EMPTY;
        label.bytes[..value.len()].copy_from_slice(bytes);
        label.len = value.len() as u8;
        Ok(label)
    }

    /// Returns the label text, or an empty string for system packages.
    pub fn as_str(&self) -> &str {
        // Safety: bytes are copied only from a validated `&str`.
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    /// Returns true for the empty system label.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl fmt::Debug for UserLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("UserLabel").field(&self.as_str()).finish()
    }
}

impl Ord for UserLabel {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for UserLabel {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Bounded semantic-version prerelease text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Prerelease {
    bytes: [u8; 24],
    len: u8,
}

impl Prerelease {
    fn parse(text: &str) -> Result<Self, PackageError> {
        if text.is_empty() || text.len() > 24 {
            return Err(PackageError::InvalidVersion);
        }
        for identifier in text.split('.') {
            if identifier.is_empty() {
                return Err(PackageError::InvalidVersion);
            }
            if !identifier
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(PackageError::InvalidVersion);
            }
            if identifier.bytes().all(|b| b.is_ascii_digit())
                && identifier.len() > 1
                && identifier.starts_with('0')
            {
                return Err(PackageError::InvalidVersion);
            }
        }
        let mut out = Self {
            bytes: [0u8; 24],
            len: text.len() as u8,
        };
        out.bytes[..text.len()].copy_from_slice(text.as_bytes());
        Ok(out)
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

fn compare_prerelease(left: &Prerelease, right: &Prerelease) -> Ordering {
    let mut a = left.as_str().split('.');
    let mut b = right.as_str().split('.');
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let x_num = x.bytes().all(|c| c.is_ascii_digit());
                let y_num = y.bytes().all(|c| c.is_ascii_digit());
                let ordering = match (x_num, y_num) {
                    (true, true) => {
                        let xv = x.parse::<u64>().unwrap_or(u64::MAX);
                        let yv = y.parse::<u64>().unwrap_or(u64::MAX);
                        xv.cmp(&yv)
                    }
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => x.as_bytes().cmp(y.as_bytes()),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
        }
    }
}

/// A semantic version with optional prerelease identifiers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version {
    /// Major component.
    pub major: u32,
    /// Minor component.
    pub minor: u32,
    /// Patch component.
    pub patch: u32,
    prerelease: Option<Prerelease>,
}

impl Version {
    /// Creates a stable `major.minor.patch` version.
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
            prerelease: None,
        }
    }

    /// Parses `major.minor.patch[-prerelease]`.
    pub fn parse(text: &str) -> Result<Self, PackageError> {
        if text.is_empty() || text.len() > MAX_VERSION_TEXT_BYTES {
            return Err(PackageError::InvalidVersion);
        }
        if text.contains('+') {
            return Err(PackageError::InvalidVersion);
        }
        let (core, prerelease) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(Prerelease::parse(pre)?)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let parse_part = |value: Option<&str>| -> Result<u32, PackageError> {
            let part = value.ok_or(PackageError::InvalidVersion)?;
            if part.is_empty() || part.len() > 5 {
                return Err(PackageError::InvalidVersion);
            }
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(PackageError::InvalidVersion);
            }
            if part.len() > 1 && part.starts_with('0') {
                return Err(PackageError::InvalidVersion);
            }
            part.parse::<u32>()
                .map_err(|_| PackageError::InvalidVersion)
        };
        let major = parse_part(parts.next())?;
        let minor = parse_part(parts.next())?;
        let patch = parse_part(parts.next())?;
        if parts.next().is_some() {
            return Err(PackageError::InvalidVersion);
        }
        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    /// Returns true when this is a prerelease version.
    pub const fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }

    /// Writes the version into `out` and returns the number of bytes used.
    pub fn write_into(
        &self,
        out: &mut [u8; MAX_VERSION_TEXT_BYTES],
    ) -> Result<usize, PackageError> {
        use core::fmt::Write;

        struct Writer<'a> {
            out: &'a mut [u8; MAX_VERSION_TEXT_BYTES],
            len: usize,
        }
        impl fmt::Write for Writer<'_> {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
                if end > MAX_VERSION_TEXT_BYTES {
                    return Err(fmt::Error);
                }
                self.out[self.len..end].copy_from_slice(s.as_bytes());
                self.len = end;
                Ok(())
            }
        }
        let mut writer = Writer { out, len: 0 };
        write!(writer, "{}.{}.{}", self.major, self.minor, self.patch)
            .map_err(|_| PackageError::InvalidVersion)?;
        if let Some(pre) = self.prerelease {
            write!(writer, "-{}", pre.as_str()).map_err(|_| PackageError::InvalidVersion)?;
        }
        Ok(writer.len)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let core =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }
        match (self.prerelease, other.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => compare_prerelease(&a, &b),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = self.prerelease {
            write!(f, "-{}", pre.as_str())?;
        }
        Ok(())
    }
}

/// Version constraint syntax accepted by package manifests and local requests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VersionConstraint {
    /// Any version.
    Any,
    /// Exactly this version.
    Exact(Version),
    /// Compatible caret range (`^`).
    Caret(Version),
    /// Tilde range (`~`).
    Tilde(Version),
    /// Minimum version (`>=`).
    Min(Version),
}

impl VersionConstraint {
    /// Returns true when `version` satisfies this constraint.
    pub fn matches(&self, version: Version) -> bool {
        match *self {
            Self::Any => true,
            Self::Exact(required) => version == required,
            Self::Caret(base) => {
                if version < base {
                    return false;
                }
                let upper = if base.major > 0 {
                    Version::new(base.major.saturating_add(1), 0, 0)
                } else if base.minor > 0 {
                    Version::new(0, base.minor.saturating_add(1), 0)
                } else {
                    Version::new(0, 0, base.patch.saturating_add(1))
                };
                version < upper
            }
            Self::Tilde(base) => {
                if version < base {
                    return false;
                }
                let upper = Version::new(base.major, base.minor.saturating_add(1), 0);
                version < upper
            }
            Self::Min(base) => version >= base,
        }
    }
}

/// Package installation scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageScope {
    /// System-managed package under `/system/apps`.
    System,
    /// Per-user package under `/users/<name>/apps`.
    User,
}

/// Declared app/service permission names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    /// Read/write user-document storage.
    FilesUserData,
    /// Access system storage areas.
    FilesSystem,
    /// Loopback/local network services only.
    NetworkLocal,
    /// Internet network access.
    NetworkInternet,
    /// Play audio.
    AudioPlayback,
    /// Capture audio with a visible indicator.
    AudioCapture,
    /// Receive input devices.
    DeviceInput,
    /// Access camera devices with a visible indicator.
    DeviceCamera,
    /// Send notifications.
    Notifications,
    /// Access the clipboard broker.
    Clipboard,
    /// Capture the screen.
    ScreenCapture,
    /// Start automatically at login/boot.
    Autostart,
    /// Run a declared background role.
    Background,
    /// Export diagnostics with explicit consent.
    DiagnosticsExport,
    /// Manage other services.
    ServiceControl,
}

impl Permission {
    /// Returns the single-bit permission mask.
    pub const fn bit(self) -> Permissions {
        match self {
            Self::FilesUserData => Permissions::FILES_USER_DATA,
            Self::FilesSystem => Permissions::FILES_SYSTEM,
            Self::NetworkLocal => Permissions::NETWORK_LOCAL,
            Self::NetworkInternet => Permissions::NETWORK_INTERNET,
            Self::AudioPlayback => Permissions::AUDIO_PLAYBACK,
            Self::AudioCapture => Permissions::AUDIO_CAPTURE,
            Self::DeviceInput => Permissions::DEVICE_INPUT,
            Self::DeviceCamera => Permissions::DEVICE_CAMERA,
            Self::Notifications => Permissions::NOTIFICATIONS,
            Self::Clipboard => Permissions::CLIPBOARD,
            Self::ScreenCapture => Permissions::SCREEN_CAPTURE,
            Self::Autostart => Permissions::AUTOSTART,
            Self::Background => Permissions::BACKGROUND,
            Self::DiagnosticsExport => Permissions::DIAGNOSTICS_EXPORT,
            Self::ServiceControl => Permissions::SERVICE_CONTROL,
        }
    }

    /// Returns the stable permission token accepted in signed manifests.
    pub const fn name(self) -> &'static str {
        match self {
            Self::FilesUserData => "files.user-data",
            Self::FilesSystem => "files.system",
            Self::NetworkLocal => "network.local",
            Self::NetworkInternet => "network.internet",
            Self::AudioPlayback => "audio.playback",
            Self::AudioCapture => "audio.capture",
            Self::DeviceInput => "device.input",
            Self::DeviceCamera => "device.camera",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
            Self::ScreenCapture => "screen.capture",
            Self::Autostart => "autostart",
            Self::Background => "background",
            Self::DiagnosticsExport => "diagnostics.export",
            Self::ServiceControl => "service.control",
        }
    }

    /// Parses a known permission token.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "files.user-data" => Some(Self::FilesUserData),
            "files.system" => Some(Self::FilesSystem),
            "network.local" => Some(Self::NetworkLocal),
            "network.internet" => Some(Self::NetworkInternet),
            "audio.playback" => Some(Self::AudioPlayback),
            "audio.capture" => Some(Self::AudioCapture),
            "device.input" => Some(Self::DeviceInput),
            "device.camera" => Some(Self::DeviceCamera),
            "notifications" => Some(Self::Notifications),
            "clipboard" => Some(Self::Clipboard),
            "screen.capture" => Some(Self::ScreenCapture),
            "autostart" => Some(Self::Autostart),
            "background" => Some(Self::Background),
            "diagnostics.export" => Some(Self::DiagnosticsExport),
            "service.control" => Some(Self::ServiceControl),
            _ => None,
        }
    }
}

/// Checked permission bitmask.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Permissions(pub u32);

impl Permissions {
    /// No permissions.
    pub const NONE: Self = Self(0);
    /// User-data file access.
    pub const FILES_USER_DATA: Self = Self(1 << 0);
    /// System file access.
    pub const FILES_SYSTEM: Self = Self(1 << 1);
    /// Local network access.
    pub const NETWORK_LOCAL: Self = Self(1 << 2);
    /// Internet access.
    pub const NETWORK_INTERNET: Self = Self(1 << 3);
    /// Audio playback.
    pub const AUDIO_PLAYBACK: Self = Self(1 << 4);
    /// Audio capture.
    pub const AUDIO_CAPTURE: Self = Self(1 << 5);
    /// Input device access.
    pub const DEVICE_INPUT: Self = Self(1 << 6);
    /// Camera access.
    pub const DEVICE_CAMERA: Self = Self(1 << 7);
    /// Notifications.
    pub const NOTIFICATIONS: Self = Self(1 << 8);
    /// Clipboard broker.
    pub const CLIPBOARD: Self = Self(1 << 9);
    /// Screen capture.
    pub const SCREEN_CAPTURE: Self = Self(1 << 10);
    /// Automatic startup.
    pub const AUTOSTART: Self = Self(1 << 11);
    /// Background role.
    pub const BACKGROUND: Self = Self(1 << 12);
    /// Diagnostics export.
    pub const DIAGNOSTICS_EXPORT: Self = Self(1 << 13);
    /// Service control.
    pub const SERVICE_CONTROL: Self = Self(1 << 14);
    /// All defined permissions.
    pub const ALL: Self = Self((1 << 15) - 1);

    /// Returns true when every bit in `required` is present.
    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// Returns true when no bits are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Union of two masks.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Bits in `self` that are not in `other`.
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Returns true when `self` contains no bits outside `allowed`.
    pub const fn is_subset_of(self, allowed: Self) -> bool {
        self.0 & !allowed.0 == 0
    }
}

/// A package-relative path validated against traversal and script rules.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PackagePath {
    bytes: [u8; MAX_PATH_BYTES],
    len: u8,
}

impl PackagePath {
    /// Validates a package-relative path.
    pub fn parse(value: &str) -> Result<Self, PackageError> {
        if value.len() > MAX_PATH_BYTES {
            return Err(PackageError::InvalidPath);
        }
        nova_formats::validate_archive_path(value).map_err(|_| PackageError::InvalidPath)?;
        let mut path = Self {
            bytes: [0u8; MAX_PATH_BYTES],
            len: value.len() as u8,
        };
        path.bytes[..value.len()].copy_from_slice(value.as_bytes());
        Ok(path)
    }

    /// Returns the relative path text.
    pub fn as_str(&self) -> &str {
        // Safety: bytes are copied only from a validated `&str`.
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }
}

impl fmt::Debug for PackagePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PackagePath").field(&self.as_str()).finish()
    }
}

impl Ord for PackagePath {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for PackagePath {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One dependency edge with a version constraint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dependency {
    /// Required package identifier.
    pub id: PackageId,
    /// Acceptable versions.
    pub constraint: VersionConstraint,
}

impl Dependency {
    /// Creates a dependency.
    pub const fn new(id: PackageId, constraint: VersionConstraint) -> Self {
        Self { id, constraint }
    }

    /// Parses `id`, `id=1.2.3`, `id^1.2.3`, `id~1.2.3` or `id>=1.2.3`.
    pub fn parse(text: &str) -> Result<Self, PackageError> {
        if text.is_empty() || text.len() > 96 {
            return Err(PackageError::InvalidConstraint);
        }
        let mut operator = None;
        for (index, byte) in text.bytes().enumerate() {
            if matches!(byte, b'^' | b'~' | b'=' | b'>') {
                operator = Some((index, byte));
                break;
            }
        }
        let (id_text, constraint) = match operator {
            None => (text, VersionConstraint::Any),
            Some((index, b'>')) => {
                let rest = &text[index..];
                if !rest.starts_with(">=") {
                    return Err(PackageError::InvalidConstraint);
                }
                let version = Version::parse(&rest[2..])?;
                (&text[..index], VersionConstraint::Min(version))
            }
            Some((index, b'=')) => {
                let version = Version::parse(&text[index + 1..])?;
                (&text[..index], VersionConstraint::Exact(version))
            }
            Some((index, b'^')) => {
                let version = Version::parse(&text[index + 1..])?;
                (&text[..index], VersionConstraint::Caret(version))
            }
            Some((index, b'~')) => {
                let version = Version::parse(&text[index + 1..])?;
                (&text[..index], VersionConstraint::Tilde(version))
            }
            Some(_) => return Err(PackageError::InvalidConstraint),
        };
        let id = PackageId::parse(id_text)?;
        Ok(Self { id, constraint })
    }
}

/// One installed or archived file record with content hash and permissions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstalledFile {
    /// Relative path inside the package root.
    pub path: PackagePath,
    /// SHA-256 of the file bytes.
    pub sha256: Digest32,
    /// File size in bytes.
    pub size: u64,
    /// Permission bits restricted to `0o777`.
    pub mode: u16,
}

/// Fixed-capacity set of file records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileSet {
    files: [Option<InstalledFile>; MAX_PACKAGE_FILES],
    len: u8,
}

impl Default for FileSet {
    fn default() -> Self {
        Self::new()
    }
}

impl FileSet {
    /// Creates an empty file set.
    pub const fn new() -> Self {
        Self {
            files: [None; MAX_PACKAGE_FILES],
            len: 0,
        }
    }

    /// Adds a file record after validating path, mode and duplicates.
    pub fn push(&mut self, file: InstalledFile) -> Result<(), PackageError> {
        if file.mode & !0o777 != 0 {
            return Err(PackageError::InvalidMode);
        }
        if file.path.as_str().is_empty() {
            return Err(PackageError::InvalidPath);
        }
        let index = usize::from(self.len);
        if index >= MAX_PACKAGE_FILES {
            return Err(PackageError::Capacity);
        }
        for existing in self.files[..index].iter().flatten() {
            if existing.path == file.path {
                return Err(PackageError::InvalidField);
            }
        }
        self.files[index] = Some(file);
        self.len += 1;
        Ok(())
    }

    /// Number of file records.
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// True when no files are recorded.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over recorded files.
    pub fn iter(&self) -> impl Iterator<Item = &InstalledFile> {
        self.files[..usize::from(self.len)].iter().flatten()
    }

    /// Returns one record by index.
    pub fn get(&self, index: usize) -> Option<&InstalledFile> {
        if index >= usize::from(self.len) {
            return None;
        }
        self.files[index].as_ref()
    }
}

/// Manifest metadata supplied after container/trust verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageManifest {
    /// Package identifier.
    pub id: PackageId,
    /// Package version.
    pub version: Version,
    /// System or per-user scope.
    pub scope: PackageScope,
    /// Owning user for per-user packages, empty for system packages.
    pub owner: UserLabel,
    /// Declared permissions.
    pub permissions: Permissions,
    /// Declared dependencies.
    dependencies: [Option<Dependency>; MAX_PACKAGE_DEPS],
    dependency_count: u8,
    /// Declared conflicting package identifiers (catalog policy only).
    conflicts: [Option<PackageId>; MAX_PACKAGE_CONFLICTS],
    conflict_count: u8,
    /// Files expected in the package archive.
    pub files: FileSet,
}

impl PackageManifest {
    /// Creates an empty manifest with no permissions, dependencies or files.
    pub fn new(id: PackageId, version: Version, scope: PackageScope, owner: UserLabel) -> Self {
        let owner = match scope {
            PackageScope::System => UserLabel::EMPTY,
            PackageScope::User => owner,
        };
        Self {
            id,
            version,
            scope,
            owner,
            permissions: Permissions::NONE,
            dependencies: [None; MAX_PACKAGE_DEPS],
            dependency_count: 0,
            conflicts: [None; MAX_PACKAGE_CONFLICTS],
            conflict_count: 0,
            files: FileSet::new(),
        }
    }

    /// Sets declared permissions, rejecting bits outside the defined mask.
    pub fn set_permissions(&mut self, permissions: Permissions) -> Result<(), PackageError> {
        if !permissions.is_subset_of(Permissions::ALL) {
            return Err(PackageError::UnknownPermission);
        }
        self.permissions = permissions;
        Ok(())
    }

    /// Adds a dependency, rejecting duplicates and self-dependencies.
    pub fn push_dependency(&mut self, dependency: Dependency) -> Result<(), PackageError> {
        if dependency.id == self.id {
            return Err(PackageError::DependencyCycle);
        }
        let count = usize::from(self.dependency_count);
        if count >= MAX_PACKAGE_DEPS {
            return Err(PackageError::Capacity);
        }
        for existing in self.dependencies[..count].iter().flatten() {
            if existing.id == dependency.id {
                return Err(PackageError::InvalidField);
            }
        }
        self.dependencies[count] = Some(dependency);
        self.dependency_count += 1;
        Ok(())
    }

    /// Adds a declared conflict identifier.
    pub fn push_conflict(&mut self, conflict: PackageId) -> Result<(), PackageError> {
        if conflict == self.id {
            return Err(PackageError::Conflict);
        }
        let count = usize::from(self.conflict_count);
        if count >= MAX_PACKAGE_CONFLICTS {
            return Err(PackageError::Capacity);
        }
        for existing in self.conflicts[..count].iter().flatten() {
            if *existing == conflict {
                return Err(PackageError::InvalidField);
            }
        }
        self.conflicts[count] = Some(conflict);
        self.conflict_count += 1;
        Ok(())
    }

    /// Iterates over declared dependencies.
    pub fn dependencies(&self) -> impl Iterator<Item = &Dependency> {
        self.dependencies[..usize::from(self.dependency_count)]
            .iter()
            .flatten()
    }

    /// Iterates over declared conflicts.
    pub fn conflicts(&self) -> impl Iterator<Item = &PackageId> {
        self.conflicts[..usize::from(self.conflict_count)]
            .iter()
            .flatten()
    }

    /// Returns true when automatic startup is requested.
    pub const fn requests_autostart(&self) -> bool {
        self.permissions.contains(Permissions::AUTOSTART)
    }

    /// Returns true when a background role is requested.
    pub const fn requests_background(&self) -> bool {
        self.permissions.contains(Permissions::BACKGROUND)
    }

    /// Validates scope/owner rules and file metadata.
    pub fn validate(&self) -> Result<(), PackageError> {
        match self.scope {
            PackageScope::System => {
                if !self.owner.is_empty() {
                    return Err(PackageError::InvalidUser);
                }
            }
            PackageScope::User => {
                if self.owner.as_str().is_empty()
                    || UserLabel::parse(self.owner.as_str())? != self.owner
                {
                    return Err(PackageError::InvalidUser);
                }
            }
        }
        if !self.permissions.is_subset_of(Permissions::ALL) {
            return Err(PackageError::UnknownPermission);
        }
        let mut count = 0usize;
        for file in self.files.iter() {
            if file.mode & !0o777 != 0 {
                return Err(PackageError::InvalidMode);
            }
            let reparsed = PackagePath::parse(file.path.as_str())?;
            if reparsed != file.path {
                return Err(PackageError::InvalidPath);
            }
            count += 1;
        }
        if count != self.files.len() {
            return Err(PackageError::InvalidField);
        }
        Ok(())
    }
}

/// Builds a version-specific install directory prefix into `out`.
///
/// System packages use `/system/apps/<id>/<version>`; user packages use
/// `/users/<owner>/apps/<id>/<version>`.
pub fn format_version_prefix(
    manifest: &PackageManifest,
    out: &mut [u8; MAX_INSTALL_PATH_BYTES],
) -> Result<usize, PackageError> {
    use core::fmt::Write;

    struct Writer<'a> {
        out: &'a mut [u8; MAX_INSTALL_PATH_BYTES],
        len: usize,
    }
    impl fmt::Write for Writer<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
            if end > MAX_INSTALL_PATH_BYTES {
                return Err(fmt::Error);
            }
            self.out[self.len..end].copy_from_slice(s.as_bytes());
            self.len = end;
            Ok(())
        }
    }
    let mut writer = Writer { out, len: 0 };
    match manifest.scope {
        PackageScope::System => write!(writer, "/system/apps/{}", manifest.id),
        PackageScope::User => write!(
            writer,
            "/users/{}/apps/{}",
            manifest.owner.as_str(),
            manifest.id
        ),
    }
    .map_err(|_| PackageError::InvalidPath)?;
    write!(writer, "/{}", manifest.version).map_err(|_| PackageError::InvalidPath)?;
    Ok(writer.len)
}

/// Builds the full path for a package file into `out`.
pub fn format_file_path(
    manifest: &PackageManifest,
    relative: PackagePath,
    out: &mut [u8; MAX_INSTALL_PATH_BYTES],
) -> Result<usize, PackageError> {
    let prefix_len = format_version_prefix(manifest, out)?;
    let relative_bytes = relative.as_str().as_bytes();
    let total = prefix_len
        .checked_add(1)
        .and_then(|value| value.checked_add(relative_bytes.len()))
        .ok_or(PackageError::InvalidPath)?;
    if total > MAX_INSTALL_PATH_BYTES {
        return Err(PackageError::InvalidPath);
    }
    out[prefix_len] = b'/';
    out[prefix_len + 1..total].copy_from_slice(relative_bytes);
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_ids_follow_the_dotted_rules() {
        let id = PackageId::parse("org.nova.demo").unwrap();
        assert_eq!(id.as_str(), "org.nova.demo");
        for bad in ["", "Org.nova", "org..nova", "org/nova", "org.nova!", ".org"] {
            assert_eq!(PackageId::parse(bad), Err(PackageError::InvalidId));
        }
    }

    #[test]
    fn semantic_versions_order_and_parse() {
        let a = Version::parse("1.2.3").unwrap();
        let b = Version::parse("1.2.4").unwrap();
        let pre = Version::parse("1.2.4-beta.2").unwrap();
        let pre2 = Version::parse("1.2.4-beta.11").unwrap();
        assert!(a < pre);
        assert!(pre < pre2);
        assert!(pre2 < b);
        assert_eq!(Version::parse("1.02.3"), Err(PackageError::InvalidVersion));
        assert_eq!(Version::parse("1.2"), Err(PackageError::InvalidVersion));
        assert_eq!(
            Version::parse("1.2.3+meta"),
            Err(PackageError::InvalidVersion)
        );
        let mut buf = [0u8; MAX_VERSION_TEXT_BYTES];
        let n = pre.write_into(&mut buf).unwrap();
        assert_eq!(core::str::from_utf8(&buf[..n]).unwrap(), "1.2.4-beta.2");
    }

    #[test]
    fn constraints_match_caret_tilde_exact_and_min() {
        let v = |text| Version::parse(text).unwrap();
        let caret = VersionConstraint::Caret(v("1.2.3"));
        assert!(caret.matches(v("1.2.3")));
        assert!(caret.matches(v("1.9.0")));
        assert!(!caret.matches(v("2.0.0")));
        assert!(!caret.matches(v("1.2.2")));
        let zero_caret = VersionConstraint::Caret(v("0.2.3"));
        assert!(zero_caret.matches(v("0.2.9")));
        assert!(!zero_caret.matches(v("0.3.0")));
        let patch_caret = VersionConstraint::Caret(v("0.0.3"));
        assert!(patch_caret.matches(v("0.0.3")));
        assert!(!patch_caret.matches(v("0.0.4")));
        let tilde = VersionConstraint::Tilde(v("1.2.3"));
        assert!(tilde.matches(v("1.2.9")));
        assert!(!tilde.matches(v("1.3.0")));
        assert!(VersionConstraint::Exact(v("1.2.3")).matches(v("1.2.3")));
        assert!(!VersionConstraint::Exact(v("1.2.3")).matches(v("1.2.4")));
        assert!(VersionConstraint::Min(v("1.2.3")).matches(v("9.0.0")));
        assert!(!VersionConstraint::Min(v("1.2.3")).matches(v("1.2.2")));
    }

    #[test]
    fn dependency_strings_parse_supported_operators() {
        let dep = Dependency::parse("org.nova.audio>=1.2.3").unwrap();
        assert_eq!(dep.id.as_str(), "org.nova.audio");
        assert_eq!(
            dep.constraint,
            VersionConstraint::Min(Version::new(1, 2, 3))
        );
        assert!(matches!(
            Dependency::parse("org.nova.audio^1.2.3")
                .unwrap()
                .constraint,
            VersionConstraint::Caret(_)
        ));
        assert!(matches!(
            Dependency::parse("org.nova.audio~1.2.3")
                .unwrap()
                .constraint,
            VersionConstraint::Tilde(_)
        ));
        assert!(matches!(
            Dependency::parse("org.nova.audio=1.2.3")
                .unwrap()
                .constraint,
            VersionConstraint::Exact(_)
        ));
        assert_eq!(
            Dependency::parse("org.nova.audio").unwrap().constraint,
            VersionConstraint::Any
        );
        for bad in ["", "org.nova.audio>1.2.3", "org.nova.audio^", "Org.bad"] {
            assert!(Dependency::parse(bad).is_err());
        }
    }

    #[test]
    fn permissions_are_fail_closed_and_narrow() {
        let play = Permission::AudioPlayback.bit();
        let net = Permission::NetworkInternet.bit();
        let mask = play.union(net);
        assert!(mask.contains(play));
        assert!(!mask.contains(Permission::AudioCapture.bit()));
        assert!(play.is_subset_of(mask));
        assert_eq!(mask.difference(play), net);
        assert_eq!(
            Permission::from_name("audio.playback"),
            Some(Permission::AudioPlayback)
        );
        assert_eq!(Permission::from_name("unknown"), None);
        let unknown = Permissions(1 << 31);
        assert_eq!(unknown.difference(Permissions::ALL).0, 1 << 31);
    }

    #[test]
    fn paths_reject_traversal_scripts_and_duplicates() {
        assert!(PackagePath::parse("apps/demo/data.txt").is_ok());
        for bad in ["/abs", "../x", "a/../b", "install.sh", "a\\b", "x:y", ""] {
            assert!(PackagePath::parse(bad).is_err(), "{bad}");
        }
        let mut files = FileSet::new();
        let file = InstalledFile {
            path: PackagePath::parse("data.txt").unwrap(),
            sha256: Digest32::compute(b"x"),
            size: 1,
            mode: 0o644,
        };
        files.push(file).unwrap();
        assert_eq!(files.push(file), Err(PackageError::InvalidField));
        let mut bad_mode = file;
        bad_mode.mode = 0o4755;
        assert_eq!(
            FileSet::new().push(bad_mode),
            Err(PackageError::InvalidMode)
        );
    }

    #[test]
    fn version_prefix_is_scope_specific() {
        let id = PackageId::parse("org.nova.demo").unwrap();
        let version = Version::new(1, 2, 3);
        let mut buf = [0u8; MAX_INSTALL_PATH_BYTES];
        let system = PackageManifest::new(id, version, PackageScope::System, UserLabel::EMPTY);
        let n = format_version_prefix(&system, &mut buf).unwrap();
        assert_eq!(
            core::str::from_utf8(&buf[..n]).unwrap(),
            "/system/apps/org.nova.demo/1.2.3"
        );
        let owner = UserLabel::parse("alice").unwrap();
        let user = PackageManifest::new(id, version, PackageScope::User, owner);
        let n = format_version_prefix(&user, &mut buf).unwrap();
        assert_eq!(
            core::str::from_utf8(&buf[..n]).unwrap(),
            "/users/alice/apps/org.nova.demo/1.2.3"
        );
        let rel = PackagePath::parse("bin/demo").unwrap();
        let n = format_file_path(&system, rel, &mut buf).unwrap();
        assert_eq!(
            core::str::from_utf8(&buf[..n]).unwrap(),
            "/system/apps/org.nova.demo/1.2.3/bin/demo"
        );
    }
}
