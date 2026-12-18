//! Kernel-granted block-device capability and trusted-service bootstrap.
//!
//! Block access is a kernel object object (`BLOCK_DEVICE_ATA`) with explicit
//! rights. Only the kernel service-start path grants it, and only to the
//! kernel-registered storage service. Service start is controlled by a
//! kernel-granted `ServiceControl` handle carried by the supervisor.

use core::mem::size_of;

use nova_security::{ObjectType, Rights};
#[cfg(feature = "storage-probe-test")]
use nova_syscall::SERVICE_ID_STORAGE_PROBE;
use nova_syscall::{
    BLOCK_DEVICE_ATA, BlockInfoRequest, BlockInfoResponse, BlockReadRequest, BlockReadResponse,
    INPUT_POLL_KEYBOARD, INPUT_POLL_POINTER, InputPollRequest, InputPollResponse,
    InputStatusRequest, InputStatusResponse, KeyEventRecord, MAX_BLOCK_READ_BYTES,
    PointerEventRecord, SERVICE_ID_SESSION, SERVICE_ID_STARTUP, SERVICE_ID_STORAGE,
    SERVICE_ID_TERMINAL, STATUS_BUSY, STATUS_FAULT, STATUS_INVALID_ARGUMENT, STATUS_IO,
    STATUS_NO_DEVICE, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PERMISSION, STATUS_STATE,
    STATUS_WRONG_TYPE, ServiceStartRequest, ServiceStartResponse,
};

use crate::capability;
use crate::drivers::ata;

/// Kernel scratch buffer for one bounded block read. A successful transport
/// read is copied to the caller only after the whole request succeeds.
static mut BLOCK_READ_SCRATCH: [u8; MAX_BLOCK_READ_BYTES] = [0; MAX_BLOCK_READ_BYTES];

