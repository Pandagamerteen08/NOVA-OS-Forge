//! Native NOVA installer service (ring-3, freestanding).
//!
//! Handles supplied by the kernel installer launch:
//! - `0x0001_0001`: target block device (read/write capability)
//! - `0x0001_0002`: source block device (read-only capability)
//! - `0x0001_0003`: service endpoint (reserved)
//!
//! The source disk is a GPT disk whose first partition is FAT32 with the
//! install payload (`/EFI/BOOT/BOOTX64.EFI`, `/boot/limine/limine.conf`,
//! `/boot/limine/nova-kernel`, and optional `/system/*` files). The installer
//! validates the source Limine configuration and kernel, then writes a
//! generated two-entry Limine A/B configuration (`default_entry: 1`) plus two
//! separate kernel files (`/boot/limine/nova-kernel` and
//! `/boot/limine/nova-kernel-b`) to the target ESP. The target is a
//! disposable disk. No disk is written until the operator confirms with
//! Enter; Escape cancels. All payload copies use bounded 4 KiB streaming;
//! NovaFS remains the bounded 16 MiB model with its documented 128 KiB file
//! limit.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::{MaybeUninit, size_of};
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use nova_installer::layout::{
    ALIGNMENT_SECTORS, LayoutPlan, LayoutRequest, MIN_DATA_MIB, MIN_ESP_MIB, MIN_RECOVERY_MIB,
    MIN_SYSTEM_MIB, guided_layout,
};
use nova_installer::stream::{FatStreamSource, OverlayStreamSource, StreamInstallFile};
use nova_installer::{InstallEngineError, InstallReport, install_to_disk_streaming};
use nova_storage::{BlockDevice, Geometry, WritableBlockDevice};
use nova_syscall::key;
use nova_syscall::{
    ABI_RECORD_VERSION, BlockFlushRequest, BlockFlushResponse, BlockInfoRequest, BlockInfoResponse,
    BlockReadRequest, BlockReadResponse, BlockWriteRequest, BlockWriteResponse,
    INPUT_POLL_KEYBOARD, INPUT_POLL_REQUEST_BYTES, INPUT_POLL_RESPONSE_BYTES, InputPollRequest,
    InputPollResponse, RecordHeader, STATUS_OK, SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES,
    SURFACE_PRESENT_BYTES, SYS_BLOCK_FLUSH, SYS_BLOCK_INFO, SYS_BLOCK_READ, SYS_BLOCK_WRITE,
    SYS_EXIT, SYS_INPUT_POLL, SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_WRITE, SYS_YIELD,
    SurfaceInfo, SurfacePresent, is_error,
};
use nova_terminal::font::{FONT_HEIGHT, FONT_WIDTH, glyph};

const TARGET_HANDLE: u64 = 0x0001_0001;
const SOURCE_HANDLE: u64 = 0x0001_0002;

const MAX_PRESENT_PIXELS: usize = 16_384;
// Direct plus recursive /system payloads. The approved ISO has 14 files; the
// bound leaves room for packaged metadata while keeping stack arrays small.
const MAX_SYSTEM_FILES: usize = 16;
// Three ESP boot files plus up to three destination copies per /system file.
const MAX_STREAM_FILES: usize = 64;
const SECTORS_PER_MIB: u64 = 2048;
const MAX_BOOT_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Synthetic stream path that serves the generated Limine A/B configuration.
const GENERATED_BOOT_CONFIG_SOURCE: &str = "nova:generated-boot-config";

const COLOR_BACKGROUND: u32 = 0x0009_0E1C;
const COLOR_PANEL: u32 = 0x0010_1828;
const COLOR_PANEL_EDGE: u32 = 0x0022_334D;
const COLOR_TEXT: u32 = 0x00F0_F5FF;
const COLOR_DIM: u32 = 0x0091_A5C3;
const COLOR_ACCENT: u32 = 0x0037_A0FF;
const COLOR_WARN: u32 = 0x00FF_B86B;
const COLOR_ERROR: u32 = 0x00FF_6E6E;

static mut BAND_PIXELS: [u32; MAX_PRESENT_PIXELS] = [0; MAX_PRESENT_PIXELS];
static mut SURFACE: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

#[inline]
unsafe fn syscall3(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;
    // Safety: kernel syscall gate preserves callee-saved registers and
    // declares all caller-saved registers clobbered.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    result
}

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: same register contract as syscall3 with the fourth argument in
    // r10.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            inlateout("r10") d => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    result
}

