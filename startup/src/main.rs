//! Native NOVA OS ring-3 startup overlay.
//!
//! This freestanding user-space program receives bounded progress lines from
//! the supervisor over one kernel-granted IPC endpoint and renders the startup
//! experience in XRGB8888 bands through the kernel surface syscall. It owns no
//! block device, no service-control handle and no keyboard queue. When the
//! supervisor reports READY, the overlay shows the completed state briefly,
//! exits cleanly, and the kernel releases display ownership for Terminal.

#![no_std]
#![no_main]

mod protocol;

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;
use core::ptr::{addr_of, addr_of_mut};

use nova_syscall::{
    ABI_RECORD_VERSION, IpcReceiveRequest, IpcReceiveResponse, MAX_IPC_PAYLOAD_BYTES, STATUS_OK,
    STATUS_TIMEOUT, SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES, SURFACE_PRESENT_BYTES, SYS_EXIT,
    SYS_GETPID, SYS_IPC_RECEIVE, SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_VERSION, SYS_WRITE,
    SurfaceInfo, SurfacePresent, is_error,
};
use nova_terminal::font::{FONT_HEIGHT, FONT_WIDTH, glyph};
use protocol::{
    STAGE_COUNT, STAGE_LABELS, STAGE_REQUIRED, StageProgress, StartupMessage, Text, parse_message,
    stage_index,
};

/// Fresh-process endpoint handle: the kernel installs the receive capability
/// as the startup process's first handle.
const ENDPOINT_HANDLE: u64 = 0x0001_0001;
/// Largest single surface rectangle accepted by the kernel display service.
const MAX_PRESENT_PIXELS: usize = 16_384;
/// Bounded receive timeout used for animation steps (100 Hz scheduler ticks).
const FRAME_TICKS: u64 = 25;
/// Bounded wait before concluding that the supervisor stopped reporting.
const STARTUP_TIMEOUT_TICKS: u64 = 700;
/// Hold the completed startup frame for two 50-tick steps (about 1.0 s).
const READY_HOLD_STEPS: usize = 2;
const READY_STEP_TICKS: u64 = 50;

const COLOR_BACKGROUND: u32 = 0x0009_0E1C;
const COLOR_PANEL: u32 = 0x0010_1828;
const COLOR_PANEL_EDGE: u32 = 0x0022_334D;
const COLOR_TEXT: u32 = 0x00F0_F5FF;
const COLOR_DIM: u32 = 0x0091_A5C3;
const COLOR_ACCENT: u32 = 0x0037_A0FF;
const COLOR_READY: u32 = 0x0045_D483;
const COLOR_FAILED: u32 = 0x00FF_6E6E;
const COLOR_PENDING: u32 = 0x0050_607A;
const COLOR_TRACK: u32 = 0x001B_2840;

static mut BAND_PIXELS: [u32; MAX_PRESENT_PIXELS] = [0; MAX_PRESENT_PIXELS];
static mut RECEIVE_BUFFER: [u8; MAX_IPC_PAYLOAD_BYTES] = [0; MAX_IPC_PAYLOAD_BYTES];
static mut SURFACE_INFO: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

#[derive(Clone, Copy)]
struct View {
    states: [StageProgress; STAGE_COUNT],
    details: [Text; STAGE_COUNT],
    mode: Text,
    error_component: Text,
    error_cause: Text,
    has_error: bool,
    ready: bool,
    reduced_motion: bool,
    phase: u32,
}

impl View {
    const fn new() -> Self {
        Self {
            states: [StageProgress::Pending; STAGE_COUNT],
            details: [Text::empty(); STAGE_COUNT],
            mode: Text::empty(),
            error_component: Text::empty(),
            error_cause: Text::empty(),
            has_error: false,
            ready: false,
            reduced_motion: false,
            phase: 0,
        }
    }

