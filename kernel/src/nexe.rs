//! Trusted signed `.nexe` verification and disk-backed execution entry point.
//!
//! The kernel verifies the complete container in ring 0 against the embedded
//! development trust root before any process is created. Unsigned development
//! containers are rejected in this path. Verification uses the existing
//! `nova-formats` policy and audited SHA-256/Ed25519 crates; the verified
//! static ELF64 payload then enters the same loader as every other process.

use core::mem::size_of;

use nova_formats::{
    ContainerKind, FormatError, PURPOSE_APP, PURPOSE_SYSTEM, TrustKey, TrustStore, VerifyOptions,
    verify_container,
};
use nova_syscall::{
    MAX_NEXE_CONTAINER_BYTES, NEXE_PURPOSE_APP, NEXE_PURPOSE_SYSTEM, NexeSpawnRequest,
    NexeSpawnResponse, STATUS_BUSY, STATUS_INVALID_ARGUMENT, STATUS_OK, STATUS_PERMISSION,
    STATUS_STATE,
};

/// Embedded public development trust root. No private key exists in the repo.
const DEV_ROOT_TRUST_TEXT: &str = include_str!("../../assets/trust/nova-dev-root.pub");

/// Bounded static copy buffer for one complete `.nexe` container. The syscall
/// runs with interrupts disabled on one processor, so this has one owner.
static mut NEXE_CONTAINER: [u8; MAX_NEXE_CONTAINER_BYTES] = [0; MAX_NEXE_CONTAINER_BYTES];

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_32(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(out)
}

/// Parses the versioned embedded development trust metadata.
///
/// Returns an error when the header or any required field is malformed so a
/// corrupt trust asset fails closed instead of accepting unsigned code.
fn dev_trust_store() -> Result<TrustStore, ()> {
    let mut lines = DEV_ROOT_TRUST_TEXT.lines().map(str::trim);
    if lines.next() != Some("NOVA-TRUST-V1") {
        return Err(());
    }
    let mut key_id = None;
    let mut public_key = None;
    let mut purposes = None;
    let mut valid_from = None;
    let mut valid_until = None;
    for line in lines {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once('=').ok_or(())?;
        match name {
            "key_id" => key_id = Some(value.parse::<u32>().map_err(|_| ())?),
            "public_key" => public_key = Some(decode_hex_32(value).ok_or(())?),
            "purposes" => purposes = Some(value.parse::<u32>().map_err(|_| ())?),
            "valid_from" => valid_from = Some(value.parse::<u64>().map_err(|_| ())?),
            "valid_until" => valid_until = Some(value.parse::<u64>().map_err(|_| ())?),
            _ => return Err(()),
        }
    }
    let (Some(key_id), Some(public_key), Some(purposes), Some(valid_from), Some(valid_until)) =
        (key_id, public_key, purposes, valid_from, valid_until)
    else {
        return Err(());
    };
    let mut store = TrustStore::new();
    store
        .add_key(TrustKey {
            key_id,
            public_key: nova_formats::crypto::PublicKey(public_key),
            purposes,
            valid_from,
            valid_until: Some(valid_until),
            revoked: false,
        })
        .map_err(|_| ())?;
    Ok(store)
}

fn verification_error_status(error: FormatError) -> i32 {
    match error {
        FormatError::InvalidSignature
        | FormatError::UntrustedKey
        | FormatError::KeyUnusable
        | FormatError::WrongPurpose
        | FormatError::UnsignedNotAllowed
        | FormatError::InvalidUnsignedContainer
        | FormatError::KeyNotFound => STATUS_PERMISSION,
        FormatError::InvalidElf
        | FormatError::ForbiddenElf
        | FormatError::InvalidManifest
        | FormatError::MissingField
        | FormatError::UnknownField
        | FormatError::InvalidField
        | FormatError::Duplicate
        | FormatError::InvalidPath
        | FormatError::NameTooLong
        | FormatError::ScriptForbidden
        | FormatError::InvalidArchive
        | FormatError::InvalidDriver
        | FormatError::InvalidRepoMetadata
        | FormatError::UnsupportedVersion
        | FormatError::Unsupported
        | FormatError::TooSmall
        | FormatError::TooLarge
        | FormatError::BadMagic
        | FormatError::MalformedHeader
        | FormatError::Bounds
        | FormatError::HashMismatch
        | FormatError::TrustStoreFull
        | FormatError::MetadataExpired
        | FormatError::MetadataNotYetValid
        | FormatError::MetadataRollback
        | FormatError::Overflow => STATUS_INVALID_ARGUMENT,
    }
}

fn write_response<T: Copy>(pid: u64, address: u64, value: &T) -> u64 {
    let Some(space) = crate::process::space(pid) else {
        return nova_syscall::ERROR_STATE;
    };
    // Safety: every response record is `repr(C)` plain data with no
    // references.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    match space.copy_to_user(address, bytes) {
        Ok(()) => 0,
        Err(_) => nova_syscall::ERROR_FAULT,
    }
}

/// Handles `SYS_NEXE_SPAWN`.
///
/// The complete signed container is copied from the caller, verified in ring
/// 0 against the embedded trust root, and loaded as a child process only after
/// signature, hashes, manifest and strict ELF validation succeed. The new
/// process inherits no handles, so it cannot authorize itself or touch
/// kernel-owned devices directly.
pub fn syscall_nexe_spawn(pid: u64, req: &NexeSpawnRequest, resp_ptr: u64) -> u64 {
    let mut response = NexeSpawnResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        pid: 0,
    };
    let status = (|| -> Result<(), i32> {
        if req.flags != 0 || req.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let purpose = match req.purpose {
            NEXE_PURPOSE_SYSTEM => PURPOSE_SYSTEM,
            NEXE_PURPOSE_APP => PURPOSE_APP,
            _ => return Err(STATUS_INVALID_ARGUMENT),
        };
        let length = req.container_len as usize;
        if length == 0 || length > MAX_NEXE_CONTAINER_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        // Safety: single-core syscall path with interrupts disabled and a
        // static buffer with one owner.
        let buffer = unsafe { &mut *core::ptr::addr_of_mut!(NEXE_CONTAINER) };
        let bytes = &mut buffer[..length];
        space
            .copy_from_user(req.container_ptr, bytes)
            .map_err(|_| nova_syscall::STATUS_FAULT)?;
        let trust = dev_trust_store().map_err(|_| STATUS_PERMISSION)?;
        let verified = verify_container(
            bytes,
            ContainerKind::Nexe,
            &trust,
            purpose,
            VerifyOptions {
                now: 0,
                allow_dev_unsigned: false,
            },
        )
        .map_err(|error| {
            unsafe {
                crate::serial::write_string("[NEXE] Rejected container: ");
                crate::serial::write_line(error.description());
            }
            verification_error_status(error)
        })?;

        // The child is created with a fresh, empty handle table. Verification
        // only proves which developer-approved code is being loaded; it never
        // transfers capabilities, service-control authority or device access
        // to the caller or the new process.
        let child_pid =
            crate::user_sched::spawn_service(verified.payload, pid).map_err(|error| {
                use crate::user_sched::SpawnError;
                match error {
                    SpawnError::TaskFull => STATUS_BUSY,
                    SpawnError::Inactive | SpawnError::Register | SpawnError::Process(_) => {
                        STATUS_STATE
                    }
                }
            })?;
        unsafe {
            crate::serial::write_string("[NEXE] Spawned trusted PID ");
            crate::write_number(child_pid);
            crate::serial::write_string(" from signed container.\n");
        }
        response.pid = child_pid;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}
