//! Error types for the package manager core.

use nova_formats::FormatError;

/// Error returned by package parsing, resolution, verification or storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageError {
    /// A fixed-capacity table or list is full.
    Capacity,
    /// Package or dependency identifier is invalid.
    InvalidId,
    /// Semantic version syntax is invalid.
    InvalidVersion,
    /// Dependency constraint syntax is invalid.
    InvalidConstraint,
    /// User or owner label is invalid.
    InvalidUser,
    /// Package-relative path is invalid or unsafe.
    InvalidPath,
    /// File mode contains bits outside `0o777`.
    InvalidMode,
    /// A manifest field is missing, duplicated or inconsistent.
    InvalidField,
    /// A declared permission name is unknown.
    UnknownPermission,
    /// The package architecture is not supported by this ABI.
    UnsupportedArch,
    /// The user did not grant every declared permission.
    ConsentRequired,
    /// The granted set contains permissions the package did not declare.
    InvalidGrant,
    /// A system-scope package needs explicit administrator approval.
    AdminApprovalRequired,
    /// A package with this identifier is already installed at this version.
    AlreadyInstalled,
    /// An update would silently downgrade the installed version.
    DowngradeNotAllowed,
    /// The requested package is not installed.
    NotInstalled,
    /// A package cannot change scope or owning user without removal first.
    ScopeConflict,
    /// A dependency is missing from the catalog or installed database.
    MissingDependency,
    /// No candidate version satisfies all collected constraints.
    VersionConflict,
    /// Declared package conflicts overlap.
    Conflict,
    /// Selected dependencies form a cycle.
    DependencyCycle,
    /// Resolution did not converge within its fixed bound.
    ResolutionLimit,
    /// Another installed package depends on the package being removed.
    DependencyInUse,
    /// No previous version is kept for rollback.
    NoPreviousVersion,
    /// Files of the previous version are not present, so rollback is refused.
    MissingPreviousFiles,
    /// Package manager state does not allow the operation.
    State,
    /// Underlying signed container or trust verification failed.
    Format(FormatError),
    /// Staged filesystem operation failed.
    FileSystem,
    /// A payload hash does not match its manifest or declared digest.
    HashMismatch,
    /// A payload size does not match its manifest metadata.
    SizeMismatch,
    /// Package metadata and payload list disagree.
    FileMismatch,
    /// Repository metadata has not been verified yet.
    RepositoryUnavailable,
    /// Repository metadata is expired.
    RepositoryExpired,
    /// Repository metadata is not valid yet.
    RepositoryNotYetValid,
    /// Repository metadata sequence is older than the accepted state.
    RepositoryRollback,
    /// Repository metadata belongs to a different update channel.
    ChannelMismatch,
    /// Repository metadata reuses an already accepted sequence.
    RepositoryReplay,
    /// Repository metadata payload hash differs for the same sequence.
    RepositoryInconsistent,
    /// An output buffer is too small for the requested result.
    BufferTooSmall,
}

impl From<FormatError> for PackageError {
    fn from(value: FormatError) -> Self {
        Self::Format(value)
    }
}

impl PackageError {
    /// Returns a short stable explanation for UI and logs.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Capacity => "package storage is full",
            Self::InvalidId => "invalid package identifier",
            Self::InvalidVersion => "invalid semantic version",
            Self::InvalidConstraint => "invalid version constraint",
            Self::InvalidUser => "invalid user label",
            Self::InvalidPath => "invalid package path",
            Self::InvalidMode => "invalid file mode",
            Self::InvalidField => "invalid package field",
            Self::UnknownPermission => "unknown permission",
            Self::UnsupportedArch => "unsupported architecture",
            Self::ConsentRequired => "explicit user consent is required",
            Self::InvalidGrant => "grant contains undeclared permissions",
            Self::AdminApprovalRequired => "administrator approval is required",
            Self::AlreadyInstalled => "package version is already installed",
            Self::DowngradeNotAllowed => "downgrade requires explicit approval",
            Self::NotInstalled => "package is not installed",
            Self::ScopeConflict => "package scope conflicts with installation",
            Self::MissingDependency => "required dependency is missing",
            Self::VersionConflict => "no version satisfies all constraints",
            Self::Conflict => "package conflicts with another package",
            Self::DependencyCycle => "dependency cycle detected",
            Self::ResolutionLimit => "dependency resolution limit reached",
            Self::DependencyInUse => "another package depends on this package",
            Self::NoPreviousVersion => "no previous version is available",
            Self::MissingPreviousFiles => "previous version files are missing",
            Self::State => "operation is not valid in the current state",
            Self::Format(error) => error.description(),
            Self::FileSystem => "filesystem transaction failed",
            Self::HashMismatch => "file hash mismatch",
            Self::SizeMismatch => "file size mismatch",
            Self::FileMismatch => "package files do not match metadata",
            Self::RepositoryUnavailable => "repository metadata is unavailable",
            Self::RepositoryExpired => "repository metadata has expired",
            Self::RepositoryNotYetValid => "repository metadata is not valid yet",
            Self::RepositoryRollback => "repository metadata rollback rejected",
            Self::ChannelMismatch => "repository channel mismatch",
            Self::RepositoryReplay => "repository metadata replay rejected",
            Self::RepositoryInconsistent => "repository metadata changed at the same sequence",
            Self::BufferTooSmall => "output buffer is too small",
        }
    }
}
