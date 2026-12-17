//! Versioned NOVA containers: `.nexe`, `.nlib`, `.ndrv` and `.npkg`.
//!
//! Header layout (all integers little-endian, fixed 176 bytes):
//! - `0..8`: magic (`NOVAEXE\0`, `NOVALIB\0`, `NOVADRV\0`, `NOVAPKG\0`)
//! - `8..12`: format version (1)
//! - `12..16`: kind code
//! - `16..20`: flags (bit 0 = explicit development-unsigned mode)
//! - `20..24`: minimum ABI version
//! - `24..28`: maximum ABI version
//! - `28..32`: signing key identifier (0 for unsigned development mode)
//! - `32..40`: manifest byte length
//! - `40..48`: payload byte length
//! - `48..80`: payload SHA-256
//! - `80..112`: manifest SHA-256
//! - `112..176`: Ed25519 signature over the signing digest
//!
//! The signing digest is `SHA-256(domain || header[0..112])` where the domain
//! is length-prefixed by `Digest32::compute_parts`. Signatures are Ed25519 over
//! that 32-byte digest. Bytes `112..176` are not part of the signed prefix.

use crate::FormatError;
use crate::crypto::{Digest32, SignatureBytes, TrustStore};
use crate::elf::{validate_nexe_elf, validate_nlib_payload};
use crate::manifest::{Manifest, parse_manifest, parse_string_array};
use crate::package::{ArchiveView, parse_package_archive};

/// Fixed container header size.
pub const CONTAINER_HEADER_LEN: usize = 176;
/// Current container format version.
pub const CONTAINER_VERSION: u32 = 1;
/// Header field offset where the signed prefix ends.
pub const SIGNED_PREFIX_LEN: usize = 112;
/// Flag bit: container is unsigned and usable only with explicit dev option.
pub const FLAG_DEV_UNSIGNED: u32 = 1 << 0;
/// ABI version required by this repository.
pub const ABI_MIN: u32 = 0x0410;
/// Highest ABI version accepted by this repository.
pub const ABI_MAX: u32 = 0x0410;
/// Maximum manifest length.
pub const MAX_MANIFEST_BYTES: usize = 32 * 1024;
/// Maximum payload length.
pub const MAX_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
/// Maximum complete container length.
pub const MAX_CONTAINER_BYTES: usize =
    CONTAINER_HEADER_LEN + MAX_MANIFEST_BYTES + MAX_PAYLOAD_BYTES;
/// Domain separation tag for container signatures.
const SIGNING_DOMAIN: &[u8] = b"NOVA-CONTAINER-SIGN-V1";

/// Supported container kinds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContainerKind {
    /// Native application executable.
    Nexe,
    /// Native static library container (static linking only).
    Nlib,
    /// Native driver package.
    Ndrv,
    /// Native signed package archive.
    Npkg,
}

impl ContainerKind {
    /// Returns the kind code stored in byte range `12..16`.
    pub const fn code(self) -> u32 {
        match self {
            Self::Nexe => 1,
            Self::Nlib => 2,
            Self::Ndrv => 3,
            Self::Npkg => 4,
        }
    }

    /// Returns the 8-byte magic.
    pub const fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::Nexe => b"NOVAEXE\0",
            Self::Nlib => b"NOVALIB\0",
            Self::Ndrv => b"NOVADRV\0",
            Self::Npkg => b"NOVAPKG\0",
        }
    }

    /// Decodes a kind code.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            1 => Some(Self::Nexe),
            2 => Some(Self::Nlib),
            3 => Some(Self::Ndrv),
            4 => Some(Self::Npkg),
            _ => None,
        }
    }

    /// Returns a stable lowercase name for diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nexe => "nexe",
            Self::Nlib => "nlib",
            Self::Ndrv => "ndrv",
            Self::Npkg => "npkg",
        }
    }
}

/// Parsed fixed container header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContainerHeader {
    pub version: u32,
    pub kind: ContainerKind,
    pub flags: u32,
    pub abi_min: u32,
    pub abi_max: u32,
    pub key_id: u32,
    pub manifest_len: u64,
    pub payload_len: u64,
    pub payload_hash: Digest32,
    pub manifest_hash: Digest32,
    pub signature: [u8; 64],
}

