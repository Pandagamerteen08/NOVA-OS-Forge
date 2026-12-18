//! Native NOVA neutral session landing screen.
//!
//! This freestanding ring-3 program is the normal post-startup experience
//! before any desktop environment exists. It owns the kernel-granted
//! full-screen surface and input queues, renders a neutral NOVA landing screen
//! with real uptime/status data, displays a software pointer cursor from PS/2
//! mouse events, and exits with status 42 when the user requests Terminal with
//! Ctrl+Alt+T. The supervisor owns the Terminal launch handoff. This program
//! never launches Terminal itself and never draws a taskbar, dock, launcher,
//! window, or desktop shell.

#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use nova_syscall::key as key_code;
use nova_syscall::{
    ABI_RECORD_VERSION, INPUT_POLL_KEYBOARD, INPUT_POLL_POINTER, INPUT_POLL_REQUEST_BYTES,
    INPUT_POLL_RESPONSE_BYTES, INPUT_STATUS_REQUEST_BYTES, INPUT_STATUS_RESPONSE_BYTES,
    InputPollRequest, InputPollResponse, InputStatusRequest, InputStatusResponse, KeyEventRecord,
    MODIFIER_ALT, MODIFIER_CTRL, PointerEventRecord, RecordHeader, STATUS_OK,
    SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES,
    SURFACE_PRESENT_BYTES, SYS_EXIT, SYS_GETPID, SYS_INPUT_POLL, SYS_INPUT_STATUS,
    SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_UPTIME_INFO, SYS_VERSION, SYS_WRITE, SYS_YIELD,
    SurfaceInfo, SurfacePresent, UPTIME_INFO_BYTES, UptimeInfo, VERSION_VALUE, is_error,
};
use nova_terminal::font::{FONT_HEIGHT, FONT_WIDTH, glyph};

/// Largest single surface rectangle accepted by the kernel display service.
const MAX_PRESENT_PIXELS: usize = 16_384;

/// Software cursor height in pixels.
const CURSOR_HEIGHT: i32 = 18;

/// Software cursor width in pixels.
const CURSOR_WIDTH: i32 = 12;

const COLOR_BACKGROUND: u32 = 0x0009_0e1c;
const COLOR_PANEL: u32 = 0x0010_1828;
const COLOR_PANEL_EDGE: u32 = 0x0022_334d;
const COLOR_TEXT: u32 = 0x00f0_f5ff;
const COLOR_DIM: u32 = 0x0091_a5c3;
const COLOR_ACCENT: u32 = 0x0037_a0ff;
const COLOR_READY: u32 = 0x0045_d483;
const COLOR_CURSOR: u32 = 0x00ff_ffff;
const COLOR_CURSOR_SHADOW: u32 = 0x0000_0000;

/// Crisp arrow cursor bitmap. Bit 11 is the leftmost pixel of each row.
const CURSOR_SHAPE: [u16; CURSOR_HEIGHT as usize] = [
    0b1000_0000_0000,
    0b1100_0000_0000,
    0b1110_0000_0000,
    0b1111_0000_0000,
    0b1111_1000_0000,
    0b1111_1100_0000,
    0b1111_1110_0000,
    0b1111_1111_0000,
    0b1111_1111_1000,
    0b1111_1111_1100,
    0b1111_1111_1110,
    0b1111_1110_0000,
    0b1111_0110_0000,
    0b1110_0011_0000,
    0b1100_0011_0000,
    0b1000_0001_1000,
    0b0000_0001_1000,
    0b0000_0001_1000,
];

static mut BAND_PIXELS: [u32; MAX_PRESENT_PIXELS] = [0; MAX_PRESENT_PIXELS];
static mut SURFACE_INFO: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

/// Mutable view state owned by the single session task.
struct State {
    width: u32,
    height: u32,
    max_present_pixels: u32,
    cursor_x: i32,
    cursor_y: i32,
    pointer_buttons: u8,
    input_status_known: bool,
    keyboard_ready: bool,
    mouse_ready: bool,
    uptime_available: bool,
    uptime_seconds: u64,
}

