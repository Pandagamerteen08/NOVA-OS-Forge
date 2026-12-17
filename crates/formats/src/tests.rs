extern crate std;

use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use ed25519_dalek::{Signer, SigningKey};

use crate::FormatError;
use crate::container::{
    ABI_MAX, ABI_MIN, CONTAINER_HEADER_LEN, CONTAINER_VERSION, ContainerHeader, ContainerKind,
    FLAG_DEV_UNSIGNED, VerifyOptions, encode_header, signing_digest, verify_container,
};
use crate::crypto::{
    Digest32, PURPOSE_APP, PURPOSE_DEV_CHANNEL, PURPOSE_DRIVER, PURPOSE_PACKAGE, PURPOSE_REPO,
    PURPOSE_STABLE_CHANNEL, PURPOSE_SYSTEM, PublicKey, SignatureBytes, TrustKey, TrustStore,
    encode_hex, verify_ed25519,
};
use crate::elf::{validate_nexe_elf, validate_nlib_payload};
use crate::manifest::{ManifestValue, parse_manifest, parse_string_array};
use crate::package::{ARCHIVE_MAGIC, parse_package_archive};
use crate::repo::{
    Channel, REPO_METADATA_LEN, RepoMetadata, encode_repo_metadata, repo_signing_digest,
    verify_repo_metadata,
};

fn key(seed: [u8; 32]) -> SigningKey {
    SigningKey::from_bytes(&seed)
}

fn public_key(signing: &SigningKey) -> PublicKey {
    PublicKey(signing.verifying_key().to_bytes())
}

fn trust_store(key_id: u32, signing: &SigningKey, purposes: u32) -> TrustStore {
    let mut store = TrustStore::new();
    store
        .add_key(TrustKey {
            key_id,
            public_key: public_key(signing),
            purposes,
            valid_from: 0,
            valid_until: None,
            revoked: false,
        })
        .unwrap();
    store
}

fn hex(digest: &Digest32) -> String {
    let mut out = [0u8; 64];
    encode_hex(digest, &mut out).unwrap();
    String::from_utf8(out.to_vec()).unwrap()
}