impl ContainerHeader {
    /// Returns true when this container declares unsigned development mode.
    pub const fn is_dev_unsigned(&self) -> bool {
        self.flags & FLAG_DEV_UNSIGNED != 0
    }
}

/// Options controlling production versus development verification.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VerifyOptions {
    /// Caller-supplied current time tick used for key and metadata validity.
    pub now: u64,
    /// True only for explicit development-mode unsigned containers.
    pub allow_dev_unsigned: bool,
}

/// Compact metadata result for inspection tools.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatInfo {
    pub kind: ContainerKind,
    pub header: ContainerHeader,
}

/// A fully validated container borrowing the input slice.
#[derive(Clone, Copy, Debug)]
pub struct VerifiedContainer<'a> {
    pub header: ContainerHeader,
    pub manifest: Manifest<'a>,
    pub payload: &'a [u8],
    pub package: Option<ArchiveView<'a>>,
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

fn copy_digest(data: &[u8], offset: usize) -> Result<Digest32, FormatError> {
    let end = offset.checked_add(32).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    let mut out = [0u8; 32];
    out.copy_from_slice(bytes);
    Ok(Digest32(out))
}

/// Encodes a container header. The caller must set hashes, signature and valid
/// fields; use [`signing_digest`] to compute the message to sign.
pub fn encode_header(header: &ContainerHeader) -> [u8; CONTAINER_HEADER_LEN] {
    let mut out = [0u8; CONTAINER_HEADER_LEN];
    out[0..8].copy_from_slice(header.kind.magic());
    write_u32(&mut out, 8, header.version);
    write_u32(&mut out, 12, header.kind.code());
    write_u32(&mut out, 16, header.flags);
    write_u32(&mut out, 20, header.abi_min);
    write_u32(&mut out, 24, header.abi_max);
    write_u32(&mut out, 28, header.key_id);
    write_u64(&mut out, 32, header.manifest_len);
    write_u64(&mut out, 40, header.payload_len);
    out[48..80].copy_from_slice(&header.payload_hash.0);
    out[80..112].copy_from_slice(&header.manifest_hash.0);
    out[112..176].copy_from_slice(&header.signature);
    out
}

/// Computes the 32-byte signing digest for a container header. The signature
/// field is ignored.
pub fn signing_digest(header: &ContainerHeader) -> Digest32 {
    let mut copy = *header;
    copy.signature = [0u8; 64];
    let encoded = encode_header(&copy);
    Digest32::compute_parts(SIGNING_DOMAIN, &[&encoded[..SIGNED_PREFIX_LEN]])
}

/// Parses and structurally validates only the fixed container header. This
/// does not verify hashes, signatures or the payload; use [`verify_container`]
/// before trusting a container.
pub fn parse_container_header(
    data: &[u8],
    expected: ContainerKind,
) -> Result<ContainerHeader, FormatError> {
    parse_header_inner(data, expected)
}

fn parse_header_inner(
    data: &[u8],
    expected: ContainerKind,
) -> Result<ContainerHeader, FormatError> {
    if data.len() < CONTAINER_HEADER_LEN {
        return Err(FormatError::TooSmall);
    }
    if &data[0..8] != expected.magic() {
        return Err(FormatError::BadMagic);
    }
    let version = read_u32(data, 8)?;
    if version != CONTAINER_VERSION {
        return Err(FormatError::UnsupportedVersion);
    }
    let kind_code = read_u32(data, 12)?;
    let kind = ContainerKind::from_code(kind_code).ok_or(FormatError::MalformedHeader)?;
    if kind != expected {
        return Err(FormatError::MalformedHeader);
    }
    let flags = read_u32(data, 16)?;
    if flags & !FLAG_DEV_UNSIGNED != 0 {
        return Err(FormatError::MalformedHeader);
    }
    let abi_min = read_u32(data, 20)?;
    let abi_max = read_u32(data, 24)?;
    if abi_min == 0 || abi_min > abi_max || abi_min > ABI_MAX || abi_max < ABI_MIN {
        return Err(FormatError::UnsupportedVersion);
    }
    let key_id = read_u32(data, 28)?;
    let manifest_len = read_u64(data, 32)?;
    let payload_len = read_u64(data, 40)?;
    if manifest_len > MAX_MANIFEST_BYTES as u64 || payload_len > MAX_PAYLOAD_BYTES as u64 {
        return Err(FormatError::TooLarge);
    }
    let payload_hash = copy_digest(data, 48)?;
    let manifest_hash = copy_digest(data, 80)?;
    let mut signature = [0u8; 64];
    signature.copy_from_slice(data.get(112..176).ok_or(FormatError::Bounds)?);
    Ok(ContainerHeader {
        version,
        kind,
        flags,
        abi_min,
        abi_max,
        key_id,
        manifest_len,
        payload_len,
        payload_hash,
        manifest_hash,
        signature,
    })
}

