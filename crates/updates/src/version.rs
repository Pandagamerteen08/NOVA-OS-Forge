//! Update metadata, channel freshness and verification gates.
//!
//! Signature and package-trust checks are supplied as already-verified fields
//! from `nova-formats`/the trusted update service. This crate applies the
//! update-specific policy: A/B slot rules, ABI and dependency checks, free
//! space, migration/FS checks, channel key purpose and freshness/rollback
//! protection.

/// Maximum number of migrations in one update manifest.
pub const MAX_MIGRATIONS: u16 = 64;
/// Maximum length of a package ID or dependency name.
pub const MAX_ID_BYTES: usize = 64;
/// Maximum length of a channel key-purpose identifier.
pub const MAX_KEY_PURPOSE_BYTES: usize = 64;

/// Stable/development channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// Stable production channel.
    Stable,
    /// Development channel with separate signing keys.
    Development,
}

impl Channel {
    /// Key-purpose identifier that must sign metadata for this channel.
    pub const fn key_purpose(self) -> &'static str {
        match self {
            Self::Stable => "nova.update.stable",
            Self::Development => "nova.update.development",
        }
    }

    /// Short ASCII name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Development => "development",
        }
    }
}

/// A/B system slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    /// System slot A.
    A,
    /// System slot B.
    B,
}

impl Slot {
    /// The other system slot.
    pub const fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    /// Short ASCII name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

/// Semantic version `major.minor.patch`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version {
    /// Major component.
    pub major: u16,
    /// Minor component.
    pub minor: u16,
    /// Patch component.
    pub patch: u16,
}

impl Version {
    /// Construct a version.
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parse a strict three-part numeric version.
    ///
    /// Leading zeroes are rejected except for a single `0`. Empty parts,
    /// extra parts, signs and trailing characters are rejected.
    pub fn parse(text: &str) -> Result<Self, UpdateError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() {
            return Err(UpdateError::InvalidVersion);
        }
        let mut parts = [0u16; 3];
        let mut part_index = 0usize;
        let mut value = 0u32;
        let mut digits = 0u8;
        let mut leading_zero = false;

        for (index, byte) in bytes.iter().copied().enumerate() {
            if byte == b'.' {
                if digits == 0 || part_index >= 2 {
                    return Err(UpdateError::InvalidVersion);
                }
                parts[part_index] = value as u16;
                part_index += 1;
                value = 0;
                digits = 0;
                leading_zero = false;
                continue;
            }
            if !byte.is_ascii_digit() {
                return Err(UpdateError::InvalidVersion);
            }
            if byte == b'0' && digits == 0 {
                leading_zero = true;
            } else if leading_zero {
                return Err(UpdateError::InvalidVersion);
            }
            if digits >= 5 {
                return Err(UpdateError::InvalidVersion);
            }
            value = value * 10 + u32::from(byte - b'0');
            if value > u32::from(u16::MAX) {
                return Err(UpdateError::InvalidVersion);
            }
            digits += 1;
            if index + 1 == bytes.len() {
                if digits == 0 || part_index != 2 {
                    return Err(UpdateError::InvalidVersion);
                }
                parts[part_index] = value as u16;
            }
        }
        if digits == 0 || part_index != 2 {
            return Err(UpdateError::InvalidVersion);
        }
        Ok(Self::new(parts[0], parts[1], parts[2]))
    }

    /// Number of components encoding is deterministic.
    pub const fn components(self) -> [u16; 3] {
        [self.major, self.minor, self.patch]
    }
}

/// ABI version as major/minor.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Abi {
    /// Major ABI number.
    pub major: u16,
    /// Minor ABI number.
    pub minor: u16,
}

impl Abi {
    /// Construct an ABI version.
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }
}

/// One dependency requirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dependency<'a> {
    /// Package ID.
    pub id: &'a str,
    /// Minimum required version.
    pub minimum: Version,
}

/// One installed package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstalledPackage<'a> {
    /// Package ID.
    pub id: &'a str,
    /// Installed version.
    pub version: Version,
}

