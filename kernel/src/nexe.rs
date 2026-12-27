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

/// Verifies one embedded signed `.nexe` container and returns its payload.
///
/// Used by the production service-start path when the ISO build pipeline has
/// embedded canonical signed containers. Verification is always fail-closed:
/// unsigned containers are rejected and no error path returns executable
/// bytes.
#[cfg(nova_signed_nexe)]
pub fn verify_signed_embedded<'a>(
    container: &'a [u8],
    purpose: u32,
    name: &'static str,
) -> Result<&'a [u8], i32> {
    let trust = match dev_trust_store() {
        Ok(trust) => trust,
        Err(()) => {
            unsafe {
                crate::serial::write_string("[NEXE] Rejected signed ");
                crate::serial::write_string(name);
                crate::serial::write_line(": embedded trust root is invalid");
            }
            return Err(STATUS_PERMISSION);
        }
    };
    match verify_container(
        container,
        ContainerKind::Nexe,
        &trust,
        purpose,
        VerifyOptions {
            now: 0,
            allow_dev_unsigned: false,
        },
    ) {
        Ok(verified) => {
            unsafe {
                crate::serial::write_string("[NEXE] Verified signed ");
                crate::serial::write_string(name);
                crate::serial::write_line(" container.");
            }
            Ok(verified.payload)
        }
        Err(error) => {
            unsafe {
                crate::serial::write_string("[NEXE] Rejected signed ");
                crate::serial::write_string(name);
                crate::serial::write_string(": ");
                crate::serial::write_line(error.description());
            }
            Err(verification_error_status(error))
        }
    }
}

#[cfg(nova_signed_nexe)]
fn self_test_verify(bytes: &[u8], purpose: u32, trust: &TrustStore) -> bool {
    verify_container(
        bytes,
        ContainerKind::Nexe,
        trust,
        purpose,
        VerifyOptions {
            now: 0,
            allow_dev_unsigned: false,
        },
    )
    .is_ok()
}