/// Screen geometry shared by drawing and targeted repaint operations.
#[derive(Clone, Copy)]
struct Layout {
    compact: bool,
    panel_x: i32,
    panel_y: i32,
    panel_w: i32,
    panel_h: i32,
    content_x: i32,
    content_w: i32,
    title_y: i32,
    title_scale: u32,
    subtitle_y: i32,
    divider_y: i32,
    clock_y: i32,
    clock_scale: u32,
    status_y: i32,
    shortcut_y: i32,
    footer_y: i32,
}

impl Layout {
    fn compute(width: u32, height: u32) -> Self {
        let panel_w = width.saturating_sub(48).min(680).max(1);
        let panel_h = height.saturating_sub(64).min(520).max(1);
        let panel_x = (width.saturating_sub(panel_w) / 2) as i32;
        let panel_y = (height.saturating_sub(panel_h) / 2) as i32;
        let panel_w_i = panel_w as i32;
        let panel_h_i = panel_h as i32;
        let compact = panel_w < 600 || height < 560;
        let pad = if compact { 22 } else { 32 };
        let content_x = panel_x + pad;
        let content_w = panel_w_i - pad * 2;
        let title_scale: u32 = if compact { 2 } else { 3 };
        let title_y = panel_y + if compact { 20 } else { 28 };
        let subtitle_y = title_y + (FONT_HEIGHT as i32) * (title_scale as i32) + 6;
        let divider_y = subtitle_y + (FONT_HEIGHT as i32) + 12;
        let clock_y = divider_y + 22;
        let clock_scale: u32 = if compact { 1 } else { 2 };
        let status_y = clock_y + (FONT_HEIGHT as i32) * (clock_scale as i32) + 16;
        let shortcut_y = status_y + (FONT_HEIGHT as i32) * 2 + 22;
        let footer_y = panel_y + panel_h_i - 24;

        Self {
            compact,
            panel_x,
            panel_y,
            panel_w: panel_w_i,
            panel_h: panel_h_i,
            content_x,
            content_w,
            title_y,
            title_scale,
            subtitle_y,
            divider_y,
            clock_y,
            clock_scale,
            status_y,
            shortcut_y,
            footer_y,
        }
    }
}

/// Fixed-size log line builder so each marker is emitted in one `SYS_WRITE`.
struct LogLine {
    bytes: [u8; 192],
    len: usize,
}

impl LogLine {
    const fn new() -> Self {
        Self {
            bytes: [0; 192],
            len: 0,
        }
    }

    fn push_str(&mut self, text: &[u8]) {
        for &byte in text {
            if self.len < self.bytes.len() {
                self.bytes[self.len] = byte;
                self.len += 1;
            }
        }
    }

    fn push_u64(&mut self, mut value: u64) {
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

        self.push_str(&digits[index..]);
    }

    fn push_i64(&mut self, value: i64) {
        if value < 0 {
            self.push_str(b"-");
            self.push_u64(value.unsigned_abs());
        } else {
            self.push_u64(value as u64);
        }
    }

    fn push_hex_u64(&mut self, mut value: u64) {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut buffer = [b'0'; 16];

        for index in (0..16).rev() {
            buffer[index] = DIGITS[(value & 0xf) as usize];
            value >>= 4;
        }

        self.push_str(&buffer);
    }

    fn emit(&self) {
        write_bytes(&self.bytes[..self.len]);
    }
}

