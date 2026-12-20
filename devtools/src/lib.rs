//! NOVA host developer tools: key generation, packing, signing and verification.
//!
//! The tool supports development/test keys only. Every private-key file must
//! carry the `NOVA-DEV-KEY-V1` marker and is written only to an explicit path
//! outside this repository. Production private keys are never generated into,
//! read from, or embedded in tracked repository paths by this tool.

pub mod chime;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signer, SigningKey};
use nova_formats::{
    ABI_MAX, ABI_MIN, ARCHIVE_MAGIC, CONTAINER_HEADER_LEN, CONTAINER_VERSION, Channel,
    ContainerHeader, ContainerKind, Digest32, FLAG_DEV_UNSIGNED, MAX_ARCHIVE_ENTRIES,
    MAX_ARCHIVE_FILE_BYTES, PURPOSE_APP, PURPOSE_DEV_CHANNEL, PURPOSE_DRIVER, PURPOSE_PACKAGE,
    PURPOSE_REPO, PURPOSE_STABLE_CHANNEL, PURPOSE_SYSTEM, PURPOSE_TEST, PublicKey, RepoMetadata,
    TrustKey, TrustStore, VerifyOptions, encode_header, encode_repo_metadata,
    parse_container_header, parse_manifest, repo_signing_digest, signing_digest,
    validate_archive_path, verify_container, verify_repo_metadata,
};
use sha2::{Digest, Sha256};

/// Marker required in every development/test private-key file.
pub const DEV_KEY_HEADER: &str = "NOVA-DEV-KEY-V1";

/// Information about a generated development key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyInfo {
    pub key_id: u32,
    pub public_key: String,
    pub path: PathBuf,
}

/// Result of building a signed or development-unsigned container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackResult {
    pub kind: String,
    pub output: PathBuf,
    pub bytes: usize,
    pub key_id: Option<u32>,
    pub public_key: Option<String>,
    pub unsigned_dev: bool,
}

/// Summary printed by the `verify` command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifySummary {
    pub kind: String,
    pub id: String,
    pub version: String,
    pub key_id: u32,
    pub unsigned_dev: bool,
    pub archived_files: usize,
}

struct DevKey {
    signing: SigningKey,
    key_id: u32,
    public_key: [u8; 32],
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn hex_decode(text: &str, expected_len: usize) -> Result<Vec<u8>, String> {
    if text.len() != expected_len * 2 {
        return Err("malformed hexadecimal value".to_string());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(expected_len);
    let mut index = 0usize;
    while index < bytes.len() {
        let high =
            hex_nibble(bytes[index]).ok_or_else(|| "malformed hexadecimal value".to_string())?;
        let low = hex_nibble(bytes[index + 1])
            .ok_or_else(|| "malformed hexadecimal value".to_string())?;
        out.push((high << 4) | low);
        index += 2;
    }
    Ok(out)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Derives a non-zero key identifier from the first 4 SHA-256 bytes of the
/// public key in little-endian order.
pub fn derive_key_id(public_key: &[u8; 32]) -> u32 {
    let digest = Sha256::digest(public_key);
    let id = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
    if id == 0 { 1 } else { id }
}

fn repo_root() -> Result<PathBuf, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest
        .parent()
        .ok_or_else(|| "devtools manifest has no parent directory".to_string())?;
    fs::canonicalize(root).map_err(|error| format!("cannot resolve repository root: {error}"))
}

fn canonical_parent(path: &Path) -> Result<PathBuf, String> {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    fs::canonicalize(parent).map_err(|error| format!("cannot resolve output directory: {error}"))
}

fn write_new_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
    file.write_all(data)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    file.sync_all()
        .map_err(|error| format!("cannot sync {}: {error}", path.display()))?;
    Ok(())
}

/// Generates a development Ed25519 key pair and writes the private seed to a
/// new file outside the repository. Existing files are never overwritten.
pub fn generate_key(path: &Path) -> Result<KeyInfo, String> {
    if path.file_name().is_none() {
        return Err("key output path must name a file".to_string());
    }
    let parent = canonical_parent(path)?;
    let root = repo_root()?;
    if parent.starts_with(&root) {
        return Err(
            "refusing to write a private key inside the repository; choose an explicit path outside it"
                .to_string(),
        );
    }
    if path.exists() {
        return Err(format!(
            "refusing to overwrite existing file {}",
            path.display()
        ));
    }
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).map_err(|error| format!("random source failed: {error}"))?;
    let signing = SigningKey::from_bytes(&seed);
    let public_key = signing.verifying_key().to_bytes();
    let key_id = derive_key_id(&public_key);
    let text = format!("{DEV_KEY_HEADER}\nseed={}\n", hex_encode(&seed));
    write_new_file(path, text.as_bytes())?;
    seed.fill(0);
    Ok(KeyInfo {
        key_id,
        public_key: hex_encode(&public_key),
        path: path.to_path_buf(),
    })
}

