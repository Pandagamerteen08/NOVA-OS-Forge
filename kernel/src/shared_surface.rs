//! Bounded kernel shared surfaces for the ring-3 display service.
//!
//! A shared surface is a kernel-owned object holding XRGB8888 frames. It is
//! the only shared-memory object type in the ABI: ordinary IPC stays
//! copy-through and file transfers stay on bounded IPC records. Creating a
//! surface installs a capability handle and maps it writable into the creator.
//! A transferred handle lets the display service map the same frames
//! read-only into its own address space after checking its rights.
//!
//! Frames are allocated from the global physical allocator and are released
//! exactly once when no capability handle and no address-space mapping remain.
//! Process teardown detaches mappings without releasing the surface frames;
//! the shared-surface object releases them when its last reference disappears.

use core::mem::size_of;

use nova_security::{Handle, ObjectType, Rights};
use nova_syscall::{
    SHARED_SURFACE_MAP_WRITABLE, SHARED_SURFACE_MAX_HEIGHT, SHARED_SURFACE_MAX_WIDTH,
    SHARED_SURFACE_MIN_HEIGHT, SHARED_SURFACE_MIN_WIDTH, STATUS_BUSY, STATUS_INVALID_ARGUMENT,
    STATUS_NOT_FOUND, STATUS_OK, STATUS_PERMISSION, STATUS_STATE, SharedSurfaceCreateRequest,
    SharedSurfaceCreateResponse, SharedSurfaceInfoRequest, SharedSurfaceInfoResponse,
    SharedSurfaceMapRequest, SharedSurfaceMapResponse, SharedSurfaceUnmapRequest,
    SharedSurfaceUnmapResponse,
};

use crate::arch::x86_64::process::{PAGE_BYTES, SpaceError, allocate_frame, release_frame};

/// Maximum live graphics shared surfaces.
pub const MAX_SHARED_SURFACES: usize = 16;

/// Maximum pages in one shared surface (1280 x 768 XRGB8888 = 960 pages).
pub const MAX_SURFACE_FRAMES: usize = 960;

/// Maximum pixel byte length of one shared surface.
pub const MAX_SURFACE_BYTES: usize =
    SHARED_SURFACE_MAX_WIDTH as usize * SHARED_SURFACE_MAX_HEIGHT as usize * 4;

/// One kernel shared-surface object.
struct SharedSurface {
    live: bool,
    width: u32,
    height: u32,
    byte_len: u32,
    page_count: u32,
    map_count: u32,
    frames: [u64; MAX_SURFACE_FRAMES],
}

impl SharedSurface {
    const EMPTY: Self = Self {
        live: false,
        width: 0,
        height: 0,
        byte_len: 0,
        page_count: 0,
        map_count: 0,
        frames: [0; MAX_SURFACE_FRAMES],
    };
}

static mut SURFACES: [SharedSurface; MAX_SHARED_SURFACES] =
    [SharedSurface::EMPTY; MAX_SHARED_SURFACES];

fn surfaces() -> *mut [SharedSurface; MAX_SHARED_SURFACES] {
    core::ptr::addr_of_mut!(SURFACES)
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

/// Returns the physical frame for one page of a live shared surface.
pub fn frame_for(surface_id: u32, page_index: usize) -> Option<u64> {
    let index = surface_id.checked_sub(1)? as usize;
    if index >= MAX_SHARED_SURFACES || page_index >= MAX_SURFACE_FRAMES {
        return None;
    }
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let surface = &(*surfaces())[index];
        if !surface.live || page_index >= surface.page_count as usize {
            None
        } else {
            Some(surface.frames[page_index])
        }
    }
}

/// Decrements the mapping reference count for one surface.
pub fn release_mapping(surface_id: u32) {
    let index = surface_id.wrapping_sub(1) as usize;
    if surface_id == 0 || index >= MAX_SHARED_SURFACES {
        return;
    }
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let surface = &mut (*surfaces())[index];
        if surface.live {
            surface.map_count = surface.map_count.saturating_sub(1);
        }
    }
    free_unreferenced();
}

/// Frees every surface that has no handle and no mapping.
pub fn free_unreferenced() {
    for index in 0..MAX_SHARED_SURFACES {
        let surface_id = index as u32 + 1;
        // Safety: single-core kernel path with interrupts disabled. The frame
        // release routine only touches the allocator and this dead slot.
        unsafe {
            let surface = &mut (*surfaces())[index];
            if !surface.live || surface.map_count != 0 {
                continue;
            }
            if crate::capability::has_any_handle(ObjectType::SharedSurface, surface_id) {
                continue;
            }
            let page_count = surface.page_count as usize;
            for frame in surface.frames.iter_mut().take(page_count) {
                if *frame != 0 {
                    let owned = *frame;
                    *frame = 0;
                    let _ = release_frame(owned);
                }
            }
            *surface = SharedSurface::EMPTY;
        }
    }
}

