#![no_std]

//! NOVA OS boot protocol definitions.
//!
//! Initial bootloader: Limine.
//! Architecture: x86-64.
//! Requested base revision: 6.

use core::ffi::c_void;

/// Requested Limine base protocol revision.
pub const LIMINE_BASE_REVISION: u64 = 6;

/// Limine base revision magic values.
pub const BASE_REVISION_MAGIC: [u64; 2] = [0xf956_2b2d_5c95_a6c8, 0x6a7b_3849_4453_6bdc];

/// Beginning of the Limine request region.
pub const REQUESTS_START_MARKER: [u64; 4] = [
    0xf6b8_f4b3_9de7_d1ae,
    0xfab9_1a69_40fc_b9cf,
    0x785c_6ed0_15d3_e316,
    0x181e_920a_7852_b9d9,
];

/// End of the Limine request region.
pub const REQUESTS_END_MARKER: [u64; 2] = [0xadc0_e053_1bb1_0d03, 0x9572_709f_3176_4c62];

/// Common Limine request magic values.
pub const COMMON_MAGIC: [u64; 2] = [0xc7b1_dd30_df4c_8b88, 0x0a82_e883_a194_f07b];

/// Bootloader information request identifier.
pub const BOOTLOADER_INFO_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0xf550_38d8_e2a1_202f,
    0x2794_26fc_f5f5_9740,
];

/// Framebuffer request identifier.
pub const FRAMEBUFFER_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0x9d58_27dc_d881_dd75,
    0xa314_8604_f6fa_b11b,
];

/// Limine RGB framebuffer memory model.
pub const FRAMEBUFFER_RGB: u8 = 1;

/// Limine base revision request.
#[repr(C)]
pub struct BaseRevisionTag {
    pub magic: [u64; 2],
    pub revision: u64,
}

impl BaseRevisionTag {
    pub const fn new(revision: u64) -> Self {
        Self {
            magic: BASE_REVISION_MAGIC,
            revision,
        }
    }
}

/// Bootloader information response.
#[repr(C)]
pub struct BootloaderInfoResponse {
    pub revision: u64,
    pub name: *const u8,
    pub version: *const u8,
}

/// Bootloader information request.
#[repr(C)]
pub struct BootloaderInfoRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut BootloaderInfoResponse,
}

impl BootloaderInfoRequest {
    pub const fn new() -> Self {
        Self {
            id: BOOTLOADER_INFO_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for BootloaderInfoRequest {
    fn default() -> Self {
        Self::new()
    }
}

/// Limine video mode information.
#[repr(C)]
pub struct VideoMode {
    pub pitch: u64,
    pub width: u64,
    pub height: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
}

/// Limine framebuffer information.
#[repr(C)]
pub struct LimineFramebuffer {
    pub address: *mut c_void,
    pub width: u64,
    pub height: u64,
    pub pitch: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
    pub unused: [u8; 7],
    pub edid_size: u64,
    pub edid: *mut c_void,
    pub mode_count: u64,
    pub modes: *mut *mut VideoMode,
    pub upright_rotation: u64,
}

/// Limine framebuffer response.
#[repr(C)]
pub struct FramebufferResponse {
    pub revision: u64,
    pub framebuffer_count: u64,
    pub framebuffers: *mut *mut LimineFramebuffer,
}

/// Limine framebuffer request.
#[repr(C)]
pub struct FramebufferRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut FramebufferResponse,
}

impl FramebufferRequest {
    pub const fn new() -> Self {
        Self {
            id: FRAMEBUFFER_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for FramebufferRequest {
    fn default() -> Self {
        Self::new()
    }
}