fn load_dev_key(path: &Path, repository_root: &Path) -> Result<DevKey, String> {
    let canonical = fs::canonicalize(path)
        .map_err(|error| format!("cannot open key file {}: {error}", path.display()))?;
    if canonical.starts_with(repository_root) {
        return Err(
            "refusing to read a private key from inside the repository; keep development keys outside Git"
                .to_string(),
        );
    }
    let text = fs::read_to_string(&canonical)
        .map_err(|error| format!("cannot read key file {}: {error}", canonical.display()))?;
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header = lines.next().unwrap_or("");
    if header != DEV_KEY_HEADER {
        return Err(
            "key file is not marked as a NOVA development/test key (expected NOVA-DEV-KEY-V1 header)"
                .to_string(),
        );
    }
    let seed_line = lines
        .next()
        .ok_or_else(|| "key file has no seed line".to_string())?;
    let seed_hex = seed_line
        .strip_prefix("seed=")
        .ok_or_else(|| "key file seed line must start with seed=".to_string())?;
    if lines.next().is_some() {
        return Err("key file contains unexpected extra lines".to_string());
    }
    let seed_bytes = hex_decode(seed_hex, 32)?;
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&seed_bytes);
    let signing = SigningKey::from_bytes(&seed);
    seed.fill(0);
    let public_key = signing.verifying_key().to_bytes();
    Ok(DevKey {
        signing,
        key_id: derive_key_id(&public_key),
        public_key,
    })
}

fn all_purposes() -> u32 {
    PURPOSE_SYSTEM
        | PURPOSE_APP
        | PURPOSE_PACKAGE
        | PURPOSE_DRIVER
        | PURPOSE_REPO
        | PURPOSE_STABLE_CHANNEL
        | PURPOSE_DEV_CHANNEL
        | PURPOSE_TEST
}

fn default_purpose(kind: ContainerKind) -> u32 {
    match kind {
        ContainerKind::Nexe => PURPOSE_APP,
        ContainerKind::Nlib => PURPOSE_SYSTEM,
        ContainerKind::Ndrv => PURPOSE_DRIVER,
        ContainerKind::Npkg => PURPOSE_PACKAGE,
    }
}

fn parse_kind(text: &str) -> Result<ContainerKind, String> {
    match text {
        "nexe" => Ok(ContainerKind::Nexe),
        "nlib" => Ok(ContainerKind::Nlib),
        "ndrv" => Ok(ContainerKind::Ndrv),
        "npkg" => Ok(ContainerKind::Npkg),
        _ => Err(format!("unknown container kind '{text}'")),
    }
}

fn parse_purpose_list(text: &str) -> Result<u32, String> {
    let mut mask = 0u32;
    for raw in text.split(',') {
        let name = raw.trim();
        let bits = match name {
            "system" => PURPOSE_SYSTEM,
            "app" => PURPOSE_APP,
            "package" => PURPOSE_PACKAGE,
            "driver" => PURPOSE_DRIVER,
            "repo" => PURPOSE_REPO,
            "stable" => PURPOSE_REPO | PURPOSE_STABLE_CHANNEL,
            "dev" => PURPOSE_REPO | PURPOSE_DEV_CHANNEL,
            "test" => PURPOSE_TEST,
            "all" => all_purposes(),
            _ => return Err(format!("unknown key purpose '{name}'")),
        };
        mask |= bits;
    }
    if mask == 0 {
        return Err("trusted key requires at least one purpose".to_string());
    }
    Ok(mask)
}

