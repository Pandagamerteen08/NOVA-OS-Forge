//! Kernel per-process capability tables.
//!
//! The portable policy lives in `nova-security`. This module owns the fixed
//! per-process tables, maps process slots to tables, and joins the policy to
//! kernel object identifiers and the new ABI status values. The single-core
//! kernel runs every mutation with interrupts disabled.

use nova_process::MAX_PROCESSES;
use nova_security::{Capability, CapabilityError, Handle, HandleTable, ObjectType, Rights};
use nova_syscall::{
    OBJECT_TYPE_AUDIO_DEVICE, OBJECT_TYPE_BLOCK_DEVICE, OBJECT_TYPE_ENDPOINT,
    OBJECT_TYPE_IDENTITY_AUTHORITY, OBJECT_TYPE_NETWORK_DEVICE, OBJECT_TYPE_REPLY,
    OBJECT_TYPE_SERVICE_CONTROL, OBJECT_TYPE_SHARED_SURFACE, STATUS_INSUFFICIENT_RIGHTS,
    STATUS_INVALID_HANDLE, STATUS_INVALID_RIGHTS, STATUS_NOT_TRANSFERABLE, STATUS_STALE_HANDLE,
    STATUS_TABLE_FULL, STATUS_WRONG_TYPE,
};

/// Maximum live handles in one process table.
pub const HANDLE_CAPACITY: usize = 64;

/// One process's handle table and owner identifier.
struct ProcessHandles {
    pid: u64,
    table: HandleTable<HANDLE_CAPACITY>,
}

impl ProcessHandles {
    const EMPTY: Self = Self {
        pid: 0,
        table: HandleTable::new(),
    };
}

/// Fixed per-process handle tables indexed by process table slot.
static mut HANDLES: [ProcessHandles; MAX_PROCESSES] =
    [const { ProcessHandles::EMPTY }; MAX_PROCESSES];

/// Returns the table array pointer.
fn tables() -> *mut [ProcessHandles; MAX_PROCESSES] {
    core::ptr::addr_of_mut!(HANDLES)
}

/// Resets the table for a newly created process slot.
///
/// Called by the kernel process module before any capability is installed.
pub fn on_process_created(slot: usize, pid: u64) {
    if slot >= MAX_PROCESSES || pid == 0 {
        return;
    }

    // Safety: the boot path is single-core, interrupts are disabled around
    // process creation, and the slot belongs to the new process.
    unsafe {
        let slots = &mut *tables();
        slots[slot] = ProcessHandles {
            pid,
            table: HandleTable::new(),
        };
    }
}

/// Clears every handle for one process.
///
/// Returns the number of live handles cleared. The caller must also release
/// IPC objects and pending operations tied to this process.
pub fn release_process(pid: u64) -> usize {
    if pid == 0 {
        return 0;
    }

    let (cleared, held_authority) = {
        // Safety: the boot path is single-core and interrupts are disabled.
        let mut found = 0usize;
        let mut held_authority = false;
        unsafe {
            for slot in &mut *tables() {
                if slot.pid == pid {
                    found = slot.table.len();
                    held_authority = slot.table.has_object_rights(
                        ObjectType::IdentityAuthority,
                        1,
                        Rights::IDENTITY_BIND,
                    );
                    slot.pid = 0;
                    slot.table.clear();
                    break;
                }
            }
        }
        (found, held_authority)
    };

    if cleared != 0 {
        crate::shared_surface::free_unreferenced();
    }

    // Fail closed when the last identity authority exits (for example, an
    // accounts service restart): no live process may keep a user session.
    if held_authority {
        let revoked = revoke_users_without_authority(1);
        if revoked != 0 {
            // Safety: serial output is initialized before processes run and
            // this single-core teardown path runs with interrupts disabled.
            unsafe {
                crate::serial::write_string(
                    "[IDENTITY] revoked live user principals after authority exit: ",
                );
                crate::write_number(revoked as u64);
                crate::serial::write_string("\n");
            }
        }
    }

    cleared
}

/// Finds the table slot for one process.
fn find_table(pid: u64) -> Option<usize> {
    if pid == 0 {
        return None;
    }

    // Safety: the handle table array is static and only mutated on the
    // single-core boot path with interrupts disabled.
    unsafe {
        let slots = &*tables();
        slots.iter().position(|slot| slot.pid == pid)
    }
}

/// Installs one capability in a process table.
pub fn install(
    pid: u64,
    object_type: ObjectType,
    object_id: u32,
    rights: Rights,
) -> Result<Handle, CapabilityError> {
    let index = find_table(pid).ok_or(CapabilityError::InvalidHandle)?;

    // Safety: the slot index belongs to pid and this single-core path owns it.
    unsafe {
        (*tables())[index]
            .table
            .install(object_type, object_id, rights)
    }
}

/// Looks up one live handle in a process table.
pub fn lookup(pid: u64, handle: Handle) -> Result<Capability, CapabilityError> {
    let index = find_table(pid).ok_or(CapabilityError::InvalidHandle)?;

    // Safety: the slot index belongs to pid and only this single-core path
    // mutates the table.
    unsafe { (*tables())[index].table.lookup(handle) }
}

/// Requires a handle with one object type and every requested right.
pub fn require(
    pid: u64,
    handle: Handle,
    object_type: ObjectType,
    rights: Rights,
) -> Result<Capability, CapabilityError> {
    let index = find_table(pid).ok_or(CapabilityError::InvalidHandle)?;

    // Safety: the slot index belongs to pid and only this single-core path
    // mutates the table.
    unsafe {
        (*tables())[index]
            .table
            .require(handle, object_type, rights)
    }
}