#[inline]
unsafe fn syscall3(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;

    // Safety: the kernel syscall gate preserves callee-saved registers and all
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

    // Safety: the syscall gate preserves callee-saved registers and clobbers
    // only caller-saved registers declared here.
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

fn ptr_u64<T>(pointer: *const T) -> u64 {
    pointer as u64
}

fn ptr_mut_u64<T>(pointer: *mut T) -> u64 {
    pointer as u64
}

fn zeroed<T>() -> T {
    // Safety: every caller uses a plain-data repr(C) syscall record for which
    // all-zero bytes are a valid initial value.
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

fn log_hex(value: u64) {
    let mut line = LogLine::new();
    line.push_str(b"0x");
    line.push_hex_u64(value);
    line.emit();
}

fn log_number(value: u64) {
    let mut line = LogLine::new();
    line.push_u64(value);
    line.emit();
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
    write_bytes(b"[SESSION] PANIC: neutral session aborted");

    if let Some(location) = info.location() {
        write_bytes(b" at ");
        write_bytes(location.file().as_bytes());
        write_bytes(b":");
        log_number(u64::from(location.line()));
    }

    write_bytes(b"\n");
    exit_process(70)
}

/// Queries keyboard and pointer readiness through the extended input ABI.
fn query_input_status() -> (bool, bool, bool) {
    let request = InputStatusRequest {
        header: RecordHeader::new(INPUT_STATUS_REQUEST_BYTES as u32),
    };
    let mut response = zeroed::<InputStatusResponse>();
    let result = unsafe {
        syscall4(
            SYS_INPUT_STATUS,
            ptr_u64(&request),
            INPUT_STATUS_REQUEST_BYTES,
            ptr_mut_u64(&mut response),
            INPUT_STATUS_RESPONSE_BYTES,
        )
    };

    if result != 0
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return (false, false, false);
    }

    (
        true,
        response.keyboard_ready != 0,
        response.mouse_ready != 0,
    )
}

/// Copies the newest ready input events without blocking.
struct PolledInput {
    flags: u32,
    keyboard_ready: bool,
    mouse_ready: bool,
    keyboard: KeyEventRecord,
    pointer: PointerEventRecord,
}

fn poll_input() -> Result<PolledInput, u64> {
    let request = InputPollRequest {
        header: RecordHeader::new(INPUT_POLL_REQUEST_BYTES as u32),
        flags: 0,
        reserved: 0,
    };
    let mut response = zeroed::<InputPollResponse>();
    let result = unsafe {
        syscall4(
            SYS_INPUT_POLL,
            ptr_u64(&request),
            INPUT_POLL_REQUEST_BYTES,
            ptr_mut_u64(&mut response),
            INPUT_POLL_RESPONSE_BYTES,
        )
    };

    if result != 0 {
        return Err(result);
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(8);
    }
    if response.header.status != STATUS_OK {
        return Err(9);
    }

    Ok(PolledInput {
        flags: response.flags,
        keyboard_ready: response.keyboard_ready != 0,
        mouse_ready: response.mouse_ready != 0,
        keyboard: response.keyboard,
        pointer: response.pointer,
    })
}

/// Refreshes monotonic uptime. Returns true when the displayed value changed.
fn refresh_uptime(state: &mut State) -> bool {
    let mut uptime = zeroed::<UptimeInfo>();
    let result = unsafe {
        syscall3(
            SYS_UPTIME_INFO,
            ptr_mut_u64(&mut uptime),
            UPTIME_INFO_BYTES,
            0,
        )
    };
    let available = result == 0 && uptime.available != 0;
    let seconds = if available { uptime.seconds } else { 0 };
    let changed = state.uptime_available != available || state.uptime_seconds != seconds;
    state.uptime_available = available;
    state.uptime_seconds = seconds;
    changed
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

    let value = color & 0x00ff_ffff;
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

fn draw_cursor(
    band: &mut [u32],
    width: u32,
    band_y: u32,
    band_h: u32,
    cursor_x: i32,
    cursor_y: i32,
) {
    for pass in 0..2 {
        let offset = if pass == 0 { 1 } else { 0 };
        let color = if pass == 0 {
            COLOR_CURSOR_SHADOW
        } else {
            COLOR_CURSOR
        };

        for (row, mask) in CURSOR_SHAPE.iter().enumerate() {
            for column in 0..CURSOR_WIDTH {
                let bit = 11 - column as u32;
                if (mask >> bit) & 1 != 0 {
                    fill_rect(
                        band,
                        width,
                        band_y,
                        band_h,
                        cursor_x + column + offset,
                        cursor_y + row as i32 + offset,
                        1,
                        1,
                        color,
                    );
                }
            }
        }
    }
}

fn push_decimal(buffer: &mut [u8], length: &mut usize, mut value: u64) {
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

    for &byte in &digits[index..] {
        if *length < buffer.len() {
            buffer[*length] = byte;
            *length += 1;
        }
    }
}

fn push_two_digits(buffer: &mut [u8], length: &mut usize, value: u64) {
    if *length + 2 <= buffer.len() {
        buffer[*length] = b'0' + ((value / 10) % 10) as u8;
        buffer[*length + 1] = b'0' + (value % 10) as u8;
        *length += 2;
    }
}

fn format_uptime(state: &State, buffer: &mut [u8; 48]) -> usize {
    if !state.uptime_available {
        let text = b"Uptime unavailable";
        buffer[..text.len()].copy_from_slice(text);
        return text.len();
    }

    let mut length = 0usize;

    for &byte in b"Uptime " {
        buffer[length] = byte;
        length += 1;
    }

    let total = state.uptime_seconds;
    push_decimal(buffer, &mut length, total / 3600);
    if length < buffer.len() {
        buffer[length] = b':';
        length += 1;
    }
    push_two_digits(buffer, &mut length, (total / 60) % 60);
    if length < buffer.len() {
        buffer[length] = b':';
        length += 1;
    }
    push_two_digits(buffer, &mut length, total % 60);
    length
}

fn status_text<'a>(
    known: bool,
    ready: bool,
    ready_text: &'a [u8],
    absent_text: &'a [u8],
    unavailable_text: &'a [u8],
) -> &'a [u8] {
    if !known {
        unavailable_text
    } else if ready {
        ready_text
    } else {
        absent_text
    }
}