fn build_trust_store(specs: &[String]) -> Result<TrustStore, String> {
    let mut store = TrustStore::new();
    for spec in specs {
        let mut fields = spec.split(':');
        let id_text = fields
            .next()
            .ok_or_else(|| "trust entry missing key id".to_string())?;
        let key_text = fields
            .next()
            .ok_or_else(|| "trust entry missing public key".to_string())?;
        let purposes_text = fields
            .next()
            .ok_or_else(|| "trust entry missing purposes".to_string())?;
        if fields.next().is_some() {
            return Err("trust entry must be id:public-key-hex:purposes".to_string());
        }
        let key_id: u32 = id_text
            .parse()
            .map_err(|_| format!("invalid key id '{id_text}'"))?;
        let key_bytes = hex_decode(key_text, 32)?;
        let mut public = [0u8; 32];
        public.copy_from_slice(&key_bytes);
        store
            .add_key(TrustKey {
                key_id,
                public_key: PublicKey(public),
                purposes: parse_purpose_list(purposes_text)?,
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .map_err(|error| format!("trust key rejected: {}", error.description()))?;
    }
    Ok(store)
}

fn append_archive_entry(out: &mut Vec<u8>, path: &str, mode: u16, data: &[u8]) {
    let digest = Digest32::compute(data);
    out.extend_from_slice(&(path.len() as u16).to_le_bytes());
    out.extend_from_slice(&mode.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    out.extend_from_slice(&digest.0);
    out.extend_from_slice(path.as_bytes());
    out.extend_from_slice(data);
}

fn build_package_archive(manifest_text: &str, root: &Path) -> Result<Vec<u8>, String> {
    let manifest = parse_manifest(manifest_text)
        .map_err(|error| format!("manifest rejected: {}", error.description()))?;
    let count = manifest.section_occurrences("files");
    if count > MAX_ARCHIVE_ENTRIES {
        return Err("package has too many files".to_string());
    }
    let mut archive = Vec::new();
    archive.extend_from_slice(ARCHIVE_MAGIC);
    archive.extend_from_slice(&(count as u32).to_le_bytes());
    archive.extend_from_slice(&0u32.to_le_bytes());
    for index in 0..count {
        let occurrence = u16::try_from(index).map_err(|_| "too many files".to_string())?;
        let path = manifest
            .require_string_in("files", occurrence, "path")
            .map_err(|error| format!("manifest files path: {}", error.description()))?;
        validate_archive_path(path)
            .map_err(|error| format!("manifest files path: {}", error.description()))?;
        let sha_text = manifest
            .require_string_in("files", occurrence, "sha256")
            .map_err(|error| format!("manifest files sha256: {}", error.description()))?;
        let expected = Digest32::from_hex(sha_text)
            .map_err(|error| format!("manifest files sha256: {}", error.description()))?;
        let mode_value = match manifest.get_in("files", occurrence, "mode") {
            Some(nova_formats::ManifestValue::Integer(value)) => value,
            Some(_) => return Err("manifest files mode must be an integer".to_string()),
            None => return Err("manifest files mode is missing".to_string()),
        };
        let mode = u16::try_from(mode_value).map_err(|_| "file mode out of range".to_string())?;
        if mode & !0o777 != 0 {
            return Err(format!("file mode for {path} has forbidden bits"));
        }
        let source = root.join(path);
        let data = fs::read(&source)
            .map_err(|error| format!("cannot read package file {}: {error}", source.display()))?;
        if data.len() > MAX_ARCHIVE_FILE_BYTES {
            return Err(format!("package file {path} is too large"));
        }
        let actual = Digest32::compute(&data);
        if !actual.equals_constant_time(&expected) {
            return Err(format!("package file {path} hash does not match manifest"));
        }
        append_archive_entry(&mut archive, path, mode, &data);
    }
    Ok(archive)
}

/// Packs a `.nexe`, `.nlib`, `.ndrv` or `.npkg` container and self-verifies it
/// before writing the output file. Output files are never overwritten.
pub fn pack(
    kind: ContainerKind,
    payload_path: Option<&Path>,
    manifest_path: &Path,
    root: Option<&Path>,
    output_path: &Path,
    key_path: Option<&Path>,
    unsigned_dev: bool,
) -> Result<PackResult, String> {
    if unsigned_dev && key_path.is_some() {
        return Err("--unsigned-dev cannot be combined with --key".to_string());
    }
    if !unsigned_dev && key_path.is_none() {
        return Err(
            "production signing requires a marked development/test key; no embedded production key exists"
                .to_string(),
        );
    }
    let root_dir = repo_root()?;
    let manifest_text = fs::read_to_string(manifest_path)
        .map_err(|error| format!("cannot read manifest {}: {error}", manifest_path.display()))?;
    let payload: Vec<u8> = match kind {
        ContainerKind::Npkg => {
            let root = root.ok_or_else(|| "npkg packing requires --root DIR".to_string())?;
            build_package_archive(&manifest_text, root)?
        }
        _ => {
            let payload_path =
                payload_path.ok_or_else(|| "this kind requires --payload FILE".to_string())?;
            fs::read(payload_path).map_err(|error| {
                format!("cannot read payload {}: {error}", payload_path.display())
            })?
        }
    };
    let manifest_bytes = manifest_text.as_bytes();
    let payload_hash = Digest32::compute(&payload);
    let manifest_hash = Digest32::compute(manifest_bytes);

    let mut header = ContainerHeader {
        version: CONTAINER_VERSION,
        kind,
        flags: if unsigned_dev { FLAG_DEV_UNSIGNED } else { 0 },
        abi_min: ABI_MIN,
        abi_max: ABI_MAX,
        key_id: 0,
        manifest_len: manifest_bytes.len() as u64,
        payload_len: payload.len() as u64,
        payload_hash,
        manifest_hash,
        signature: [0u8; 64],
    };

    let mut result = PackResult {
        kind: kind.name().to_string(),
        output: output_path.to_path_buf(),
        bytes: 0,
        key_id: None,
        public_key: None,
        unsigned_dev,
    };

    let mut trust = TrustStore::new();
    let (purpose, dev_key) = if unsigned_dev {
        let parsed = parse_manifest(&manifest_text)
            .map_err(|error| format!("manifest rejected: {}", error.description()))?;
        if !matches!(
            parsed.get("", "developer_mode"),
            Some(nova_formats::ManifestValue::Bool(true))
        ) {
            return Err(
                "unsigned development containers require developer_mode = true".to_string(),
            );
        }
        (default_purpose(kind), None)
    } else {
        let key_path = key_path.ok_or_else(|| "signing key required".to_string())?;
        let dev_key = load_dev_key(key_path, &root_dir)?;
        header.key_id = dev_key.key_id;
        let digest = signing_digest(&header);
        let signature = dev_key.signing.sign(digest.as_bytes());
        header.signature = signature.to_bytes();
        trust
            .add_key(TrustKey {
                key_id: dev_key.key_id,
                public_key: PublicKey(dev_key.public_key),
                purposes: all_purposes(),
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .map_err(|error| format!("generated trust entry rejected: {}", error.description()))?;
        result.key_id = Some(dev_key.key_id);
        result.public_key = Some(hex_encode(&dev_key.public_key));
        (default_purpose(kind), Some(dev_key))
    };

    let encoded = encode_header(&header);
    let mut container =
        Vec::with_capacity(CONTAINER_HEADER_LEN + manifest_bytes.len() + payload.len());
    container.extend_from_slice(&encoded);
    container.extend_from_slice(manifest_bytes);
    container.extend_from_slice(&payload);
    let options = VerifyOptions {
        now: 0,
        allow_dev_unsigned: unsigned_dev,
    };
    verify_container(&container, kind, &trust, purpose, options)
        .map_err(|error| format!("self-verification failed: {}", error.description()))?;
    write_new_file(output_path, &container)?;
    result.bytes = container.len();
    drop(dev_key);
    Ok(result)
}

/// Verifies a packed container with explicit trusted keys. Unsigned containers
/// require `allow_dev_unsigned = true`.
pub fn verify_file(
    path: &Path,
    kind: ContainerKind,
    trust_specs: &[String],
    now: u64,
    allow_dev_unsigned: bool,
) -> Result<VerifySummary, String> {
    let data =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let trust = build_trust_store(trust_specs)?;
    let verified = verify_container(
        &data,
        kind,
        &trust,
        default_purpose(kind),
        VerifyOptions {
            now,
            allow_dev_unsigned,
        },
    )
    .map_err(|error| format!("verification failed: {}", error.description()))?;
    let id = verified
        .manifest
        .require_string("", "id")
        .map_err(|error| format!("manifest id: {}", error.description()))?
        .to_string();
    let version = verified
        .manifest
        .require_string("", "version")
        .map_err(|error| format!("manifest version: {}", error.description()))?
        .to_string();
    Ok(VerifySummary {
        kind: kind.name().to_string(),
        id,
        version,
        key_id: verified.header.key_id,
        unsigned_dev: verified.header.is_dev_unsigned(),
        archived_files: verified.package.map_or(0, |archive| archive.len()),
    })
}

/// Prints a human-readable header inspection without trusting the container.
pub fn inspect_file(path: &Path, kind: ContainerKind) -> Result<String, String> {
    let data =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let header = parse_container_header(&data, kind)
        .map_err(|error| format!("header rejected: {}", error.description()))?;
    Ok(format!(
        "kind={}\nformat_version={}\nflags=0x{:08x}\nabi_min=0x{:04x}\nabi_max=0x{:04x}\nkey_id={}\nmanifest_len={}\npayload_len={}\npayload_sha256={}\nmanifest_sha256={}\nsignature_present={}",
        header.kind.name(),
        header.version,
        header.flags,
        header.abi_min,
        header.abi_max,
        header.key_id,
        header.manifest_len,
        header.payload_len,
        hex_encode(&header.payload_hash.0),
        hex_encode(&header.manifest_hash.0),
        header.signature.iter().any(|byte| *byte != 0)
    ))
}

/// Creates and self-verifies signed repository metadata with expiry.
pub fn repo_sign(
    payload_path: &Path,
    sequence: u64,
    issued_at: u64,
    expires_at: u64,
    channel: Channel,
    key_path: &Path,
    output_path: &Path,
) -> Result<u32, String> {
    let root_dir = repo_root()?;
    let dev_key = load_dev_key(key_path, &root_dir)?;
    let payload = fs::read(payload_path)
        .map_err(|error| format!("cannot read payload {}: {error}", payload_path.display()))?;
    let mut metadata = RepoMetadata {
        version: 1,
        channel,
        key_id: dev_key.key_id,
        sequence,
        issued_at,
        expires_at,
        payload_hash: Digest32::compute(&payload),
        signature: [0u8; 64],
    };
    let digest = repo_signing_digest(&metadata);
    metadata.signature = dev_key.signing.sign(digest.as_bytes()).to_bytes();
    let encoded = encode_repo_metadata(&metadata);
    let mut trust = TrustStore::new();
    trust
        .add_key(TrustKey {
            key_id: dev_key.key_id,
            public_key: PublicKey(dev_key.public_key),
            purposes: channel.purpose(),
            valid_from: 0,
            valid_until: None,
            revoked: false,
        })
        .map_err(|error| format!("self-check trust entry rejected: {}", error.description()))?;
    verify_repo_metadata(&mut trust, &encoded, issued_at)
        .map_err(|error| format!("self-verification failed: {}", error.description()))?;
    write_new_file(output_path, &encoded)?;
    Ok(dev_key.key_id)
}

/// Verifies signed repository metadata through a trust store.
pub fn repo_verify(
    path: &Path,
    trust_specs: &[String],
    now: u64,
) -> Result<(Channel, u64, u64, u32), String> {
    let data =
        fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut trust = build_trust_store(trust_specs)?;
    let info = verify_repo_metadata(&mut trust, &data, now)
        .map_err(|error| format!("repository metadata rejected: {}", error.description()))?;
    Ok((info.channel, info.sequence, info.expires_at, info.key_id))
}

struct ParsedArgs {
    positional: Vec<String>,
    values: BTreeMap<String, String>,
    flags: BTreeSet<String>,
}

fn parse_cli(
    args: &[String],
    value_flags: &[&str],
    bool_flags: &[&str],
    repeatable_flags: &[&str],
) -> Result<ParsedArgs, String> {
    let mut parsed = ParsedArgs {
        positional: Vec::new(),
        values: BTreeMap::new(),
        flags: BTreeSet::new(),
    };
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        if arg.starts_with("--") {
            if repeatable_flags.contains(&arg.as_str()) {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("{arg} requires a value"))?;
                parsed
                    .values
                    .entry(arg.clone())
                    .and_modify(|existing| {
                        existing.push('\n');
                        existing.push_str(value);
                    })
                    .or_insert_with(|| value.clone());
                index += 2;
            } else if value_flags.contains(&arg.as_str()) {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("{arg} requires a value"))?;
                if parsed.values.insert(arg.clone(), value.clone()).is_some() {
                    return Err(format!("{arg} was supplied more than once"));
                }
                index += 2;
            } else if bool_flags.contains(&arg.as_str()) {
                if !parsed.flags.insert(arg.clone()) {
                    return Err(format!("{arg} was supplied more than once"));
                }
                index += 1;
            } else {
                return Err(format!("unknown option {arg}"));
            }
        } else {
            parsed.positional.push(arg.clone());
            index += 1;
        }
    }
    Ok(parsed)
}

fn required<'a>(parsed: &'a ParsedArgs, name: &str) -> Result<&'a str, String> {
    parsed
        .values
        .get(name)
        .map(String::as_str)
        .ok_or_else(|| format!("missing required option {name}"))
}