/// Minimal valid static ELF64 x86-64 executable accepted by the validator.
fn minimal_elf() -> Vec<u8> {
    let phoff = 64u64;
    let filesz = 64u64 + 56 + 8;
    let entry = 0x40_0000u64 + 64 + 56;
    let mut data = vec![0u8; filesz as usize];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[4] = 2; // 64-bit
    data[5] = 1; // little endian
    data[6] = 1; // version
    data[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    data[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86-64
    data[20..24].copy_from_slice(&1u32.to_le_bytes());
    data[24..32].copy_from_slice(&entry.to_le_bytes());
    data[32..40].copy_from_slice(&phoff.to_le_bytes());
    data[52..54].copy_from_slice(&64u16.to_le_bytes()); // ehsize
    data[54..56].copy_from_slice(&56u16.to_le_bytes()); // phentsize
    data[56..58].copy_from_slice(&1u16.to_le_bytes()); // phnum
    let ph = 64usize;
    data[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    data[ph + 4..ph + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
    data[ph + 8..ph + 16].copy_from_slice(&0u64.to_le_bytes()); // p_offset
    data[ph + 16..ph + 24].copy_from_slice(&0x40_0000u64.to_le_bytes());
    data[ph + 24..ph + 32].copy_from_slice(&0x40_0000u64.to_le_bytes());
    data[ph + 32..ph + 40].copy_from_slice(&filesz.to_le_bytes());
    data[ph + 40..ph + 48].copy_from_slice(&filesz.to_le_bytes());
    data[ph + 48..ph + 56].copy_from_slice(&0x1000u64.to_le_bytes());
    data
}

fn minimal_relocatable_elf() -> Vec<u8> {
    let mut data = vec![0u8; 64];
    data[0..4].copy_from_slice(b"\x7fELF");
    data[4] = 2;
    data[5] = 1;
    data[6] = 1;
    data[16..18].copy_from_slice(&1u16.to_le_bytes()); // ET_REL
    data[18..20].copy_from_slice(&62u16.to_le_bytes());
    data[20..24].copy_from_slice(&1u32.to_le_bytes());
    data[52..54].copy_from_slice(&64u16.to_le_bytes());
    data[54..56].copy_from_slice(&56u16.to_le_bytes());
    data[58..60].copy_from_slice(&64u16.to_le_bytes());
    data
}

fn nexe_manifest() -> &'static str {
    r#"
# Demo application manifest
id = "org.nova.demo"
version = "1.2.3"
arch = "x86-64"
display_name = "Demo"
permissions = ["audio.playback", "files.read.own"]
dependencies = ["org.nova.audio=1.0.0"]
"#
}

fn build_container(
    kind: ContainerKind,
    manifest: &str,
    payload: &[u8],
    signer: Option<(u32, &SigningKey)>,
    unsigned_dev: bool,
) -> Vec<u8> {
    let manifest_bytes = manifest.as_bytes();
    let flags = if unsigned_dev { FLAG_DEV_UNSIGNED } else { 0 };
    let mut header = ContainerHeader {
        version: CONTAINER_VERSION,
        kind,
        flags,
        abi_min: ABI_MIN,
        abi_max: ABI_MAX,
        key_id: signer.map_or(0, |(id, _)| id),
        manifest_len: manifest_bytes.len() as u64,
        payload_len: payload.len() as u64,
        payload_hash: Digest32::compute(payload),
        manifest_hash: Digest32::compute(manifest_bytes),
        signature: [0u8; 64],
    };
    if let Some((_, signing)) = signer {
        let digest = signing_digest(&header);
        let signature = signing.sign(digest.as_bytes());
        header.signature = signature.to_bytes();
    }
    let encoded = encode_header(&header);
    let mut out = Vec::with_capacity(encoded.len() + manifest_bytes.len() + payload.len());
    out.extend_from_slice(&encoded);
    out.extend_from_slice(manifest_bytes);
    out.extend_from_slice(payload);
    out
}

fn make_archive(files: &[(&str, u16, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(ARCHIVE_MAGIC);
    out.extend_from_slice(&(files.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for (path, mode, data) in files {
        let path_bytes = path.as_bytes();
        out.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&mode.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&Digest32::compute(data).0);
        out.extend_from_slice(path_bytes);
        out.extend_from_slice(data);
    }
    out
}

fn package_manifest(files: &[(&str, u16, &[u8])]) -> String {
    let mut text = String::from(
        "id = \"org.nova.demo\"\nversion = \"1.0.0\"\narch = \"x86-64\"\npermissions = [\"network.internet\"]\ndependencies = []\n",
    );
    for (path, mode, data) in files {
        text.push_str("[[files]]\n");
        text.push_str("path = \"");
        text.push_str(path);
        text.push_str("\"\nsha256 = \"");
        text.push_str(&hex(&Digest32::compute(data)));
        text.push_str("\"\nmode = ");
        text.push_str(&mode.to_string());
        text.push('\n');
    }
    text
}

#[test]
fn valid_signed_nexe_round_trip_and_manifest_fields() {
    let signing = key([7u8; 32]);
    let payload = minimal_elf();
    let bytes = build_container(
        ContainerKind::Nexe,
        nexe_manifest(),
        &payload,
        Some((42, &signing)),
        false,
    );
    let trust = trust_store(42, &signing, PURPOSE_APP);
    let verified = verify_container(
        &bytes,
        ContainerKind::Nexe,
        &trust,
        PURPOSE_APP,
        VerifyOptions {
            now: 10,
            allow_dev_unsigned: false,
        },
    )
    .unwrap();
    assert_eq!(verified.header.key_id, 42);
    assert_eq!(
        verified.manifest.require_string("", "id").unwrap(),
        "org.nova.demo"
    );
    assert_eq!(
        verified.manifest.require_string("", "version").unwrap(),
        "1.2.3"
    );
    assert_eq!(
        verified.manifest.get("", "dependencies"),
        Some(ManifestValue::Array("\"org.nova.audio=1.0.0\""))
    );
    assert_eq!(verified.payload, payload.as_slice());
    assert!(verified.package.is_none());
    assert!(bytes.len() > CONTAINER_HEADER_LEN);
}

#[test]
fn tampering_payload_manifest_and_signature_is_rejected() {
    let signing = key([1u8; 32]);
    let payload = minimal_elf();
    let bytes = build_container(
        ContainerKind::Nexe,
        nexe_manifest(),
        &payload,
        Some((1, &signing)),
        false,
    );
    let trust = trust_store(1, &signing, PURPOSE_APP);

    let mut bad_payload = bytes.clone();
    let last = bad_payload.len() - 1;
    bad_payload[last] ^= 0x55;
    assert_eq!(
        verify_container(
            &bad_payload,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::HashMismatch
    );

    let mut bad_manifest = bytes.clone();
    let index = bad_manifest
        .windows(4)
        .position(|window| window == b"Demo")
        .unwrap();
    bad_manifest[index] = b'X';
    assert_eq!(
        verify_container(
            &bad_manifest,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::HashMismatch
    );

    let mut bad_signature = bytes.clone();
    bad_signature[120] ^= 0x80;
    assert_eq!(
        verify_container(
            &bad_signature,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::InvalidSignature
    );

    // Recompute all hashes but keep the old signature: signature must fail.
    let mut resized_payload = payload.clone();
    resized_payload[64 + 56] ^= 1;
    let mut header = ContainerHeader {
        version: CONTAINER_VERSION,
        kind: ContainerKind::Nexe,
        flags: 0,
        abi_min: ABI_MIN,
        abi_max: ABI_MAX,
        key_id: 1,
        manifest_len: nexe_manifest().len() as u64,
        payload_len: resized_payload.len() as u64,
        payload_hash: Digest32::compute(&resized_payload),
        manifest_hash: Digest32::compute(nexe_manifest().as_bytes()),
        signature: {
            let mut signature = [0u8; 64];
            let original = &bytes[CONTAINER_HEADER_LEN - 64..CONTAINER_HEADER_LEN];
            signature.copy_from_slice(original);
            signature
        },
    };
    header.signature.copy_from_slice(&bytes[112..176]);
    let mut forged = encode_header(&header).to_vec();
    forged.extend_from_slice(nexe_manifest().as_bytes());
    forged.extend_from_slice(&resized_payload);
    assert_eq!(
        verify_container(
            &forged,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::InvalidSignature
    );
}

#[test]
fn key_trust_store_checks() {
    let good = key([2u8; 32]);
    let wrong = key([3u8; 32]);
    let payload = minimal_elf();
    let bytes = build_container(
        ContainerKind::Nexe,
        nexe_manifest(),
        &payload,
        Some((10, &good)),
        false,
    );
    let trust = trust_store(10, &good, PURPOSE_APP);

    // Wrong purpose.
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_DRIVER,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::WrongPurpose
    );
    // Unknown key.
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &trust_store(11, &good, PURPOSE_APP),
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::UntrustedKey
    );
    // Key signed by wrong private key.
    let wrong_signed = build_container(
        ContainerKind::Nexe,
        nexe_manifest(),
        &payload,
        Some((10, &wrong)),
        false,
    );
    assert_eq!(
        verify_container(
            &wrong_signed,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::InvalidSignature
    );
    // Revoked key.
    let mut revoked = trust;
    revoked.revoke_key(10).unwrap();
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &revoked,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::KeyUnusable
    );
    // Not yet valid and expired windows.
    let mut future = TrustStore::new();
    future
        .add_key(TrustKey {
            key_id: 10,
            public_key: public_key(&good),
            purposes: PURPOSE_APP,
            valid_from: 100,
            valid_until: Some(200),
            revoked: false,
        })
        .unwrap();
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &future,
            PURPOSE_APP,
            VerifyOptions {
                now: 99,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::KeyUnusable
    );
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &future,
            PURPOSE_APP,
            VerifyOptions {
                now: 200,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::KeyUnusable
    );
    assert!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &future,
            PURPOSE_APP,
            VerifyOptions {
                now: 199,
                allow_dev_unsigned: false
            }
        )
        .is_ok()
    );
}

#[test]
fn unsigned_development_mode_is_explicit_only() {
    let payload = minimal_elf();
    let mut manifest = String::from(nexe_manifest());
    manifest.push_str("developer_mode = true\n");
    let bytes = build_container(ContainerKind::Nexe, &manifest, &payload, None, true);
    let trust = TrustStore::new();
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::UnsignedNotAllowed
    );
    assert!(
        verify_container(
            &bytes,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: true
            }
        )
        .is_ok()
    );

    let missing_flag = build_container(ContainerKind::Nexe, nexe_manifest(), &payload, None, true);
    assert_eq!(
        verify_container(
            &missing_flag,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: true
            }
        )
        .unwrap_err(),
        FormatError::InvalidUnsignedContainer
    );

    let mut bad = bytes.clone();
    bad[120] = 1;
    assert_eq!(
        verify_container(
            &bad,
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: true
            }
        )
        .unwrap_err(),
        FormatError::InvalidUnsignedContainer
    );
}

#[test]
fn malformed_containers_fail_closed() {
    let signing = key([4u8; 32]);
    let payload = minimal_elf();
    let bytes = build_container(
        ContainerKind::Nexe,
        nexe_manifest(),
        &payload,
        Some((4, &signing)),
        false,
    );
    let trust = trust_store(4, &signing, PURPOSE_APP);
    let opts = VerifyOptions {
        now: 1,
        allow_dev_unsigned: false,
    };

    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        verify_container(&bad_magic, ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::BadMagic
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::BadMagic
    );
    assert_eq!(
        verify_container(&bytes[..10], ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::TooSmall
    );
    assert_eq!(
        verify_container(
            &bytes[..bytes.len() - 1],
            ContainerKind::Nexe,
            &trust,
            PURPOSE_APP,
            opts
        )
        .unwrap_err(),
        FormatError::Bounds
    );

    let mut bad_version = bytes.clone();
    bad_version[8..12].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(
        verify_container(&bad_version, ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::UnsupportedVersion
    );

    let mut bad_abi = bytes.clone();
    bad_abi[20..24].copy_from_slice(&0x9999u32.to_le_bytes());
    assert_eq!(
        verify_container(&bad_abi, ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::UnsupportedVersion
    );

    let mut bad_flags = bytes.clone();
    bad_flags[16..20].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(
        verify_container(&bad_flags, ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::MalformedHeader
    );

    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(
        verify_container(&trailing, ContainerKind::Nexe, &trust, PURPOSE_APP, opts).unwrap_err(),
        FormatError::Bounds
    );
}

#[test]
fn elf_validation_rejects_dynamic_pie_relocated_and_writable_exec() {
    let payload = minimal_elf();
    let info = validate_nexe_elf(&payload).unwrap();
    assert_eq!(info.load_segments, 1);
    assert!(info.entry > info.min_vaddr && info.entry < info.max_vaddr);

    let mut pie = payload.clone();
    pie[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
    assert_eq!(
        validate_nexe_elf(&pie).unwrap_err(),
        FormatError::InvalidElf
    );

    let mut wrong_machine = payload.clone();
    wrong_machine[18..20].copy_from_slice(&183u16.to_le_bytes());
    assert_eq!(
        validate_nexe_elf(&wrong_machine).unwrap_err(),
        FormatError::InvalidElf
    );

    let mut wx = payload.clone();
    wx[64 + 4..64 + 8].copy_from_slice(&7u32.to_le_bytes()); // PF_R|PF_W|PF_X
    assert_eq!(
        validate_nexe_elf(&wx).unwrap_err(),
        FormatError::ForbiddenElf
    );

    let mut dynamic = payload.clone();
    let len = dynamic.len() as u64;
    dynamic.resize(len as usize + 56, 0);
    // Extend load segment to cover a second program header entry.
    dynamic[64 + 32..64 + 40].copy_from_slice(&len.to_le_bytes());
    dynamic[64 + 40..64 + 48].copy_from_slice(&len.to_le_bytes());
    dynamic[56..58].copy_from_slice(&2u16.to_le_bytes());
    let ph2 = 64 + 56;
    dynamic[ph2..ph2 + 4].copy_from_slice(&2u32.to_le_bytes()); // PT_DYNAMIC
    assert_eq!(
        validate_nexe_elf(&dynamic).unwrap_err(),
        FormatError::ForbiddenElf
    );

    let mut no_exec = payload.clone();
    no_exec[64 + 4..64 + 8].copy_from_slice(&4u32.to_le_bytes()); // PF_R only
    assert_eq!(
        validate_nexe_elf(&no_exec).unwrap_err(),
        FormatError::InvalidElf
    );

    let mut bad_bounds = payload.clone();
    bad_bounds[64 + 8..64 + 16].copy_from_slice(&9999u64.to_le_bytes());
    assert_eq!(
        validate_nexe_elf(&bad_bounds).unwrap_err(),
        FormatError::Bounds
    );
}

#[test]
fn nlib_is_static_only() {
    let signing = key([5u8; 32]);
    let ar = b"!<arch>\nstatic archive bytes".to_vec();
    let manifest =
        "id = \"org.nova.lib\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nlinking = \"static\"\n";
    let bytes = build_container(
        ContainerKind::Nlib,
        manifest,
        &ar,
        Some((5, &signing)),
        false,
    );
    let trust = trust_store(5, &signing, PURPOSE_SYSTEM);
    let verified = verify_container(
        &bytes,
        ContainerKind::Nlib,
        &trust,
        PURPOSE_SYSTEM,
        VerifyOptions {
            now: 1,
            allow_dev_unsigned: false,
        },
    )
    .unwrap();
    assert_eq!(
        verified.manifest.require_string("", "linking").unwrap(),
        "static"
    );

    let rel = minimal_relocatable_elf();
    validate_nlib_payload(&rel).unwrap();

    let dynamic_manifest =
        "id = \"org.nova.lib\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nlinking = \"dynamic\"\n";
    let bytes = build_container(
        ContainerKind::Nlib,
        dynamic_manifest,
        &ar,
        Some((5, &signing)),
        false,
    );
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nlib,
            &trust,
            PURPOSE_SYSTEM,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::ForbiddenElf
    );
    let unknown = "id = \"org.nova.lib\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nlinking = \"static\"\ndynamic = true\n";
    let bytes = build_container(
        ContainerKind::Nlib,
        unknown,
        &ar,
        Some((5, &signing)),
        false,
    );
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Nlib,
            &trust,
            PURPOSE_SYSTEM,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::UnknownField
    );
}

#[test]
fn package_round_trip_and_validation() {
    let signing = key([6u8; 32]);
    let files: &[(&str, u16, &[u8])] = &[
        ("apps/demo/data.txt", 0o644, b"hello NOVA"),
        ("apps/demo/demo.nexe", 0o755, b"binary"),
    ];
    let archive = make_archive(files);
    let manifest = package_manifest(files);
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest,
        &archive,
        Some((6, &signing)),
        false,
    );
    let trust = trust_store(6, &signing, PURPOSE_PACKAGE);
    let verified = verify_container(
        &bytes,
        ContainerKind::Npkg,
        &trust,
        PURPOSE_PACKAGE,
        VerifyOptions {
            now: 1,
            allow_dev_unsigned: false,
        },
    )
    .unwrap();
    let view = verified.package.unwrap();
    assert_eq!(view.len(), 2);
    assert_eq!(view.find("apps/demo/data.txt").unwrap().data, b"hello NOVA");
    assert_eq!(view.entry(1).unwrap().mode, 0o755);
    assert!(parse_package_archive(&archive).is_ok());
}

#[test]
fn package_rejects_traversal_scripts_duplicates_and_bad_hashes() {
    let signing = key([8u8; 32]);
    let trust = trust_store(8, &signing, PURPOSE_PACKAGE);
    let opts = VerifyOptions {
        now: 1,
        allow_dev_unsigned: false,
    };

    let bad_path = make_archive(&[("../evil.txt", 0o644, b"x")]);
    let manifest = package_manifest(&[("../evil.txt", 0o644, b"x")]);
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest,
        &bad_path,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::InvalidPath
    );

    for path in ["/abs.txt", "a/../b", "a\\b", "C:drive", "a//b", "a/./b"] {
        let archive = make_archive(&[(path, 0o644, b"x")]);
        let manifest = package_manifest(&[(path, 0o644, b"x")]);
        let bytes = build_container(
            ContainerKind::Npkg,
            &manifest,
            &archive,
            Some((8, &signing)),
            false,
        );
        let err = verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts)
            .unwrap_err();
        assert!(matches!(
            err,
            FormatError::InvalidPath
                | FormatError::ScriptForbidden
                | FormatError::MalformedHeader
                | FormatError::InvalidManifest
        ));
    }

    let script_file = make_archive(&[("install.sh", 0o755, b"echo pwn")]);
    let manifest = package_manifest(&[("install.sh", 0o755, b"echo pwn")]);
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest,
        &script_file,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::ScriptForbidden
    );

    let script_manifest =
        "id = \"org.nova.bad\"\nversion = \"1.0.0\"\narch = \"any\"\npost_install = \"run\"\n";
    let empty_archive = make_archive(&[]);
    let bytes = build_container(
        ContainerKind::Npkg,
        script_manifest,
        &empty_archive,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::ScriptForbidden
    );

    let mut duplicate = make_archive(&[("a.txt", 0o644, b"1"), ("a.txt", 0o644, b"2")]);
    let manifest = package_manifest(&[("a.txt", 0o644, b"1")]);
    // Corrupt the archive file count? Instead use matching duplicate manifest.
    let manifest = format!(
        "{manifest}[[files]]\npath = \"a.txt\"\nsha256 = \"{}\"\nmode = 420\n",
        hex(&Digest32::compute(b"2"))
    );
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest,
        &duplicate,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::Duplicate
    );
    duplicate.clear();

    let files: &[(&str, u16, &[u8])] = &[("a.txt", 0o644, b"data")];
    let mut archive = make_archive(files);
    let manifest = package_manifest(files);
    let data_start = archive.len() - 4;
    archive[data_start] ^= 1;
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest,
        &archive,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::HashMismatch
    );
    // Recompute container hash over tampered archive: header-file mismatch must fail.
    let manifest_ok = package_manifest(files);
    let bytes = build_container(
        ContainerKind::Npkg,
        &manifest_ok,
        &archive,
        Some((8, &signing)),
        false,
    );
    assert_eq!(
        verify_container(&bytes, ContainerKind::Npkg, &trust, PURPOSE_PACKAGE, opts).unwrap_err(),
        FormatError::HashMismatch
    );
}