    fn apply(&mut self, message: StartupMessage<'_>) -> bool {
        match message {
            StartupMessage::Mode(mode) => {
                let mut next = Text::empty();
                next.set(mode.as_bytes());
                if next != self.mode {
                    self.mode = next;
                    true
                } else {
                    false
                }
            }
            StartupMessage::Progress {
                name,
                state,
                detail,
            } => {
                let Some(index) = stage_index(name) else {
                    return false;
                };
                let mut next_detail = Text::empty();
                next_detail.set(detail.as_bytes());
                let changed = self.states[index] != state || self.details[index] != next_detail;
                self.states[index] = state;
                self.details[index] = next_detail;
                changed
            }
            StartupMessage::Error { component, cause } => {
                self.error_component.set(component.as_bytes());
                self.error_cause.set(cause.as_bytes());
                self.has_error = true;
                true
            }
            StartupMessage::Ready => {
                if self.ready {
                    false
                } else {
                    self.ready = true;
                    true
                }
            }
            StartupMessage::ReducedMotion => {
                self.reduced_motion = true;
                true
            }
            StartupMessage::Continue | StartupMessage::Unknown => false,
        }
    }
}

#[inline]
unsafe fn syscall3(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;

    // Safety: the syscall gate preserves callee-saved registers and all
    // caller-saved registers are declared clobbered.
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

    // Safety: the syscall gate preserves callee-saved registers and all
    // caller-saved registers are declared clobbered.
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
    // Safety: every caller uses a plain-data repr(C) syscall record or buffer
    // for which all-zero bytes are a valid initial value.
    unsafe { core::mem::MaybeUninit::<T>::zeroed().assume_init() }
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;

    while offset < bytes.len() {
        let remaining = bytes.len() - offset;
        let length = remaining.min(256);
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

fn log_number(value: u64) {
    let mut buffer = [0u8; 24];
    let mut index = buffer.len();
    let mut current = value;

    if current == 0 {
        index -= 1;
        buffer[index] = b'0';
    } else {
        while current > 0 && index > 0 {
            index -= 1;
            buffer[index] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    write_bytes(&buffer[index..]);
}

/// Writes the overlay-ready marker in one syscall so service logs cannot
/// interleave inside the PID and ABI fields checked by the QEMU harness.
fn log_ready(pid: u64, version: u64) {
    const PREFIX: &[u8] = b"[STARTUP] Startup overlay ready, PID ";
    const MIDDLE: &[u8] = b", ABI 0x";
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut line = [0u8; 96];
    let mut length = 0usize;

    line[..PREFIX.len()].copy_from_slice(PREFIX);
    length += PREFIX.len();

    let mut digits = [0u8; 24];
    let mut start = digits.len();
    let mut current = pid;

    if current == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while current > 0 {
            start -= 1;
            digits[start] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    let number = &digits[start..];
    line[length..length + number.len()].copy_from_slice(number);
    length += number.len();
    line[length..length + MIDDLE.len()].copy_from_slice(MIDDLE);
    length += MIDDLE.len();

    let mut hex = [b'0'; 16];
    let mut value = version;

    for index in (0..16).rev() {
        hex[index] = HEX[(value & 0xf) as usize];
        value >>= 4;
    }

    line[length..length + hex.len()].copy_from_slice(&hex);
    length += hex.len();
    line[length] = b'.';
    length += 1;
    line[length] = b'\n';
    length += 1;
    write_bytes(&line[..length]);
}

fn log_hex(value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [b'0'; 16];
    let mut current = value;

    for index in (0..16).rev() {
        buffer[index] = DIGITS[(current & 0xf) as usize];
        current >>= 4;
    }

    write_bytes(b"0x");
    write_bytes(&buffer);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall3(SYS_EXIT, code, 0, 0) };

    loop {
        // Safety: SYS_EXIT never returns; spin in ring 3 only if it did.
        unsafe { asm!("pause", options(nomem, nostack)) }
    }
}

#[panic_handler]
fn panic_handler(info: &PanicInfo) -> ! {
    write_bytes(b"[STARTUP] PANIC: startup overlay aborted");

    if let Some(location) = info.location() {
        write_bytes(b" at ");
        write_bytes(location.file().as_bytes());
        write_bytes(b":");
        log_number(u64::from(location.line()));
    }

    write_bytes(b"\n");
    exit_process(70)
}

fn text_width(text: &[u8], scale: u32, max_chars: usize) -> i32 {
    let count = text.len().min(max_chars) as i32;
    count * (FONT_WIDTH as i32) * (scale as i32)
}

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

    let value = color & 0x00FF_FFFF;
    let stride = width as usize;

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
    let char_advance = (FONT_WIDTH as i32) * scale_i;
    let mut draw_x = x;
    let mut drawn = 0usize;

    for &byte in text {
        if drawn >= max_chars {
            break;
        }

        let bits = glyph(byte);
        if draw_x + char_advance > 0 && draw_x < width as i32 {
            for (row, row_bits) in bits.iter().enumerate() {
                if *row_bits == 0 {
                    continue;
                }
                let pixel_y = y + (row as i32) * scale_i;
                for column in 0..FONT_WIDTH {
                    if (row_bits >> (7 - column)) & 1 != 0 {
                        let pixel_x = draw_x + (column as i32) * scale_i;
                        fill_rect(
                            band, width, band_y, band_h, pixel_x, pixel_y, scale_i, scale_i, color,
                        );
                    }
                }
            }
        }

        draw_x += char_advance;
        drawn += 1;
    }
}

fn state_label(state: StageProgress) -> &'static str {
    match state {
        StageProgress::Starting => "Starting",
        StageProgress::Ready => "Ready",
        StageProgress::Failed => "Failed",
        StageProgress::Pending => "Pending",
    }
}

fn state_color(state: StageProgress) -> u32 {
    match state {
        StageProgress::Ready => COLOR_READY,
        StageProgress::Starting => COLOR_ACCENT,
        StageProgress::Failed => COLOR_FAILED,
        StageProgress::Pending => COLOR_PENDING,
    }
}

fn default_detail(state: StageProgress) -> &'static [u8] {
    match state {
        StageProgress::Starting => b"Starting...",
        StageProgress::Ready => b"Ready",
        StageProgress::Failed => b"Unavailable",
        StageProgress::Pending => b"Waiting",
    }
}

fn draw_frame_band(view: &View, band_y: u32, band_h: u32, band: &mut [u32]) {
    let width = unsafe { (*addr_of!(SURFACE_INFO)).width };
    let height = unsafe { (*addr_of!(SURFACE_INFO)).height };
    let screen_w = width as i32;
    let screen_h = height as i32;

    fill_rect(
        band,
        width,
        band_y,
        band_h,
        0,
        0,
        screen_w,
        screen_h,
        COLOR_BACKGROUND,
    );

    let panel_w = width.saturating_sub(48).min(680).max(1);
    let panel_h = height.saturating_sub(64).min(430).max(1);
    let panel_x = ((width.saturating_sub(panel_w)) / 2) as i32;
    let panel_y = ((height.saturating_sub(panel_h)) / 2) as i32;
    let panel_w_i = panel_w as i32;
    let panel_h_i = panel_h as i32;
    let compact = panel_w < 560 || height < 520;
    let pad = if compact { 22 } else { 32 };
    let content_x = panel_x + pad;
    let content_w = panel_w_i - pad * 2;

    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w_i,
        panel_h_i,
        COLOR_PANEL,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w_i,
        1,
        COLOR_PANEL_EDGE,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y + panel_h_i - 1,
        panel_w_i,
        1,
        COLOR_PANEL_EDGE,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        1,
        panel_h_i,
        COLOR_PANEL_EDGE,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x + panel_w_i - 1,
        panel_y,
        1,
        panel_h_i,
        COLOR_PANEL_EDGE,
    );

    let title_scale: u32 = if compact { 2 } else { 3 };
    let title_y = panel_y + if compact { 20 } else { 28 };
    let mark_w = 22 * (title_scale as i32);
    let mark_x = content_x;
    let mark_y = title_y + 4;
    let bar_h = if compact { 3 } else { 4 };
    for (index, color) in [COLOR_ACCENT, COLOR_READY, COLOR_TEXT, COLOR_ACCENT]
        .iter()
        .enumerate()
    {
        let bar_w = mark_w - (index as i32) * (mark_w / 6);
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            mark_x,
            mark_y + (index as i32) * (bar_h + 4),
            bar_w,
            bar_h,
            *color,
        );
    }
    let title_x = mark_x + mark_w + 14;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        title_x,
        title_y,
        title_scale,
        COLOR_TEXT,
        b"NOVA OS",
        8,
    );

    let subtitle = if view.has_error {
        "Startup needs attention"
    } else if view.ready {
        "Startup complete"
    } else {
        "Starting NOVA OS"
    };
    let subtitle_y = title_y + (FONT_HEIGHT as i32) * (title_scale as i32) + 6;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        content_x,
        subtitle_y,
        1,
        COLOR_DIM,
        subtitle.as_bytes(),
        60,
    );

    let mode_bytes = view.mode.as_bytes();
    let mode_display: &[u8] = if mode_bytes.is_empty() {
        b"Normal"
    } else {
        mode_bytes
    };
    let mut mode_line = [0u8; 28];
    let prefix = b"Mode: ";
    let mut mode_len = 0usize;
    for &byte in prefix {
        mode_line[mode_len] = byte;
        mode_len += 1;
    }
    for &byte in mode_display.iter().take(20) {
        mode_line[mode_len] = byte;
        mode_len += 1;
    }
    let mode_w = text_width(&mode_line[..mode_len], 1, 28);
    draw_text(
        band,
        width,
        band_y,
        band_h,
        panel_x + panel_w_i - pad - mode_w,
        subtitle_y,
        1,
        COLOR_ACCENT,
        &mode_line[..mode_len],
        28,
    );

    let divider_y = subtitle_y + (FONT_HEIGHT as i32) + 12;
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        content_x,
        divider_y,
        content_w,
        1,
        COLOR_PANEL_EDGE,
    );

    let rows_start = divider_y + 14;
    let row_h = if compact { 34 } else { 40 };
    let detail_x = content_x + 104;

    for (index, label) in STAGE_LABELS.iter().enumerate() {
        let row_y = rows_start + (index as i32) * row_h;
        let state = view.states[index];
        let status = state_label(state);
        let status_w = text_width(status.as_bytes(), 1, 12);
        let status_x = content_x + content_w - status_w;

        fill_rect(
            band,
            width,
            band_y,
            band_h,
            content_x,
            row_y + 4,
            10,
            10,
            state_color(state),
        );
        draw_text(
            band,
            width,
            band_y,
            band_h,
            content_x + 22,
            row_y,
            1,
            COLOR_TEXT,
            label.as_bytes(),
            12,
        );

        let detail = view.details[index].as_bytes();
        let detail_bytes = if detail.is_empty() {
            default_detail(state)
        } else {
            detail
        };
        let available = ((status_x - 14 - detail_x) / FONT_WIDTH as i32).max(0) as usize;
        draw_text(
            band,
            width,
            band_y,
            band_h,
            detail_x,
            row_y,
            1,
            COLOR_DIM,
            detail_bytes,
            available,
        );
        draw_text(
            band,
            width,
            band_y,
            band_h,
            status_x,
            row_y,
            1,
            state_color(state),
            status.as_bytes(),
            12,
        );
    }

    let bar_y = rows_start + (STAGE_COUNT as i32) * row_h + 8;
    let bar_h = if compact { 4 } else { 6 };
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        content_x,
        bar_y,
        content_w,
        bar_h,
        COLOR_TRACK,
    );

    let mut required_ready = 0u32;
    let mut required_total = 0u32;
    let mut required_failed = 0u32;
    for index in 0..STAGE_COUNT {
        if STAGE_REQUIRED[index] {
            required_total += 1;
            match view.states[index] {
                StageProgress::Ready => required_ready += 1,
                StageProgress::Failed => required_failed += 1,
                StageProgress::Pending | StageProgress::Starting => {}
            }
        }
    }

    if view.ready {
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            content_x,
            bar_y,
            content_w,
            bar_h,
            COLOR_READY,
        );
    } else if view.has_error || required_failed > 0 {
        let failure_w = (content_w / 3).max(24);
        let failure_x = content_x + content_w - failure_w;
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            failure_x,
            bar_y,
            failure_w,
            bar_h,
            COLOR_FAILED,
        );
    } else if view.reduced_motion {
        let segment = (content_w / 4).max(20);
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            content_x,
            bar_y,
            segment,
            bar_h,
            COLOR_ACCENT,
        );
    } else {
        let segment = (content_w / 4).max(20);
        let travel = (content_w - segment).max(0);
        let steps = 7i32;
        let phase = (view.phase as i32 % (steps * 2)).min(steps * 2 - 1);
        let position = if phase <= steps {
            (travel * phase) / steps
        } else {
            (travel * (steps * 2 - phase)) / steps
        };
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            content_x + position,
            bar_y,
            segment,
            bar_h,
            COLOR_ACCENT,
        );
    }

    let summary_y = bar_y + bar_h + 12;
    if view.has_error {
        let mut line = [0u8; 96];
        let mut length = 0usize;
        let component = view.error_component.as_bytes();
        if !component.is_empty() {
            for &byte in component.iter().take(24) {
                line[length] = byte;
                length += 1;
            }
            line[length] = b':';
            line[length + 1] = b' ';
            length += 2;
        }
        for &byte in view.error_cause.as_bytes().iter().take(64) {
            line[length] = byte;
            length += 1;
        }
        let max_chars = (content_w / FONT_WIDTH as i32).max(1) as usize;
        draw_text(
            band,
            width,
            band_y,
            band_h,
            content_x,
            summary_y,
            1,
            COLOR_FAILED,
            &line[..length],
            max_chars,
        );
    } else {
        let mut line = [0u8; 48];
        let mut length = 0usize;
        let text: &[u8] = if view.ready {
            b"All required services ready."
        } else {
            b"Required services ready: "
        };
        for &byte in text {
            line[length] = byte;
            length += 1;
        }
        if !view.ready {
            line[length] = b'0' + (required_ready.min(9) as u8);
            length += 1;
            line[length] = b'/';
            length += 1;
            line[length] = b'0' + (required_total.min(9) as u8);
            length += 1;
            line[length] = b'.';
            length += 1;
        }
        draw_text(
            band,
            width,
            band_y,
            band_h,
            content_x,
            summary_y,
            1,
            if view.ready { COLOR_READY } else { COLOR_DIM },
            &line[..length],
            48,
        );
    }

    let footer_y = panel_y + panel_h_i - 24;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        content_x,
        footer_y,
        1,
        COLOR_DIM,
        b"Pre-desktop startup",
        24,
    );
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Dirty {
    None,
    Header,
    Stage(usize),
    BarSummary,
    Bar,
    Full,
}