/// Creates one zeroed bounded shared surface and returns its object ID.
fn create_object(width: u32, height: u32) -> Result<u32, i32> {
    if !(SHARED_SURFACE_MIN_WIDTH..=SHARED_SURFACE_MAX_WIDTH).contains(&width)
        || !(SHARED_SURFACE_MIN_HEIGHT..=SHARED_SURFACE_MAX_HEIGHT).contains(&height)
    {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let Some(byte_len_u64) = (width as u64)
        .checked_mul(height as u64)
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Err(STATUS_INVALID_ARGUMENT);
    };
    if byte_len_u64 == 0 || byte_len_u64 > MAX_SURFACE_BYTES as u64 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let byte_len = byte_len_u64 as u32;
    let page_count = (byte_len as usize).div_ceil(PAGE_BYTES as usize);
    if page_count == 0 || page_count > MAX_SURFACE_FRAMES {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    let mut slot = None;
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        for index in 0..MAX_SHARED_SURFACES {
            if !(*surfaces())[index].live {
                slot = Some(index);
                break;
            }
        }
    }
    let Some(slot) = slot else {
        return Err(STATUS_BUSY);
    };

    let mut frames = [0u64; MAX_SURFACE_FRAMES];
    for (page_index, frame_slot) in frames.iter_mut().take(page_count).enumerate() {
        match allocate_frame() {
            Ok(frame) => *frame_slot = frame,
            Err(_) => {
                for frame in frames.iter().take(page_index) {
                    let _ = release_frame(*frame);
                }
                return Err(STATUS_STATE);
            }
        }
    }

    // Safety: the slot was free and single-core path owns the table.
    unsafe {
        (*surfaces())[slot] = SharedSurface {
            live: true,
            width,
            height,
            byte_len,
            page_count: page_count as u32,
            map_count: 0,
            frames,
        };
    }
    Ok(slot as u32 + 1)
}

/// Frees a surface object directly when no handle or mapping was installed.
fn discard_unused_object(surface_id: u32) {
    let index = surface_id.wrapping_sub(1) as usize;
    if surface_id == 0 || index >= MAX_SHARED_SURFACES {
        return;
    }
    // Safety: the single-core path owns this newly created, unreferenced slot.
    unsafe {
        let surface = &mut (*surfaces())[index];
        if surface.live && surface.map_count == 0 {
            let page_count = surface.page_count as usize;
            for frame in surface.frames.iter_mut().take(page_count) {
                if *frame != 0 {
                    let owned = *frame;
                    *frame = 0;
                    let _ = release_frame(owned);
                }
            }
            *surface = SharedSurface::EMPTY;
        }
    }
}

fn surface_snapshot(surface_id: u32) -> Option<(u32, u32, u32, u32)> {
    let index = surface_id.checked_sub(1)? as usize;
    if index >= MAX_SHARED_SURFACES {
        return None;
    }
    // Safety: single-core kernel path with interrupts disabled.
    unsafe {
        let surface = &(*surfaces())[index];
        if surface.live {
            Some((
                surface.width,
                surface.height,
                surface.byte_len,
                surface.page_count,
            ))
        } else {
            None
        }
    }
}

fn map_error_status(error: SpaceError) -> i32 {
    match error {
        SpaceError::OutOfMemory | SpaceError::FrameCapacity | SpaceError::TableCapacity => {
            STATUS_BUSY
        }
        SpaceError::AlreadyMapped | SpaceError::NotMapped => STATUS_STATE,
        SpaceError::PermissionDenied => STATUS_PERMISSION,
        _ => STATUS_INVALID_ARGUMENT,
    }
}

