//! Kernel-owned bounded full-screen display surface.
//!
//! The service keeps the single validated [`Display`] created during boot and
//! exposes only geometry and bounded rectangle presentation to the one ring-3
//! client that the kernel explicitly grants ownership to. User code never
//! receives the framebuffer address, pitch, channel masks or device access.
//! The owner is kernel state: it is granted only by the controlled launch path
//! and released when that process exits or faults. A future compositor can
//! reuse the same surface boundary with multiple kernel-owned surface records.

use core::cell::UnsafeCell;

use nova_graphics::Display;
use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_PERMISSION, ERROR_STATE, SURFACE_FORMAT_XRGB8888,
    SurfaceInfo,
};

/// Largest rectangle (in pixels) accepted by one present call.
pub const MAX_PRESENT_PIXELS: usize = 16_384;

/// Kernel-owned display and single surface owner.
struct SurfaceState {
    /// Boot-validated display, or `None` before initialization.
    display: Option<Display>,
    /// PID that owns the full-screen surface, or zero when unowned.
    owner_pid: u64,
}

struct DisplayCell(UnsafeCell<SurfaceState>);

// Safety: the single-core kernel accesses the display only from boot code with
// interrupts disabled or from a syscall handler, which runs with IF clear. The
// keyboard and timer interrupt handlers never touch the display.
unsafe impl Sync for DisplayCell {}

static DISPLAY: DisplayCell = DisplayCell(UnsafeCell::new(SurfaceState {
    display: None,
    owner_pid: 0,
}));

/// Stores the boot-validated display for syscall clients.
///
/// The surface starts unowned. Only the kernel launch path can grant it.
pub fn initialize(display: Display) {
    // Safety: boot owns the cell before any user task exists.
    unsafe {
        *DISPLAY.0.get() = SurfaceState {
            display: Some(display),
            owner_pid: 0,
        };
    }
}

/// Returns the PID that owns the surface, or zero.
pub fn owner_pid() -> u64 {
    // Safety: syscall handlers run with interrupts disabled and boot code has
    // finished writing the cell.
    unsafe { (*DISPLAY.0.get()).owner_pid }
}

/// Grants surface ownership to one kernel-selected process.
///
/// This is called only by the controlled Terminal launch path. A second
/// process cannot take ownership from a live owner, and no syscall can change
/// the owner.
pub fn grant_owner(pid: u64) -> Result<(), u64> {
    if pid == 0 {
        return Err(ERROR_ARGUMENT);
    }

    // Safety: this single-core path runs with interrupts disabled.
    unsafe {
        let state = &mut *DISPLAY.0.get();

        if state.display.is_none() {
            return Err(ERROR_STATE);
        }

        if state.owner_pid == pid {
            return Ok(());
        }

        if state.owner_pid != 0 {
            return Err(ERROR_PERMISSION);
        }

        state.owner_pid = pid;
    }

    unsafe {
        crate::serial::write_string("[DISPLAY] Surface owner granted to PID ");
        crate::write_number(pid);
        crate::serial::write_line(".");
    }

    Ok(())
}

/// Releases surface ownership when the owning process exits or faults.
///
/// Returns true when no owner remains after the call. Releasing an unowned
/// surface or another PID's surface leaves the owner unchanged.
pub fn release_owner(pid: u64) -> bool {
    if pid == 0 {
        return owner_pid() == 0;
    }

    let (released, changed) = unsafe {
        let state = &mut *DISPLAY.0.get();

        if state.owner_pid == pid {
            state.owner_pid = 0;
            (true, true)
        } else {
            (state.owner_pid == 0, false)
        }
    };

    if changed {
        unsafe {
            crate::serial::write_string("[DISPLAY] Surface ownership released for PID ");
            crate::write_number(pid);
            crate::serial::write_line(".");
        }
    }

    released
}

/// Returns the read-only surface geometry without checking ownership.
fn geometry() -> Result<SurfaceInfo, u64> {
    // Safety: syscall handlers run with interrupts disabled and boot code has
    // finished writing the cell.
    unsafe {
        let Some(display) = (*DISPLAY.0.get()).display.as_ref() else {
            return Err(ERROR_STATE);
        };
        let info = display.info();

        if info.width > u32::MAX as usize || info.height > u32::MAX as usize {
            return Err(ERROR_STATE);
        }

        Ok(SurfaceInfo {
            width: info.width as u32,
            height: info.height as u32,
            format: SURFACE_FORMAT_XRGB8888,
            bytes_per_pixel: 4,
            max_present_pixels: MAX_PRESENT_PIXELS as u32,
            reserved: [0; 3],
        })
    }
}

/// Requires the calling process to own the kernel surface.
pub fn require_owner(pid: u64) -> Result<(), u64> {
    if geometry().is_err() {
        return Err(ERROR_STATE);
    }

    if pid == 0 || owner_pid() != pid {
        return Err(ERROR_PERMISSION);
    }

    Ok(())
}

/// Returns the read-only surface geometry for the owning client.
pub fn info(owner: u64) -> Result<SurfaceInfo, u64> {
    let info = geometry()?;
    require_owner(owner)?;
    Ok(info)
}

/// Validates a rectangle against the live display without checking ownership.
///
/// Syscall argument validation uses this before the ownership check so an
/// unauthorized caller still gets a safe argument or fault error and never
/// reaches the presentation path.
pub fn validate_rect(x: u32, y: u32, width: u32, height: u32) -> Result<usize, u64> {
    let geometry = geometry()?;
    let count = (width as u64)
        .checked_mul(height as u64)
        .ok_or(ERROR_ARGUMENT)?;

    if width == 0
        || height == 0
        || count > MAX_PRESENT_PIXELS as u64
        || u64::from(x) + u64::from(width) > u64::from(geometry.width)
        || u64::from(y) + u64::from(height) > u64::from(geometry.height)
    {
        return Err(ERROR_ARGUMENT);
    }

    usize::try_from(count).map_err(|_| ERROR_ARGUMENT)
}

/// Presents one already-validated XRGB8888 rectangle for the owning process.
pub fn present(
    owner: u64,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    pixels: &[u32],
) -> Result<(), u64> {
    require_owner(owner)?;
    let count = validate_rect(x, y, width, height)?;

    if pixels.len() != count {
        return Err(ERROR_ARGUMENT);
    }

    // Safety: syscall handlers run with interrupts disabled; the cell is only
    // initialized once during boot.
    unsafe {
        let Some(display) = (*DISPLAY.0.get()).display.as_mut() else {
            return Err(ERROR_STATE);
        };

        if !display.present_xrgb8888(
            x as usize,
            y as usize,
            width as usize,
            height as usize,
            pixels,
        ) {
            return Err(ERROR_FAULT);
        }
    }

    Ok(())
}
