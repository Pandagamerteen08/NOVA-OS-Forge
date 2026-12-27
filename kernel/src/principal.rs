//! Kernel-managed process principals.
//!
//! The portable transition policy lives in `nova-security::principal`. This
//! module binds it to the live kernel process table: one record per process
//! slot, created atomically with the process record, read when an IPC sender
//! is captured, and removed only on successful process teardown. Trusted
//! kernel-started services and kernel-created root images receive `System`;
//! raw user spawns receive an unauthenticated principal or inherit a bound
//! user's fields with a fresh process instance.

use core::mem::size_of;

use nova_process::MAX_PROCESSES;
use nova_security::Handle;
use nova_security::principal::{PrincipalError, PrincipalTable};
use nova_syscall::{
    CallerIdentity, ERROR_FAULT, IdentityBindRequest, IdentityBindResponse, IdentityInfoResponse,
    IdentityVerifyRequest, IdentityVerifyResponse, PRINCIPAL_KIND_SYSTEM, PRINCIPAL_ROLE_NONE,
    PRINCIPAL_ROLE_SERVICE, ResponseHeader, STATUS_INVALID_ARGUMENT, STATUS_OK, STATUS_PERMISSION,
    STATUS_STALE_IDENTITY, STATUS_STATE,
};

static mut PRINCIPALS: PrincipalTable<MAX_PROCESSES> = PrincipalTable::new();

fn table() -> *mut PrincipalTable<MAX_PROCESSES> {
    core::ptr::addr_of_mut!(PRINCIPALS)
}

fn principal_error_status(error: PrincipalError) -> i32 {
    match error {
        PrincipalError::StaleIdentity | PrincipalError::SlotEmpty => STATUS_STALE_IDENTITY,
        PrincipalError::ProtectedSystem => STATUS_PERMISSION,
        PrincipalError::InvalidBindRole | PrincipalError::InvalidBindFields => {
            STATUS_INVALID_ARGUMENT
        }
        PrincipalError::SlotOutOfRange | PrincipalError::SlotInUse => STATUS_STATE,
    }
}

/// Assigns the initial principal for one newly created process slot.
pub fn on_process_created(
    slot: usize,
    pid: u64,
    parent_pid: u64,
    trusted_system: bool,
) -> Result<CallerIdentity, PrincipalError> {
    // Safety: single-core process creation runs with interrupts disabled and
    // the slot belongs to the new process.
    unsafe {
        let principals = &mut *table();
        if trusted_system || parent_pid == 0 {
            principals.create_trusted(slot, pid)
        } else {
            let parent = principals.find_valid_by_pid(parent_pid);
            principals.create_child(slot, pid, parent)
        }
    }
}

/// Clears the principal record for a process slot after teardown.
pub fn on_process_destroyed(slot: usize) {
    // Safety: single-core teardown path with interrupts disabled.
    unsafe {
        let _ = (*table()).remove(slot);
    }
}

/// Lowers every live `User` principal to `Unauthenticated`.
///
/// Called by capability teardown when the last process holding an
/// `IdentityAuthority` handle exits. Returns the number of lowered records.
pub fn revoke_all_users() -> usize {
    // Safety: single-core kernel path with interrupts disabled; the table is
    // static and this mutation does not create or remove process slots.
    unsafe { (*table()).revoke_all_users() }
}

/// Returns the live, validated identity for one process.
pub fn identity_for_pid(pid: u64) -> Option<CallerIdentity> {
    if pid == 0 {
        return None;
    }
    let slot = crate::process::slot_of_pid(pid)?;
    // Safety: the table is static and mutated only on the single-core kernel
    // path with interrupts disabled.
    let identity = unsafe { (*table()).get_valid(slot) }?;
    (identity.sender_pid == pid).then_some(identity)
}

fn write_response<T: Copy>(pid: u64, address: u64, value: &T) -> u64 {
    let Some(space) = crate::process::space(pid) else {
        return ERROR_FAULT;
    };
    // Safety: every response record is `repr(C)` plain data with no
    // references; the byte view covers exactly one initialized value.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    match space.copy_to_user(address, bytes) {
        Ok(()) => 0,
        Err(_) => ERROR_FAULT,
    }
}