/// Handles `SYS_SHARED_SURFACE_CREATE`.
pub fn syscall_create(pid: u64, req: &SharedSurfaceCreateRequest, resp_ptr: u64) -> u64 {
    let mut response = SharedSurfaceCreateResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        handle: 0,
        base_address: 0,
        byte_len: 0,
        stride: 0,
        surface_id: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        if req.flags != 0 || req.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let surface_id = create_object(req.width, req.height)?;
        let Some((width, _height, byte_len, page_count)) = surface_snapshot(surface_id) else {
            discard_unused_object(surface_id);
            return Err(STATUS_STATE);
        };
        let Some(space) = crate::process::space_mut(pid) else {
            discard_unused_object(surface_id);
            return Err(STATUS_STATE);
        };
        let mapped = {
            // Safety: the surface is live and not mutated while this
            // synchronous syscall runs with interrupts disabled. The frame
            // slice borrows the static table only for the mapping call.
            let frames = unsafe {
                let surface = &(*surfaces())[(surface_id - 1) as usize];
                core::slice::from_raw_parts(surface.frames.as_ptr(), page_count as usize)
            };
            match space.map_shared_range(surface_id, frames, byte_len, true) {
                Ok(base) => base,
                Err(error) => {
                    discard_unused_object(surface_id);
                    return Err(map_error_status(error));
                }
            }
        };
        let rights = Rights::SURFACE_MAP
            .union(Rights::SURFACE_READ)
            .union(Rights::SURFACE_WRITE)
            .union(Rights::TRANSFER);
        let handle =
            match crate::capability::install(pid, ObjectType::SharedSurface, surface_id, rights) {
                Ok(handle) => handle,
                Err(error) => {
                    let _ = space.unmap_shared_range(mapped, byte_len);
                    discard_unused_object(surface_id);
                    return Err(crate::capability::error_status(error));
                }
            };
        // Safety: the single-core path owns the live surface object.
        unsafe {
            let surface = &mut (*surfaces())[(surface_id - 1) as usize];
            surface.map_count = 1;
        }
        response.handle = handle.raw();
        response.base_address = mapped;
        response.byte_len = byte_len;
        response.stride = width.checked_mul(4).ok_or(STATUS_INVALID_ARGUMENT)?;
        response.surface_id = surface_id;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_SHARED_SURFACE_INFO`.
pub fn syscall_info(pid: u64, req: &SharedSurfaceInfoRequest, resp_ptr: u64) -> u64 {
    let mut response = SharedSurfaceInfoResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        width: 0,
        height: 0,
        format: 0,
        stride: 0,
        byte_len: 0,
        surface_id: 0,
    };
    let status = (|| -> Result<(), i32> {
        let capability = crate::capability::require(
            pid,
            Handle::from_raw(req.handle),
            ObjectType::SharedSurface,
            Rights::SURFACE_MAP,
        )
        .map_err(crate::capability::error_status)?;
        let Some((width, height, byte_len, _pages)) = surface_snapshot(capability.object_id) else {
            return Err(STATUS_NOT_FOUND);
        };
        response.width = width;
        response.height = height;
        response.format = nova_syscall::SURFACE_FORMAT_XRGB8888;
        response.stride = width.checked_mul(4).ok_or(STATUS_INVALID_ARGUMENT)?;
        response.byte_len = byte_len;
        response.surface_id = capability.object_id;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_SHARED_SURFACE_MAP`.
pub fn syscall_map(pid: u64, req: &SharedSurfaceMapRequest, resp_ptr: u64) -> u64 {
    let mut response = SharedSurfaceMapResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
        base_address: 0,
        byte_len: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        if req.reserved != 0 || req.flags & !SHARED_SURFACE_MAP_WRITABLE != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let writable = req.flags & SHARED_SURFACE_MAP_WRITABLE != 0;
        let required = if writable {
            Rights::SURFACE_MAP
                .union(Rights::SURFACE_READ)
                .union(Rights::SURFACE_WRITE)
        } else {
            Rights::SURFACE_MAP.union(Rights::SURFACE_READ)
        };
        let capability = crate::capability::require(
            pid,
            Handle::from_raw(req.handle),
            ObjectType::SharedSurface,
            required,
        )
        .map_err(crate::capability::error_status)?;
        let Some((_width, _height, byte_len, page_count)) = surface_snapshot(capability.object_id)
        else {
            return Err(STATUS_NOT_FOUND);
        };
        let Some(space) = crate::process::space_mut(pid) else {
            return Err(STATUS_STATE);
        };
        // Safety: the surface is live and not mutated while this synchronous
        // syscall runs with interrupts disabled.
        let frames = unsafe {
            let surface = &(*surfaces())[(capability.object_id - 1) as usize];
            core::slice::from_raw_parts(surface.frames.as_ptr(), page_count as usize)
        };
        let base = space
            .map_shared_range(capability.object_id, frames, byte_len, writable)
            .map_err(map_error_status)?;
        // Safety: the single-core path owns the live surface object.
        unsafe {
            let surface = &mut (*surfaces())[(capability.object_id - 1) as usize];
            surface.map_count = surface.map_count.saturating_add(1);
        }
        response.base_address = base;
        response.byte_len = byte_len;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_SHARED_SURFACE_UNMAP`.
pub fn syscall_unmap(pid: u64, req: &SharedSurfaceUnmapRequest, resp_ptr: u64) -> u64 {
    let mut response = SharedSurfaceUnmapResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_INVALID_ARGUMENT),
    };
    let status = (|| -> Result<(), i32> {
        if req.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let Some(space) = crate::process::space_mut(pid) else {
            return Err(STATUS_STATE);
        };
        let surface_id = space
            .unmap_shared_range(req.base_address, req.byte_len)
            .map_err(map_error_status)?;
        release_mapping(surface_id);
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}
