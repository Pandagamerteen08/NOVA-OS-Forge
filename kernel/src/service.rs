//! Kernel-granted block-device capability and trusted-service bootstrap.
//!
//! Block access is a kernel object object (`BLOCK_DEVICE_ATA`) with explicit
//! rights. Only the kernel service-start path grants it, and only to the
//! kernel-registered storage service. Service start is controlled by a
//! kernel-granted `ServiceControl` handle carried by the supervisor.

use core::mem::size_of;

use nova_security::{Capability, ObjectType, Rights};
#[cfg(any(feature = "storage-probe-test", feature = "storage-write-test"))]
use nova_syscall::SERVICE_ID_STORAGE_PROBE;
use nova_syscall::{
    BLOCK_DEVICE_ATA, BlockFlushRequest, BlockFlushResponse, BlockInfoRequest, BlockInfoResponse,
    BlockReadRequest, BlockReadResponse, BlockWriteRequest, BlockWriteResponse,
    INPUT_POLL_KEYBOARD, INPUT_POLL_POINTER, InputPollRequest, InputPollResponse,
    InputStatusRequest, InputStatusResponse, KeyEventRecord, MAX_BLOCK_READ_BYTES,
    MAX_BLOCK_WRITE_BYTES, PointerEventRecord, SERVICE_ID_ACCOUNTS, SERVICE_ID_AUDIO,
    SERVICE_ID_DEVICE_MANAGER, SERVICE_ID_DISPLAY, SERVICE_ID_FILES, SERVICE_ID_HELP,
    SERVICE_ID_INSTALLER, SERVICE_ID_LOGGING, SERVICE_ID_NETWORK, SERVICE_ID_PACKAGE,
    SERVICE_ID_PACKAGE_MANAGER, SERVICE_ID_RECOVERY, SERVICE_ID_SERVICE_MANAGER,
    SERVICE_ID_SESSION, SERVICE_ID_SETTINGS, SERVICE_ID_SETTINGS_APP, SERVICE_ID_SETUP,
    SERVICE_ID_STARTUP, SERVICE_ID_STORAGE, SERVICE_ID_SYSTEM_MONITOR, SERVICE_ID_TERMINAL,
    SERVICE_ID_UPDATE, SERVICE_ID_WINDOW_TEST, STATUS_BUSY, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_IO, STATUS_NO_DEVICE, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PERMISSION, STATUS_STATE,
    STATUS_WRONG_TYPE, ServiceStartRequest, ServiceStartResponse,
};
#[cfg(nova_signed_nexe)]
use nova_syscall::{NEXE_PURPOSE_APP, NEXE_PURPOSE_SYSTEM};

use crate::capability;
use crate::drivers::ata;

/// Secondary block object exposed only to the trusted installer for the
/// read-only source payload disk on the primary ATA slave.
const BLOCK_DEVICE_ATA_SECONDARY: u32 = 2;

/// Test-only service identifier for the queued-IPC regression helper in the
/// `storage-write-test` diagnostic image. Production kernels reject it.
#[cfg(feature = "storage-write-test")]
const SERVICE_ID_IPC_QUEUE_PROBE: u32 = 0xF001;

/// Maps a block capability object identifier to a primary-channel ATA drive.
fn block_drive(object_id: u32) -> Option<u8> {
    match object_id {
        BLOCK_DEVICE_ATA => Some(ata::ATA_MASTER),
        BLOCK_DEVICE_ATA_SECONDARY => Some(ata::ATA_SLAVE),
        _ => None,
    }
}

/// Kernel scratch buffer for one bounded block read. A successful transport
/// read is copied to the caller only after the whole request succeeds.
static mut BLOCK_READ_SCRATCH: [u8; MAX_BLOCK_READ_BYTES] = [0; MAX_BLOCK_READ_BYTES];

/// Kernel scratch buffer for one bounded block write.
static mut BLOCK_WRITE_SCRATCH: [u8; MAX_BLOCK_WRITE_BYTES] = [0; MAX_BLOCK_WRITE_BYTES];