fn check_header(request: &nova_syscall::RecordHeader) -> Result<(), i32> {
    if request.version != nova_syscall::ABI_RECORD_VERSION {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

fn write_response<T: Copy>(pid: u64, address: u64, value: &T) -> u64 {
    let Some(space) = crate::process::space(pid) else {
        return nova_syscall::ERROR_STATE;
    };
    // Safety: every response record is repr(C) plain data with no references.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    match space.copy_to_user(address, bytes) {
        Ok(()) => 0,
        Err(_) => nova_syscall::ERROR_FAULT,
    }
}

/// Handles `SYS_BLOCK_INFO`.
pub fn syscall_block_info(pid: u64, req: &BlockInfoRequest, resp_ptr: u64) -> u64 {
    let mut response = BlockInfoResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        block_size: 0,
        read_only: 1,
        block_count: 0,
        max_transfer_blocks: 0,
        reserved: 0,
    };

    let status = match check_header(&req.header) {
        Err(status) => status,
        Ok(()) => {
            let allowed = capability::has_object_rights_for_process(
                pid,
                ObjectType::BlockDevice,
                BLOCK_DEVICE_ATA,
                Rights::BLOCK_INFO,
            );
            if !allowed {
                STATUS_PERMISSION
            } else {
                match ata::block_info() {
                    Ok(geometry) => {
                        response.block_size = geometry.block_size;
                        response.read_only = 1;
                        response.block_count = geometry.block_count;
                        response.max_transfer_blocks = geometry.max_transfer_blocks;
                        STATUS_OK
                    }
                    Err(_) => STATUS_NO_DEVICE,
                }
            }
        }
    };

    response.header = nova_syscall::ResponseHeader::new(status);
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_BLOCK_READ`.
pub fn syscall_block_read(pid: u64, req: &BlockReadRequest, resp_ptr: u64) -> u64 {
    let mut response = BlockReadResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reserved: 0,
    };

    let status = match (|| -> Result<(), i32> {
        check_header(&req.header)?;

        let capability = capability::require(
            pid,
            nova_security::Handle::from_raw(req.block_device_handle),
            ObjectType::BlockDevice,
            Rights::BLOCK_READ,
        )
        .map_err(capability::error_status)?;

        if capability.object_id != BLOCK_DEVICE_ATA {
            return Err(STATUS_STATE);
        }

        if req.count == 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let geometry = ata::block_info().map_err(|_| STATUS_NO_DEVICE)?;
        let block_size = geometry.block_size;

        if req.count > geometry.max_transfer_blocks {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let byte_count = u64::from(req.count)
            .checked_mul(u64::from(block_size))
            .ok_or(STATUS_INVALID_ARGUMENT)?;

        if byte_count > MAX_BLOCK_READ_BYTES as u64 || u64::from(req.buffer_len) != byte_count {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let end = req
            .lba
            .checked_add(u64::from(req.count))
            .ok_or(STATUS_INVALID_ARGUMENT)?;

        if end > geometry.block_count {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };

        if space
            .validate_user_range(req.buffer_ptr, byte_count, true)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }

        let length = byte_count as usize;
        // Safety: the syscall runs with interrupts disabled on one processor
        // and this static scratch buffer has one owner. The slice covers the
        // validated request length.
        let scratch = unsafe { &mut *core::ptr::addr_of_mut!(BLOCK_READ_SCRATCH) };
        let buffer = &mut scratch[..length];

        ata::read_blocks(req.lba, req.count, buffer).map_err(|_| STATUS_IO)?;

        space
            .copy_to_user(req.buffer_ptr, buffer)
            .map_err(|_| STATUS_FAULT)?;

        Ok(())
    })() {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    };

    response.header = nova_syscall::ResponseHeader::new(status);
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_INPUT_POLL` for the single input owner.
pub fn syscall_input_poll(pid: u64, req: &InputPollRequest, resp_ptr: u64) -> u64 {
    let mut response = InputPollResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        flags: 0,
        keyboard_ready: u8::from(crate::drivers::keyboard::ready()),
        mouse_ready: u8::from(crate::drivers::mouse::ready()),
        reserved0: 0,
        reserved1: 0,
        keyboard: KeyEventRecord {
            code: 0,
            pressed: 0,
            modifiers: 0,
            reserved: 0,
        },
        pointer: PointerEventRecord {
            dx: 0,
            dy: 0,
            buttons: 0,
            wheel: 0,
            reserved: 0,
        },
    };

    if req.header.version != nova_syscall::ABI_RECORD_VERSION || req.flags != 0 || req.reserved != 0
    {
        return write_response(pid, resp_ptr, &response);
    }

    if crate::drivers::keyboard::input_owner() != pid {
        response.header = nova_syscall::ResponseHeader::new(STATUS_PERMISSION);
        return write_response(pid, resp_ptr, &response);
    }

    if let Some(event) = crate::drivers::keyboard::pop_service_event_for(pid) {
        response.flags |= INPUT_POLL_KEYBOARD;
        response.keyboard.code = event.code;
        response.keyboard.pressed = u8::from(event.pressed);
        response.keyboard.modifiers = event.modifiers;
    }

    if let Some(event) = crate::drivers::mouse::pop_event_for(pid) {
        response.flags |= INPUT_POLL_POINTER;
        response.pointer.dx = event.dx;
        response.pointer.dy = event.dy;
        response.pointer.buttons = event.buttons;
        response.pointer.wheel = event.wheel;
    }

    response.header = nova_syscall::ResponseHeader::new(STATUS_OK);
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_INPUT_STATUS` for any active ring-3 caller.
pub fn syscall_input_status(pid: u64, req: &InputStatusRequest, resp_ptr: u64) -> u64 {
    let mut response = InputStatusResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        keyboard_ready: u8::from(crate::drivers::keyboard::ready()),
        mouse_ready: u8::from(crate::drivers::mouse::ready()),
        reserved0: 0,
        reserved1: 0,
    };

    if req.header.version != nova_syscall::ABI_RECORD_VERSION {
        return write_response(pid, resp_ptr, &response);
    }

    response.header = nova_syscall::ResponseHeader::new(STATUS_OK);
    write_response(pid, resp_ptr, &response)
}

fn spawn_error_status(error: crate::user_sched::SpawnError) -> i32 {
    use crate::user_sched::SpawnError;

    match error {
        SpawnError::TaskFull => STATUS_BUSY,
        SpawnError::Inactive | SpawnError::Register | SpawnError::Process(_) => STATUS_STATE,
    }
}

/// Handles `SYS_SERVICE_START`.
pub fn syscall_service_start(pid: u64, req: &ServiceStartRequest, resp_ptr: u64) -> u64 {
    let mut response = ServiceStartResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        pid: 0,
        endpoint_handle: 0,
    };

    let status = (|| -> Result<(), i32> {
        if req.header.version != nova_syscall::ABI_RECORD_VERSION {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        if req.flags != 0 || req.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let _control = capability::require(
            pid,
            nova_security::Handle::from_raw(req.control_handle),
            ObjectType::ServiceControl,
            Rights::SERVICE_START,
        )
        .map_err(capability::error_status)?;

        match req.service_id {
            SERVICE_ID_STORAGE => {
                if req.arg_handle != 0 {
                    return Err(STATUS_INVALID_ARGUMENT);
                }

                // The trusted storage service owns nested GPT/FAT parsers that
                // keep up to two 4 KiB sector buffers live on the stack, so it
                // receives an explicit 32 KiB user stack (8 pages). Ordinary
                // processes keep the 16 KiB default.
                const STORAGE_SERVICE_STACK_PAGES: usize = 8;
                let child_pid = crate::user_sched::spawn_service_with_stack(
                    crate::service_images::STORAGE_SERVICE_ELF,
                    pid,
                    STORAGE_SERVICE_STACK_PAGES,
                )
                .map_err(spawn_error_status)?;

                let Some(endpoint_id) = crate::ipc::create_endpoint_object() else {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_BUSY);
                };

                // Deterministic grant order for the storage service: slot 0 is
                // the read-only block device, slot 1 is the receive endpoint.
                if capability::install(
                    child_pid,
                    ObjectType::BlockDevice,
                    BLOCK_DEVICE_ATA,
                    Rights::BLOCK_READ.union(Rights::BLOCK_INFO),
                )
                .is_err()
                    || capability::install(
                        child_pid,
                        ObjectType::Endpoint,
                        endpoint_id,
                        Rights::RECEIVE,
                    )
                    .is_err()
                {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    crate::ipc::free_unreferenced_endpoint(endpoint_id);
                    return Err(STATUS_STATE);
                }

                let endpoint_handle = capability::install(
                    pid,
                    ObjectType::Endpoint,
                    endpoint_id,
                    Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER),
                )
                .map_err(|error| {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    crate::ipc::free_unreferenced_endpoint(endpoint_id);
                    capability::error_status(error)
                })?;

                response.pid = child_pid;
                response.endpoint_handle = endpoint_handle.raw();
                Ok(())
            }
            SERVICE_ID_STARTUP => {
                if req.arg_handle != 0 {
                    return Err(STATUS_INVALID_ARGUMENT);
                }

                let child_pid =
                    crate::user_sched::spawn_service(crate::service_images::STARTUP_ELF, pid)
                        .map_err(spawn_error_status)?;

                if crate::display_service::grant_owner(child_pid).is_err() {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                let Some(endpoint_id) = crate::ipc::create_endpoint_object() else {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_BUSY);
                };

                if capability::install(
                    child_pid,
                    ObjectType::Endpoint,
                    endpoint_id,
                    Rights::RECEIVE,
                )
                .is_err()
                {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    crate::ipc::free_unreferenced_endpoint(endpoint_id);
                    return Err(STATUS_STATE);
                }

                let endpoint_handle = match capability::install(
                    pid,
                    ObjectType::Endpoint,
                    endpoint_id,
                    Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER),
                ) {
                    Ok(handle) => handle,
                    Err(error) => {
                        let _ = crate::display_service::release_owner(child_pid);
                        let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                        crate::ipc::free_unreferenced_endpoint(endpoint_id);
                        return Err(capability::error_status(error));
                    }
                };

                unsafe {
                    crate::serial::write_string("[STARTUP] Launching native startup, PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }

                response.pid = child_pid;
                response.endpoint_handle = endpoint_handle.raw();
                Ok(())
            }
            SERVICE_ID_SESSION => {
                if req.arg_handle != 0 {
                    return Err(STATUS_INVALID_ARGUMENT);
                }

                let child_pid =
                    crate::user_sched::spawn_service(crate::service_images::SESSION_ELF, pid)
                        .map_err(spawn_error_status)?;

                if crate::display_service::grant_owner(child_pid).is_err()
                    || crate::drivers::keyboard::set_input_owner(child_pid).is_err()
                    || crate::drivers::mouse::set_input_owner(child_pid).is_err()
                {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::drivers::keyboard::release_input_owner(child_pid);
                    let _ = crate::drivers::mouse::release_input_owner(child_pid);
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                unsafe {
                    crate::serial::write_string("[SESSION] Launching native neutral session, PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }

                response.pid = child_pid;
                response.endpoint_handle = 0;
                Ok(())
            }
            SERVICE_ID_TERMINAL => {
                let transferred = capability::duplicate_subset(
                    pid,
                    nova_security::Handle::from_raw(req.arg_handle),
                    Rights::SEND.union(Rights::CALL),
                )
                .map_err(capability::error_status)?;

                if transferred.object_type != ObjectType::Endpoint {
                    return Err(STATUS_WRONG_TYPE);
                }

                let child_pid =
                    crate::user_sched::spawn_service(crate::terminal_image::TERMINAL_ELF, pid)
                        .map_err(spawn_error_status)?;

                if capability::install(
                    child_pid,
                    transferred.object_type,
                    transferred.object_id,
                    transferred.rights,
                )
                .is_err()
                {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                if crate::display_service::grant_owner(child_pid).is_err()
                    || crate::drivers::keyboard::set_input_owner(child_pid).is_err()
                    || crate::drivers::mouse::set_input_owner(child_pid).is_err()
                {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::drivers::keyboard::release_input_owner(child_pid);
                    let _ = crate::drivers::mouse::release_input_owner(child_pid);
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                // Exact existing Terminal launch marker: service bootstrap
                // replaces only the kernel launch wrapper, not the Terminal.
                unsafe {
                    crate::serial::write_string(
                        "[TERMINAL] Launching native user-space Terminal, PID ",
                    );
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }

                response.pid = child_pid;
                response.endpoint_handle = 0;
                Ok(())
            }
            // The storage probe is a development fixture. It exists only in
            // the isolated diagnostic kernel; normal kernels reject this
            // service ID and embed no probe ELF.
            #[cfg(feature = "storage-probe-test")]
            SERVICE_ID_STORAGE_PROBE => {
                let transferred = capability::duplicate_subset(
                    pid,
                    nova_security::Handle::from_raw(req.arg_handle),
                    Rights::SEND.union(Rights::CALL),
                )
                .map_err(capability::error_status)?;

                if transferred.object_type != ObjectType::Endpoint {
                    return Err(STATUS_WRONG_TYPE);
                }

                let child_pid =
                    crate::user_sched::spawn_service(crate::service_images::STORAGE_PROBE_ELF, pid)
                        .map_err(spawn_error_status)?;

                if capability::install(
                    child_pid,
                    transferred.object_type,
                    transferred.object_id,
                    transferred.rights,
                )
                .is_err()
                {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                response.pid = child_pid;
                response.endpoint_handle = 0;
                Ok(())
            }
            _ => Err(STATUS_NOT_SUPPORTED),
        }
    })();

    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}