/// Removes one live handle from a process table.
pub fn remove(pid: u64, handle: Handle) -> Result<Capability, CapabilityError> {
    let index = find_table(pid).ok_or(CapabilityError::InvalidHandle)?;

    // Safety: the slot index belongs to pid and only this single-core path
    // mutates the table.
    unsafe { (*tables())[index].table.remove(handle) }
}

/// Derives a checked transferable subset from a process handle.
pub fn duplicate_subset(
    pid: u64,
    handle: Handle,
    requested: Rights,
) -> Result<Capability, CapabilityError> {
    let index = find_table(pid).ok_or(CapabilityError::InvalidHandle)?;

    // Safety: the slot index belongs to pid and only this single-core path
    // mutates the table.
    unsafe { (*tables())[index].table.duplicate_subset(handle, requested) }
}

/// Number of free handle slots in one process table.
pub fn free_slots(pid: u64) -> Option<usize> {
    let index = find_table(pid)?;

    // Safety: the slot index belongs to pid and the table is static.
    unsafe {
        let table = &(*tables())[index].table;
        Some(table.capacity().saturating_sub(table.len()))
    }
}

/// Revokes every handle in one process table that names an object.
pub fn revoke_object_for_process(pid: u64, object_type: ObjectType, object_id: u32) -> usize {
    let Some(index) = find_table(pid) else {
        return 0;
    };

    // Safety: the slot index belongs to pid and only this single-core path
    // mutates the table.
    unsafe {
        (*tables())[index]
            .table
            .revoke_object(object_type, object_id)
    }
}

/// Returns true when a process holds any live handle for an object that grants
/// every right in `rights`.
pub fn has_object_rights_for_process(
    pid: u64,
    object_type: ObjectType,
    object_id: u32,
    rights: Rights,
) -> bool {
    let Some(index) = find_table(pid) else {
        return false;
    };

    // Safety: the slot index belongs to pid and the table is static.
    unsafe {
        (*tables())[index]
            .table
            .has_object_rights(object_type, object_id, rights)
    }
}

/// Lowers every live `User` principal when no process holds an
/// `IdentityAuthority` handle for `object_id` any more.
///
/// Shared by explicit `SYS_HANDLE_CLOSE` handling and last-holder process
/// teardown so both close paths fail closed in the same way.
pub fn revoke_users_without_authority(object_id: u32) -> usize {
    if object_id == 0 || has_any_handle(ObjectType::IdentityAuthority, object_id) {
        return 0;
    }
    crate::principal::revoke_all_users()
}

/// Returns true when any process table still holds a handle for an object.
pub fn has_any_handle(object_type: ObjectType, object_id: u32) -> bool {
    if object_id == 0 {
        return false;
    }

    // Each object type has at least one allowed right, and every live handle
    // has a non-empty valid rights mask. Checking each individual right finds
    // any handle regardless of the subset it carries.
    let candidates: &[Rights] = match object_type {
        ObjectType::Endpoint => &[
            Rights::SEND,
            Rights::RECEIVE,
            Rights::CALL,
            Rights::TRANSFER,
        ],
        ObjectType::Reply => &[Rights::REPLY],
        ObjectType::BlockDevice => &[Rights::BLOCK_READ, Rights::BLOCK_INFO, Rights::BLOCK_WRITE],
        ObjectType::ServiceControl => &[Rights::SERVICE_START],
        ObjectType::SharedSurface => &[
            Rights::SURFACE_MAP,
            Rights::SURFACE_READ,
            Rights::SURFACE_WRITE,
            Rights::TRANSFER,
        ],
        ObjectType::AudioDevice => &[Rights::AUDIO_CONTROL],
        ObjectType::NetworkDevice => &[Rights::NETWORK_CONTROL],
        ObjectType::IdentityAuthority => &[Rights::IDENTITY_BIND],
    };

    // Safety: the handle tables are static and only mutated with interrupts
    // disabled on the single processor.
    unsafe {
        let slots = &*tables();
        slots.iter().any(|slot| {
            slot.pid != 0
                && candidates.iter().any(|rights| {
                    slot.table
                        .has_object_rights(object_type, object_id, *rights)
                })
        })
    }
}

/// Maps a portable object type to the ABI code.
pub const fn object_type_code(object_type: ObjectType) -> u32 {
    match object_type {
        ObjectType::Endpoint => OBJECT_TYPE_ENDPOINT,
        ObjectType::Reply => OBJECT_TYPE_REPLY,
        ObjectType::BlockDevice => OBJECT_TYPE_BLOCK_DEVICE,
        ObjectType::ServiceControl => OBJECT_TYPE_SERVICE_CONTROL,
        ObjectType::SharedSurface => OBJECT_TYPE_SHARED_SURFACE,
        ObjectType::AudioDevice => OBJECT_TYPE_AUDIO_DEVICE,
        ObjectType::NetworkDevice => OBJECT_TYPE_NETWORK_DEVICE,
        ObjectType::IdentityAuthority => OBJECT_TYPE_IDENTITY_AUTHORITY,
    }
}

/// Maps a capability error to a new ABI status value.
pub const fn error_status(error: CapabilityError) -> i32 {
    match error {
        CapabilityError::InvalidHandle => STATUS_INVALID_HANDLE,
        CapabilityError::StaleHandle => STATUS_STALE_HANDLE,
        CapabilityError::WrongType => STATUS_WRONG_TYPE,
        CapabilityError::InsufficientRights => STATUS_INSUFFICIENT_RIGHTS,
        CapabilityError::TableFull => STATUS_TABLE_FULL,
        CapabilityError::NotTransferable => STATUS_NOT_TRANSFERABLE,
        CapabilityError::InvalidRights => STATUS_INVALID_RIGHTS,
    }
}
