//! ACPI shutdown and restart, exposed through the bounded power syscall.
//!
//! Power actions require the kernel-granted `ServiceControl` capability so an
//! ordinary application cannot halt the machine. QUERY is read-only and may be
//! called by any active ring-3 process. The implementation uses the validated
//! FADT PM1a control block when present and QEMU's conventional shutdown and
//! reset ports as a bounded fallback.

use core::arch::asm;
use core::mem::size_of;

use nova_security::{Handle, ObjectType, Rights};
use nova_syscall::{
    POWER_ACTION_QUERY, POWER_ACTION_RESTART, POWER_ACTION_SHUTDOWN, POWER_FLAG_RESTART_SUPPORTED,
    POWER_FLAG_SHUTDOWN_SUPPORTED, PowerRequest, PowerResponse, STATUS_INVALID_ARGUMENT,
    STATUS_NOT_SUPPORTED, STATUS_OK,
};

use crate::capability;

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

/// Writes one word to an I/O port.
///
/// # Safety
///
/// The caller must select a port that accepts a 16-bit write.
unsafe fn outw(port: u16, value: u16) {
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") value, options(nostack));
    }
}

/// Writes one byte to an I/O port.
///
/// # Safety
///
/// The caller must select a port that accepts an 8-bit write.
unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nostack));
    }
}

fn io_delay() {
    for _ in 0..800 {
        core::hint::spin_loop();
    }
}

/// Attempts an ACPI S5 shutdown. Returns false when no port accepted it.
fn try_shutdown() -> bool {
    let port = crate::arch::x86_64::acpi::pm1a_control_port().unwrap_or(0x604);
    // Safety: port 0x604 is the QEMU PIIX4 PM1a control block and the FADT
    // port is the validated ACPI PM1a control block. SLP_TYP=0 with SLP_EN=1
    // requests S5 on the supported QEMU profile.
    unsafe {
        outw(port, 0x2000);
    }
    io_delay();
    false
}

/// Attempts an on-board reset through the QEMU/PCI reset control port.
fn try_restart() -> bool {
    // Safety: port 0xCF9 is the conventional PCI reset control register on the
    // supported QEMU/x86 profile; writing 0x06 selects a full reset.
    unsafe {
        outb(0xcf9, 0x06);
    }
    io_delay();
    // Safety: the 8042 keyboard-controller pulse-reset fallback is used only
    // when the PCI reset did not take effect.
    unsafe {
        outb(0x64, 0xfe);
    }
    io_delay();
    false
}

/// Handles `SYS_POWER`.
pub fn syscall_power(pid: u64, req: &PowerRequest, resp_ptr: u64) -> u64 {
    let mut response = PowerResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        supported_flags: POWER_FLAG_SHUTDOWN_SUPPORTED | POWER_FLAG_RESTART_SUPPORTED,
        action: req.action,
    };
    let status = (|| -> Result<(), i32> {
        if req.flags != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        match req.action {
            POWER_ACTION_QUERY => Ok(()),
            POWER_ACTION_SHUTDOWN | POWER_ACTION_RESTART => {
                capability::require(
                    pid,
                    Handle::from_raw(req.control_handle),
                    ObjectType::ServiceControl,
                    Rights::SERVICE_START,
                )
                .map_err(capability::error_status)?;
                let initiated = if req.action == POWER_ACTION_SHUTDOWN {
                    try_shutdown()
                } else {
                    try_restart()
                };
                if initiated {
                    Ok(())
                } else {
                    Err(STATUS_NOT_SUPPORTED)
                }
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        }
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}