/// Screen layout values shared by the dirty-region helpers.
#[derive(Clone, Copy)]
struct Layout {
    height: u32,
    panel_y: i32,
    panel_h: i32,
    rows_start: i32,
    row_h: i32,
    bar_y: i32,
    bar_h: i32,
    summary_y: i32,
}

impl Layout {
    fn compute() -> Self {
        let (width, height) = unsafe {
            let info = &*addr_of!(SURFACE_INFO);
            (info.width, info.height)
        };
        let panel_w = width.saturating_sub(48).min(680).max(1);
        let panel_h = height.saturating_sub(64).min(430).max(1);
        let panel_y = ((height.saturating_sub(panel_h)) / 2) as i32;
        let compact = panel_w < 560 || height < 520;
        let title_scale: i32 = if compact { 2 } else { 3 };
        let title_y = panel_y + if compact { 20 } else { 28 };
        let subtitle_y = title_y + (FONT_HEIGHT as i32) * title_scale + 6;
        let divider_y = subtitle_y + (FONT_HEIGHT as i32) + 12;
        let rows_start = divider_y + 14;
        let row_h = if compact { 34 } else { 40 };
        let bar_y = rows_start + (STAGE_COUNT as i32) * row_h + 8;
        let bar_h = if compact { 4 } else { 6 };
        let summary_y = bar_y + bar_h + 12;

        Self {
            height,
            panel_y,
            panel_h: panel_h as i32,
            rows_start,
            row_h,
            bar_y,
            bar_h,
            summary_y,
        }
    }
}