fn zeroed<T>() -> T {
    // Safety: callers use plain-data syscall records for which zero bytes are
    // a valid initial value.
    unsafe { MaybeUninit::<T>::zeroed().assume_init() }
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        let length = (bytes.len() - offset).min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall3(SYS_WRITE, pointer, length as u64, 0) };
        if is_error(result) {
            return;
        }
        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn log_u64(mut value: u64) {
    let mut digits = [0u8; 24];
    let mut index = digits.len();
    if value == 0 {
        index -= 1;
        digits[index] = b'0';
    } else {
        while value > 0 && index > 0 {
            index -= 1;
            digits[index] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    write_bytes(&digits[index..]);
}

fn log_line_number(prefix: &str, value: u64, suffix: &str) {
    log_text(prefix);
    log_u64(value);
    log_text(suffix);
    log_text("\n");
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall3(SYS_EXIT, code, 0, 0) };
    loop {
        unsafe {
            asm!("pause", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[INSTALLER] FAILED: panic\n");
    exit_process(1)
}

fn fail(reason: &str, code: u64) -> ! {
    log_text("[INSTALLER] FAILED: ");
    log_text(reason);
    log_text("\n");
    exit_process(code)
}

// ============================================================
// Bounded block-device wrappers over kernel syscalls.
// ============================================================

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct BlockIoError;

const BLOCK_SIZE: usize = 512;
const BLOCK_BATCH_SECTORS: usize = 8;
const BLOCK_BATCH_BYTES: usize = BLOCK_BATCH_SECTORS * BLOCK_SIZE;

struct KernelBlock {
    handle: u64,
    geometry: Geometry,
    writable: bool,
    // Coalesce contiguous single-sector writes into one 4 KiB kernel block
    // request. The kernel accepts at most MAX_BLOCK_WRITE_BYTES (4 KiB) in a
    // request and performs the whole run as one multi-sector PIO command.
    pending: [u8; BLOCK_BATCH_BYTES],
    pending_lba: u64,
    pending_count: u32,
    // Small read cache for sequential FAT and verification reads.
    read_cache: [u8; BLOCK_BATCH_BYTES],
    read_lba: u64,
    read_count: u32,
}

const LBA28_SECTOR_BOUND: u64 = 0x1000_0000;

fn query_block_info() -> Result<BlockInfoResponse, &'static str> {
    let request = BlockInfoRequest {
        header: RecordHeader::new(size_of::<BlockInfoRequest>() as u32),
    };
    let mut response = zeroed::<BlockInfoResponse>();
    let result = unsafe {
        syscall4(
            SYS_BLOCK_INFO,
            (&raw const request) as u64,
            size_of::<BlockInfoRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<BlockInfoResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return Err("block device is unavailable");
    }
    if response.block_size != 512 {
        return Err("block device is not 512-byte sector");
    }
    Ok(response)
}

fn raw_block_read(
    handle: u64,
    lba: u64,
    count: u32,
    buffer_ptr: u64,
    buffer_len: u32,
) -> Result<(), BlockIoError> {
    let request = BlockReadRequest {
        header: RecordHeader::new(size_of::<BlockReadRequest>() as u32),
        block_device_handle: handle,
        lba,
        count,
        buffer_len,
        buffer_ptr,
    };
    let mut response = zeroed::<BlockReadResponse>();
    let result = unsafe {
        syscall4(
            SYS_BLOCK_READ,
            (&raw const request) as u64,
            size_of::<BlockReadRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<BlockReadResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return Err(BlockIoError);
    }
    Ok(())
}

fn raw_block_write(
    handle: u64,
    lba: u64,
    count: u32,
    buffer_ptr: u64,
    buffer_len: u32,
) -> Result<(), BlockIoError> {
    let request = BlockWriteRequest {
        header: RecordHeader::new(size_of::<BlockWriteRequest>() as u32),
        block_device_handle: handle,
        lba,
        count,
        buffer_len,
        buffer_ptr,
    };
    let mut response = zeroed::<BlockWriteResponse>();
    let result = unsafe {
        syscall4(
            SYS_BLOCK_WRITE,
            (&raw const request) as u64,
            size_of::<BlockWriteRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<BlockWriteResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return Err(BlockIoError);
    }
    Ok(())
}

fn raw_block_flush(handle: u64) -> Result<(), BlockIoError> {
    let request = BlockFlushRequest {
        header: RecordHeader::new(size_of::<BlockFlushRequest>() as u32),
        block_device_handle: handle,
    };
    let mut response = zeroed::<BlockFlushResponse>();
    let result = unsafe {
        syscall4(
            SYS_BLOCK_FLUSH,
            (&raw const request) as u64,
            size_of::<BlockFlushRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<BlockFlushResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return Err(BlockIoError);
    }
    Ok(())
}

impl KernelBlock {
    fn new_empty(handle: u64, geometry: Geometry, writable: bool) -> Self {
        Self {
            handle,
            geometry,
            writable,
            pending: [0u8; BLOCK_BATCH_BYTES],
            pending_lba: 0,
            pending_count: 0,
            read_cache: [0u8; BLOCK_BATCH_BYTES],
            read_lba: 0,
            read_count: 0,
        }
    }

    fn open(handle: u64, require_writable: bool) -> Result<Self, &'static str> {
        let response = query_block_info()?;
        if require_writable && response.read_only != 0 {
            return Err("target block device is read-only");
        }
        let geometry = Geometry::new(
            response.block_size as usize,
            response.block_count,
            (response.max_transfer_blocks as usize).clamp(1, BLOCK_BATCH_SECTORS),
            8,
        )
        .map_err(|_| "block device geometry is invalid")?;
        Ok(Self::new_empty(handle, geometry, require_writable))
    }

    /// Opens the secondary (source) block capability.
    ///
    /// `SYS_BLOCK_INFO` has no handle field and reports the primary block
    /// capability. The installer therefore measures the read-only source
    /// transport with a bounded binary search over singly-read LBA28 sectors.
    /// The geometry starts at the LBA28 transport bound and is narrowed before
    /// any GPT or FAT parser uses it.
    fn open_source(handle: u64) -> Result<Self, &'static str> {
        let response = query_block_info()?;
        let initial = Geometry::new(
            response.block_size as usize,
            LBA28_SECTOR_BOUND,
            (response.max_transfer_blocks as usize).clamp(1, BLOCK_BATCH_SECTORS),
            8,
        )
        .map_err(|_| "source block geometry is invalid")?;
        let mut block = Self::new_empty(handle, initial, false);
        let sectors = block.measure_source_capacity()?;
        block.geometry = Geometry::new(
            response.block_size as usize,
            sectors,
            (response.max_transfer_blocks as usize).clamp(1, BLOCK_BATCH_SECTORS),
            8,
        )
        .map_err(|_| "source block capacity is invalid")?;
        Ok(block)
    }

    fn invalidate_read_cache(&mut self) {
        self.read_count = 0;
    }

    fn flush_pending(&mut self) -> Result<(), BlockIoError> {
        if self.pending_count == 0 {
            return Ok(());
        }
        let lba = self.pending_lba;
        let count = self.pending_count;
        let ptr = self.pending.as_ptr() as u64;
        let len = count * BLOCK_SIZE as u32;
        let end = lba.checked_add(u64::from(count)).ok_or(BlockIoError)?;
        if end > self.geometry.block_count() {
            return Err(BlockIoError);
        }
        raw_block_write(self.handle, lba, count, ptr, len)?;
        self.pending_count = 0;
        Ok(())
    }

    fn probe_readable_sector(&mut self, lba: u64) -> bool {
        let mut sector = [0u8; BLOCK_SIZE];
        self.read_block(lba, &mut sector).is_ok()
    }

    fn measure_source_capacity(&mut self) -> Result<u64, &'static str> {
        if !self.probe_readable_sector(0) {
            return Err("source block device is unreadable");
        }
        // Highest LBA accepted by the LBA28 transport is LBA28_SECTOR_BOUND - 1.
        let mut readable = 0u64;
        let mut beyond = LBA28_SECTOR_BOUND;
        while readable + 1 < beyond {
            let middle = readable + (beyond - readable) / 2;
            if self.probe_readable_sector(middle) {
                readable = middle;
            } else {
                beyond = middle;
            }
        }
        Ok(readable + 1)
    }
}

impl BlockDevice for KernelBlock {
    type Error = BlockIoError;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != BLOCK_SIZE || lba >= self.geometry.block_count() {
            return Err(BlockIoError);
        }
        // A read after buffered writes must observe those writes first.
        self.flush_pending()?;
        let hit = self.read_count > 0
            && lba >= self.read_lba
            && lba < self.read_lba + u64::from(self.read_count);
        if !hit {
            let remaining = self.geometry.block_count() - lba;
            let batch = remaining.min(BLOCK_BATCH_SECTORS as u64) as u32;
            let ptr = self.read_cache.as_mut_ptr() as u64;
            let result = raw_block_read(self.handle, lba, batch, ptr, batch * BLOCK_SIZE as u32);
            if result.is_err() && batch > 1 {
                // The final sectors of a device may not support a full batch
                // spanning the geometry boundary. Fall back to one sector so
                // capacity probing and end-of-volume reads stay exact.
                raw_block_read(self.handle, lba, 1, ptr, BLOCK_SIZE as u32)?;
                self.read_lba = lba;
                self.read_count = 1;
            } else {
                result?;
                self.read_lba = lba;
                self.read_count = batch;
            }
        }
        let offset = (lba - self.read_lba) as usize * BLOCK_SIZE;
        buffer.copy_from_slice(&self.read_cache[offset..offset + BLOCK_SIZE]);
        Ok(())
    }
}

impl WritableBlockDevice for KernelBlock {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        if !self.writable || buffer.len() != BLOCK_SIZE || lba >= self.geometry.block_count() {
            return Err(BlockIoError);
        }
        self.invalidate_read_cache();
        let contiguous =
            self.pending_count > 0 && lba == self.pending_lba + u64::from(self.pending_count);
        if self.pending_count > 0 && !contiguous {
            self.flush_pending()?;
        }
        if self.pending_count == 0 {
            self.pending_lba = lba;
        }
        let offset = self.pending_count as usize * BLOCK_SIZE;
        self.pending[offset..offset + BLOCK_SIZE].copy_from_slice(buffer);
        self.pending_count += 1;
        if self.pending_count as usize >= BLOCK_BATCH_SECTORS {
            self.flush_pending()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        if !self.writable {
            return Ok(());
        }
        self.flush_pending()?;
        raw_block_flush(self.handle)
    }
}

impl Drop for KernelBlock {
    fn drop(&mut self) {
        if self.writable && self.pending_count > 0 {
            let _ = self.flush_pending();
        }
    }
}

// ============================================================
// Bounded full-screen renderer (Spleen 8x16, XRGB8888 bands).
// ============================================================

fn fill_rect(
    band: &mut [u32],
    width: u32,
    band_y: u32,
    band_h: u32,
    x: i32,
    y: i32,
    rect_w: i32,
    rect_h: i32,
    color: u32,
) {
    if rect_w <= 0 || rect_h <= 0 {
        return;
    }
    let band_top = band_y as i64;
    let band_bottom = (band_y + band_h) as i64;
    let top = (y as i64).max(band_top).max(0);
    let bottom = (y as i64 + rect_h as i64).min(band_bottom);
    let left = (x as i64).max(0);
    let right = (x as i64 + rect_w as i64).min(width as i64);
    if top >= bottom || left >= right {
        return;
    }
    let stride = width as usize;
    let value = color & 0x00FF_FFFF;
    for row in top..bottom {
        let start = (row - band_top) as usize * stride + left as usize;
        let end = (row - band_top) as usize * stride + right as usize;
        if let Some(slice) = band.get_mut(start..end) {
            slice.fill(value);
        }
    }
}

fn draw_text(
    band: &mut [u32],
    width: u32,
    band_y: u32,
    band_h: u32,
    x: i32,
    y: i32,
    scale: u32,
    color: u32,
    text: &[u8],
    max_chars: usize,
) {
    if scale == 0 {
        return;
    }
    let glyph_height = (FONT_HEIGHT as i32) * (scale as i32);
    let band_top = band_y as i64;
    let band_bottom = (band_y + band_h) as i64;
    if (y as i64 + glyph_height as i64) <= band_top || (y as i64) >= band_bottom {
        return;
    }
    let scale_i = scale as i32;
    let advance = (FONT_WIDTH as i32) * scale_i;
    let mut draw_x = x;
    let mut drawn = 0usize;
    for &byte in text {
        if drawn >= max_chars || draw_x >= width as i32 {
            break;
        }
        let bits = glyph(if (0x20..=0x7e).contains(&byte) {
            byte
        } else {
            b'?'
        });
        for (row, row_bits) in bits.iter().enumerate() {
            if *row_bits == 0 {
                continue;
            }
            for column in 0..FONT_WIDTH {
                if (row_bits >> (7 - column)) & 1 != 0 {
                    fill_rect(
                        band,
                        width,
                        band_y,
                        band_h,
                        draw_x + (column as i32) * scale_i,
                        y + (row as i32) * scale_i,
                        scale_i,
                        scale_i,
                        color,
                    );
                }
            }
        }
        draw_x += advance;
        drawn += 1;
    }
}

fn draw_frame_band(
    title: &str,
    lines: &[&str],
    footer: &str,
    notice: Option<(&str, u32)>,
    band_y: u32,
    band_h: u32,
    band: &mut [u32],
) {
    let width = unsafe { SURFACE.width };
    let height = unsafe { SURFACE.height };
    band.fill(COLOR_BACKGROUND);
    let panel_x = 56i32;
    let panel_y = 48i32;
    let panel_w = width as i32 - 112;
    let panel_h = height as i32 - 96;
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w,
        panel_h,
        COLOR_PANEL,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w,
        2,
        COLOR_PANEL_EDGE,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y + panel_h - 2,
        panel_w,
        2,
        COLOR_PANEL_EDGE,
    );
    let text_x = panel_x + 28;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + 22,
        2,
        COLOR_ACCENT,
        title.as_bytes(),
        56,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + 22 + (FONT_HEIGHT as i32) * 2 + 8,
        panel_w - 56,
        1,
        COLOR_PANEL_EDGE,
    );
    let mut y = panel_y + 22 + (FONT_HEIGHT as i32) * 2 + 24;
    for line in lines {
        draw_text(
            band,
            width,
            band_y,
            band_h,
            text_x,
            y,
            1,
            COLOR_TEXT,
            line.as_bytes(),
            96,
        );
        y += FONT_HEIGHT as i32 + 7;
    }
    if let Some((message, color)) = notice {
        draw_text(
            band,
            width,
            band_y,
            band_h,
            text_x,
            y + 8,
            1,
            color,
            message.as_bytes(),
            96,
        );
    }
    draw_text(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + panel_h - 34,
        1,
        COLOR_DIM,
        footer.as_bytes(),
        96,
    );
}

fn present_screen(title: &str, lines: &[&str], footer: &str, notice: Option<(&str, u32)>) -> bool {
    let (width, height) = unsafe { (SURFACE.width, SURFACE.height) };
    if width == 0 || height == 0 {
        return false;
    }
    let band_max = (MAX_PRESENT_PIXELS / width as usize).max(1) as u32;
    let mut y = 0u32;
    while y < height {
        let band_h = band_max.min(height - y);
        let count = width as usize * band_h as usize;
        if count > MAX_PRESENT_PIXELS {
            return false;
        }
        // Safety: static buffer owned by this single task; slice bounded.
        let band =
            unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(BAND_PIXELS).cast(), count) };
        draw_frame_band(title, lines, footer, notice, y, band_h, band);
        let descriptor = SurfacePresent {
            x: 0,
            y,
            width,
            height: band_h,
            pixels: addr_of_mut!(BAND_PIXELS) as u64,
            flags: 0,
            reserved: 0,
        };
        let result = unsafe {
            syscall3(
                SYS_SURFACE_PRESENT,
                (&raw const descriptor) as u64,
                SURFACE_PRESENT_BYTES,
                0,
            )
        };
        if is_error(result) {
            return false;
        }
        y += band_h;
    }
    true
}