/// Handles `SYS_IDENTITY_BIND`.
///
/// Only a holder of an `IdentityAuthority` capability may bind. The kernel
/// validates the target instance token, protects other processes' `System`
/// principals and allocates the monotonic session generation.
pub fn syscall_identity_bind(pid: u64, req: &IdentityBindRequest, resp_ptr: u64) -> u64 {
    let mut response = IdentityBindResponse {
        header: ResponseHeader::new(STATUS_STATE),
        session_generation: 0,
        reserved: 0,
    };
    let outcome = (|| -> Result<u64, i32> {
        if req.reserved0 != 0
            || req.reserved1 != 0
            || req.reserved2 != 0
            || req.authority_handle == 0
            || req.target_pid == 0
            || req.target_instance == 0
        {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let revoke = req.target_role == PRINCIPAL_ROLE_NONE;
        let zero_fields =
            req.account_id == 0 && req.uid == 0 && req.gid == 0 && req.session_id == 0;
        if (revoke && !zero_fields)
            || (!revoke
                && (req.account_id == 0 || req.uid == 0 || req.gid == 0 || req.session_id == 0))
        {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let _authority = crate::capability::require(
            pid,
            Handle::from_raw(req.authority_handle),
            nova_security::ObjectType::IdentityAuthority,
            nova_security::Rights::IDENTITY_BIND,
        )
        .map_err(capability_status)?;
        let target_state = crate::process::state(req.target_pid);
        if !matches!(
            target_state,
            crate::process::ProcessState::Created
                | crate::process::ProcessState::Ready
                | crate::process::ProcessState::Running
        ) {
            return Err(STATUS_STALE_IDENTITY);
        }
        let target_slot =
            crate::process::slot_of_pid(req.target_pid).ok_or(STATUS_STALE_IDENTITY)?;
        // Safety: single-core syscall path with interrupts disabled.
        let identity = unsafe {
            if revoke {
                (*table()).revoke_user(pid, target_slot, req.target_pid, req.target_instance)
            } else {
                (*table()).bind_user(
                    pid,
                    target_slot,
                    req.target_pid,
                    req.target_instance,
                    req.target_role,
                    req.account_id,
                    req.uid,
                    req.gid,
                    req.session_id,
                )
            }
        }
        .map_err(principal_error_status)?;
        Ok(identity.session_generation)
    })();
    match outcome {
        Ok(session_generation) => {
            response.header.status = STATUS_OK;
            response.session_generation = session_generation;
        }
        Err(status) => {
            response.header.status = status;
        }
    }
    write_response(pid, resp_ptr, &response)
}

fn capability_status(error: nova_security::CapabilityError) -> i32 {
    crate::capability::error_status(error)
}

/// Handles `SYS_IDENTITY_INFO`.
pub fn syscall_identity_info(
    pid: u64,
    _req: &nova_syscall::IdentityInfoRequest,
    resp_ptr: u64,
) -> u64 {
    let response = match identity_for_pid(pid) {
        Some(identity) => IdentityInfoResponse {
            header: ResponseHeader::new(STATUS_OK),
            identity,
        },
        None => IdentityInfoResponse {
            header: ResponseHeader::new(STATUS_STATE),
            identity: CallerIdentity::EMPTY,
        },
    };
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_IDENTITY_VERIFY`.
///
/// Only a valid `System` service principal may check whether a known process
/// instance is still live. The reply exposes one liveness bit and never copies
/// identity fields of another process.
pub fn syscall_identity_verify(pid: u64, req: &IdentityVerifyRequest, resp_ptr: u64) -> u64 {
    let mut response = IdentityVerifyResponse {
        header: ResponseHeader::new(STATUS_STALE_IDENTITY),
        live: 0,
        reserved: 0,
    };
    let outcome = (|| -> Result<(), i32> {
        let caller = identity_for_pid(pid).ok_or(STATUS_PERMISSION)?;
        if caller.principal_kind != PRINCIPAL_KIND_SYSTEM || caller.role != PRINCIPAL_ROLE_SERVICE {
            return Err(STATUS_PERMISSION);
        }
        if req.target_pid == 0 || req.target_instance == 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let target_state = crate::process::state(req.target_pid);
        if !matches!(
            target_state,
            crate::process::ProcessState::Created
                | crate::process::ProcessState::Ready
                | crate::process::ProcessState::Running
        ) {
            return Err(STATUS_STALE_IDENTITY);
        }
        let target = identity_for_pid(req.target_pid).ok_or(STATUS_STALE_IDENTITY)?;
        if target.sender_instance != req.target_instance {
            return Err(STATUS_STALE_IDENTITY);
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => {
            response.header.status = STATUS_OK;
            response.live = 1;
        }
        Err(status) => {
            response.header.status = status;
        }
    }
    write_response(pid, resp_ptr, &response)
}