fn check_plain_identifier(value: &str, max_len: usize) -> Result<(), FormatError> {
    if value.is_empty() {
        return Err(FormatError::InvalidField);
    }
    if value.len() > max_len {
        return Err(FormatError::NameTooLong);
    }
    if !value.bytes().all(|b| {
        b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || matches!(b, b'.' | b'_' | b'-' | b'=' | b'<' | b'>')
    }) {
        return Err(FormatError::InvalidField);
    }
    Ok(())
}

fn validate_package_id(value: &str) -> Result<(), FormatError> {
    if value.len() > 64 {
        return Err(FormatError::NameTooLong);
    }
    validate_dotted_id(value)
}

fn validate_dotted_id(value: &str) -> Result<(), FormatError> {
    if value.is_empty() {
        return Err(FormatError::InvalidField);
    }
    for segment in value.split('.') {
        if segment.is_empty() || segment.len() > 32 {
            return Err(FormatError::InvalidField);
        }
        if !segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        {
            return Err(FormatError::InvalidField);
        }
    }
    Ok(())
}

fn validate_semver(value: &str) -> Result<(), FormatError> {
    if value.is_empty() || value.len() > 32 {
        return Err(if value.is_empty() {
            FormatError::InvalidField
        } else {
            FormatError::NameTooLong
        });
    }
    let mut parts = value.split('.');
    for _ in 0..3 {
        let part = parts.next().ok_or(FormatError::InvalidField)?;
        if part.is_empty() || part.len() > 5 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(FormatError::InvalidField);
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err(FormatError::InvalidField);
        }
        let _ = part.parse::<u32>().map_err(|_| FormatError::InvalidField)?;
    }
    if parts.next().is_some() {
        return Err(FormatError::InvalidField);
    }
    Ok(())
}

fn validate_string_list(
    manifest: &Manifest<'_>,
    key: &str,
    allow_empty: bool,
) -> Result<(), FormatError> {
    let mut items = [""; 32];
    for entry in manifest.entries() {
        if entry.section.is_empty() && entry.key == key {
            let Some(raw) = (match entry.value {
                crate::manifest::ManifestValue::Array(raw) => Some(raw),
                _ => None,
            }) else {
                return Err(FormatError::InvalidField);
            };
            let count = parse_string_array(raw, &mut items)?;
            if count == 0 && !allow_empty {
                return Err(FormatError::InvalidField);
            }
            for (index, item) in items[..count].iter().enumerate() {
                check_plain_identifier(item, 96)?;
                if items[..index].contains(item) {
                    return Err(FormatError::Duplicate);
                }
            }
            return Ok(());
        }
    }
    Ok(())
}

fn is_forbidden_script_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("scripts")
        || name.eq_ignore_ascii_case("hooks")
        || name.eq_ignore_ascii_case("post_install")
        || name.eq_ignore_ascii_case("pre_install")
        || name.eq_ignore_ascii_case("install_command")
        || name.eq_ignore_ascii_case("install_script")
        || name.eq_ignore_ascii_case("script")
        || name.eq_ignore_ascii_case("hook")
}