fn check_header(request: &nova_syscall::RecordHeader) -> Result<(), i32> {
    if request.version != nova_syscall::ABI_RECORD_VERSION {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

/// Reports an ATA transport failure on the serial diagnostic stream before
/// the syscall maps it to `STATUS_IO`. The reason text is static and bounded.
fn log_ata_failure(operation: &str, reason: &str) {
    // Safety: the serial console is the kernel diagnostic sink and the
    // syscall path is single-threaded with interrupts disabled.
    unsafe {
        crate::serial::write_string("[BLK-IO] block ");
        crate::serial::write_string(operation);
        crate::serial::write_string(" failed: ");
        crate::serial::write_line(reason);
    }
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
        read_only: 0,
        block_count: 0,
        max_transfer_blocks: 0,
        reserved: 0,
    };

    let status = match check_header(&req.header) {
        Err(status) => status,
        Ok(()) => {
            let primary = capability::has_object_rights_for_process(
                pid,
                ObjectType::BlockDevice,
                BLOCK_DEVICE_ATA,
                Rights::BLOCK_INFO,
            );
            let secondary = capability::has_object_rights_for_process(
                pid,
                ObjectType::BlockDevice,
                BLOCK_DEVICE_ATA_SECONDARY,
                Rights::BLOCK_INFO,
            );
            if !primary && !secondary {
                STATUS_PERMISSION
            } else {
                let object_id = if primary {
                    BLOCK_DEVICE_ATA
                } else {
                    BLOCK_DEVICE_ATA_SECONDARY
                };
                let Some(drive) = block_drive(object_id) else {
                    return write_response(
                        pid,
                        resp_ptr,
                        &BlockInfoResponse {
                            header: nova_syscall::ResponseHeader::new(STATUS_STATE),
                            ..response
                        },
                    );
                };
                match ata::block_info_for(drive) {
                    Ok(geometry) => {
                        response.block_size = geometry.block_size;
                        response.read_only = u32::from(object_id != BLOCK_DEVICE_ATA);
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

        let drive = block_drive(capability.object_id).ok_or(STATUS_STATE)?;

        if req.count == 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let geometry = ata::block_info_for(drive).map_err(|_| STATUS_NO_DEVICE)?;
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

        ata::read_blocks_for(drive, req.lba, req.count, buffer).map_err(|reason| {
            log_ata_failure("read", reason);
            STATUS_IO
        })?;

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

/// Handles `SYS_BLOCK_WRITE`.
pub fn syscall_block_write(pid: u64, req: &BlockWriteRequest, resp_ptr: u64) -> u64 {
    let mut response = BlockWriteResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reserved: 0,
    };

    let status = match (|| -> Result<(), i32> {
        check_header(&req.header)?;
        let capability = capability::require(
            pid,
            nova_security::Handle::from_raw(req.block_device_handle),
            ObjectType::BlockDevice,
            Rights::BLOCK_WRITE,
        )
        .map_err(capability::error_status)?;
        let drive = block_drive(capability.object_id).ok_or(STATUS_STATE)?;
        if req.count == 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let geometry = ata::block_info_for(drive).map_err(|_| STATUS_NO_DEVICE)?;
        let block_size = geometry.block_size;
        if req.count > geometry.max_transfer_blocks {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let byte_count = u64::from(req.count)
            .checked_mul(u64::from(block_size))
            .ok_or(STATUS_INVALID_ARGUMENT)?;
        if byte_count > MAX_BLOCK_WRITE_BYTES as u64 || u64::from(req.buffer_len) != byte_count {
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
            .validate_user_range(req.buffer_ptr, byte_count, false)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }
        let length = byte_count as usize;
        // Safety: single-core syscall path with interrupts disabled and a
        // static scratch buffer with one owner.
        let scratch = unsafe { &mut *core::ptr::addr_of_mut!(BLOCK_WRITE_SCRATCH) };
        let buffer = &mut scratch[..length];
        space
            .copy_from_user(req.buffer_ptr, buffer)
            .map_err(|_| STATUS_FAULT)?;
        ata::write_blocks_for(drive, req.lba, req.count, buffer).map_err(|reason| {
            log_ata_failure("write", reason);
            STATUS_IO
        })?;
        Ok(())
    })() {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    };

    response.header = nova_syscall::ResponseHeader::new(status);
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_BLOCK_FLUSH`.
pub fn syscall_block_flush(pid: u64, req: &BlockFlushRequest, resp_ptr: u64) -> u64 {
    let mut response = BlockFlushResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reserved: 0,
    };
    let status = match (|| -> Result<(), i32> {
        check_header(&req.header)?;
        let capability = capability::require(
            pid,
            nova_security::Handle::from_raw(req.block_device_handle),
            ObjectType::BlockDevice,
            Rights::BLOCK_WRITE,
        )
        .map_err(capability::error_status)?;
        let drive = block_drive(capability.object_id).ok_or(STATUS_STATE)?;
        ata::flush_cache_for(drive).map_err(|reason| {
            log_ata_failure("flush", reason);
            STATUS_IO
        })?;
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

/// Returns the executable payload for one trusted service or application.
///
/// Production builds verify the embedded signed `.nexe` container in ring 0
/// and return only its payload; unsigned or tampered containers fail closed
/// before any process is created. Development compile-only builds without the
/// signed staging directory use the raw embedded ELF image.
fn verified_image(service_id: u32, raw: &'static [u8]) -> Result<&'static [u8], i32> {
    #[cfg(nova_signed_nexe)]
    {
        let (container, purpose, name, disk_path) = match service_id {
            SERVICE_ID_STARTUP => (
                crate::service_images::STARTUP_NEXE,
                NEXE_PURPOSE_SYSTEM,
                "startup.nexe",
                None,
            ),
            SERVICE_ID_SETUP => (
                crate::service_images::SETUP_NEXE,
                NEXE_PURPOSE_SYSTEM,
                "setup.nexe",
                Some("/system/setup.nexe"),
            ),
            SERVICE_ID_INSTALLER => (
                crate::service_images::INSTALLER_NEXE,
                NEXE_PURPOSE_SYSTEM,
                "installer.nexe",
                Some("/system/installer.nexe"),
            ),
            SERVICE_ID_TERMINAL => (
                crate::service_images::TERMINAL_NEXE,
                NEXE_PURPOSE_APP,
                "terminal.nexe",
                Some("/system/apps/org.nova.terminal.nexe"),
            ),
            SERVICE_ID_FILES => (
                crate::service_images::FILES_NEXE,
                NEXE_PURPOSE_APP,
                "files.nexe",
                Some("/system/apps/org.nova.files.nexe"),
            ),
            SERVICE_ID_SETTINGS_APP => (
                crate::service_images::SETTINGS_NEXE,
                NEXE_PURPOSE_APP,
                "settings.nexe",
                Some("/system/apps/org.nova.settings.nexe"),
            ),
            SERVICE_ID_SYSTEM_MONITOR => (
                crate::service_images::SYSTEM_MONITOR_NEXE,
                NEXE_PURPOSE_APP,
                "system-monitor.nexe",
                Some("/system/apps/org.nova.system-monitor.nexe"),
            ),
            SERVICE_ID_PACKAGE_MANAGER => (
                crate::service_images::PACKAGE_MANAGER_NEXE,
                NEXE_PURPOSE_APP,
                "package-manager.nexe",
                Some("/system/apps/org.nova.package-manager.nexe"),
            ),
            SERVICE_ID_HELP => (
                crate::service_images::HELP_NEXE,
                NEXE_PURPOSE_APP,
                "help.nexe",
                Some("/system/apps/org.nova.help.nexe"),
            ),
            SERVICE_ID_WINDOW_TEST => (
                crate::service_images::WINDOW_TEST_NEXE,
                NEXE_PURPOSE_APP,
                "window-test.nexe",
                None,
            ),
            _ => return Ok(raw),
        };
        if let Some(path) = disk_path {
            match crate::nexe::load_disk_backed(path, purpose, name) {
                crate::nexe::DiskNexeOutcome::Loaded(payload) => return Ok(payload),
                crate::nexe::DiskNexeOutcome::Rejected(status) => return Err(status),
                crate::nexe::DiskNexeOutcome::Absent => {}
            }
        }
        crate::nexe::verify_signed_embedded(container, purpose, name)
    }
    #[cfg(not(nova_signed_nexe))]
    {
        let _ = service_id;
        Ok(raw)
    }
}

/// Logs proof that a production child was launched only after signed-container
/// verification succeeded.
fn log_signed_spawn(service_id: u32, child_pid: u64) {
    #[cfg(nova_signed_nexe)]
    {
        let name = match service_id {
            SERVICE_ID_STARTUP => "startup.nexe",
            SERVICE_ID_SETUP => "setup.nexe",
            SERVICE_ID_INSTALLER => "installer.nexe",
            SERVICE_ID_TERMINAL => "terminal.nexe",
            SERVICE_ID_FILES => "files.nexe",
            SERVICE_ID_SETTINGS_APP => "settings.nexe",
            SERVICE_ID_SYSTEM_MONITOR => "system-monitor.nexe",
            SERVICE_ID_PACKAGE_MANAGER => "package-manager.nexe",
            SERVICE_ID_HELP => "help.nexe",
            SERVICE_ID_WINDOW_TEST => "window-test.nexe",
            _ => return,
        };
        unsafe {
            crate::serial::write_string("[NEXE] Spawned PID ");
            crate::write_number(child_pid);
            crate::serial::write_string(" from verified signed ");
            crate::serial::write_string(name);
            crate::serial::write_line(" container.");
        }
    }
    #[cfg(not(nova_signed_nexe))]
    {
        let _ = (service_id, child_pid);
    }
}

/// Rejects a missing or wrong-typed service argument capability.
fn duplicate_endpoint_arg(pid: u64, arg_handle: u64, rights: Rights) -> Result<Capability, i32> {
    if arg_handle == 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let capability =
        capability::duplicate_subset(pid, nova_security::Handle::from_raw(arg_handle), rights)
            .map_err(capability::error_status)?;
    if capability.object_type != ObjectType::Endpoint {
        return Err(STATUS_WRONG_TYPE);
    }
    Ok(capability)
}

fn install_receive_endpoint(child_pid: u64) -> Result<u32, i32> {
    let Some(endpoint_id) = crate::ipc::create_endpoint_object() else {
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
        crate::ipc::free_unreferenced_endpoint(endpoint_id);
        return Err(STATUS_STATE);
    }
    Ok(endpoint_id)
}

fn grant_parent_endpoint(pid: u64, endpoint_id: u32) -> Result<u64, i32> {
    capability::install(
        pid,
        ObjectType::Endpoint,
        endpoint_id,
        Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER),
    )
    .map(|handle| handle.raw())
    .map_err(capability::error_status)
}

fn cleanup_child_endpoint(child_pid: u64, endpoint_id: Option<u32>) {
    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
    if let Some(endpoint_id) = endpoint_id {
        crate::ipc::free_unreferenced_endpoint(endpoint_id);
    }
}

/// Starts a registry-managed service with `[optional storage arg, endpoint]`.
fn start_optional_service(
    pid: u64,
    service_id: u32,
    arg_handle: u64,
    named: bool,
) -> Result<(u64, u64), i32> {
    let image = match service_id {
        SERVICE_ID_DEVICE_MANAGER => crate::service_images::DEVICE_MANAGER_ELF,
        SERVICE_ID_SETTINGS => crate::service_images::SETTINGS_SERVICE_ELF,
        SERVICE_ID_ACCOUNTS => crate::service_images::ACCOUNTS_SERVICE_ELF,
        SERVICE_ID_PACKAGE => crate::service_images::PACKAGE_SERVICE_ELF,
        SERVICE_ID_AUDIO => crate::service_images::AUDIO_SERVICE_ELF,
        SERVICE_ID_NETWORK => crate::service_images::NETWORK_SERVICE_ELF,
        SERVICE_ID_DISPLAY => crate::service_images::DISPLAY_SERVICE_ELF,
        SERVICE_ID_LOGGING => crate::service_images::RUNTIME_LOG_SERVICE_ELF,
        SERVICE_ID_UPDATE => crate::service_images::UPDATE_SERVICE_ELF,
        SERVICE_ID_RECOVERY => crate::service_images::RECOVERY_SERVICE_ELF,
        _ => return Err(STATUS_NOT_SUPPORTED),
    };
    let arg = if named {
        Some(duplicate_endpoint_arg(
            pid,
            arg_handle,
            Rights::SEND.union(Rights::CALL),
        )?)
    } else {
        None
    };
    let stack_pages = match service_id {
        SERVICE_ID_ACCOUNTS => 32,
        SERVICE_ID_SETTINGS => 256,
        SERVICE_ID_PACKAGE => 96,
        SERVICE_ID_DISPLAY => 32,
        SERVICE_ID_LOGGING | SERVICE_ID_UPDATE | SERVICE_ID_RECOVERY => 64,
        _ => 16,
    };
    let child_pid = crate::user_sched::spawn_service_with_stack(image, pid, stack_pages)
        .map_err(spawn_error_status)?;
    if (service_id == SERVICE_ID_AUDIO && crate::hardware::grant_audio_device(child_pid).is_err())
        || (service_id == SERVICE_ID_NETWORK
            && crate::hardware::grant_network_device(child_pid).is_err())
    {
        cleanup_child_endpoint(child_pid, None);
        return Err(STATUS_STATE);
    }
    if let Some(arg) = arg
        && capability::install(child_pid, arg.object_type, arg.object_id, arg.rights).is_err()
    {
        cleanup_child_endpoint(child_pid, None);
        return Err(STATUS_STATE);
    }
    let endpoint_id = match install_receive_endpoint(child_pid) {
        Ok(endpoint_id) => endpoint_id,
        Err(status) => {
            cleanup_child_endpoint(child_pid, None);
            return Err(status);
        }
    };
    if service_id == SERVICE_ID_ACCOUNTS
        && capability::install(
            child_pid,
            ObjectType::IdentityAuthority,
            1,
            Rights::IDENTITY_BIND,
        )
        .is_err()
    {
        cleanup_child_endpoint(child_pid, Some(endpoint_id));
        return Err(STATUS_STATE);
    }
    if service_id == SERVICE_ID_DISPLAY
        && (crate::display_service::grant_owner(child_pid).is_err()
            || crate::drivers::keyboard::set_input_owner(child_pid).is_err()
            || crate::drivers::mouse::set_input_owner(child_pid).is_err())
    {
        let _ = crate::display_service::release_owner(child_pid);
        let _ = crate::drivers::keyboard::release_input_owner(child_pid);
        let _ = crate::drivers::mouse::release_input_owner(child_pid);
        cleanup_child_endpoint(child_pid, Some(endpoint_id));
        return Err(STATUS_STATE);
    }
    match grant_parent_endpoint(pid, endpoint_id) {
        Ok(handle) => Ok((child_pid, handle)),
        Err(status) => {
            if service_id == SERVICE_ID_DISPLAY {
                let _ = crate::display_service::release_owner(child_pid);
                let _ = crate::drivers::keyboard::release_input_owner(child_pid);
                let _ = crate::drivers::mouse::release_input_owner(child_pid);
            }
            cleanup_child_endpoint(child_pid, Some(endpoint_id));
            Err(status)
        }
    }
}

fn start_registry_client(
    pid: u64,
    arg_handle: u64,
    image: &[u8],
    stack_pages: usize,
) -> Result<u64, i32> {
    let arg = duplicate_endpoint_arg(pid, arg_handle, Rights::SEND.union(Rights::CALL))?;
    let child_pid = crate::user_sched::spawn_app_with_stack(image, pid, stack_pages)
        .map_err(spawn_error_status)?;
    if capability::install(child_pid, arg.object_type, arg.object_id, arg.rights).is_err() {
        cleanup_child_endpoint(child_pid, None);
        return Err(STATUS_STATE);
    }
    Ok(child_pid)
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

                // The trusted storage service owns nested GPT/FAT/NovaFS
                // parsers that keep sector and CRC buffers live on the stack
                // during writable mutations. Sampled stack high-water reached
                // 51,600 B with a 16-page stack (13.9 KiB headroom), so it
                // receives 20 pages (80 KiB) to keep about 30 KiB of margin
                // against unsampled frames. Ordinary processes keep the
                // 16 KiB default.
                const STORAGE_SERVICE_STACK_PAGES: usize = 20;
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
                    Rights::BLOCK_READ
                        .union(Rights::BLOCK_INFO)
                        .union(Rights::BLOCK_WRITE),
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

                let image = verified_image(req.service_id, crate::service_images::STARTUP_ELF)?;
                let child_pid =
                    crate::user_sched::spawn_service(image, pid).map_err(spawn_error_status)?;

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

                log_signed_spawn(req.service_id, child_pid);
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
                // The session may receive one service endpoint as its first
                // handle (for example the display service endpoint). With no
                // argument handle, the original single screen path is kept.
                let transferred = if req.arg_handle != 0 {
                    let capability = capability::duplicate_subset(
                        pid,
                        nova_security::Handle::from_raw(req.arg_handle),
                        Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER),
                    )
                    .map_err(capability::error_status)?;
                    if capability.object_type != ObjectType::Endpoint {
                        return Err(STATUS_WRONG_TYPE);
                    }
                    Some(capability)
                } else {
                    None
                };

                let child_pid =
                    crate::user_sched::spawn_service(crate::service_images::SESSION_ELF, pid)
                        .map_err(spawn_error_status)?;

                if let Some(capability) = transferred
                    && capability::install(
                        child_pid,
                        capability.object_type,
                        capability.object_id,
                        capability.rights,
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

                let image = verified_image(req.service_id, crate::terminal_image::TERMINAL_ELF)?;
                let child_pid =
                    crate::user_sched::spawn_app(image, pid).map_err(spawn_error_status)?;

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

                log_signed_spawn(req.service_id, child_pid);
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
            SERVICE_ID_SERVICE_MANAGER => {
                let storage_arg = duplicate_endpoint_arg(
                    pid,
                    req.arg_handle,
                    Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER),
                )?;
                let child_pid = crate::user_sched::spawn_service_with_stack(
                    crate::service_images::SERVICE_MANAGER_ELF,
                    pid,
                    24,
                )
                .map_err(spawn_error_status)?;
                if capability::install(
                    child_pid,
                    ObjectType::ServiceControl,
                    1,
                    Rights::SERVICE_START,
                )
                .is_err()
                    || capability::install(
                        child_pid,
                        storage_arg.object_type,
                        storage_arg.object_id,
                        storage_arg.rights,
                    )
                    .is_err()
                {
                    cleanup_child_endpoint(child_pid, None);
                    return Err(STATUS_STATE);
                }
                let endpoint_id = match install_receive_endpoint(child_pid) {
                    Ok(endpoint_id) => endpoint_id,
                    Err(status) => {
                        cleanup_child_endpoint(child_pid, None);
                        return Err(status);
                    }
                };
                let parent_handle = match grant_parent_endpoint(pid, endpoint_id) {
                    Ok(handle) => handle,
                    Err(status) => {
                        cleanup_child_endpoint(child_pid, Some(endpoint_id));
                        return Err(status);
                    }
                };
                unsafe {
                    crate::serial::write_string("[SVC-MGR] Launching native service manager, PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }
                response.pid = child_pid;
                response.endpoint_handle = parent_handle;
                Ok(())
            }
            SERVICE_ID_DEVICE_MANAGER
            | SERVICE_ID_SETTINGS
            | SERVICE_ID_ACCOUNTS
            | SERVICE_ID_PACKAGE
            | SERVICE_ID_AUDIO
            | SERVICE_ID_NETWORK
            | SERVICE_ID_DISPLAY
            | SERVICE_ID_LOGGING
            | SERVICE_ID_UPDATE
            | SERVICE_ID_RECOVERY => {
                let named = matches!(
                    req.service_id,
                    SERVICE_ID_SETTINGS
                        | SERVICE_ID_ACCOUNTS
                        | SERVICE_ID_PACKAGE
                        | SERVICE_ID_AUDIO
                        | SERVICE_ID_LOGGING
                        | SERVICE_ID_UPDATE
                        | SERVICE_ID_RECOVERY
                );
                let (child_pid, parent_handle) =
                    start_optional_service(pid, req.service_id, req.arg_handle, named)?;
                unsafe {
                    crate::serial::write_string("[SVC-MGR] Launching managed service ");
                    crate::write_number(u64::from(req.service_id));
                    crate::serial::write_string(", PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }
                response.pid = child_pid;
                response.endpoint_handle = parent_handle;
                Ok(())
            }
            SERVICE_ID_SETUP => {
                let arg =
                    duplicate_endpoint_arg(pid, req.arg_handle, Rights::SEND.union(Rights::CALL))?;
                let image =
                    verified_image(req.service_id, crate::service_images::SETUP_SERVICE_ELF)?;
                let child_pid = crate::user_sched::spawn_service_with_stack(image, pid, 32)
                    .map_err(spawn_error_status)?;
                if capability::install(child_pid, arg.object_type, arg.object_id, arg.rights)
                    .is_err()
                {
                    cleanup_child_endpoint(child_pid, None);
                    return Err(STATUS_STATE);
                }
                if crate::display_service::grant_owner(child_pid).is_err()
                    || crate::drivers::keyboard::set_input_owner(child_pid).is_err()
                    || crate::drivers::mouse::set_input_owner(child_pid).is_err()
                {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::drivers::keyboard::release_input_owner(child_pid);
                    let _ = crate::drivers::mouse::release_input_owner(child_pid);
                    cleanup_child_endpoint(child_pid, None);
                    return Err(STATUS_STATE);
                }
                log_signed_spawn(req.service_id, child_pid);
                unsafe {
                    crate::serial::write_string("[SVC] Launching trusted setup service PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }
                response.pid = child_pid;
                response.endpoint_handle = 0;
                Ok(())
            }
            SERVICE_ID_INSTALLER => {
                if req.arg_handle != 0 {
                    return Err(STATUS_INVALID_ARGUMENT);
                }
                // Installer mode requires both a writable target (primary
                // master) and a read-only source payload disk (primary slave).
                // Return NO_DEVICE before creating a process when either is
                // absent so ordinary boot can continue safely.
                if ata::block_info_for(ata::ATA_MASTER).is_err()
                    || ata::block_info_for(ata::ATA_SLAVE).is_err()
                {
                    return Err(STATUS_NO_DEVICE);
                }
                let image =
                    verified_image(req.service_id, crate::service_images::INSTALLER_SERVICE_ELF)?;
                let child_pid = crate::user_sched::spawn_service_with_stack(image, pid, 48)
                    .map_err(spawn_error_status)?;
                // Deterministic installer handle order:
                // slot 0 (0x0001_0001): writable target disk
                // slot 1 (0x0001_0002): read-only source payload disk
                if capability::install(
                    child_pid,
                    ObjectType::BlockDevice,
                    BLOCK_DEVICE_ATA,
                    Rights::BLOCK_READ
                        .union(Rights::BLOCK_INFO)
                        .union(Rights::BLOCK_WRITE),
                )
                .is_err()
                    || capability::install(
                        child_pid,
                        ObjectType::BlockDevice,
                        BLOCK_DEVICE_ATA_SECONDARY,
                        Rights::BLOCK_READ.union(Rights::BLOCK_INFO),
                    )
                    .is_err()
                {
                    cleanup_child_endpoint(child_pid, None);
                    return Err(STATUS_STATE);
                }
                if crate::display_service::grant_owner(child_pid).is_err()
                    || crate::drivers::keyboard::set_input_owner(child_pid).is_err()
                    || crate::drivers::mouse::set_input_owner(child_pid).is_err()
                {
                    let _ = crate::display_service::release_owner(child_pid);
                    let _ = crate::drivers::keyboard::release_input_owner(child_pid);
                    let _ = crate::drivers::mouse::release_input_owner(child_pid);
                    cleanup_child_endpoint(child_pid, None);
                    return Err(STATUS_STATE);
                }
                log_signed_spawn(req.service_id, child_pid);
                unsafe {
                    crate::serial::write_string("[SVC] Launching trusted installer service PID ");
                    crate::write_number(child_pid);
                    crate::serial::write_line(".");
                }
                response.pid = child_pid;
                response.endpoint_handle = 0;
                Ok(())
            }
            SERVICE_ID_WINDOW_TEST
            | SERVICE_ID_FILES
            | SERVICE_ID_SYSTEM_MONITOR
            | SERVICE_ID_PACKAGE_MANAGER
            | SERVICE_ID_HELP
            | SERVICE_ID_SETTINGS_APP => {
                let image = match req.service_id {
                    SERVICE_ID_WINDOW_TEST => crate::service_images::WINDOW_TEST_ELF,
                    SERVICE_ID_FILES => crate::service_images::FILES_APP_ELF,
                    SERVICE_ID_SYSTEM_MONITOR => crate::service_images::SYSTEM_MONITOR_APP_ELF,
                    SERVICE_ID_PACKAGE_MANAGER => crate::service_images::PACKAGE_MANAGER_APP_ELF,
                    SERVICE_ID_HELP => crate::service_images::HELP_APP_ELF,
                    _ => crate::service_images::SETTINGS_APP_ELF,
                };
                let image = verified_image(req.service_id, image)?;
                let stack_pages = 32;
                let child_pid = start_registry_client(pid, req.arg_handle, image, stack_pages)?;
                log_signed_spawn(req.service_id, child_pid);
                unsafe {
                    crate::serial::write_string("[SVC] Launching client application ");
                    crate::write_number(u64::from(req.service_id));
                    crate::serial::write_string(", PID ");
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
            #[cfg(any(feature = "storage-probe-test", feature = "storage-write-test"))]
            SERVICE_ID_STORAGE_PROBE => {
                // The writable diagnostic fixture also passes its storage
                // endpoint as the argument when it starts the real accounts
                // service, so it needs the transferable subset only in that
                // diagnostic build. Production probe builds keep the
                // non-transferable SEND/CALL handle.
                #[cfg(feature = "storage-write-test")]
                let requested_rights = Rights::SEND.union(Rights::CALL).union(Rights::TRANSFER);
                #[cfg(not(feature = "storage-write-test"))]
                let requested_rights = Rights::SEND.union(Rights::CALL);
                let transferred = capability::duplicate_subset(
                    pid,
                    nova_security::Handle::from_raw(req.arg_handle),
                    requested_rights,
                )
                .map_err(capability::error_status)?;

                if transferred.object_type != ObjectType::Endpoint {
                    return Err(STATUS_WRONG_TYPE);
                }

                #[cfg(feature = "storage-write-test")]
                let image = crate::service_images::STORAGE_WRITE_PROBE_ELF;
                #[cfg(not(feature = "storage-write-test"))]
                let image = crate::service_images::STORAGE_PROBE_ELF;
                let child_pid = crate::user_sched::spawn_service_with_stack(image, pid, 32)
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

                // The writable identity fixture is the only probe that may
                // bind user principals. It receives a non-transferable
                // IdentityAuthority handle in slot 1 (0x0001_0002) for the
                // runtime authorization tests. Production builds embed no
                // probe.
                #[cfg(feature = "storage-write-test")]
                if capability::install(
                    child_pid,
                    ObjectType::IdentityAuthority,
                    1,
                    Rights::IDENTITY_BIND,
                )
                .is_err()
                {
                    let _ = crate::user_sched::terminate_unstarted_service(child_pid);
                    return Err(STATUS_STATE);
                }

                // The writable diagnostic fixture also receives a test-only
                // service-control capability so it can start the real accounts
                // service and exercise its caller-authorization handlers in
                // QEMU. Production builds embed no probe.
                #[cfg(feature = "storage-write-test")]
                if capability::install(
                    child_pid,
                    ObjectType::ServiceControl,
                    1,
                    Rights::SERVICE_START,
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
            // Test-only helper for the storage-write probe's queued-IPC
            // revocation regression. It receives the caller's send/call
            // endpoint in slot 0 and a non-transferable IdentityAuthority
            // handle in slot 1 so it can bind itself as a user before it
            // blocks in a call. Production kernels reject this identifier.
            #[cfg(feature = "storage-write-test")]
            SERVICE_ID_IPC_QUEUE_PROBE => {
                let arg =
                    duplicate_endpoint_arg(pid, req.arg_handle, Rights::SEND.union(Rights::CALL))?;
                let child_pid = crate::user_sched::spawn_service_with_stack(
                    crate::service_images::IPC_QUEUE_PROBE_ELF,
                    pid,
                    16,
                )
                .map_err(spawn_error_status)?;
                if capability::install(child_pid, arg.object_type, arg.object_id, arg.rights)
                    .is_err()
                    || capability::install(
                        child_pid,
                        ObjectType::IdentityAuthority,
                        1,
                        Rights::IDENTITY_BIND,
                    )
                    .is_err()
                {
                    cleanup_child_endpoint(child_pid, None);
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