#[test]
fn package_manifest_file_mismatch_is_rejected() {
    let signing = key([9u8; 32]);
    let trust = trust_store(9, &signing, PURPOSE_PACKAGE);
    let files: &[(&str, u16, &[u8])] = &[("a.txt", 0o644, b"data")];
    let archive = make_archive(files);
    let wrong_mode = package_manifest(&[("a.txt", 0o600, b"data")]);
    let bytes = build_container(
        ContainerKind::Npkg,
        &wrong_mode,
        &archive,
        Some((9, &signing)),
        false,
    );
    assert_eq!(
        verify_container(
            &bytes,
            ContainerKind::Npkg,
            &trust,
            PURPOSE_PACKAGE,
            VerifyOptions {
                now: 1,
                allow_dev_unsigned: false
            }
        )
        .unwrap_err(),
        FormatError::InvalidArchive
    );
}

#[test]
fn driver_manifest_validation() {
    let signing = key([10u8; 32]);
    let payload = minimal_elf();
    let manifest = r#"
id = "org.nova.driver.ahci"
version = "1.0.0"
arch = "x86-64"
bus = "pci"
hardware_ids = ["1b21:1064", "8086:2829"]
boot_critical = false
experimental = false
capabilities = ["pci.bar0", "irq"]
"#;
    let bytes = build_container(
        ContainerKind::Ndrv,
        manifest,
        &payload,
        Some((10, &signing)),
        false,
    );
    let trust = trust_store(10, &signing, PURPOSE_DRIVER);
    let opts = VerifyOptions {
        now: 1,
        allow_dev_unsigned: false,
    };
    let verified =
        verify_container(&bytes, ContainerKind::Ndrv, &trust, PURPOSE_DRIVER, opts).unwrap();
    assert_eq!(verified.manifest.require_string("", "bus").unwrap(), "pci");

    for bad in [
        "id = \"org.nova.driver.bad\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nbus = \"pci\"\nhardware_ids = []\n",
        "id = \"org.nova.driver.bad\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nbus = \"isa\"\nhardware_ids = [\"1:2\"]\n",
        "id = \"org.nova.driver.bad\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nbus = \"pci\"\nhardware_ids = [\"1b21:1064\", \"1b21:1064\"]\n",
        "id = \"org.nova.driver.bad\"\nversion = \"1.0.0\"\narch = \"x86-64\"\nbus = \"pci\"\nhardware_ids = [\"1b21:1064\"]\nboot_critical = true\nexperimental = true\n",
    ] {
        let bytes = build_container(
            ContainerKind::Ndrv,
            bad,
            &payload,
            Some((10, &signing)),
            false,
        );
        assert_eq!(
            verify_container(&bytes, ContainerKind::Ndrv, &trust, PURPOSE_DRIVER, opts)
                .unwrap_err(),
            FormatError::InvalidDriver
        );
    }
}