fn parse_u64_arg(parsed: &ParsedArgs, name: &str) -> Result<u64, String> {
    required(parsed, name)?
        .parse::<u64>()
        .map_err(|_| format!("{name} must be an unsigned integer"))
}

fn usage() -> &'static str {
    "NOVA development format tool\n\
     Usage:\n\
       nova-devtools keygen <private-key-path>\n\
       nova-devtools pack <nexe|nlib|ndrv|npkg> --manifest FILE --out FILE [--payload FILE] [--root DIR] [--key FILE | --unsigned-dev]\n\
       nova-devtools verify <kind> <file> [--trust ID:PUBLIC_HEX:PURPOSES]... [--now N] [--allow-dev-unsigned]\n\
       nova-devtools inspect <kind> <file>\n\
       nova-devtools repo-sign --payload FILE --sequence N --issued-at N --expires-at N --channel stable|development --key FILE --out FILE\n\
       nova-devtools repo-verify FILE --trust ID:PUBLIC_HEX:PURPOSES... --now N\n\
       nova-devtools compose-chime --out FILE\n\
     Development keys are marked NOVA-DEV-KEY-V1 and must be kept outside the repository.\n"
}

/// Runs one CLI command from arguments (without the program name).
pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    let rest = &args[1..];
    match command {
        "--help" | "-h" | "help" => {
            print!("{}", usage());
            Ok(())
        }
        "keygen" => {
            let parsed = parse_cli(rest, &[], &[], &[])?;
            if parsed.positional.len() != 1 {
                return Err("usage: nova-devtools keygen <private-key-path>".to_string());
            }
            let info = generate_key(Path::new(&parsed.positional[0]))?;
            println!("status=ok");
            println!("key_id={}", info.key_id);
            println!("public_key={}", info.public_key);
            println!(
                "key_file={} (development key; keep outside Git)",
                info.path.display()
            );
            Ok(())
        }
        "pack" => {
            let parsed = parse_cli(
                rest,
                &["--payload", "--manifest", "--root", "--out", "--key"],
                &["--unsigned-dev"],
                &[],
            )?;
            if parsed.positional.len() != 1 {
                return Err("usage: nova-devtools pack <kind> ...".to_string());
            }
            let kind = parse_kind(&parsed.positional[0])?;
            let manifest = Path::new(required(&parsed, "--manifest")?);
            let out = Path::new(required(&parsed, "--out")?);
            let payload = parsed.values.get("--payload").map(Path::new);
            let root = parsed.values.get("--root").map(Path::new);
            let key = parsed.values.get("--key").map(Path::new);
            let unsigned_dev = parsed.flags.contains("--unsigned-dev");
            let result = pack(kind, payload, manifest, root, out, key, unsigned_dev)?;
            println!("status=ok");
            println!("kind={}", result.kind);
            println!("output={}", result.output.display());
            println!("bytes={}", result.bytes);
            println!("unsigned_dev={}", result.unsigned_dev);
            if let Some(key_id) = result.key_id {
                println!("key_id={key_id}");
            }
            if let Some(public_key) = result.public_key {
                println!("public_key={public_key}");
            }
            Ok(())
        }
        "verify" => {
            let parsed = parse_cli(rest, &["--now"], &["--allow-dev-unsigned"], &["--trust"])?;
            if parsed.positional.len() != 2 {
                return Err("usage: nova-devtools verify <kind> <file> ...".to_string());
            }
            let kind = parse_kind(&parsed.positional[0])?;
            let file = Path::new(&parsed.positional[1]);
            let trust_specs: Vec<String> = parsed
                .values
                .get("--trust")
                .map(|value| value.lines().map(str::to_string).collect())
                .unwrap_or_default();
            let now = match parsed.values.get("--now") {
                Some(text) => text
                    .parse::<u64>()
                    .map_err(|_| "--now must be an unsigned integer".to_string())?,
                None => 0,
            };
            let summary = verify_file(
                file,
                kind,
                &trust_specs,
                now,
                parsed.flags.contains("--allow-dev-unsigned"),
            )?;
            println!("status=ok");
            println!("kind={}", summary.kind);
            println!("id={}", summary.id);
            println!("version={}", summary.version);
            println!("key_id={}", summary.key_id);
            println!("unsigned_dev={}", summary.unsigned_dev);
            println!("archived_files={}", summary.archived_files);
            Ok(())
        }
        "inspect" => {
            let parsed = parse_cli(rest, &[], &[], &[])?;
            if parsed.positional.len() != 2 {
                return Err("usage: nova-devtools inspect <kind> <file>".to_string());
            }
            let kind = parse_kind(&parsed.positional[0])?;
            let text = inspect_file(Path::new(&parsed.positional[1]), kind)?;
            println!("{text}");
            Ok(())
        }
        "repo-sign" => {
            let parsed = parse_cli(
                rest,
                &[
                    "--payload",
                    "--sequence",
                    "--issued-at",
                    "--expires-at",
                    "--channel",
                    "--key",
                    "--out",
                ],
                &[],
                &[],
            )?;
            let payload = Path::new(required(&parsed, "--payload")?);
            let key = Path::new(required(&parsed, "--key")?);
            let out = Path::new(required(&parsed, "--out")?);
            let channel = match required(&parsed, "--channel")? {
                "stable" => Channel::Stable,
                "development" => Channel::Development,
                other => return Err(format!("unknown channel '{other}'")),
            };
            let sequence = parse_u64_arg(&parsed, "--sequence")?;
            let issued_at = parse_u64_arg(&parsed, "--issued-at")?;
            let expires_at = parse_u64_arg(&parsed, "--expires-at")?;
            let key_id = repo_sign(payload, sequence, issued_at, expires_at, channel, key, out)?;
            println!("status=ok");
            println!("channel={}", channel.name());
            println!("sequence={sequence}");
            println!("key_id={key_id}");
            println!("output={}", out.display());
            Ok(())
        }
        "compose-chime" => {
            let parsed = parse_cli(rest, &["--out"], &[], &[])?;
            if !parsed.positional.is_empty() {
                return Err("usage: nova-devtools compose-chime --out FILE".to_string());
            }
            let out = Path::new(required(&parsed, "--out")?);
            let wav = chime::compose_startup_chime_wav();
            fs::write(out, &wav)
                .map_err(|error| format!("cannot write {}: {error}", out.display()))?;
            println!("status=ok");
            println!("output={}", out.display());
            println!("bytes={}", wav.len());
            println!("frames={}", chime::CHIME_FRAMES);
            println!("duration_ms={}", chime::CHIME_DURATION_MS);
            println!("sample_rate={}", chime::CHIME_SAMPLE_RATE);
            println!("channels={}", chime::CHIME_CHANNELS);
            Ok(())
        }
        "repo-verify" => {
            let parsed = parse_cli(rest, &["--now"], &[], &["--trust"])?;
            if parsed.positional.len() != 1 {
                return Err(
                    "usage: nova-devtools repo-verify <file> --trust ... --now N".to_string(),
                );
            }
            let trust_specs: Vec<String> = parsed
                .values
                .get("--trust")
                .map(|value| value.lines().map(str::to_string).collect())
                .unwrap_or_default();
            let now = parse_u64_arg(&parsed, "--now")?;
            let (channel, sequence, expires_at, key_id) =
                repo_verify(Path::new(&parsed.positional[0]), &trust_specs, now)?;
            println!("status=ok");
            println!("channel={}", channel.name());
            println!("sequence={sequence}");
            println!("expires_at={expires_at}");
            println!("key_id={key_id}");
            Ok(())
        }
        other => Err(format!("unknown command '{other}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nova-devtools-{label}-{}-{counter}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn join(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn minimal_elf() -> Vec<u8> {
        let phoff = 64u64;
        let filesz = 64u64 + 56 + 8;
        let entry = 0x40_0000u64 + 64 + 56;
        let mut data = vec![0u8; filesz as usize];
        data[0..4].copy_from_slice(b"\x7fELF");
        data[4] = 2;
        data[5] = 1;
        data[6] = 1;
        data[16..18].copy_from_slice(&2u16.to_le_bytes());
        data[18..20].copy_from_slice(&62u16.to_le_bytes());
        data[20..24].copy_from_slice(&1u32.to_le_bytes());
        data[24..32].copy_from_slice(&entry.to_le_bytes());
        data[32..40].copy_from_slice(&phoff.to_le_bytes());
        data[52..54].copy_from_slice(&64u16.to_le_bytes());
        data[54..56].copy_from_slice(&56u16.to_le_bytes());
        data[56..58].copy_from_slice(&1u16.to_le_bytes());
        let ph = 64usize;
        data[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes());
        data[ph + 4..ph + 8].copy_from_slice(&5u32.to_le_bytes());
        data[ph + 16..ph + 24].copy_from_slice(&0x40_0000u64.to_le_bytes());
        data[ph + 24..ph + 32].copy_from_slice(&0x40_0000u64.to_le_bytes());
        data[ph + 32..ph + 40].copy_from_slice(&filesz.to_le_bytes());
        data[ph + 40..ph + 48].copy_from_slice(&filesz.to_le_bytes());
        data[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes());
        data
    }

    fn write_file(path: &Path, data: &[u8]) {
        fs::write(path, data).unwrap();
    }

    #[test]
    fn keygen_writes_marked_key_outside_repo_and_refuses_overwrite() {
        let dir = TempDir::new("keygen");
        let key_path = dir.join("dev.key");
        let first = generate_key(&key_path).unwrap();
        assert_eq!(first.public_key.len(), 64);
        assert_ne!(first.key_id, 0);
        let text = fs::read_to_string(&key_path).unwrap();
        assert!(text.starts_with(DEV_KEY_HEADER));
        let again = generate_key(&key_path);
        assert!(again.is_err());
        let other = generate_key(&dir.join("second.key")).unwrap();
        assert_ne!(first.public_key, other.public_key);
    }

    #[test]
    fn keygen_refuses_paths_inside_repository() {
        let repo_root = repo_root().unwrap();
        let root_target = repo_root.join("nova-devtools-test-should-not-create.key");
        let result = generate_key(&root_target);
        assert!(result.is_err());
        assert!(!root_target.exists());
    }

    #[test]
    fn unmarked_or_malformed_key_files_are_rejected() {
        let dir = TempDir::new("badkey");
        let root = repo_root().unwrap();
        let unmarked = dir.join("unmarked.key");
        write_file(
            &unmarked,
            b"seed=0000000000000000000000000000000000000000000000000000000000000000\n",
        );
        assert!(load_dev_key(&unmarked, &root).is_err());

        let bad = dir.join("bad.key");
        write_file(&bad, format!("{DEV_KEY_HEADER}\nseed=xyz\n").as_bytes());
        assert!(load_dev_key(&bad, &root).is_err());
    }

    fn pack_nexe(dir: &TempDir, manifest_extra: &str, unsigned: bool) -> (PathBuf, PathBuf) {
        let key_path = dir.join("dev.key");
        let info = generate_key(&key_path).unwrap();
        let payload_path = dir.join("app.elf");
        write_file(&payload_path, &minimal_elf());
        let manifest_path = dir.join("app.toml");
        write_file(
            &manifest_path,
            format!(
                "id = \"org.nova.demo\"\nversion = \"1.0.0\"\narch = \"x86-64\"\ndisplay_name = \"Demo\"\npermissions = [\"audio.playback\"]\ndependencies = []\n{manifest_extra}"
            )
            .as_bytes(),
        );
        let output_path = dir.join(if unsigned {
            "app-unsigned.nexe"
        } else {
            "app.nexe"
        });
        let key = if unsigned {
            None
        } else {
            Some(key_path.as_path())
        };
        let result = pack(
            ContainerKind::Nexe,
            Some(&payload_path),
            &manifest_path,
            None,
            &output_path,
            key,
            unsigned,
        )
        .unwrap();
        assert_eq!(result.unsigned_dev, unsigned);
        if !unsigned {
            assert_eq!(result.key_id, Some(info.key_id));
        }
        (output_path, key_path)
    }

    #[test]
    fn pack_verify_and_tamper_detection_for_nexe() {
        let dir = TempDir::new("nexe");
        let (output_path, key_path) = pack_nexe(&dir, "", false);
        let info = load_dev_key(&key_path, &repo_root().unwrap()).unwrap();
        let trust = format!("{}:{}:app", info.key_id, hex_encode(&info.public_key));
        let summary = verify_file(
            &output_path,
            ContainerKind::Nexe,
            std::slice::from_ref(&trust),
            0,
            false,
        )
        .unwrap();
        assert_eq!(summary.id, "org.nova.demo");
        assert_eq!(summary.version, "1.0.0");
        assert!(!summary.unsigned_dev);
        let inspected = inspect_file(&output_path, ContainerKind::Nexe).unwrap();
        assert!(inspected.contains("kind=nexe"));

        let mut tampered = fs::read(&output_path).unwrap();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        let tampered_path = dir.join("tampered.nexe");
        write_file(&tampered_path, &tampered);
        assert!(verify_file(&tampered_path, ContainerKind::Nexe, &[trust], 0, false).is_err());
    }

    #[test]
    fn pack_requires_key_or_explicit_unsigned_dev_mode() {
        let dir = TempDir::new("unsigned");
        let (unsigned_path, _) = pack_nexe(&dir, "developer_mode = true\n", true);
        let summary = verify_file(&unsigned_path, ContainerKind::Nexe, &[], 0, true).unwrap();
        assert!(summary.unsigned_dev);
        assert!(verify_file(&unsigned_path, ContainerKind::Nexe, &[], 0, false).is_err());

        // Signed mode without a key must fail before writing.
        let payload = minimal_elf();
        let payload_path = dir.join("p.elf");
        write_file(&payload_path, &payload);
        let manifest_path = dir.join("m.toml");
        write_file(
            &manifest_path,
            b"id = \"org.nova.demo\"\nversion = \"1.0.0\"\narch = \"x86-64\"\n",
        );
        let out = dir.join("no-key.nexe");
        assert!(
            pack(
                ContainerKind::Nexe,
                Some(&payload_path),
                &manifest_path,
                None,
                &out,
                None,
                false
            )
            .is_err()
        );
        assert!(!out.exists());

        // Unsigned without developer_mode = true must fail.
        let manifest_path2 = dir.join("m2.toml");
        write_file(
            &manifest_path2,
            b"id = \"org.nova.demo\"\nversion = \"1.0.0\"\narch = \"x86-64\"\n",
        );
        let out2 = dir.join("bad-unsigned.nexe");
        assert!(
            pack(
                ContainerKind::Nexe,
                Some(&payload_path),
                &manifest_path2,
                None,
                &out2,
                None,
                true
            )
            .is_err()
        );
        assert!(!out2.exists());
    }

    #[test]
    fn npkg_pack_reads_files_checks_hashes_and_verifies() {
        let dir = TempDir::new("npkg");
        let root = dir.join("root");
        fs::create_dir_all(root.join("apps/demo")).unwrap();
        write_file(&root.join("apps/demo/data.txt"), b"hello package");
        write_file(&root.join("apps/demo/demo.nexe"), &minimal_elf());
        let data_hash = hex_encode(&Digest32::compute(b"hello package").0);
        let exe_hash = hex_encode(&Digest32::compute(&minimal_elf()).0);
        let manifest = format!(
            "id = \"org.nova.demo\"\nversion = \"1.0.0\"\narch = \"x86-64\"\npermissions = [\"audio.playback\"]\ndependencies = []\n[[files]]\npath = \"apps/demo/data.txt\"\nsha256 = \"{data_hash}\"\nmode = 420\n[[files]]\npath = \"apps/demo/demo.nexe\"\nsha256 = \"{exe_hash}\"\nmode = 493\n"
        );
        let manifest_path = dir.join("pkg.toml");
        write_file(&manifest_path, manifest.as_bytes());
        let key_path = dir.join("pkg.key");
        let info = generate_key(&key_path).unwrap();
        let out_path = dir.join("demo.npkg");
        let result = pack(
            ContainerKind::Npkg,
            None,
            &manifest_path,
            Some(&root),
            &out_path,
            Some(&key_path),
            false,
        )
        .unwrap();
        assert_eq!(result.kind, "npkg");
        let trust = format!("{}:{}:package", info.key_id, info.public_key);
        let summary = verify_file(&out_path, ContainerKind::Npkg, &[trust], 0, false).unwrap();
        assert_eq!(summary.archived_files, 2);

        // Wrong manifest hash must fail before reading/packing.
        let bad_manifest = manifest.replace(&data_hash, &"0".repeat(64));
        let bad_manifest_path = dir.join("bad.toml");
        write_file(&bad_manifest_path, bad_manifest.as_bytes());
        let out_bad = dir.join("bad.npkg");
        assert!(
            pack(
                ContainerKind::Npkg,
                None,
                &bad_manifest_path,
                Some(&root),
                &out_bad,
                Some(&key_path),
                false
            )
            .is_err()
        );
        assert!(!out_bad.exists());
    }

    #[test]
    fn repo_metadata_sign_and_verify_with_rollback() {
        let dir = TempDir::new("repo");
        let key_path = dir.join("repo.key");
        let info = generate_key(&key_path).unwrap();
        let payload_path = dir.join("payload.bin");
        write_file(&payload_path, b"repo index payload");
        let first = dir.join("repo-1.bin");
        let key_id = repo_sign(
            &payload_path,
            5,
            10,
            100,
            Channel::Stable,
            &key_path,
            &first,
        )
        .unwrap();
        assert_eq!(key_id, info.key_id);
        let trust = format!("{}:{}:stable", info.key_id, info.public_key);
        let (channel, sequence, _, verified_key) =
            repo_verify(&first, std::slice::from_ref(&trust), 20).unwrap();
        assert_eq!(channel, Channel::Stable);
        assert_eq!(sequence, 5);
        assert_eq!(verified_key, info.key_id);

        let second = dir.join("repo-2.bin");
        repo_sign(
            &payload_path,
            4,
            10,
            100,
            Channel::Stable,
            &key_path,
            &second,
        )
        .unwrap();
        // Fresh store accepts sequence 4; after sequence 5, rollback is rejected.
        let mut store = build_trust_store(&[trust]).unwrap();
        assert!(verify_repo_metadata(&mut store, &fs::read(&first).unwrap(), 20).is_ok());
        assert!(verify_repo_metadata(&mut store, &fs::read(&second).unwrap(), 20).is_err());

        let expired = dir.join("repo-expired.bin");
        repo_sign(
            &payload_path,
            6,
            10,
            20,
            Channel::Stable,
            &key_path,
            &expired,
        )
        .unwrap();
        let mut fresh =
            build_trust_store(&[format!("{}:{}:stable", info.key_id, info.public_key)]).unwrap();
        assert!(verify_repo_metadata(&mut fresh, &fs::read(&expired).unwrap(), 20).is_err());
    }

    #[test]
    fn dev_root_public_metadata_matches_derived_key_id() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/trust/nova-dev-root.pub");
        let text = fs::read_to_string(&path).unwrap();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("NOVA-TRUST-V1"));
        let mut fields = BTreeMap::new();
        for line in lines.filter(|line| !line.trim().is_empty()) {
            let (name, value) = line.split_once('=').unwrap();
            fields.insert(name, value);
        }
        assert_eq!(fields.get("key_id"), Some(&"1894866988"));
        let public_hex = fields.get("public_key").unwrap();
        let public_bytes = hex_decode(public_hex, 32).unwrap();
        let mut public = [0u8; 32];
        public.copy_from_slice(&public_bytes);
        assert_eq!(derive_key_id(&public), 1894866988);
        assert_eq!(fields.get("purposes"), Some(&"127"));
        assert_eq!(fields.get("valid_from"), Some(&"0"));
        assert_eq!(fields.get("valid_until"), Some(&"4294967295"));
    }

    #[test]
    fn cli_parses_and_runs_basic_commands() {
        let dir = TempDir::new("cli");
        let key_path = dir.join("cli.key");
        let args = vec!["keygen".to_string(), key_path.display().to_string()];
        run(&args).unwrap();
        assert!(key_path.exists());
        let chime_path = dir.join("chime.wav");
        run(&[
            "compose-chime".to_string(),
            "--out".to_string(),
            chime_path.display().to_string(),
        ])
        .unwrap();
        assert_eq!(
            fs::read(&chime_path).unwrap().len(),
            44 + chime::CHIME_FRAMES * 4
        );
        assert!(run(&[]).is_ok());
        assert!(run(&["unknown".to_string()]).is_err());
        let key = load_dev_key(&key_path, &repo_root().unwrap()).unwrap();
        let trust = format!("{}:{}:app", key.key_id, hex_encode(&key.public_key));
        assert_eq!(
            parse_purpose_list("app,package").unwrap(),
            PURPOSE_APP | PURPOSE_PACKAGE
        );
        assert!(parse_purpose_list("bogus").is_err());
        let store = build_trust_store(&[trust]).unwrap();
        assert!(store.lookup(key.key_id).is_some());
    }
}