fn validate_manifest_common(
    manifest: &Manifest<'_>,
    kind: ContainerKind,
) -> Result<bool, FormatError> {
    // Explicit script/hook rejection has priority over generic unknown fields.
    for entry in manifest.entries() {
        if is_forbidden_script_name(entry.section) || is_forbidden_script_name(entry.key) {
            return Err(FormatError::ScriptForbidden);
        }
    }

    let allowed_root: &[&str] = match kind {
        ContainerKind::Nexe => &[
            "id",
            "version",
            "arch",
            "display_name",
            "permissions",
            "dependencies",
            "developer_mode",
        ],
        ContainerKind::Nlib => &["id", "version", "arch", "linking", "dependencies"],
        ContainerKind::Ndrv => &[
            "id",
            "version",
            "arch",
            "bus",
            "hardware_ids",
            "boot_critical",
            "experimental",
            "capabilities",
            "dependencies",
        ],
        ContainerKind::Npkg => &["id", "version", "arch", "permissions", "dependencies"],
    };
    let files_allowed = kind == ContainerKind::Npkg;
    for entry in manifest.entries() {
        if entry.section.is_empty() {
            if !allowed_root.contains(&entry.key) {
                return Err(FormatError::UnknownField);
            }
        } else if entry.section == "files" && files_allowed {
            if !matches!(entry.key, "path" | "sha256" | "mode") {
                return Err(FormatError::UnknownField);
            }
        } else {
            return Err(FormatError::UnknownField);
        }
    }

    let id = manifest.require_string("", "id")?;
    validate_package_id(id)?;
    let version = manifest.require_string("", "version")?;
    validate_semver(version)?;
    let arch = manifest.require_string("", "arch")?;
    match kind {
        ContainerKind::Npkg => {
            if arch != "x86-64" && arch != "any" {
                return Err(FormatError::InvalidField);
            }
        }
        _ => {
            if arch != "x86-64" {
                return Err(FormatError::InvalidField);
            }
        }
    }
    if manifest.get("", "display_name").is_some() {
        let name = manifest.require_string("", "display_name")?;
        if name.is_empty() || name.len() > 96 || name.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err(FormatError::InvalidField);
        }
    }
    validate_string_list(manifest, "permissions", true)?;
    validate_string_list(manifest, "dependencies", true)?;
    let developer_mode = match manifest.get("", "developer_mode") {
        None => false,
        Some(value) => value.as_bool().ok_or(FormatError::InvalidField)?,
    };

    match kind {
        ContainerKind::Nlib => {
            let linking = manifest.require_string("", "linking")?;
            if linking != "static" {
                return Err(FormatError::ForbiddenElf);
            }
        }
        ContainerKind::Ndrv => {
            let bus = manifest.require_string("", "bus")?;
            if !matches!(bus, "pci" | "usb" | "acpi") {
                return Err(FormatError::InvalidDriver);
            }
            let mut hardware_ids = [""; 32];
            let count = match manifest.get("", "hardware_ids") {
                Some(crate::manifest::ManifestValue::Array(raw)) => {
                    parse_string_array(raw, &mut hardware_ids)?
                }
                Some(_) => return Err(FormatError::InvalidDriver),
                None => return Err(FormatError::MissingField),
            };
            if count == 0 {
                return Err(FormatError::InvalidDriver);
            }
            for (index, id) in hardware_ids[..count].iter().enumerate() {
                if id.len() < 3
                    || id.len() > 32
                    || !id.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'-')
                    })
                {
                    return Err(FormatError::InvalidDriver);
                }
                if hardware_ids[..index].contains(id) {
                    return Err(FormatError::InvalidDriver);
                }
            }
            let boot_critical = match manifest.get("", "boot_critical") {
                None => false,
                Some(value) => value.as_bool().ok_or(FormatError::InvalidDriver)?,
            };
            let experimental = match manifest.get("", "experimental") {
                None => false,
                Some(value) => value.as_bool().ok_or(FormatError::InvalidDriver)?,
            };
            if boot_critical && experimental {
                return Err(FormatError::InvalidDriver);
            }
            validate_string_list(manifest, "capabilities", true)?;
        }
        ContainerKind::Npkg => {
            // Verify manifest files against the archive after archive parsing.
        }
        ContainerKind::Nexe => {}
    }
    Ok(developer_mode)
}