#[test]
fn manifest_parser_is_strict_and_bounded() {
    let manifest = parse_manifest("# c\nid = \"x\"\nflag = true\ncount = 12\nlist = [\"a\", \"b\",]\n[one]\nk = \"v\"\n[[files]]\npath = \"a\"\n[[files]]\npath = \"b\"\n").unwrap();
    assert_eq!(manifest.require_string("", "id").unwrap(), "x");
    assert!(manifest.require_bool("", "flag").unwrap());
    assert_eq!(manifest.require_u64("", "count").unwrap(), 12);
    let mut items = [""; 4];
    assert_eq!(
        manifest.string_array_into("", "list", &mut items).unwrap(),
        2
    );
    assert_eq!(items[..2], ["a", "b"]);
    assert_eq!(manifest.section_occurrences("files"), 2);
    assert_eq!(manifest.require_string_in("files", 1, "path").unwrap(), "b");

    for bad in [
        "key = \"unterminated",
        "key = \"escaped\\n\"",
        "key = [\"a\", 2]",
        "key = 12x",
        "key = \"a\"\nkey = \"b\"",
        "[dup]\na = 1\n[dup]\nb = 2",
        "bad key = 1",
        "[files\nx = 1",
        "[[files]]\nx = 1\n[files]\ny = 2",
    ] {
        assert!(parse_manifest(bad).is_err(), "expected error for {bad:?}");
    }
    let mut only = [""; 1];
    assert!(parse_string_array("\"a\", \"b\"", &mut only).is_err());
    assert_eq!(parse_string_array("", &mut only).unwrap(), 0);
}