fn clamp_region(top: i32, bottom: i32, height: u32) -> Option<(u32, u32)> {
    let top = top.max(0).min(height as i32);
    let bottom = bottom.max(top).min(height as i32);

    if top < bottom {
        Some((top as u32, bottom as u32))
    } else {
        None
    }
}

/// Presents one vertical band range. The framebuffer retains pixels outside
/// the range, so a progress update does not repaint the whole screen.
fn present_region(view: &View, top: u32, bottom: u32) -> bool {
    let (width, height) = unsafe {
        let info = &*addr_of!(SURFACE_INFO);
        (info.width, info.height)
    };

    if width == 0 || height == 0 || top >= bottom || bottom > height {
        return false;
    }

    let band_max = (MAX_PRESENT_PIXELS / width as usize).max(1) as u32;
    let mut y = top;

    while y < bottom {
        let band_h = band_max.min(bottom - y);
        let count = width as usize * band_h as usize;
        if count > MAX_PRESENT_PIXELS {
            return false;
        }

        // Safety: the static band buffer is owned by this single task and the
        // slice length is bounded by MAX_PRESENT_PIXELS.
        let band =
            unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(BAND_PIXELS).cast(), count) };
        draw_frame_band(view, y, band_h, band);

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
            log_text("[STARTUP] Surface present failed: ");
            log_hex(result);
            log_text("\n");
            return false;
        }

        y += band_h;
    }

    true
}

