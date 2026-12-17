//! Versioned NOVA native formats, signing checks and trust policy.
//!
//! The crate is `no_std`, bounded and allocation-free. It parses and validates
//! `.nexe` executables, `.nlib` static-library containers, `.ndrv` driver
//! packages, `.npkg` packages and signed repository metadata. Cryptographic
//! primitives come from audited pure-Rust crates (`sha2` and
//! `ed25519-dalek`); this crate contains no custom cryptography and no
//! `unsafe` code.
//!
//! Production verification rejects unsigned containers. Development unsigned
//! verification is an explicit option and is never enabled by default.

#![no_std]

pub mod container;
pub mod crypto;
pub mod elf;
pub mod manifest;
pub mod package;
pub mod repo;

pub use container::{
    ABI_MAX, ABI_MIN, CONTAINER_HEADER_LEN, CONTAINER_VERSION, ContainerHeader, ContainerKind,
    FLAG_DEV_UNSIGNED, FormatInfo, MAX_CONTAINER_BYTES, MAX_MANIFEST_BYTES, MAX_PAYLOAD_BYTES,
    VerifyOptions, encode_header, parse_container_header, signing_digest, verify_container,
};
pub use crypto::{
    Digest32, MAX_TRUST_KEYS, PURPOSE_APP, PURPOSE_DEV_CHANNEL, PURPOSE_DRIVER, PURPOSE_PACKAGE,
    PURPOSE_REPO, PURPOSE_STABLE_CHANNEL, PURPOSE_SYSTEM, PURPOSE_TEST, PublicKey, SignatureBytes,
    TrustKey, TrustStore, encode_hex, verify_ed25519,
};
pub use elf::{ElfInfo, validate_nexe_elf, validate_nlib_payload};
pub use manifest::{Manifest, ManifestEntry, ManifestValue, parse_manifest, parse_string_array};
pub use package::{
    ARCHIVE_HEADER_LEN, ARCHIVE_MAGIC, ArchiveEntry, ArchiveView, MAX_ARCHIVE_ENTRIES,
    MAX_ARCHIVE_FILE_BYTES, parse_package_archive, validate_archive_path, validate_package_archive,
};
pub use repo::{
    Channel, REPO_MAGIC, RepoMetadata, RepoMetadataInfo, encode_repo_metadata, parse_repo_metadata,
    repo_signing_digest, verify_repo_metadata,
};

/// Errors returned by format, signature and trust checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatError {
    /// Input is shorter than the required header or record.
    TooSmall,
    /// Header or payload length exceeds a hard limit.
    TooLarge,
    /// Magic bytes do not match the expected format.
    BadMagic,
    /// Format version is not supported.
    UnsupportedVersion,
    /// Header field or record is malformed or inconsistent.
    MalformedHeader,
    /// Length or offset arithmetic failed or ran outside the input.
    Bounds,
    /// Manifest syntax is invalid.
    InvalidManifest,
    /// A required manifest field is missing.
    MissingField,
    /// A manifest field or section is not allowed for this format.
    UnknownField,
    /// A field has the wrong type or invalid value.
    InvalidField,
    /// Duplicate manifest key, section, path or identity.
    Duplicate,
    /// Path contains an absolute component, traversal, NUL or bad separator.
    InvalidPath,
    /// Name, identifier or path exceeds the allowed length.
    NameTooLong,
    /// A script or executable hook was declared in a package.
    ScriptForbidden,
    /// ELF header, program header or segment is invalid.
    InvalidElf,
    /// ELF payload uses a dynamic, relocated, PIE or writable-executable form.
    ForbiddenElf,
    /// Stored data hash does not match computed data.
    HashMismatch,
    /// Ed25519 signature verification failed.
    InvalidSignature,
    /// Signer key is not present in the trust store.
    UntrustedKey,
    /// Signer key is revoked, expired or not yet valid.
    KeyUnusable,
    /// Signer key is not authorised for this purpose.
    WrongPurpose,
    /// Production verification rejects a container marked unsigned.
    UnsignedNotAllowed,
    /// Unsigned development container has inconsistent fields.
    InvalidUnsignedContainer,
    /// Trust store table is full.
    TrustStoreFull,
    /// Trust key ID is not present.
    KeyNotFound,
    /// Signed metadata is expired.
    MetadataExpired,
    /// Signed metadata is not valid yet.
    MetadataNotYetValid,
    /// Signed metadata sequence is older than the accepted sequence.
    MetadataRollback,
    /// Package archive layout is invalid.
    InvalidArchive,
    /// Driver manifest uses unsupported flags or hardware identifiers.
    InvalidDriver,
    /// Repository metadata byte layout is invalid.
    InvalidRepoMetadata,
    /// Time or sequence arithmetic overflowed.
    Overflow,
    /// Requested feature is not supported by this version.
    Unsupported,
}

impl FormatError {
    /// Stable short description suitable for logs and UI errors.
    pub const fn description(self) -> &'static str {
        match self {
            Self::TooSmall => "input too small",
            Self::TooLarge => "input too large",
            Self::BadMagic => "bad magic",
            Self::UnsupportedVersion => "unsupported version",
            Self::MalformedHeader => "malformed header",
            Self::Bounds => "bounds check failed",
            Self::InvalidManifest => "invalid manifest syntax",
            Self::MissingField => "missing manifest field",
            Self::UnknownField => "unknown manifest field",
            Self::InvalidField => "invalid manifest field",
            Self::Duplicate => "duplicate entry",
            Self::InvalidPath => "invalid path",
            Self::NameTooLong => "name too long",
            Self::ScriptForbidden => "install scripts are forbidden",
            Self::InvalidElf => "invalid ELF payload",
            Self::ForbiddenElf => "forbidden ELF form",
            Self::HashMismatch => "hash mismatch",
            Self::InvalidSignature => "invalid Ed25519 signature",
            Self::UntrustedKey => "untrusted signing key",
            Self::KeyUnusable => "signing key is not usable",
            Self::WrongPurpose => "claim is not authorised for this purpose",
            Self::UnsignedNotAllowed => "unsigned container rejected in production mode",
            Self::InvalidUnsignedContainer => "invalid unsigned development container",
            Self::TrustStoreFull => "trust store is full",
            Self::KeyNotFound => "trust key not found",
            Self::MetadataExpired => "metadata expired",
            Self::MetadataNotYetValid => "metadata is not valid yet",
            Self::MetadataRollback => "metadata sequence rolled back",
            Self::InvalidArchive => "invalid package archive",
            Self::InvalidDriver => "invalid driver manifest",
            Self::InvalidRepoMetadata => "invalid repository metadata",
            Self::Overflow => "integer overflow",
            Self::Unsupported => "unsupported format feature",
        }
    }
}

#[cfg(test)]
mod tests;