/// Runs a bounded fail-closed verification self-test over the embedded signed
/// startup container and logs stable markers for runtime acceptance tests.
///
/// Tampering occurs only in the kernel's private bounded scratch buffer; no
/// process is created for any rejected case and the valid boot continues.
#[cfg(nova_signed_nexe)]
pub fn run_embedded_nexe_self_test() {
    let startup = crate::service_images::STARTUP_NEXE;
    let terminal = crate::service_images::TERMINAL_NEXE;
    let Ok(trust) = dev_trust_store() else {
        unsafe {
            crate::serial::write_line("[NEXE-TEST] FAILED trust=invalid valid=rejected");
        }
        return;
    };
    let valid = self_test_verify(startup, PURPOSE_SYSTEM, &trust);
    let app_valid = self_test_verify(terminal, PURPOSE_APP, &trust);
    let invalid_purpose = !self_test_verify(startup, 0, &trust);

    let len = startup.len();
    let mut signature_tamper = false;
    let mut signature_missing = false;
    let mut metadata_tamper = false;
    let mut metadata_length = false;
    let mut payload_tamper = false;
    let mut truncated = false;

    if len > 0 && len <= MAX_NEXE_CONTAINER_BYTES && len >= 177 {
        let scratch = unsafe {
            core::slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(NEXE_CONTAINER).cast::<u8>(),
                len,
            )
        };

        // Signature tamper: one bit in the Ed25519 signature is changed.
        scratch.copy_from_slice(startup);
        scratch[112] ^= 0x01;
        signature_tamper = !self_test_verify(scratch, PURPOSE_SYSTEM, &trust);

        // Missing signature: an all-zero signature with a non-zero key id.
        scratch.copy_from_slice(startup);
        for byte in &mut scratch[112..176] {
            *byte = 0;
        }
        signature_missing = !self_test_verify(scratch, PURPOSE_SYSTEM, &trust);

        // Metadata tamper: the signed manifest bytes no longer match their hash.
        scratch.copy_from_slice(startup);
        let manifest_len = u64::from_le_bytes([
            scratch[32],
            scratch[33],
            scratch[34],
            scratch[35],
            scratch[36],
            scratch[37],
            scratch[38],
            scratch[39],
        ]) as usize;
        if manifest_len > 0 {
            scratch[176] ^= 0x01;
            metadata_tamper = !self_test_verify(scratch, PURPOSE_SYSTEM, &trust);
        }

        // Invalid metadata: manifest length beyond the approved format bound.
        scratch.copy_from_slice(startup);
        scratch[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
        metadata_length = !self_test_verify(scratch, PURPOSE_SYSTEM, &trust);

        // Invalid payload: the executable payload hash no longer matches.
        scratch.copy_from_slice(startup);
        scratch[len - 1] ^= 0x01;
        payload_tamper = !self_test_verify(scratch, PURPOSE_SYSTEM, &trust);

        // Truncated container: no complete manifest/payload is present.
        scratch.copy_from_slice(startup);
        truncated = !self_test_verify(&scratch[..len - 1], PURPOSE_SYSTEM, &trust);

        // Restore the valid container copy after the destructive cases.
        scratch.copy_from_slice(startup);
    }

    let passed = valid
        && app_valid
        && invalid_purpose
        && signature_tamper
        && signature_missing
        && metadata_tamper
        && metadata_length
        && payload_tamper
        && truncated;
    let verdict = if passed { "passed" } else { "FAILED" };
    unsafe {
        crate::serial::write_string("[NEXE-TEST] ");
        crate::serial::write_line(verdict);
        crate::serial::write_string("[NEXE-TEST] valid=");
        crate::serial::write_line(if valid { "accepted" } else { "rejected" });
        crate::serial::write_string("[NEXE-TEST] app_valid=");
        crate::serial::write_line(if app_valid { "accepted" } else { "rejected" });
        crate::serial::write_string("[NEXE-TEST] invalid_purpose=");
        crate::serial::write_line(if invalid_purpose {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] signature_tamper=");
        crate::serial::write_line(if signature_tamper {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] signature_missing=");
        crate::serial::write_line(if signature_missing {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] metadata_tamper=");
        crate::serial::write_line(if metadata_tamper {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] metadata_length=");
        crate::serial::write_line(if metadata_length {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] payload_tamper=");
        crate::serial::write_line(if payload_tamper {
            "rejected"
        } else {
            "accepted"
        });
        crate::serial::write_string("[NEXE-TEST] truncated=");
        crate::serial::write_line(if truncated { "rejected" } else { "accepted" });
    }
}

/// Outcome of a disk-backed signed `.nexe` lookup.
#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
#[derive(Clone, Copy)]
pub enum DiskNexeOutcome {
    /// No readable signed container exists on the primary ATA disk.
    Absent,
    /// A candidate was found but failed a size, read or verification check.
    Rejected(i32),
    /// A verified signed container payload is ready to load.
    Loaded(&'static [u8]),
}

#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
struct AtaDisk {
    geometry: nova_storage::Geometry,
}

#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
impl nova_storage::BlockDevice for AtaDisk {
    type Error = ();

    fn geometry(&self) -> nova_storage::Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != 512 {
            return Err(());
        }
        crate::drivers::ata::read_blocks_for(crate::drivers::ata::ATA_MASTER, lba, 1, buffer)
            .map_err(|_| ())
    }
}

/// Reads one signed container from the first FAT32 GPT partition of the
/// primary ATA master into `out`.
///
/// Returns `Ok(None)` when there is no readable FAT partition or the path is
/// absent, so the caller can use its embedded signed copy. A path that is
/// present but has an invalid size or fails to read is an error and never
/// falls back.
#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
fn read_disk_container(path: &str, out: &mut [u8]) -> Result<Option<usize>, &'static str> {
    let Ok(info) = crate::drivers::ata::block_info_for(crate::drivers::ata::ATA_MASTER) else {
        return Ok(None);
    };
    let Ok(geometry) =
        nova_storage::Geometry::new(info.block_size as usize, info.block_count, 1, 1)
    else {
        return Err("disk geometry is invalid");
    };
    let mut disk = AtaDisk { geometry };
    let mut partitions = nova_storage::gpt::PartitionList::new();
    {
        let mut reader = nova_storage::BlockReader::new(&mut disk);
        if nova_storage::gpt::parse(&mut reader, &mut partitions).is_err() {
            return Ok(None);
        }
    }
    let count = partitions.len();
    for index in 0..count {
        let Some(entry) = partitions.get(index) else {
            continue;
        };
        let Ok(view) = nova_storage::partition::PartitionView::new(&mut disk, entry) else {
            continue;
        };
        let Ok(mut mount) = nova_filesystem::fat::ReadOnlyFatMount::new(view) else {
            continue;
        };
        let Ok(handle) = mount.open_path(path) else {
            continue;
        };
        let size = match mount.file_size(handle) {
            Ok(size) => size,
            Err(_) => {
                let _ = mount.close(handle);
                return Err("disk container metadata is invalid");
            }
        };
        if size == 0 || size > out.len() as u64 {
            let _ = mount.close(handle);
            return Err("disk container size is invalid");
        }
        let length = size as usize;
        let mut offset = 0usize;
        while offset < length {
            match mount.read(handle, &mut out[offset..length]) {
                Ok(0) => {
                    let _ = mount.close(handle);
                    return Err("disk container read ended early");
                }
                Ok(count) => offset += count,
                Err(_) => {
                    let _ = mount.close(handle);
                    return Err("disk container read failed");
                }
            }
        }
        let _ = mount.close(handle);
        return Ok(Some(length));
    }
    Ok(None)
}

#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
fn log_disk_nexe(name: &'static str, path: &str, verdict: &str, detail: &str) {
    // Safety: the serial console is the kernel diagnostic sink; this runs on
    // the single service-start path with interrupts disabled.
    unsafe {
        crate::serial::write_string("[NEXE] ");
        crate::serial::write_string(verdict);
        crate::serial::write_string(" disk-backed signed ");
        crate::serial::write_string(name);
        crate::serial::write_string(" from ");
        crate::serial::write_string(path);
        if !detail.is_empty() {
            crate::serial::write_string(": ");
            crate::serial::write_string(detail);
        }
        crate::serial::write_line(".");
    }
}

/// Builds `/slots/<a|b>` + `path` for the booted slot in a caller buffer.
///
/// Returns `None` when the prefixed path would exceed the bounded buffer; the
/// caller then leaves the staged lookup out and uses the base path only.
#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
fn staged_disk_path<'a>(path: &str, buffer: &'a mut [u8; 128]) -> Option<&'a str> {
    let prefix = crate::bootslot::current().staged_root();
    let total = prefix.len().checked_add(path.len())?;
    if total > buffer.len() {
        return None;
    }
    buffer[..prefix.len()].copy_from_slice(prefix.as_bytes());
    buffer[prefix.len()..total].copy_from_slice(path.as_bytes());
    core::str::from_utf8(&buffer[..total]).ok()
}

/// Loads, verifies and returns the payload of a signed `.nexe` stored on the
/// installed system volume.
///
/// The booted slot's staged directory (`/slots/a` or `/slots/b`) is checked
/// first, so a staged slot keeps its own payloads across a boot-entry switch;
/// the base path is used when the staged file is absent. The container uses
/// the same embedded development trust root, purpose, SHA-256 and Ed25519
/// checks as the embedded path. Verification is fail closed: a present but
/// tampered or malformed file is rejected and never falls back to another
/// copy.
#[cfg_attr(not(nova_signed_nexe), allow(dead_code))]
pub fn load_disk_backed(path: &str, purpose: u32, name: &'static str) -> DiskNexeOutcome {
    let pointer = core::ptr::addr_of_mut!(NEXE_CONTAINER).cast::<u8>();
    let mut staged_buffer = [0u8; 128];
    let staged_path = staged_disk_path(path, &mut staged_buffer);
    let result: Result<(Option<usize>, &str), &'static str> = {
        // Safety: single-core service-start path with interrupts disabled and
        // a static buffer with one owner. The read writes at most the buffer
        // length and is finished before the immutable verification slice is
        // created below.
        let buffer = unsafe { core::slice::from_raw_parts_mut(pointer, MAX_NEXE_CONTAINER_BYTES) };
        match staged_path {
            Some(staged) => match read_disk_container(staged, buffer) {
                Ok(Some(length)) => Ok((Some(length), staged)),
                Ok(None) => read_disk_container(path, buffer).map(|found| (found, path)),
                Err(reason) => Err(reason),
            },
            None => read_disk_container(path, buffer).map(|found| (found, path)),
        }
    };
    match result {
        Ok((None, _)) => DiskNexeOutcome::Absent,
        Ok((Some(length), used_path)) => {
            let Ok(trust) = dev_trust_store() else {
                log_disk_nexe(
                    name,
                    used_path,
                    "Rejected",
                    "embedded trust root is invalid",
                );
                return DiskNexeOutcome::Rejected(STATUS_PERMISSION);
            };
            // Safety: the read above finished and the static buffer is not
            // mutated again until the verified payload has been loaded into
            // the new process synchronously in this single-core kernel.
            let bytes = unsafe { core::slice::from_raw_parts(pointer, length) };
            match verify_container(
                bytes,
                ContainerKind::Nexe,
                &trust,
                purpose,
                VerifyOptions {
                    now: 0,
                    allow_dev_unsigned: false,
                },
            ) {
                Ok(verified) => {
                    log_disk_nexe(name, used_path, "Verified", "");
                    DiskNexeOutcome::Loaded(verified.payload)
                }
                Err(error) => {
                    log_disk_nexe(name, used_path, "Rejected", error.description());
                    DiskNexeOutcome::Rejected(verification_error_status(error))
                }
            }
        }
        Err(reason) => {
            let log_path = staged_path.unwrap_or(path);
            log_disk_nexe(name, log_path, "Rejected", reason);
            DiskNexeOutcome::Rejected(STATUS_INVALID_ARGUMENT)
        }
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

        // The child is created with a fresh, empty handle table and a
        // parent-derived principal. Verification only proves which
        // developer-approved code is being loaded; it never transfers
        // capabilities, service-control authority, device access or System
        // privilege to the caller or the new process.
        let child_pid = crate::user_sched::spawn_app(verified.payload, pid).map_err(|error| {
            use crate::user_sched::SpawnError;
            match error {
                SpawnError::TaskFull => STATUS_BUSY,
                SpawnError::Inactive | SpawnError::Register | SpawnError::Process(_) => {
                    STATUS_STATE
                }
            }
        })?;
        unsafe {
            crate::serial::write_string("[NEXE] Spawned verified PID ");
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