#[test]
fn repository_metadata_expiry_rollback_and_purpose() {
    let stable_key = key([11u8; 32]);
    let dev_key = key([12u8; 32]);
    let mut store = TrustStore::new();
    store
        .add_key(TrustKey {
            key_id: 1,
            public_key: public_key(&stable_key),
            purposes: PURPOSE_REPO | PURPOSE_STABLE_CHANNEL,
            valid_from: 0,
            valid_until: None,
            revoked: false,
        })
        .unwrap();
    store
        .add_key(TrustKey {
            key_id: 2,
            public_key: public_key(&dev_key),
            purposes: PURPOSE_REPO | PURPOSE_DEV_CHANNEL,
            valid_from: 0,
            valid_until: None,
            revoked: false,
        })
        .unwrap();

    let sign_repo = |sequence: u64,
                     issued: u64,
                     expires: u64,
                     channel: Channel,
                     key_id: u32,
                     signing: &SigningKey| {
        let mut metadata = RepoMetadata {
            version: 1,
            channel,
            key_id,
            sequence,
            issued_at: issued,
            expires_at: expires,
            payload_hash: Digest32::compute(b"payload"),
            signature: [0u8; 64],
        };
        let digest = repo_signing_digest(&metadata);
        metadata.signature = signing.sign(digest.as_bytes()).to_bytes();
        let encoded = encode_repo_metadata(&metadata);
        assert_eq!(encoded.len(), REPO_METADATA_LEN);
        encoded.to_vec()
    };

    let first = sign_repo(5, 10, 100, Channel::Stable, 1, &stable_key);
    let info = verify_repo_metadata(&mut store, &first, 10).unwrap();
    assert_eq!(info.sequence, 5);
    assert_eq!(store.min_repo_sequence(), 5);
    assert_eq!(
        verify_repo_metadata(&mut store, &first, 50)
            .unwrap()
            .sequence,
        5
    ); // equal is accepted

    let older = sign_repo(4, 10, 100, Channel::Stable, 1, &stable_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &older, 20).unwrap_err(),
        FormatError::MetadataRollback
    );

    let expired = sign_repo(6, 10, 20, Channel::Stable, 1, &stable_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &expired, 20).unwrap_err(),
        FormatError::MetadataExpired
    );
    let future = sign_repo(6, 50, 60, Channel::Stable, 1, &stable_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &future, 49).unwrap_err(),
        FormatError::MetadataNotYetValid
    );

    let wrong_channel = sign_repo(7, 10, 100, Channel::Stable, 2, &dev_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &wrong_channel, 20).unwrap_err(),
        FormatError::WrongPurpose
    );
    let bad_sig_key = sign_repo(7, 10, 100, Channel::Stable, 1, &dev_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &bad_sig_key, 20).unwrap_err(),
        FormatError::InvalidSignature
    );
    let dev = sign_repo(8, 10, 100, Channel::Development, 2, &dev_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &dev, 20).unwrap().channel,
        Channel::Development
    );
    assert_eq!(
        verify_repo_metadata(&mut store, &dev[..10], 20).unwrap_err(),
        FormatError::TooSmall
    );

    store.revoke_key(2).unwrap();
    let dev9 = sign_repo(9, 10, 100, Channel::Development, 2, &dev_key);
    assert_eq!(
        verify_repo_metadata(&mut store, &dev9, 20).unwrap_err(),
        FormatError::KeyUnusable
    );
}

