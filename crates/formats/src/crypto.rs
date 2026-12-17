//! SHA-256, Ed25519 and trust-store helpers backed by audited crates.

use sha2::{Digest, Sha256};

use crate::FormatError;

/// Fixed 32-byte digest or public key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Digest32(pub [u8; 32]);

impl Digest32 {
    /// Computes SHA-256 over `data`.
    pub fn compute(data: &[u8]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(data);
        let result = hasher.finalize();
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&result);
        Self(bytes)
    }

    /// Computes a domain-separated digest over several input slices without
    /// allocating. Each slice length is mixed in as a little-endian `u64`.
    pub fn compute_parts(domain: &[u8], parts: &[&[u8]]) -> Self {
        let mut hasher = Sha256::new();
        hasher.update((domain.len() as u64).to_le_bytes());
        hasher.update(domain);
        hasher.update((parts.len() as u64).to_le_bytes());
        for part in parts {
            hasher.update((part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        let result = hasher.finalize();
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&result);
        Self(bytes)
    }

    /// Returns the raw digest bytes.
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Compares two digests without an early-exit byte comparison.
    pub fn equals_constant_time(&self, other: &Self) -> bool {
        let mut diff = 0u8;
        let mut index = 0usize;
        while index < 32 {
            diff |= self.0[index] ^ other.0[index];
            index += 1;
        }
        diff == 0
    }

    /// Decodes exactly 64 lowercase or uppercase hexadecimal characters.
    pub fn from_hex(text: &str) -> Result<Self, FormatError> {
        if text.len() != 64 || !text.is_ascii() {
            return Err(FormatError::InvalidField);
        }
        let bytes = text.as_bytes();
        let mut out = [0u8; 32];
        let mut index = 0usize;
        while index < 32 {
            let high = hex_nibble(bytes[index * 2]).ok_or(FormatError::InvalidField)?;
            let low = hex_nibble(bytes[index * 2 + 1]).ok_or(FormatError::InvalidField)?;
            out[index] = (high << 4) | low;
            index += 1;
        }
        Ok(Self(out))
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Writes 64 lowercase hexadecimal characters for `digest` into `out`.
pub fn encode_hex(digest: &Digest32, out: &mut [u8; 64]) -> Result<(), FormatError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut index = 0usize;
    while index < 32 {
        let byte = digest.0[index];
        out[index * 2] = HEX[usize::from(byte >> 4)];
        out[index * 2 + 1] = HEX[usize::from(byte & 0x0f)];
        index += 1;
    }
    Ok(())
}

/// A 32-byte Ed25519 public key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PublicKey(pub [u8; 32]);

impl PublicKey {
    /// Returns true when the key is not all zero bytes.
    pub const fn is_nonzero(&self) -> bool {
        let mut index = 0usize;
        while index < 32 {
            if self.0[index] != 0 {
                return true;
            }
            index += 1;
        }
        false
    }
}

/// A 64-byte Ed25519 signature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SignatureBytes(pub [u8; 64]);

/// Verifies a real Ed25519 signature with `ed25519-dalek`.
pub fn verify_ed25519(
    public_key: &PublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), FormatError> {
    let verifying_key = ed25519_dalek::VerifyingKey::from_bytes(&public_key.0)
        .map_err(|_| FormatError::InvalidSignature)?;
    let signature = ed25519_dalek::Signature::from_bytes(&signature.0);
    verifying_key
        .verify_strict(message, &signature)
        .map_err(|_| FormatError::InvalidSignature)
}

// Key-purpose bit flags. A key is usable only for purposes listed in its mask.
/// System, boot and recovery components.
pub const PURPOSE_SYSTEM: u32 = 1 << 0;
/// Ordinary application executables.
pub const PURPOSE_APP: u32 = 1 << 1;
/// User and system packages.
pub const PURPOSE_PACKAGE: u32 = 1 << 2;
/// Driver packages.
pub const PURPOSE_DRIVER: u32 = 1 << 3;
/// Repository metadata.
pub const PURPOSE_REPO: u32 = 1 << 4;
/// Stable OS update channel.
pub const PURPOSE_STABLE_CHANNEL: u32 = 1 << 5;
/// Development OS update channel.
pub const PURPOSE_DEV_CHANNEL: u32 = 1 << 6;
/// Test keys accepted only by explicit test trust stores.
pub const PURPOSE_TEST: u32 = 1 << 7;

/// Maximum keys in one trust store.
pub const MAX_TRUST_KEYS: usize = 16;

/// One trusted public key and its policy metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrustKey {
    /// Stable key identifier used in signed containers.
    pub key_id: u32,
    /// Ed25519 public key.
    pub public_key: PublicKey,
    /// Bitmask of `PURPOSE_*` values this key may sign.
    pub purposes: u32,
    /// Tick at which the key becomes valid.
    pub valid_from: u64,
    /// Optional tick at which the key stops being valid (exclusive).
    pub valid_until: Option<u64>,
    /// Revocation flag. Revoked keys fail closed.
    pub revoked: bool,
}

impl TrustKey {
    /// Returns true when the key is allowed for `purpose` at `now`.
    pub fn usable_for(&self, purpose: u32, now: u64) -> bool {
        if self.revoked || purpose == 0 || self.purposes & purpose != purpose {
            return false;
        }
        if now < self.valid_from {
            return false;
        }
        if let Some(until) = self.valid_until
            && now >= until
        {
            return false;
        }
        true
    }
}

/// Fixed-capacity trust store. Empty by default: production code must add
/// NOVA-controlled keys explicitly; no embedded private or production keys
/// exist in this crate.
#[derive(Clone, Copy, Debug)]
pub struct TrustStore {
    keys: [Option<TrustKey>; MAX_TRUST_KEYS],
    len: usize,
    min_repo_sequence: u64,
}

impl Default for TrustStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TrustStore {
    /// Creates an empty trust store with a zero metadata floor.
    pub const fn new() -> Self {
        Self {
            keys: [None; MAX_TRUST_KEYS],
            len: 0,
            min_repo_sequence: 0,
        }
    }

    /// Adds a non-revoked key. Duplicate key IDs are rejected.
    pub fn add_key(&mut self, key: TrustKey) -> Result<(), FormatError> {
        if key.key_id == 0 || !key.public_key.is_nonzero() || key.purposes == 0 {
            return Err(FormatError::InvalidField);
        }
        if let Some(until) = key.valid_until
            && until <= key.valid_from
        {
            return Err(FormatError::InvalidField);
        }
        if self.lookup(key.key_id).is_some() {
            return Err(FormatError::Duplicate);
        }
        if self.len >= MAX_TRUST_KEYS {
            return Err(FormatError::TrustStoreFull);
        }
        let index = self.len;
        self.keys[index] = Some(key);
        self.len += 1;
        Ok(())
    }

    /// Marks a key revoked. Revocation is permanent and offline-safe.
    pub fn revoke_key(&mut self, key_id: u32) -> Result<(), FormatError> {
        for slot in self.keys.iter_mut().flatten() {
            if slot.key_id == key_id {
                slot.revoked = true;
                return Ok(());
            }
        }
        Err(FormatError::KeyNotFound)
    }

    /// Returns a key by ID, including revoked keys.
    pub fn lookup(&self, key_id: u32) -> Option<&TrustKey> {
        self.keys.iter().flatten().find(|key| key.key_id == key_id)
    }

    /// Verifies an Ed25519 signature with a key allowed for `purpose`.
    /// Returns the matching key on success.
    pub fn verify(
        &self,
        purpose: u32,
        key_id: u32,
        message: &[u8],
        signature: &SignatureBytes,
        now: u64,
    ) -> Result<TrustKey, FormatError> {
        let key = self.lookup(key_id).ok_or(FormatError::UntrustedKey)?;
        if key.revoked {
            return Err(FormatError::KeyUnusable);
        }
        if key.purposes & purpose != purpose || purpose == 0 {
            return Err(FormatError::WrongPurpose);
        }
        if !key.usable_for(purpose, now) {
            return Err(FormatError::KeyUnusable);
        }
        verify_ed25519(&key.public_key, message, signature)?;
        Ok(*key)
    }

    /// Returns the minimum accepted repository metadata sequence.
    pub const fn min_repo_sequence(&self) -> u64 {
        self.min_repo_sequence
    }

    /// Raises the accepted repository sequence floor. Lower values are
    /// rejected so signed metadata cannot be replayed to downgrade a system.
    pub fn accept_repo_sequence(&mut self, sequence: u64) -> Result<(), FormatError> {
        if sequence < self.min_repo_sequence {
            return Err(FormatError::MetadataRollback);
        }
        self.min_repo_sequence = sequence;
        Ok(())
    }

    /// Requires at least one non-revoked system-capable root key for offline
    /// recovery. This does not claim a physical offline key is present.
    pub fn has_usable_system_key(&self, now: u64) -> bool {
        self.keys.iter().flatten().any(|key| {
            !key.revoked
                && key.purposes & PURPOSE_SYSTEM != 0
                && key.valid_until.is_none_or(|until| now < until)
                && now >= key.valid_from
        })
    }
}