fn draw_frame_band(state: &State, band_y: u32, band_h: u32, band: &mut [u32]) {
    let width = state.width;
    let height = state.height;
    let layout = Layout::compute(width, height);

    fill_rect(
        band,
        width,
        band_y,
        band_h,
        0,
        0,
        width as i32,
        height as i32,
        COLOR_BACKGROUND,
    );

    fill_rect(
        band,
        width,
        band_y,
        band_h,
        layout.panel_x,
        layout.panel_y,
        layout.panel_w,
        layout.panel_h,
        COLOR_PANEL,
    );

    for (x, y, rect_w, rect_h) in [
        (layout.panel_x, layout.panel_y, layout.panel_w, 1),
        (
            layout.panel_x,
            layout.panel_y + layout.panel_h - 1,
            layout.panel_w,
            1,
        ),
        (layout.panel_x, layout.panel_y, 1, layout.panel_h),
        (
            layout.panel_x + layout.panel_w - 1,
            layout.panel_y,
            1,
            layout.panel_h,
        ),
    ] {
        fill_rect(
            band,
            width,
            band_y,
            band_h,
            x,
            y,
            rect_w,
            rect_h,
            COLOR_PANEL_EDGE,
        );
    }

    let mark_w = 22 * (layout.title_scale as i32);
    let mark_x = layout.content_x;
    let mark_y = layout.title_y + 4;
    let bar_h = if layout.compact { 3 } else { 4 };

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
        layout.title_y,
        layout.title_scale,
        COLOR_TEXT,
        b"NOVA OS",
        8,
    );
    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.subtitle_y,
        1,
        COLOR_DIM,
        b"Neutral session - no desktop shell",
        40,
    );

    let mode_text = b"Pre-desktop";
    let mode_w = mode_text.len() as i32 * FONT_WIDTH as i32;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.panel_x + layout.panel_w - if layout.compact { 22 } else { 32 } - mode_w,
        layout.subtitle_y,
        1,
        COLOR_ACCENT,
        mode_text,
        12,
    );

    fill_rect(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.divider_y,
        layout.content_w,
        1,
        COLOR_PANEL_EDGE,
    );

    let mut clock = [0u8; 48];
    let clock_len = format_uptime(state, &mut clock);
    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.clock_y,
        layout.clock_scale,
        COLOR_TEXT,
        &clock[..clock_len],
        40,
    );

    let keyboard_status = status_text(
        state.input_status_known,
        state.keyboard_ready,
        b"Keyboard ready",
        b"Keyboard absent",
        b"Keyboard status unavailable",
    );
    let mouse_status = status_text(
        state.input_status_known,
        state.mouse_ready,
        b"Pointer ready",
        b"Pointer absent",
        b"Pointer status unavailable",
    );

    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.status_y,
        1,
        if state.input_status_known && state.keyboard_ready {
            COLOR_READY
        } else {
            COLOR_DIM
        },
        keyboard_status,
        40,
    );
    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.status_y + FONT_HEIGHT as i32 + 4,
        1,
        if state.input_status_known && state.mouse_ready {
            COLOR_READY
        } else {
            COLOR_DIM
        },
        mouse_status,
        40,
    );

    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.shortcut_y,
        1,
        COLOR_ACCENT,
        b"Keyboard shortcuts",
        32,
    );
    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.shortcut_y + FONT_HEIGHT as i32 + 10,
        1,
        COLOR_TEXT,
        b"Ctrl+Alt+T   Open Terminal",
        40,
    );
    let help_lines: [&[u8]; 8] = [
        b"Ctrl+Alt+Q   Close Terminal or window",
        b"Ctrl+Alt+W   Open two-window test",
        b"Ctrl+Alt+F   Open Files",
        b"Ctrl+Alt+S   Open Settings",
        b"Ctrl+Alt+M   Open System Monitor",
        b"Ctrl+Alt+P   Open Package Manager",
        b"Ctrl+Alt+H   Open Help",
        b"Terminal starts only on request.",
    ];
    for (index, line) in help_lines.iter().enumerate() {
        draw_text(
            band,
            width,
            band_y,
            band_h,
            layout.content_x,
            layout.shortcut_y + (FONT_HEIGHT as i32 + 10) * (index as i32 + 1),
            1,
            if index == 7 { COLOR_DIM } else { COLOR_TEXT },
            line,
            48,
        );
    }

    draw_text(
        band,
        width,
        band_y,
        band_h,
        layout.content_x,
        layout.footer_y,
        1,
        COLOR_DIM,
        b"Neutral session - no windows or panels",
        48,
    );

    draw_cursor(band, width, band_y, band_h, state.cursor_x, state.cursor_y);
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