/// Current system identity relevant to an update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemState<'a> {
    /// Running system ABI.
    pub abi: Abi,
    /// Currently active system slot.
    pub active_slot: Slot,
    /// Installed OS version.
    pub installed_version: Version,
    /// Installed dependencies.
    pub installed: &'a [InstalledPackage<'a>],
}

/// Candidate signed update supplied by the package/trust layer.
///
/// The caller must set the `verified_*` fields only after trusted verification.
/// This crate still validates their consistency with the manifest fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BundleCandidate<'a> {
    /// Package ID.
    pub id: &'a str,
    /// Candidate version.
    pub version: Version,
    /// Minimum compatible ABI.
    pub abi_min: Abi,
    /// Maximum compatible ABI.
    pub abi_max: Abi,
    /// Required dependencies.
    pub dependencies: &'a [Dependency<'a>],
    /// Bytes required for staging.
    pub required_space: u64,
    /// Bytes free on target storage.
    pub available_space: u64,
    /// Slot that receives the new version.
    pub target_slot: Slot,
    /// Slot kept for rollback.
    pub rollback_slot: Slot,
    /// Number of declarative migrations.
    pub migrations: u16,
    /// Trusted verifier reports that migrations are valid and reversible.
    pub migrations_verified: bool,
    /// Trusted storage verifier reports filesystem checks passed.
    pub filesystem_verified: bool,
    /// Signature was verified by the trust layer.
    pub signature_verified: bool,
    /// Signer key purpose reported by the trust layer.
    pub key_purpose: &'a str,
    /// SHA-256 recorded in the signed manifest.
    pub expected_sha256: [u8; 32],
    /// SHA-256 measured from the downloaded payload.
    pub actual_sha256: [u8; 32],
    /// Channel the bundle claims.
    pub channel: Channel,
}

/// Signed repository metadata freshness fields, already verified by trust layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepoFreshness<'a> {
    /// Channel of the metadata.
    pub channel: Channel,
    /// Signing key purpose reported by the trust layer.
    pub key_purpose: &'a str,
    /// Signature over the metadata was verified.
    pub signature_verified: bool,
    /// Issued-at Unix seconds.
    pub issued_at: u64,
    /// Expiry Unix seconds.
    pub expires_at: u64,
    /// Monotonic metadata sequence.
    pub sequence: u64,
    /// Highest sequence already seen for this channel.
    pub minimum_sequence: u64,
    /// Current trusted time in Unix seconds.
    pub now: u64,
}

/// Fully verified update. Only this value may enter the staging state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifiedUpdate<'a> {
    /// Package ID.
    pub id: &'a str,
    /// Version.
    pub version: Version,
    /// Channel.
    pub channel: Channel,
    /// Target slot.
    pub target_slot: Slot,
    /// Rollback slot (must be the previously active slot).
    pub rollback_slot: Slot,
    /// Required staging bytes.
    pub required_space: u64,
    /// Migration count.
    pub migrations: u16,
    /// Metadata sequence used for freshness.
    pub sequence: u64,
    /// Metadata expiry.
    pub expires_at: u64,
    /// Payload hash.
    pub sha256: [u8; 32],
}

/// Update policy error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError {
    /// Malformed version string.
    InvalidVersion,
    /// Empty or malformed package ID.
    InvalidId,
    /// ABI range is malformed or does not match the running system.
    IncompatibleAbi,
    /// A required dependency is missing or too old.
    MissingDependency,
    /// Update would downgrade or equal the installed version.
    Downgrade,
    /// Target slot is currently active or rollback slot is wrong.
    InvalidSlot,
    /// Staging space is insufficient.
    InsufficientSpace,
    /// Migration plan is invalid or too large.
    InvalidMigrations,
    /// Filesystem verification failed.
    FilesystemCheckFailed,
    /// Signature verification failed.
    UnsignedOrBadSignature,
    /// Key purpose does not match the channel.
    WrongKeyPurpose,
    /// Channel mismatch between bundle and metadata.
    ChannelMismatch,
    /// Metadata is not valid yet or has expired.
    StaleMetadata,
    /// Metadata sequence would roll back or freeze progress.
    SequenceReplay,
    /// Payload hash does not match the signed manifest.
    HashMismatch,
    /// Action is not valid in the current state.
    InvalidState,
    /// No staged or pending update exists.
    NoPendingUpdate,
    /// Download progress is invalid.
    InvalidProgress,
    /// Restart was not explicitly approved by the user.
    RestartNotApproved,
    /// Update approval was not given.
    NotApproved,
}

fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_ID_BYTES || !id.is_ascii() {
        return false;
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return false;
    }
    id.bytes().all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-'
    }) && id.contains('.')
}

fn valid_key_purpose(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_KEY_PURPOSE_BYTES
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-'
        })
}

/// Apply all update policy gates to a candidate bundle and metadata.
///
/// Order is deterministic. Signature/hash/ABI/slot/dependency/free-space/
/// migration/filesystem/channel/freshness checks must all pass.
pub fn verify_bundle<'a>(
    system: &SystemState<'a>,
    bundle: &BundleCandidate<'a>,
    metadata: &RepoFreshness<'a>,
) -> Result<VerifiedUpdate<'a>, UpdateError> {
    if !valid_id(bundle.id) {
        return Err(UpdateError::InvalidId);
    }
    if bundle.version <= system.installed_version {
        return Err(UpdateError::Downgrade);
    }
    if bundle.target_slot == system.active_slot {
        return Err(UpdateError::InvalidSlot);
    }
    if bundle.rollback_slot != system.active_slot {
        return Err(UpdateError::InvalidSlot);
    }
    if bundle.abi_min > bundle.abi_max || bundle.abi_min.major != bundle.abi_max.major {
        return Err(UpdateError::IncompatibleAbi);
    }
    if system.abi.major != bundle.abi_min.major
        || system.abi.minor < bundle.abi_min.minor
        || system.abi.minor > bundle.abi_max.minor
    {
        return Err(UpdateError::IncompatibleAbi);
    }
    if bundle.required_space > bundle.available_space {
        return Err(UpdateError::InsufficientSpace);
    }
    if bundle.migrations > MAX_MIGRATIONS || (bundle.migrations > 0 && !bundle.migrations_verified)
    {
        return Err(UpdateError::InvalidMigrations);
    }
    if !bundle.filesystem_verified {
        return Err(UpdateError::FilesystemCheckFailed);
    }
    if !bundle.signature_verified || !metadata.signature_verified {
        return Err(UpdateError::UnsignedOrBadSignature);
    }
    if !valid_key_purpose(bundle.key_purpose)
        || bundle.key_purpose != bundle.channel.key_purpose()
        || metadata.key_purpose != bundle.channel.key_purpose()
    {
        return Err(UpdateError::WrongKeyPurpose);
    }
    if metadata.channel != bundle.channel {
        return Err(UpdateError::ChannelMismatch);
    }
    if bundle.expected_sha256 != bundle.actual_sha256 {
        return Err(UpdateError::HashMismatch);
    }
    if metadata.expires_at <= metadata.issued_at
        || metadata.issued_at > metadata.now
        || metadata.now > metadata.expires_at
    {
        return Err(UpdateError::StaleMetadata);
    }
    if metadata.sequence == 0 || metadata.sequence < metadata.minimum_sequence {
        return Err(UpdateError::SequenceReplay);
    }
    for dependency in bundle.dependencies {
        if !valid_id(dependency.id) {
            return Err(UpdateError::InvalidId);
        }
        let found = system.installed.iter().any(|installed| {
            installed.id == dependency.id && installed.version >= dependency.minimum
        });
        if !found {
            return Err(UpdateError::MissingDependency);
        }
    }
    if bundle.dependencies.len() > 32 {
        return Err(UpdateError::InvalidId);
    }

    Ok(VerifiedUpdate {
        id: bundle.id,
        version: bundle.version,
        channel: bundle.channel,
        target_slot: bundle.target_slot,
        rollback_slot: bundle.rollback_slot,
        required_space: bundle.required_space,
        migrations: bundle.migrations,
        sequence: metadata.sequence,
        expires_at: metadata.expires_at,
        sha256: bundle.expected_sha256,
    })
}
