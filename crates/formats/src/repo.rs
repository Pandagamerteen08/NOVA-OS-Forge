//! Signed repository metadata with expiry and rollback protection.

use crate::FormatError;
use crate::crypto::{
    Digest32, PURPOSE_DEV_CHANNEL, PURPOSE_REPO, PURPOSE_STABLE_CHANNEL, SignatureBytes, TrustStore,
};

/// Repository metadata magic.
pub const REPO_MAGIC: &[u8; 8] = b"NOVAREPO";
/// Fixed repository metadata record length.
pub const REPO_METADATA_LEN: usize = 144;
/// Supported metadata format version.
pub const REPO_VERSION: u32 = 1;
const SIGNED_PREFIX_LEN: usize = 80;
const DOMAIN: &[u8] = b"NOVA-REPO-METADATA-V1";

/// Update channel identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// Stable release channel.
    Stable,
    /// Development channel, signed with separate keys.
    Development,
}

impl Channel {
    /// Stable wire code.
    pub const fn code(self) -> u32 {
        match self {
            Self::Stable => 1,
            Self::Development => 2,
        }
    }

    /// Decodes the wire code.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            1 => Some(Self::Stable),
            2 => Some(Self::Development),
            _ => None,
        }
    }

    /// Required key purpose bits for this channel.
    pub const fn purpose(self) -> u32 {
        match self {
            Self::Stable => PURPOSE_REPO | PURPOSE_STABLE_CHANNEL,
            Self::Development => PURPOSE_REPO | PURPOSE_DEV_CHANNEL,
        }
    }

    /// Stable name for diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Development => "development",
        }
    }
}

/// Decoded repository metadata record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepoMetadata {
    pub version: u32,
    pub channel: Channel,
    pub key_id: u32,
    pub sequence: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    pub payload_hash: Digest32,
    pub signature: [u8; 64],
}

/// Validated repository metadata identity and freshness.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepoMetadataInfo {
    pub channel: Channel,
    pub key_id: u32,
    pub sequence: u64,
    pub issued_at: u64,
    pub expires_at: u64,
    pub payload_hash: Digest32,
}

fn write_u32(out: &mut [u8], offset: usize, value: u32) {
    out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(out: &mut [u8], offset: usize, value: u64) {
    out[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let end = offset.checked_add(4).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, FormatError> {
    let end = offset.checked_add(8).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

/// Encodes repository metadata into its fixed 144-byte record.
pub fn encode_repo_metadata(metadata: &RepoMetadata) -> [u8; REPO_METADATA_LEN] {
    let mut out = [0u8; REPO_METADATA_LEN];
    out[0..8].copy_from_slice(REPO_MAGIC);
    write_u32(&mut out, 8, metadata.version);
    write_u32(&mut out, 12, metadata.channel.code());
    write_u32(&mut out, 16, metadata.key_id);
    write_u32(&mut out, 20, 0);
    write_u64(&mut out, 24, metadata.sequence);
    write_u64(&mut out, 32, metadata.issued_at);
    write_u64(&mut out, 40, metadata.expires_at);
    out[48..80].copy_from_slice(&metadata.payload_hash.0);
    out[80..144].copy_from_slice(&metadata.signature);
    out
}

/// Computes the 32-byte digest that repository metadata signs.
pub fn repo_signing_digest(metadata: &RepoMetadata) -> Digest32 {
    let mut copy = *metadata;
    copy.signature = [0u8; 64];
    let encoded = encode_repo_metadata(&copy);
    Digest32::compute_parts(DOMAIN, &[&encoded[..SIGNED_PREFIX_LEN]])
}

fn parse_repo(data: &[u8]) -> Result<RepoMetadata, FormatError> {
    if data.len() < REPO_METADATA_LEN {
        return Err(FormatError::TooSmall);
    }
    if data.len() != REPO_METADATA_LEN {
        return Err(FormatError::Bounds);
    }
    if &data[0..8] != REPO_MAGIC {
        return Err(FormatError::BadMagic);
    }
    let version = read_u32(data, 8)?;
    if version != REPO_VERSION {
        return Err(FormatError::UnsupportedVersion);
    }
    let channel_code = read_u32(data, 12)?;
    let channel = Channel::from_code(channel_code).ok_or(FormatError::InvalidRepoMetadata)?;
    let key_id = read_u32(data, 16)?;
    if key_id == 0 || read_u32(data, 20)? != 0 {
        return Err(FormatError::InvalidRepoMetadata);
    }
    let sequence = read_u64(data, 24)?;
    let issued_at = read_u64(data, 32)?;
    let expires_at = read_u64(data, 40)?;
    if expires_at <= issued_at || sequence == 0 {
        return Err(FormatError::InvalidRepoMetadata);
    }
    let mut payload_hash = [0u8; 32];
    payload_hash.copy_from_slice(data.get(48..80).ok_or(FormatError::Bounds)?);
    let mut signature = [0u8; 64];
    signature.copy_from_slice(data.get(80..144).ok_or(FormatError::Bounds)?);
    Ok(RepoMetadata {
        version,
        channel,
        key_id,
        sequence,
        issued_at,
        expires_at,
        payload_hash: Digest32(payload_hash),
        signature,
    })
}

/// Parses a repository metadata record without verifying it. Callers must use
/// [`verify_repo_metadata`] before trusting the fields.
pub fn parse_repo_metadata(data: &[u8]) -> Result<RepoMetadata, FormatError> {
    parse_repo(data)
}

/// Verifies signature, purpose, validity window and monotonic sequence. On
/// success the trust store raises its sequence floor to this record's
/// sequence. Replaying older metadata fails with
/// [`FormatError::MetadataRollback`].
pub fn verify_repo_metadata(
    store: &mut TrustStore,
    data: &[u8],
    now: u64,
) -> Result<RepoMetadataInfo, FormatError> {
    let metadata = parse_repo(data)?;
    if now < metadata.issued_at {
        return Err(FormatError::MetadataNotYetValid);
    }
    if now >= metadata.expires_at {
        return Err(FormatError::MetadataExpired);
    }
    if metadata.sequence < store.min_repo_sequence() {
        return Err(FormatError::MetadataRollback);
    }
    let digest = Digest32::compute_parts(DOMAIN, &[&data[..SIGNED_PREFIX_LEN]]);
    let purpose = metadata.channel.purpose();
    store.verify(
        purpose,
        metadata.key_id,
        digest.as_bytes(),
        &SignatureBytes(metadata.signature),
        now,
    )?;
    store.accept_repo_sequence(metadata.sequence)?;
    Ok(RepoMetadataInfo {
        channel: metadata.channel,
        key_id: metadata.key_id,
        sequence: metadata.sequence,
        issued_at: metadata.issued_at,
        expires_at: metadata.expires_at,
        payload_hash: metadata.payload_hash,
    })
}