/// Presents one vertical band range using bounded full-width bands.
fn present_region(state: &State, top: u32, bottom: u32) -> bool {
    if state.width == 0
        || state.height == 0
        || top >= bottom
        || bottom > state.height
        || state.max_present_pixels < state.width
    {
        return false;
    }

    let band_max = (state.max_present_pixels as usize / state.width as usize).max(1) as u32;
    let mut y = top;

    while y < bottom {
        let band_h = band_max.min(bottom - y);
        let count = state.width as usize * band_h as usize;

        if count > MAX_PRESENT_PIXELS || count > state.max_present_pixels as usize {
            return false;
        }

        // Safety: the static band buffer is owned by this single task and the
        // slice length is bounded by MAX_PRESENT_PIXELS.
        let band = unsafe {
            core::slice::from_raw_parts_mut(addr_of_mut!(BAND_PIXELS).cast::<u32>(), count)
        };
        draw_frame_band(state, y, band_h, band);

        let descriptor = SurfacePresent {
            x: 0,
            y,
            width: state.width,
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
            let mut line = LogLine::new();
            line.push_str(b"[SESSION] Surface present failed: ");
            line.push_str(b"0x");
            line.push_hex_u64(result);
            line.push_str(b".\n");
            line.emit();
            return false;
        }

        y += band_h;
    }

    true
}

fn present_frame(state: &State) -> bool {
    present_region(state, 0, state.height)
}

fn log_pointer_event(event: PointerEventRecord, state: &State) {
    let mut line = LogLine::new();
    line.push_str(b"[SESSION] Pointer event dx=");
    line.push_i64(i64::from(event.dx));
    line.push_str(b" dy=");
    line.push_i64(i64::from(event.dy));
    line.push_str(b" buttons=");
    line.push_u64(u64::from(event.buttons));
    line.push_str(b" wheel=");
    line.push_i64(i64::from(event.wheel));
    line.push_str(b" cursor=");
    line.push_i64(i64::from(state.cursor_x));
    line.push_str(b",");
    line.push_i64(i64::from(state.cursor_y));
    line.push_str(b".\n");
    line.emit();
}

