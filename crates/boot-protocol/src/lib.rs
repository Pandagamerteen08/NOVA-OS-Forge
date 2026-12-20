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

/// Limine executable-file request identifier.
///
/// The protocol keeps the historical kernel-file identifier for this request;
/// the response names the file Limine loaded as the kernel.
pub const EXECUTABLE_FILE_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0xad97_e90e_83f1_ed67,
    0x31eb_5d1c_5ff2_3b69,
];

/// Limine UUID value used in file metadata.
#[repr(C)]
pub struct LimineUuid {
    pub a: u32,
    pub b: u16,
    pub c: u16,
    pub d: [u8; 8],
}

/// Limine file description returned for the loaded executable.
///
/// Only `path` is read by NOVA; the remaining fields keep the protocol layout
/// exact so the pointer offsets are correct.
#[repr(C)]
pub struct ExecutableFile {
    pub revision: u64,
    pub address: *mut c_void,
    pub size: u64,
    pub path: *const u8,
    pub cmdline: *const u8,
    pub media_type: u32,
    pub unused: u32,
    pub tftp_ipv4: [u8; 4],
    pub tftp_port: u32,
    pub partition_index: u32,
    pub mbr_disk_id: u32,
    pub gpt_disk_uuid: LimineUuid,
    pub gpt_part_uuid: LimineUuid,
    pub part_uuid: LimineUuid,
}

/// Executable-file response.
#[repr(C)]
pub struct ExecutableFileResponse {
    pub revision: u64,
    pub kernel_file: *const ExecutableFile,
}

/// Executable-file request.
#[repr(C)]
pub struct ExecutableFileRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut ExecutableFileResponse,
}

impl ExecutableFileRequest {
    pub const fn new() -> Self {
        Self {
            id: EXECUTABLE_FILE_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for ExecutableFileRequest {
    fn default() -> Self {
        Self::new()
    }
}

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

// ============================================================
// MEMORY MAP
// ============================================================

/// Memory map request identifier.
pub const MEMMAP_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0x67cf_3d9d_378a_806f,
    0xe304_acdf_c50c_3c62,
];

/// Memory map entry type: usable RAM.
pub const MEMMAP_USABLE: u64 = 0;

/// Memory map entry type: reserved.
pub const MEMMAP_RESERVED: u64 = 1;

/// Memory map entry type: ACPI reclaimable.
pub const MEMMAP_ACPI_RECLAIMABLE: u64 = 2;

/// Memory map entry type: ACPI non-volatile storage.
pub const MEMMAP_ACPI_NVS: u64 = 3;

/// Memory map entry type: bad memory.
pub const MEMMAP_BAD_MEMORY: u64 = 4;

/// Memory map entry type: bootloader reclaimable.
pub const MEMMAP_BOOTLOADER_RECLAIMABLE: u64 = 5;

/// Memory map entry type: executable and loaded modules.
pub const MEMMAP_EXECUTABLE_AND_MODULES: u64 = 6;

/// Memory map entry type: framebuffer.
pub const MEMMAP_FRAMEBUFFER: u64 = 7;

/// Memory map entry type: reserved but mapped by the HHDM.
///
/// This type requires Limine base revision 4 or later. NOVA requests 6.
pub const MEMMAP_RESERVED_MAPPED: u64 = 8;

/// One Limine memory map entry.
///
/// The layout matches `struct limine_memmap_entry` from the Limine protocol
/// exactly: three 64-bit fields, 24 bytes, no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryMapEntry {
    /// First physical address of the region.
    pub base: u64,
    /// Size of the region in bytes.
    pub length: u64,
    /// Region type, one of the `MEMMAP_*` constants.
    pub entry_type: u64,
}

/// Limine memory map response.
#[repr(C)]
pub struct MemoryMapResponse {
    pub revision: u64,
    pub entry_count: u64,
    pub entries: *mut *mut MemoryMapEntry,
}

/// Limine memory map request.
#[repr(C)]
pub struct MemoryMapRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut MemoryMapResponse,
}

impl MemoryMapRequest {
    pub const fn new() -> Self {
        Self {
            id: MEMMAP_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for MemoryMapRequest {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================
// HIGHER-HALF DIRECT MAP (HHDM)
// ============================================================

/// HHDM request identifier.
pub const HHDM_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0x48dc_f1cb_8ad2_b852,
    0x6398_4e95_9a98_244b,
];

/// Limine HHDM response.
///
/// The offset is a virtual address. For every physical address that the
/// direct map covers, `offset + physical_address` is its virtual address.
#[repr(C)]
pub struct HhdmResponse {
    pub revision: u64,
    pub offset: u64,
}

/// Limine HHDM request.
#[repr(C)]
pub struct HhdmRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut HhdmResponse,
}

impl HhdmRequest {
    pub const fn new() -> Self {
        Self {
            id: HHDM_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for HhdmRequest {
    fn default() -> Self {
        Self::new()
    }
}

// ============================================================
// ACPI RSDP
// ============================================================

/// RSDP request identifier.
pub const RSDP_REQUEST_ID: [u64; 4] = [
    COMMON_MAGIC[0],
    COMMON_MAGIC[1],
    0xc5e7_7b6b_397e_7b43,
    0x2763_7845_accd_cf3c,
];

/// Limine RSDP response.
///
/// For base revision 6, the address is the HHDM virtual address of the RSDP.
/// The kernel converts it back to a physical address with the HHDM offset.
#[repr(C)]
pub struct RsdpResponse {
    pub revision: u64,
    pub address: u64,
}

/// Limine RSDP request.
#[repr(C)]
pub struct RsdpRequest {
    pub id: [u64; 4],
    pub revision: u64,
    pub response: *mut RsdpResponse,
}

impl RsdpRequest {
    pub const fn new() -> Self {
        Self {
            id: RSDP_REQUEST_ID,
            revision: 0,
            response: core::ptr::null_mut(),
        }
    }
}

impl Default for RsdpRequest {
    fn default() -> Self {
        Self::new()
    }
}