fn present_frame(view: &View) -> bool {
    let height = unsafe { (*addr_of!(SURFACE_INFO)).height };

    if height == 0 {
        return false;
    }

    present_region(view, 0, height)
}

fn present_dirty(view: &View, dirty: Dirty) -> bool {
    if dirty == Dirty::None {
        return true;
    }

    if dirty == Dirty::Full {
        return present_frame(view);
    }

    let layout = Layout::compute();
    let height = layout.height;
    let panel_bottom = layout.panel_y + layout.panel_h;
    let region = match dirty {
        Dirty::Header => clamp_region(layout.panel_y - 2, layout.rows_start, height),
        Dirty::Stage(index) => {
            let row_y = layout.rows_start + (index as i32) * layout.row_h;
            clamp_region(row_y - 2, row_y + layout.row_h, height)
        }
        Dirty::BarSummary => clamp_region(
            layout.rows_start + (STAGE_COUNT as i32) * layout.row_h,
            (layout.summary_y + FONT_HEIGHT as i32 + 6).min(panel_bottom),
            height,
        ),
        Dirty::Bar => clamp_region(
            layout.bar_y - 2,
            layout.bar_y + layout.bar_h + 2,
            height,
        ),
        Dirty::None | Dirty::Full => None,
    };

    match region {
        Some((top, bottom)) => present_region(view, top, bottom),
        None => present_frame(view),
    }
}

