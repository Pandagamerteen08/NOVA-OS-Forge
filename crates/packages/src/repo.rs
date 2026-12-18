//! Repository freshness, channel separation and offline package source policy.
//!
//! Signature verification lives in `nova-formats`. This module accepts only
//! already-verified metadata fields (or calls the formats verifier directly)
//! and adds package-manager freshness, rollback and channel rules.

use nova_formats::{Channel, FormatError, RepoMetadataInfo, TrustStore, verify_repo_metadata};

use crate::error::PackageError;

/// Accepted repository identity used for monotonic freshness checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcceptedMetadata {
    /// Metadata channel.
    pub channel: Channel,
    /// Signing key identifier.
    pub key_id: u32,
    /// Monotonic metadata sequence.
    pub sequence: u64,
    /// Hash of the signed repository payload.
    pub payload_hash: nova_formats::Digest32,
    /// Expiry timestamp from the verified metadata.
    pub expires_at: u64,
}

/// Bounded repository freshness state for one configured channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepositoryState {
    pub(crate) expected_channel: Channel,
    pub(crate) accepted: Option<AcceptedMetadata>,
}

impl RepositoryState {
    /// Creates state for the configured update channel.
    pub const fn new(expected_channel: Channel) -> Self {
        Self {
            expected_channel,
            accepted: None,
        }
    }

    /// Returns the configured channel.
    pub const fn expected_channel(&self) -> Channel {
        self.expected_channel
    }

    /// Returns the currently accepted metadata, if any.
    pub const fn accepted(&self) -> Option<AcceptedMetadata> {
        self.accepted
    }

    /// Returns the last accepted sequence, if any.
    pub const fn accepted_sequence(&self) -> Option<u64> {
        match self.accepted {
            Some(accepted) => Some(accepted.sequence),
            None => None,
        }
    }

    /// Checks metadata fields without changing state.
    pub fn check_verified(
        &self,
        metadata: RepoMetadataInfo,
        now: u64,
    ) -> Result<AcceptedMetadata, PackageError> {
        if metadata.channel != self.expected_channel {
            return Err(PackageError::ChannelMismatch);
        }
        if now < metadata.issued_at {
            return Err(PackageError::RepositoryNotYetValid);
        }
        if now >= metadata.expires_at {
            return Err(PackageError::RepositoryExpired);
        }
        if let Some(accepted) = self.accepted {
            if metadata.sequence < accepted.sequence {
                return Err(PackageError::RepositoryRollback);
            }
            if metadata.sequence == accepted.sequence {
                if metadata.payload_hash != accepted.payload_hash
                    || metadata.key_id != accepted.key_id
                {
                    return Err(PackageError::RepositoryInconsistent);
                }
                return Err(PackageError::RepositoryReplay);
            }
        }
        Ok(AcceptedMetadata {
            channel: metadata.channel,
            key_id: metadata.key_id,
            sequence: metadata.sequence,
            payload_hash: metadata.payload_hash,
            expires_at: metadata.expires_at,
        })
    }

    /// Accepts verified metadata fields after freshness and monotonicity checks.
    pub fn accept_verified(
        &mut self,
        metadata: RepoMetadataInfo,
        now: u64,
    ) -> Result<AcceptedMetadata, PackageError> {
        let accepted = self.check_verified(metadata, now)?;
        self.accepted = Some(accepted);
        Ok(accepted)
    }

    /// Fails unless fresh metadata has been accepted and is unexpired.
    pub fn ensure_usable(&self, now: u64) -> Result<AcceptedMetadata, PackageError> {
        let accepted = self.accepted.ok_or(PackageError::RepositoryUnavailable)?;
        if now >= accepted.expires_at {
            return Err(PackageError::RepositoryExpired);
        }
        Ok(accepted)
    }
}

/// Verifies signed repository metadata through `nova-formats` and then applies
/// package-manager channel and monotonic freshness rules.
pub fn accept_signed_metadata(
    store: &mut TrustStore,
    data: &[u8],
    now: u64,
    state: &mut RepositoryState,
) -> Result<RepoMetadataInfo, PackageError> {
    let info = verify_repo_metadata(store, data, now).map_err(|error| {
        if error == FormatError::MetadataExpired {
            PackageError::RepositoryExpired
        } else if error == FormatError::MetadataNotYetValid {
            PackageError::RepositoryNotYetValid
        } else if error == FormatError::MetadataRollback {
            PackageError::RepositoryRollback
        } else {
            PackageError::Format(error)
        }
    })?;
    state.accept_verified(info, now)?;
    Ok(info)
}

/// Where a verified package came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageOrigin {
    /// A local offline `.npkg` selected explicitly by the user.
    LocalFile,
    /// A package downloaded from signed repository metadata.
    Repository {
        /// Metadata channel the package came from.
        channel: Channel,
        /// Metadata sequence the package came from.
        sequence: u64,
    },
}

/// Checks whether a package source may be installed on this channel.
///
/// Offline local packages are always allowed; repository packages require the
/// configured channel and accepted repository metadata.
pub fn check_package_origin(
    origin: PackageOrigin,
    state: &RepositoryState,
    now: u64,
) -> Result<(), PackageError> {
    match origin {
        PackageOrigin::LocalFile => Ok(()),
        PackageOrigin::Repository { channel, sequence } => {
            if channel != state.expected_channel() {
                return Err(PackageError::ChannelMismatch);
            }
            let accepted = state.ensure_usable(now)?;
            if sequence != accepted.sequence {
                // A package from an older or newer metadata snapshot than the
                // currently accepted one must not be installed as current.
                return Err(PackageError::RepositoryInconsistent);
            }
            Ok(())
        }
    }
}

/// Documentation helper for callers verifying metadata: expiry is only valid
/// for the current instant and must be rechecked on each use.
pub fn metadata_is_fresh(info: RepoMetadataInfo, now: u64) -> bool {
    now >= info.issued_at && now < info.expires_at
}