#[test]
fn crypto_helpers_and_trust_store_limits() {
    let digest = Digest32::compute(b"hello");
    let text = hex(&digest);
    assert_eq!(Digest32::from_hex(&text).unwrap(), digest);
    assert_eq!(
        Digest32::from_hex("zz").unwrap_err(),
        FormatError::InvalidField
    );
    let other = Digest32::compute(b"world");
    assert!(digest.equals_constant_time(&digest));
    assert!(!digest.equals_constant_time(&other));

    let signing = key([13u8; 32]);
    let message = b"signed";
    let signature = signing.sign(message).to_bytes();
    verify_ed25519(&public_key(&signing), message, &SignatureBytes(signature)).unwrap();
    let mut bad_sig = signature;
    bad_sig[0] ^= 1;
    assert_eq!(
        verify_ed25519(&public_key(&signing), message, &SignatureBytes(bad_sig)).unwrap_err(),
        FormatError::InvalidSignature
    );

    let mut store = TrustStore::new();
    assert!(!store.has_usable_system_key(1));
    assert_eq!(store.revoke_key(99).unwrap_err(), FormatError::KeyNotFound);
    assert_eq!(
        store
            .add_key(TrustKey {
                key_id: 0,
                public_key: public_key(&signing),
                purposes: PURPOSE_APP,
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .unwrap_err(),
        FormatError::InvalidField
    );
    for id in 1..=16u32 {
        store
            .add_key(TrustKey {
                key_id: id,
                public_key: public_key(&signing),
                purposes: if id == 1 {
                    PURPOSE_SYSTEM | PURPOSE_APP
                } else {
                    PURPOSE_APP
                },
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .unwrap();
    }
    assert_eq!(
        store
            .add_key(TrustKey {
                key_id: 17,
                public_key: public_key(&signing),
                purposes: PURPOSE_APP,
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .unwrap_err(),
        FormatError::TrustStoreFull
    );
    assert!(store.has_usable_system_key(1));
    assert_eq!(
        store
            .add_key(TrustKey {
                key_id: 1,
                public_key: public_key(&signing),
                purposes: PURPOSE_APP,
                valid_from: 0,
                valid_until: None,
                revoked: false,
            })
            .unwrap_err(),
        FormatError::Duplicate
    );
    assert_eq!(store.accept_repo_sequence(10).unwrap(), ());
    assert_eq!(
        store.accept_repo_sequence(9).unwrap_err(),
        FormatError::MetadataRollback
    );
}

#[test]
fn all_format_errors_have_descriptions() {
    let errors = [
        FormatError::TooSmall,
        FormatError::TooLarge,
        FormatError::BadMagic,
        FormatError::UnsupportedVersion,
        FormatError::MalformedHeader,
        FormatError::Bounds,
        FormatError::InvalidManifest,
        FormatError::MissingField,
        FormatError::UnknownField,
        FormatError::InvalidField,
        FormatError::Duplicate,
        FormatError::InvalidPath,
        FormatError::NameTooLong,
        FormatError::ScriptForbidden,
        FormatError::InvalidElf,
        FormatError::ForbiddenElf,
        FormatError::HashMismatch,
        FormatError::InvalidSignature,
        FormatError::UntrustedKey,
        FormatError::KeyUnusable,
        FormatError::WrongPurpose,
        FormatError::UnsignedNotAllowed,
        FormatError::InvalidUnsignedContainer,
        FormatError::TrustStoreFull,
        FormatError::KeyNotFound,
        FormatError::MetadataExpired,
        FormatError::MetadataNotYetValid,
        FormatError::MetadataRollback,
        FormatError::InvalidArchive,
        FormatError::InvalidDriver,
        FormatError::InvalidRepoMetadata,
        FormatError::Overflow,
        FormatError::Unsupported,
    ];
    for error in errors {
        assert!(!error.description().is_empty());
    }
}