/// Receives one supervisor message, returning the payload length or `None` on
/// a bounded timeout. Any transport error is returned as a raw status.
fn receive_message(timeout_ticks: u64) -> Result<Option<usize>, u64> {
    let request = IpcReceiveRequest {
        header: nova_syscall::RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: ENDPOINT_HANDLE,
        payload_ptr: addr_of_mut!(RECEIVE_BUFFER).cast::<u8>() as u64,
        payload_len: MAX_IPC_PAYLOAD_BYTES as u32,
        reserved2: 0,
        timeout_ticks,
    };
    let mut response: IpcReceiveResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            (&raw const request) as u64,
            size_of::<IpcReceiveRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };

    if is_error(result) {
        return Err(result);
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(result);
    }
    if response.header.status == STATUS_TIMEOUT {
        return Ok(None);
    }
    if response.header.status != STATUS_OK {
        return Err(response.header.status as u64);
    }
    if response.handle_count != 0 || response.reply_handle != 0 {
        return Err(0xdead);
    }
    let length = response.payload_len as usize;
    if length > MAX_IPC_PAYLOAD_BYTES {
        return Err(0xbeef);
    }
    Ok(Some(length))
}

fn handle_message(view: &mut View, length: usize) -> Dirty {
    // Safety: the receive syscall copied `length` bounded bytes into the
    // static request buffer and this task is its only user.
    let payload =
        unsafe { core::slice::from_raw_parts(addr_of!(RECEIVE_BUFFER).cast::<u8>(), length) };
    let message = parse_message(payload);
    if let StartupMessage::Error { component, cause } = message {
        log_text("[STARTUP] Startup ERROR: ");
        log_text(component);
        log_text(": ");
        log_text(cause);
        log_text("\n");
    }
    if !view.apply(message) {
        return Dirty::None;
    }

    match message {
        StartupMessage::Mode(_) => Dirty::Header,
        StartupMessage::Progress { name, .. } => match stage_index(name) {
            Some(index) => Dirty::Stage(index),
            None => Dirty::None,
        },
        StartupMessage::Error { .. } | StartupMessage::Ready => Dirty::Full,
        StartupMessage::ReducedMotion => Dirty::Bar,
        StartupMessage::Continue | StartupMessage::Unknown => Dirty::None,
    }
}