fn init_surface() -> Result<(), &'static str> {
    let mut info = zeroed::<SurfaceInfo>();
    let result = unsafe {
        syscall3(
            SYS_SURFACE_INFO,
            (&raw mut info) as u64,
            SURFACE_INFO_BYTES,
            0,
        )
    };
    if is_error(result)
        || info.format != SURFACE_FORMAT_XRGB8888
        || info.bytes_per_pixel != 4
        || info.width == 0
        || info.height == 0
        || info.max_present_pixels == 0
    {
        return Err("framebuffer surface unavailable");
    }
    unsafe {
        *addr_of_mut!(SURFACE) = info;
    }
    Ok(())
}

fn poll_keyboard() -> Option<nova_syscall::KeyEventRecord> {
    let request = InputPollRequest {
        header: RecordHeader::new(INPUT_POLL_REQUEST_BYTES as u32),
        flags: 0,
        reserved: 0,
    };
    let mut response = zeroed::<InputPollResponse>();
    let result = unsafe {
        syscall4(
            SYS_INPUT_POLL,
            (&raw const request) as u64,
            INPUT_POLL_REQUEST_BYTES,
            (&raw mut response) as u64,
            INPUT_POLL_RESPONSE_BYTES,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return None;
    }
    if response.flags & INPUT_POLL_KEYBOARD != 0 {
        Some(response.keyboard)
    } else {
        None
    }
}

/// Waits for one explicit confirmation key. Returns true on Enter, false on
/// Escape. No timeout installs automatically. Used by informational screens
/// (completion/error) where no disk write follows.
fn wait_for_confirmation() -> bool {
    loop {
        if let Some(event) = poll_keyboard()
            && event.pressed != 0
        {
            if event.code == key::ENTER {
                return true;
            }
            if event.code == key::ESCAPE {
                return false;
            }
        }
        let _ = unsafe { syscall3(SYS_YIELD, 0, 0, 0) };
    }
}

/// Requires the operator to select the displayed target disk by pressing its
/// number (1). Enter alone does not select a disk, and Escape cancels.
fn wait_for_target_selection() -> bool {
    loop {
        if let Some(event) = poll_keyboard()
            && event.pressed != 0
        {
            if event.code == key::DIGIT0 + 1 {
                return true;
            }
            if event.code == key::ESCAPE {
                return false;
            }
        }
        let _ = unsafe { syscall3(SYS_YIELD, 0, 0, 0) };
    }
}

/// Requires the operator to type the word `INSTALL` followed by Enter before
/// any write command is issued. Escape cancels; Backspace edits; a wrong
/// letter restarts the phrase.
fn wait_for_typed_confirmation() -> bool {
    // Desired key codes for I N S T A L L (letters use A=1..Z=26).
    const EXPECTED: [u16; 7] = [
        key::A + 8,
        key::A + 13,
        key::A + 18,
        key::A + 19,
        key::A,
        key::A + 11,
        key::A + 11,
    ];
    let mut matched = 0usize;
    loop {
        if let Some(event) = poll_keyboard()
            && event.pressed != 0
        {
            if event.code == key::ESCAPE {
                return false;
            }
            if event.code == key::ENTER {
                if matched == EXPECTED.len() {
                    return true;
                }
                continue;
            }
            if event.code == key::BACKSPACE {
                matched = matched.saturating_sub(1);
                continue;
            }
            if matched < EXPECTED.len() && event.code == EXPECTED[matched] {
                matched += 1;
            } else if (key::A..=key::Z).contains(&event.code) {
                matched = usize::from(event.code == EXPECTED[0]);
            }
        }
        let _ = unsafe { syscall3(SYS_YIELD, 0, 0, 0) };
    }
}

fn append_bytes(buffer: &mut [u8], length: &mut usize, bytes: &[u8]) {
    for &byte in bytes {
        if *length < buffer.len() {
            buffer[*length] = byte;
            *length += 1;
        }
    }
}

fn append_u64(buffer: &mut [u8], length: &mut usize, mut value: u64) {
    let mut digits = [0u8; 24];
    let mut index = digits.len();
    if value == 0 {
        index -= 1;
        digits[index] = b'0';
    } else {
        while value > 0 && index > 0 {
            index -= 1;
            digits[index] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    append_bytes(buffer, length, &digits[index..]);
}

fn describe_error<E>(error: &InstallEngineError<E>) -> &'static str {
    match error {
        InstallEngineError::UnsupportedBlockSize { .. } => "unsupported block size",
        InstallEngineError::DeviceTooSmall => "target disk is too small",
        InstallEngineError::TooManyFiles => "too many payload files",
        InstallEngineError::FileTooLarge => "payload exceeds bounded filesystem limit",
        InstallEngineError::InvalidPath => "invalid payload path",
        InstallEngineError::InvalidTarget => "invalid payload target",
        InstallEngineError::MissingBootFiles => "required boot files are missing",
        InstallEngineError::ReservedPath => "payload targets a reserved path",
        InstallEngineError::PartitionFull => "a NovaFS partition is full",
        InstallEngineError::Gpt(_) => "writing the GPT failed",
        InstallEngineError::Fat(_) => "writing the FAT32 ESP failed",
        InstallEngineError::NovaFs(_) => "writing a NovaFS partition failed",
        InstallEngineError::VerificationFailed => "post-install verification failed",
        InstallEngineError::InvalidLayout => "installation layout is invalid",
        InstallEngineError::SourceError => "source payload read failed",
    }
}

fn layout_for_disk(block_count: u64) -> Result<LayoutPlan, &'static str> {
    let usable_sectors = block_count.saturating_sub(2048);
    let fixed =
        ALIGNMENT_SECTORS + (MIN_ESP_MIB + MIN_SYSTEM_MIB * 2 + MIN_RECOVERY_MIB) * SECTORS_PER_MIB;
    let minimum = fixed + MIN_DATA_MIB * SECTORS_PER_MIB;
    if usable_sectors < minimum {
        return Err("target disk is smaller than the minimum layout");
    }
    let data_mib = MIN_DATA_MIB + (usable_sectors - minimum) / SECTORS_PER_MIB;
    guided_layout(&LayoutRequest {
        disk_sectors: usable_sectors,
        esp_mib: MIN_ESP_MIB,
        system_mib: MIN_SYSTEM_MIB,
        recovery_mib: MIN_RECOVERY_MIB,
        data_mib,
    })
    .map_err(|_| "guided layout invalid for target disk")
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[INSTALLER] started\n");

    if let Err(reason) = init_surface() {
        fail(reason, 2);
    }

    let mut target = match KernelBlock::open(TARGET_HANDLE, true) {
        Ok(block) => block,
        Err(reason) => fail(reason, 3),
    };
    let mut source_block = match KernelBlock::open_source(SOURCE_HANDLE) {
        Ok(block) => block,
        Err(reason) => fail(reason, 4),
    };

    let target_blocks = target.geometry().block_count();
    let source_blocks = source_block.geometry().block_count();
    log_line_number(
        "[INSTALLER] target detected capacity=",
        target_blocks,
        " sectors",
    );
    log_line_number(
        "[INSTALLER] source detected capacity=",
        source_blocks,
        " sectors",
    );
    log_text(
        "[INSTALLER] catalog target count=1 index=1 bus=ATA role=primary-master read_only=0 writable=1\n",
    );
    log_text(
        "[INSTALLER] catalog source count=1 index=1 bus=ATA role=primary-slave read_only=1 writable=0\n",
    );

    // Safety: the current block ABI exposes only capacities, not hardware
    // serials. Refuse the ambiguous case where source and target are the same
    // size so a miswired or duplicate attachment cannot overwrite the source.
    if target_blocks == source_blocks {
        log_text("[INSTALLER] REFUSED reason=target_and_source_same_capacity\n");
        fail(
            "target and source disks have identical capacity; cannot prove distinct disks safely",
            13,
        );
    }

    let layout = match layout_for_disk(target_blocks) {
        Ok(plan) => plan,
        Err(reason) => fail(reason, 5),
    };
    log_text(
        "[INSTALLER] layout validated: ESP 64 MiB, SystemA/SystemB 512 MiB, Recovery 64 MiB, Data remaining\n",
    );

    let mut fat_source = match FatStreamSource::open(&mut source_block) {
        Ok(source) => source,
        Err(_) => fail("source disk has no valid GPT/FAT32 partition", 6),
    };

    let mut source_details = [0u8; 200];
    let mut details_len = 0usize;
    append_bytes(
        &mut source_details,
        &mut details_len,
        b"Source ATA slave (read-only): FAT32 payload, ",
    );
    append_u64(&mut source_details, &mut details_len, source_blocks);
    append_bytes(&mut source_details, &mut details_len, b" sectors");

    let mut target_details = [0u8; 200];
    let mut target_len = 0usize;
    append_bytes(
        &mut target_details,
        &mut target_len,
        b"Target 1/1 ATA master (ERASE ALL DATA): ",
    );
    append_u64(&mut target_details, &mut target_len, target_blocks);
    append_bytes(&mut target_details, &mut target_len, b" sectors");

    let mut layout_details = [0u8; 160];
    let mut layout_len = 0usize;
    append_bytes(
        &mut layout_details,
        &mut layout_len,
        b"Layout: ESP 64 MiB, System A/B 512 MiB each, Recovery 64 MiB, Data ",
    );
    let data_mib = match layout.partition(nova_installer::PartitionRole::Data) {
        Some(part) => part.end_lba.saturating_sub(part.start_lba) / SECTORS_PER_MIB,
        None => 0,
    };
    append_u64(&mut layout_details, &mut layout_len, data_mib);
    append_bytes(
        &mut layout_details,
        &mut layout_len,
        b" MiB (NovaFS bounded 16 MiB model)",
    );

    let mut source_name_storage = [[0u8; 96]; MAX_SYSTEM_FILES];
    let mut source_name_lens = [0usize; MAX_SYSTEM_FILES];
    let mut source_sizes = [0u64; MAX_SYSTEM_FILES];
    let mut system_count = 0usize;
    let mut skipped = 0u32;
    if fat_source
        .for_each_file_recursive("/system", |name, size| {
            if system_count >= MAX_SYSTEM_FILES || name.len() > 96 || size == 0 {
                skipped += 1;
                return;
            }
            let bytes = name.as_bytes();
            source_name_storage[system_count][..bytes.len()].copy_from_slice(bytes);
            source_name_lens[system_count] = bytes.len();
            source_sizes[system_count] = size;
            system_count += 1;
        })
        .is_err()
    {
        fail("source /system directory is unreadable", 7);
    }
    log_line_number(
        "[INSTALLER] source system payloads discovered=",
        system_count as u64,
        "",
    );

    let bootx64_size = match fat_source.file_size("/EFI/BOOT/BOOTX64.EFI") {
        Ok(size) if size > 0 && size <= MAX_BOOT_FILE_BYTES => size,
        _ => fail("source /EFI/BOOT/BOOTX64.EFI is missing or invalid", 8),
    };
    let limine_conf_size = match fat_source.file_size("/boot/limine/limine.conf") {
        Ok(size) if size > 0 && size <= MAX_BOOT_FILE_BYTES => size,
        _ => fail("source /boot/limine/limine.conf is missing or invalid", 8),
    };
    let kernel_size = match fat_source.file_size("/boot/limine/nova-kernel") {
        Ok(size) if size > 0 && size <= MAX_BOOT_FILE_BYTES => size,
        _ => fail("source /boot/limine/nova-kernel is missing or invalid", 8),
    };
    log_line_number("[INSTALLER] source kernel bytes=", kernel_size, "");
    log_line_number(
        "[INSTALLER] source limine config bytes=",
        limine_conf_size,
        "",
    );
    if skipped > 0 {
        log_line_number(
            "[INSTALLER] skipped unbounded /system entries=",
            u64::from(skipped),
            "",
        );
    }

    let source_line = core::str::from_utf8(&source_details[..details_len]).unwrap_or("");
    let target_line = core::str::from_utf8(&target_details[..target_len]).unwrap_or("");
    let layout_line = core::str::from_utf8(&layout_details[..layout_len]).unwrap_or("");
    let summary_title = "NOVA OS Installer";
    let summary_lines = [source_line, target_line, layout_line];

    // Step 1: explicit target selection. No disk write has been issued yet.
    if !present_screen(
        summary_title,
        &summary_lines,
        "Select target disk [1 of 1]: press 1    Esc = Cancel",
        None,
    ) {
        fail("cannot present installer screen", 9);
    }
    if !wait_for_target_selection() {
        log_text("[INSTALLER] target selection cancelled; no writes performed\n");
        log_text("[INSTALLER] cancelled by user\n");
        exit_process(2);
    }
    log_text("[INSTALLER] target selected: catalog count=1 index=1 bus=ATA role=primary-master\n");

    // Step 2: destructive-operation confirmation by typing INSTALL.
    if !present_screen(
        summary_title,
        &[
            source_line,
            target_line,
            layout_line,
            "Type INSTALL and press Enter to erase the selected target disk.",
        ],
        "Confirm erase: type INSTALL then Enter    Esc = Cancel",
        Some((
            "Destructive operation: target partition table and data will be replaced",
            COLOR_WARN,
        )),
    ) {
        fail("cannot present installer confirmation screen", 9);
    }
    if !wait_for_typed_confirmation() {
        log_text("[INSTALLER] confirmation cancelled; no writes performed\n");
        log_text("[INSTALLER] cancelled by user\n");
        exit_process(2);
    }
    log_text("[INSTALLER] confirmed: typed INSTALL\n");
    let _ = present_screen(
        summary_title,
        &summary_lines,
        "Installing... do not power off",
        Some((
            "Writing GPT and filesystems with bounded 4 KiB streaming",
            COLOR_WARN,
        )),
    );

    // Installed systems get two Limine entries and two separate kernel files
    // on the ESP. The generated configuration selects slot A by default; the
    // update and recovery services switch the default entry for A/B boots.
    let mut boot_config = [0u8; nova_updates::bootentry::MAX_BOOT_CONFIG_BYTES];
    let boot_config_len = match nova_updates::bootentry::render_boot_config(
        nova_updates::Slot::A,
        &mut boot_config,
    ) {
        Ok(length) => length,
        Err(_) => fail("cannot render A/B boot configuration", 11),
    };
    let boot_config_bytes = &boot_config[..boot_config_len];

    // Prepare fixed destination/path buffers. Because the file list borrows
    // these arrays, everything is declared before the call.
    let mut files: [StreamInstallFile<'_>; MAX_STREAM_FILES] = [StreamInstallFile {
        partition: nova_installer::PartitionRole::Esp,
        path: "",
        source_path: "",
        size: 0,
    }; MAX_STREAM_FILES];
    let mut count = 0usize;
    files[count] = StreamInstallFile {
        partition: nova_installer::PartitionRole::Esp,
        path: "/EFI/BOOT/BOOTX64.EFI",
        source_path: "/EFI/BOOT/BOOTX64.EFI",
        size: bootx64_size,
    };
    count += 1;
    files[count] = StreamInstallFile {
        partition: nova_installer::PartitionRole::Esp,
        path: "/boot/limine/limine.conf",
        source_path: GENERATED_BOOT_CONFIG_SOURCE,
        size: boot_config_len as u64,
    };
    count += 1;
    files[count] = StreamInstallFile {
        partition: nova_installer::PartitionRole::Esp,
        path: "/boot/limine/nova-kernel",
        source_path: "/boot/limine/nova-kernel",
        size: kernel_size,
    };
    count += 1;
    files[count] = StreamInstallFile {
        partition: nova_installer::PartitionRole::Esp,
        path: "/boot/limine/nova-kernel-b",
        source_path: "/boot/limine/nova-kernel",
        size: kernel_size,
    };
    count += 1;
    log_text(
        "[INSTALLER] boot configuration generated: entries=2 default=A slot_a=/boot/limine/nova-kernel slot_b=/boot/limine/nova-kernel-b\n",
    );

    let mut source_paths = [[0u8; 128]; MAX_SYSTEM_FILES];
    let mut esp_paths = [[0u8; 128]; MAX_SYSTEM_FILES];
    let mut a_paths = [[0u8; 128]; MAX_SYSTEM_FILES];
    let mut b_paths = [[0u8; 128]; MAX_SYSTEM_FILES];
    let mut path_lens = [(0usize, 0usize, 0usize, 0usize); MAX_SYSTEM_FILES];
    for index in 0..system_count {
        let name = &source_name_storage[index][..source_name_lens[index]];
        let entry = &mut path_lens[index];
        append_bytes(&mut source_paths[index], &mut entry.0, b"/system/");
        append_bytes(&mut source_paths[index], &mut entry.0, name);
        append_bytes(&mut esp_paths[index], &mut entry.1, b"/system/");
        append_bytes(&mut esp_paths[index], &mut entry.1, name);
        append_bytes(&mut a_paths[index], &mut entry.2, b"/system/");
        append_bytes(&mut a_paths[index], &mut entry.2, name);
        append_bytes(&mut b_paths[index], &mut entry.3, b"/system/");
        append_bytes(&mut b_paths[index], &mut entry.3, name);
    }
    let mut esp_only = 0u32;
    let mut nova_count = 0usize;
    for index in 0..system_count {
        let (src_len, esp_len, a_len, b_len) = path_lens[index];
        let Ok(src) = core::str::from_utf8(&source_paths[index][..src_len]) else {
            fail("source payload name is invalid", 10);
        };
        let Ok(esp) = core::str::from_utf8(&esp_paths[index][..esp_len]) else {
            fail("ESP payload name is invalid", 10);
        };
        if count >= MAX_STREAM_FILES {
            fail("too many payload files for the bounded installer", 10);
        }
        // The ESP is FAT32 and can hold every approved signed payload.
        files[count] = StreamInstallFile {
            partition: nova_installer::PartitionRole::Esp,
            path: esp,
            source_path: src,
            size: source_sizes[index],
        };
        count += 1;
        // The bounded NovaFS slots accept files up to 128 KiB. Larger files
        // remain available on the ESP and in the signed kernel-embedded set;
        // never silently drop them from the installed disk.
        if source_sizes[index] <= nova_installer::engine::MAX_INSTALL_FILE_BYTES as u64
            && nova_count < nova_installer::engine::MAX_FILES_PER_NOVA_PARTITION
        {
            let Ok(sys_a) = core::str::from_utf8(&a_paths[index][..a_len]) else {
                fail("System A payload name is invalid", 10);
            };
            let Ok(sys_b) = core::str::from_utf8(&b_paths[index][..b_len]) else {
                fail("System B payload name is invalid", 10);
            };
            for (partition, path) in [
                (nova_installer::PartitionRole::SystemA, sys_a),
                (nova_installer::PartitionRole::SystemB, sys_b),
            ] {
                if count >= MAX_STREAM_FILES {
                    fail("too many payload files for the bounded installer", 10);
                }
                files[count] = StreamInstallFile {
                    partition,
                    path,
                    source_path: src,
                    size: source_sizes[index],
                };
                count += 1;
            }
            nova_count += 1;
        } else {
            esp_only += 1;
        }
    }
    if esp_only > 0 {
        log_line_number(
            "[INSTALLER] payloads ESP-only (NovaFS 128 KiB/slot limit)=",
            u64::from(esp_only),
            "",
        );
    }
    log_line_number("[INSTALLER] write started payload_files=", count as u64, "");
    let mut install_source =
        OverlayStreamSource::new(fat_source, GENERATED_BOOT_CONFIG_SOURCE, boot_config_bytes);
    let result = install_to_disk_streaming(
        &mut target,
        &layout,
        &files[..count],
        &mut install_source,
    );
    let report: InstallReport = match result {
        Ok(report) => report,
        Err(error) => {
            let reason = describe_error(&error);
            log_text("[INSTALLER] error: ");
            log_text(reason);
            log_text("\n");
            let _ = present_screen(
                summary_title,
                &summary_lines,
                "Esc = Exit",
                Some((reason, COLOR_ERROR)),
            );
            let _ = wait_for_confirmation();
            fail(reason, 11);
        }
    };

    log_text("[INSTALLER] write completed\n");
    log_text("[INSTALLER] partition table written\n");
    log_text("[INSTALLER] filesystem formatted ESP/SystemA/SystemB/Recovery/Data\n");
    log_text("[INSTALLER] boot files installed\n");
    log_text("[INSTALLER] boot entries installed count=2 default=A\n");
    log_line_number(
        "[INSTALLER] payloads installed count=",
        u64::from(report.installed_files),
        "",
    );
    log_line_number(
        "[INSTALLER] verified files=",
        u64::from(report.verified_files),
        "",
    );
    if report.verified_files != report.installed_files || !report.checks.all_passed() {
        fail("verification mismatch", 12);
    }
    log_text("[INSTALLER] verified\n");

    let mut done_line = [0u8; 160];
    let mut done_len = 0usize;
    append_bytes(&mut done_line, &mut done_len, b"Installed ");
    append_u64(
        &mut done_line,
        &mut done_len,
        u64::from(report.verified_files),
    );
    append_bytes(
        &mut done_line,
        &mut done_len,
        b" verified files. Remove installation media and reboot.",
    );
    let done_text = core::str::from_utf8(&done_line[..done_len]).unwrap_or("");
    let _ = present_screen(
        summary_title,
        &[source_line, target_line, done_text],
        "Installation complete. Press Esc or Enter to exit.",
        Some(("Verification passed", COLOR_ACCENT)),
    );
    let _ = wait_for_confirmation();

    log_text("[INSTALLER] complete; reboot required\n");
    exit_process(0)
}