/// Applies one pointer event and returns true when the cursor moved.
fn apply_pointer_event(state: &mut State, event: PointerEventRecord) -> bool {
    let old_x = state.cursor_x;
    let old_y = state.cursor_y;
    let max_x = state.width.saturating_sub(1) as i32;
    let max_y = state.height.saturating_sub(1) as i32;

    state.pointer_buttons = event.buttons;
    state.cursor_x = (old_x + i32::from(event.dx)).max(0).min(max_x);
    state.cursor_y = (old_y + i32::from(event.dy)).max(0).min(max_y);

    log_pointer_event(event, state);
    state.cursor_x != old_x || state.cursor_y != old_y
}

fn present_cursor_regions(state: &State, old_y: i32) -> bool {
    let mut ok = true;

    // Redraw the old cursor strip with the current state, which erases the old
    // arrow because the cursor has already moved to its new position.
    if let Some((top, bottom)) = clamp_region(old_y - 1, old_y + CURSOR_HEIGHT + 1, state.height) {
        ok &= present_region(state, top, bottom);
    }

    if let Some((top, bottom)) = clamp_region(
        state.cursor_y - 1,
        state.cursor_y + CURSOR_HEIGHT + 1,
        state.height,
    ) {
        ok &= present_region(state, top, bottom);
    }

    ok
}

fn log_ready(pid: u64, version: u64) {
    let mut line = LogLine::new();
    line.push_str(b"[SESSION] Neutral session ready, PID ");
    line.push_u64(pid);
    line.push_str(b", ABI 0x");
    line.push_hex_u64(version);
    line.push_str(b".\n");
    line.emit();
}