/// Holds the completed screen without repainting while the bounded wait ticks
/// elapse. The framebuffer stays static so a screendump sees one full frame.
fn hold_completed_frame() {
    for _ in 0..READY_HOLD_STEPS {
        let _ = receive_message(READY_STEP_TICKS);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[STARTUP] User-space startup entry.\n");

    let pid = unsafe { syscall3(SYS_GETPID, 0, 0, 0) };
    let version = unsafe { syscall3(SYS_VERSION, 0, 0, 0) };

    let info_result = unsafe {
        syscall3(
            SYS_SURFACE_INFO,
            addr_of_mut!(SURFACE_INFO) as u64,
            SURFACE_INFO_BYTES,
            0,
        )
    };
    if is_error(info_result) {
        log_text("[STARTUP] Surface ownership was not granted: ");
        log_hex(info_result);
        log_text("\n");
        exit_process(2);
    }

    let info = unsafe { *(&*addr_of!(SURFACE_INFO)) };
    if info.format != SURFACE_FORMAT_XRGB8888
        || info.bytes_per_pixel != 4
        || info.width < 320
        || info.height < 240
        || info.max_present_pixels < 1
    {
        log_text("[STARTUP] Unsupported surface geometry.\n");
        exit_process(3);
    }

    let mut view = View::new();
    if !present_frame(&view) {
        exit_process(4);
    }

    log_ready(pid, version);

    let mut elapsed_ticks = 0u64;

    loop {
        match receive_message(FRAME_TICKS) {
            Ok(Some(length)) => {
                let changed = handle_message(&mut view, length);
                if view.has_error {
                    let _ = present_frame(&view);
                    log_text("[STARTUP] Startup ERROR screen displayed; holding.\n");
                    hold_completed_frame();
                    log_text("[STARTUP] Startup error screen held; exiting.\n");
                    exit_process(10);
                }
                if view.ready {
                    let _ = present_frame(&view);
                    log_text("[STARTUP] Startup READY received; completed state displayed.\n");
                    hold_completed_frame();
                    log_text("[STARTUP] Startup complete; handing off.\n");
                    exit_process(0);
                }
                let _ = match changed {
                    Dirty::Stage(index) => {
                        present_dirty(&view, Dirty::Stage(index))
                            && present_dirty(&view, Dirty::BarSummary)
                    }
                    other => present_dirty(&view, other),
                };
            }
            Ok(None) => {
                elapsed_ticks += FRAME_TICKS;
                if elapsed_ticks >= STARTUP_TIMEOUT_TICKS {
                    log_text("[STARTUP] Startup TIMEOUT waiting for supervisor.\n");
                    exit_process(9);
                }
                if !view.reduced_motion {
                    view.phase = view.phase.wrapping_add(1);
                    if view.phase % 2 == 0 && !present_dirty(&view, Dirty::Bar) {
                        exit_process(5);
                    }
                }
            }
            Err(status) => {
                log_text("[STARTUP] Startup receive failed: ");
                log_hex(status);
                log_text("\n");
                exit_process(6);
            }
        }
    }
}