fn validate_package_manifest_files(
    manifest: &Manifest<'_>,
    archive: &ArchiveView<'_>,
) -> Result<(), FormatError> {
    let occurrences = manifest.section_occurrences("files");
    if occurrences != archive.len() {
        return Err(FormatError::InvalidArchive);
    }
    for occurrence in 0..occurrences {
        let occurrence_u16 = u16::try_from(occurrence).map_err(|_| FormatError::TooLarge)?;
        let entry = archive
            .entry(occurrence)
            .ok_or(FormatError::InvalidArchive)?;
        let path = manifest.require_string_in("files", occurrence_u16, "path")?;
        let sha_text = manifest.require_string_in("files", occurrence_u16, "sha256")?;
        let mode = manifest.get_in("files", occurrence_u16, "mode");
        let Some(crate::manifest::ManifestValue::Integer(mode)) = mode else {
            return Err(FormatError::InvalidField);
        };
        let expected_hash = Digest32::from_hex(sha_text)?;
        if path != entry.path
            || mode != u64::from(entry.mode)
            || !expected_hash.equals_constant_time(&entry.sha256)
        {
            return Err(FormatError::InvalidArchive);
        }
    }
    Ok(())
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

/// Verifies a container in either production signed-only mode or explicit
/// development unsigned mode. See [`VerifyOptions`].
pub fn verify_container<'a>(
    data: &'a [u8],
    expected: ContainerKind,
    trust: &TrustStore,
    purpose: u32,
    options: VerifyOptions,
) -> Result<VerifiedContainer<'a>, FormatError> {
    if data.len() > MAX_CONTAINER_BYTES {
        return Err(FormatError::TooLarge);
    }
    let header = parse_header_inner(data, expected)?;
    let manifest_len = usize::try_from(header.manifest_len).map_err(|_| FormatError::TooLarge)?;
    let payload_len = usize::try_from(header.payload_len).map_err(|_| FormatError::TooLarge)?;
    let manifest_start = CONTAINER_HEADER_LEN;
    let manifest_end = manifest_start
        .checked_add(manifest_len)
        .ok_or(FormatError::Bounds)?;
    let payload_end = manifest_end
        .checked_add(payload_len)
        .ok_or(FormatError::Bounds)?;
    if payload_end != data.len() {
        return Err(FormatError::Bounds);
    }
    let manifest_bytes = data
        .get(manifest_start..manifest_end)
        .ok_or(FormatError::Bounds)?;
    let payload = data
        .get(manifest_end..payload_end)
        .ok_or(FormatError::Bounds)?;
    let payload_hash = Digest32::compute(payload);
    let manifest_hash = Digest32::compute(manifest_bytes);
    if !payload_hash.equals_constant_time(&header.payload_hash)
        || !manifest_hash.equals_constant_time(&header.manifest_hash)
    {
        return Err(FormatError::HashMismatch);
    }

    let unsigned = header.is_dev_unsigned();
    if unsigned {
        if !all_zero(&header.signature) || header.key_id != 0 {
            return Err(FormatError::InvalidUnsignedContainer);
        }
        if !options.allow_dev_unsigned {
            return Err(FormatError::UnsignedNotAllowed);
        }
    } else {
        if header.key_id == 0 || all_zero(&header.signature) {
            return Err(FormatError::InvalidSignature);
        }
        let digest = {
            let mut copy = header;
            copy.signature = [0u8; 64];
            let encoded = encode_header(&copy);
            Digest32::compute_parts(SIGNING_DOMAIN, &[&encoded[..SIGNED_PREFIX_LEN]])
        };
        trust.verify(
            purpose,
            header.key_id,
            digest.as_bytes(),
            &SignatureBytes(header.signature),
            options.now,
        )?;
    }

    let manifest_text =
        core::str::from_utf8(manifest_bytes).map_err(|_| FormatError::InvalidManifest)?;
    let manifest = parse_manifest(manifest_text)?;
    let developer_mode = validate_manifest_common(&manifest, expected)?;
    if unsigned && !developer_mode {
        return Err(FormatError::InvalidUnsignedContainer);
    }

    let archive = match expected {
        ContainerKind::Nexe => {
            validate_nexe_elf(payload)?;
            None
        }
        ContainerKind::Nlib => {
            validate_nlib_payload(payload)?;
            None
        }
        ContainerKind::Ndrv => {
            validate_nexe_elf(payload)?;
            None
        }
        ContainerKind::Npkg => {
            let archive = parse_package_archive(payload)?;
            validate_package_manifest_files(&manifest, &archive)?;
            Some(archive)
        }
    };

    Ok(VerifiedContainer {
        header,
        manifest,
        payload,
        package: archive,
    })
}