fn log_screen_presented(width: u32, height: u32) {
    let mut line = LogLine::new();
    line.push_str(b"[SESSION] Neutral session screen presented: ");
    line.push_u64(u64::from(width));
    line.push_str(b"x");
    line.push_u64(u64::from(height));
    line.push_str(b".\n");
    line.emit();
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SESSION] User-space session entry.\n");

    let pid = unsafe { syscall3(SYS_GETPID, 0, 0, 0) };

    if is_error(pid) {
        log_text("[SESSION] SYS_GETPID failed.\n");
        exit_process(2);
    }

    let version = unsafe { syscall3(SYS_VERSION, 0, 0, 0) };

    if version != VERSION_VALUE {
        log_text("[SESSION] Syscall ABI mismatch.\n");
        exit_process(3);
    }

    let info_result = unsafe {
        syscall3(
            SYS_SURFACE_INFO,
            addr_of_mut!(SURFACE_INFO) as u64,
            SURFACE_INFO_BYTES,
            0,
        )
    };

    if is_error(info_result) {
        log_text("[SESSION] Surface ownership was not granted: ");
        log_hex(info_result);
        log_text("\n");
        exit_process(4);
    }

    let info = unsafe { *(&raw const SURFACE_INFO) };

    if info.format != SURFACE_FORMAT_XRGB8888
        || info.bytes_per_pixel != 4
        || info.width < 320
        || info.height < 240
        || info.max_present_pixels < info.width
    {
        log_text("[SESSION] Unsupported surface geometry.\n");
        exit_process(5);
    }

    let (status_known, keyboard_ready, mouse_ready) = query_input_status();
    let mut state = State {
        width: info.width,
        height: info.height,
        max_present_pixels: info.max_present_pixels.min(MAX_PRESENT_PIXELS as u32),
        cursor_x: (info.width / 2) as i32,
        cursor_y: (info.height / 2) as i32,
        pointer_buttons: 0,
        input_status_known: status_known,
        keyboard_ready,
        mouse_ready,
        uptime_available: false,
        uptime_seconds: 0,
    };
    let _ = refresh_uptime(&mut state);

    if !present_frame(&state) {
        exit_process(6);
    }

    log_screen_presented(state.width, state.height);
    log_ready(pid, version);

    let mut idle_counter = 0u32;

    loop {
        match poll_input() {
            Ok(poll) => {
                let readiness_changed = !state.input_status_known
                    || state.keyboard_ready != poll.keyboard_ready
                    || state.mouse_ready != poll.mouse_ready;

                if readiness_changed {
                    state.input_status_known = true;
                    state.keyboard_ready = poll.keyboard_ready;
                    state.mouse_ready = poll.mouse_ready;
                    let layout = Layout::compute(state.width, state.height);
                    if let Some((top, bottom)) = clamp_region(
                        layout.status_y - 2,
                        layout.status_y + (FONT_HEIGHT as i32) * 2 + 8,
                        state.height,
                    ) {
                        let _ = present_region(&state, top, bottom);
                    }
                }

                if poll.flags & INPUT_POLL_KEYBOARD != 0 {
                    let event = poll.keyboard;
                    let chord = event.modifiers & (MODIFIER_CTRL | MODIFIER_ALT)
                        == (MODIFIER_CTRL | MODIFIER_ALT);
                    if event.pressed != 0 && event.code == key_code::SHORTCUT_FOCUS_TERMINAL {
                        log_text("[SESSION] Terminal launch requested via Ctrl+Alt+T.\n");
                        exit_process(42);
                    } else if event.pressed != 0 && chord {
                        match event.code {
                            key_code::SHORTCUT_WINDOW_TEST => {
                                log_text("[SESSION] Window test launch requested via Ctrl+Alt+W.\n");
                                exit_process(43);
                            }
                            key_code::SHORTCUT_FILES => {
                                log_text("[SESSION] Files launch requested via Ctrl+Alt+F.\n");
                                exit_process(44);
                            }
                            key_code::SHORTCUT_SETTINGS => {
                                log_text("[SESSION] Settings launch requested via Ctrl+Alt+S.\n");
                                exit_process(45);
                            }
                            key_code::SHORTCUT_SYSTEM_MONITOR => {
                                log_text("[SESSION] System Monitor launch requested via Ctrl+Alt+M.\n");
                                exit_process(46);
                            }
                            key_code::SHORTCUT_PACKAGE_MANAGER => {
                                log_text("[SESSION] Package Manager launch requested via Ctrl+Alt+P.\n");
                                exit_process(47);
                            }
                            key_code::SHORTCUT_HELP => {
                                log_text("[SESSION] Help launch requested via Ctrl+Alt+H.\n");
                                exit_process(48);
                            }
                            _ => {}
                        }
                    }
                }

                if poll.flags & INPUT_POLL_POINTER != 0 {
                    let old_y = state.cursor_y;
                    let moved = apply_pointer_event(&mut state, poll.pointer);
                    if moved && !present_cursor_regions(&state, old_y) {
                        exit_process(7);
                    }
                }

                if poll.flags & (INPUT_POLL_KEYBOARD | INPUT_POLL_POINTER) != 0 {
                    continue;
                }
            }
            Err(status) => {
                log_text("[SESSION] Input poll failed: ");
                log_hex(status);
                log_text("\n");
                exit_process(8);
            }
        }

        idle_counter = idle_counter.wrapping_add(1);
        if idle_counter % 64 == 0 && refresh_uptime(&mut state) {
            let layout = Layout::compute(state.width, state.height);
            let top = layout.clock_y - 2;
            let bottom = layout.clock_y + (FONT_HEIGHT as i32) * (layout.clock_scale as i32) + 2;
            if let Some((top, bottom)) = clamp_region(top, bottom, state.height)
                && !present_region(&state, top, bottom)
            {
                exit_process(9);
            }
        }

        let yield_result = unsafe { syscall3(SYS_YIELD, 0, 0, 0) };
        if is_error(yield_result) {
            log_text("[SESSION] SYS_YIELD failed: ");
            log_hex(yield_result);
            log_text("\n");
            exit_process(10);
        }
    }
}
