//! NOVA Package Manager — pre-desktop package service client.
//!
//! Resolves the package service through the service-manager registry and
//! requests its installed-package list with a bounded fixed request. It never
//! reports an install, update or removal that the trusted package service did
//! not confirm. If the package service is not started or does not speak the
//! expected bounded protocol, the window states that truthfully.

#![no_std]
#![no_main]

#[path = "../../pre-desktop-common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    AppWindow, COLOR_ACCENT, COLOR_ERROR, COLOR_MUTED, COLOR_OK, COLOR_SELECTED, COLOR_TEXT,
    DisplayClient, KEY_DOWN, KEY_ESCAPE, KEY_UP, call_endpoint, draw_chrome, draw_text,
    exit_process, key_letter, log_text, poll_display, registry_get_service, runtime_log,
    yield_now, LOG_LEVEL_ERROR, LOG_LEVEL_INFO, LOG_LEVEL_WARNING,
};
use nova_compositor::wire::WireEvent;
use nova_syscall::SERVICE_ID_DISPLAY;

const WINDOW_WIDTH: u32 = 600;
const WINDOW_HEIGHT: u32 = 400;
const SERVICE_PACKAGE: u32 = 13;
const PACKAGE_MAGIC: u32 = 0x504B_4731;
const PACKAGE_VERSION: u32 = 1;
const OP_STATUS: u32 = 1;
const OP_LIST: u32 = 2;
const MAX_LINES: usize = 32;
const MAX_LINE: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct PackageRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    payload: [u8; 64],
    payload_len: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PackageReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    text: [u8; 384],
    text_len: u32,
    reserved: u32,
}

#[derive(Clone, Copy)]
struct Line {
    bytes: [u8; MAX_LINE],
    len: usize,
}

impl Line {
    const EMPTY: Self = Self {
        bytes: [0u8; MAX_LINE],
        len: 0,
    };
    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

static mut LINES: [Line; MAX_LINES] = [Line::EMPTY; MAX_LINES];

struct PackageState {
    service_endpoint: u64,
    connected: bool,
    sequence: u32,
    line_count: usize,
    selected: usize,
    message: [u8; 160],
    message_len: usize,
    message_error: bool,
}

impl PackageState {
    const fn new() -> Self {
        Self {
            service_endpoint: 0,
            connected: false,
            sequence: 1,
            line_count: 0,
            selected: 0,
            message: [0u8; 160],
            message_len: 0,
            message_error: true,
        }
    }

    fn set_message(&mut self, text: &str, error: bool) {
        self.message = [0u8; 160];
        let bytes = text.as_bytes();
        let take = bytes.len().min(self.message.len());
        self.message[..take].copy_from_slice(&bytes[..take]);
        self.message_len = take;
        self.message_error = error;
    }

    fn message_text(&self) -> &str {
        core::str::from_utf8(&self.message[..self.message_len]).unwrap_or("")
    }

    fn call(&mut self, opcode: u32) -> Option<PackageReply> {
        if self.service_endpoint == 0 {
            return None;
        }
        let request = PackageRequest {
            magic: PACKAGE_MAGIC,
            version: PACKAGE_VERSION,
            opcode,
            sequence: self.sequence,
            payload: [0u8; 64],
            payload_len: 0,
            flags: 0,
        };
        self.sequence = self.sequence.wrapping_add(1).max(1);
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const PackageRequest as *const u8,
                size_of::<PackageRequest>(),
            )
        };
        let mut reply_bytes = [0u8; 416];
        let Some(len) = call_endpoint(self.service_endpoint, request_bytes, &[], &mut reply_bytes)
        else {
            return None;
        };
        if len < size_of::<PackageReply>() {
            return None;
        }
        let reply =
            unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<PackageReply>()) };
        if reply.magic != PACKAGE_MAGIC
            || reply.version != PACKAGE_VERSION
            || reply.opcode != opcode
        {
            return None;
        }
        Some(reply)
    }

    fn connect(&mut self, endpoint: u64) {
        self.service_endpoint = endpoint;
        self.connected = false;
        self.line_count = 0;
        unsafe {
            let lines = &mut *core::ptr::addr_of_mut!(LINES);
            *lines = [Line::EMPTY; MAX_LINES];
        }
        if endpoint == 0 {
            self.set_message("Package service unavailable from registry", true);
            return;
        }
        let Some(reply) = self.call(OP_LIST) else {
            self.set_message("Package service unavailable or protocol unsupported", true);
            return;
        };
        if reply.status != 0 {
            self.set_message("Package service rejected the list request", true);
            return;
        }
        self.connected = true;
        let text_len = (reply.text_len as usize).min(reply.text.len());
        let text = core::str::from_utf8(&reply.text[..text_len]).unwrap_or("");
        let lines = unsafe { &mut *core::ptr::addr_of_mut!(LINES) };
        for raw in text.split('\n') {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            if self.line_count >= MAX_LINES {
                break;
            }
            let bytes = line.as_bytes();
            let take = bytes.len().min(MAX_LINE);
            lines[self.line_count] = Line {
                bytes: {
                    let mut out = [0u8; MAX_LINE];
                    out[..take].copy_from_slice(&bytes[..take]);
                    out
                },
                len: take,
            };
            self.line_count += 1;
        }
        if self.line_count == 0 {
            self.set_message("Package service reports no installed packages", false);
        } else {
            self.set_message("Installed packages from the package service", false);
        }
    }

    fn refresh(&mut self) {
        if self.service_endpoint == 0 {
            self.set_message("Package service unavailable", true);
            return;
        }
        let Some(reply) = self.call(OP_STATUS) else {
            self.set_message("Package service status request failed", true);
            return;
        };
        if reply.status != 0 {
            self.set_message("Package service status rejected", true);
            return;
        }
        self.connect(self.service_endpoint);
    }

    fn close_all(&mut self) {
        if self.service_endpoint != 0 {
            common::close_handle(self.service_endpoint);
            self.service_endpoint = 0;
        }
    }
}

fn render(window: &mut AppWindow, state: &PackageState) {
    let Some(pixels) = window.pixels() else {
        return;
    };
    let width = window.width;
    let height = window.height;
    draw_chrome(
        pixels,
        width,
        height,
        "NOVA Package Manager",
        "Up/Down: Select   R: Refresh   Esc: Close",
        if state.connected {
            COLOR_ACCENT
        } else {
            COLOR_ERROR
        },
    );
    if !state.connected {
        draw_text(
            pixels,
            width,
            height,
            18,
            60,
            "Package service unavailable or not ready.",
            COLOR_ERROR,
            1,
        );
        draw_text(
            pixels,
            width,
            height,
            18,
            86,
            state.message_text(),
            COLOR_MUTED,
            1,
        );
        return;
    }
    let lines = unsafe { &*core::ptr::addr_of!(LINES) };
    let top = 52i32;
    let row_height = 24i32;
    let visible = 10usize;
    let scroll = if state.selected >= visible {
        state.selected + 1 - visible
    } else {
        0
    };
    for index in scroll..(scroll + visible).min(state.line_count) {
        let y = top + (index - scroll) as i32 * row_height;
        if index == state.selected {
            common::fill_rect(
                pixels,
                width,
                height,
                12,
                y - 4,
                width - 24,
                24,
                COLOR_SELECTED,
            );
            common::draw_rect_outline(
                pixels,
                width,
                height,
                12,
                y - 4,
                width - 24,
                24,
                COLOR_ACCENT,
            );
        }
        draw_text(
            pixels,
            width,
            height,
            20,
            y,
            lines[index].text(),
            if index == state.selected {
                COLOR_TEXT
            } else {
                COLOR_MUTED
            },
            1,
        );
    }
    draw_text(
        pixels,
        width,
        height,
        18,
        height as i32 - 50,
        state.message_text(),
        if state.message_error {
            COLOR_ERROR
        } else {
            COLOR_OK
        },
        1,
    );
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log("package-manager", LOG_LEVEL_ERROR, "Package Manager application panic");
    log_text("[PKG-MGR] FAILED: panic\n");
    exit_process(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[PKG-MGR] Starting NOVA Package Manager application.\n");
    runtime_log("package-manager", LOG_LEVEL_INFO, "Starting NOVA Package Manager application");
    let Some(display_handle) = registry_get_service(SERVICE_ID_DISPLAY) else {
        runtime_log("package-manager", LOG_LEVEL_ERROR, "Display service unavailable");
        log_text("[PKG-MGR] Display service unavailable.\n");
        exit_process(2);
    };
    let mut client = DisplayClient::new(display_handle);
    if !client.hello() {
        runtime_log("package-manager", LOG_LEVEL_ERROR, "Display handshake failed");
        log_text("[PKG-MGR] Display handshake failed.\n");
        exit_process(2);
    }
    let mut window = AppWindow::new();
    if !window.open(
        &mut client,
        "NOVA Package Manager",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        190,
        150,
    ) {
        runtime_log("package-manager", LOG_LEVEL_ERROR, "Window creation failed");
        log_text("[PKG-MGR] Window creation failed.\n");
        exit_process(3);
    }
    let mut state = PackageState::new();
    let endpoint = registry_get_service(SERVICE_PACKAGE).unwrap_or(0);
    state.connect(endpoint);
    if state.connected {
        runtime_log("package-manager", LOG_LEVEL_INFO, "Package service connected and list requested");
        log_text("[PKG-MGR] Package service connected and list requested.\n");
    } else {
        runtime_log("package-manager", LOG_LEVEL_WARNING, "Package service unavailable; showing truthful state");
        log_text("[PKG-MGR] Package service unavailable; showing truthful state.\n");
    }
    render(&mut window, &state);
    if !window.commit(&mut client) {
        runtime_log("package-manager", LOG_LEVEL_ERROR, "First frame commit failed");
        exit_process(4);
    }
    runtime_log("package-manager", LOG_LEVEL_INFO, "Window mapped and first frame committed");
    log_text("[PKG-MGR] Window mapped and first frame committed.\n");

    let mut dirty = false;
    loop {
        if let Some((events, count)) = poll_display(&mut client) {
            for event in events.iter().take(count as usize).flatten() {
                match event {
                    WireEvent::CloseRequested { window_index, .. }
                        if *window_index == window.index =>
                    {
                        window.destroy(&mut client);
                        state.close_all();
                        runtime_log("package-manager", LOG_LEVEL_INFO, "Close requested; closed cleanly");
                        log_text("[PKG-MGR] Close requested; closed cleanly.\n");
                        exit_process(0);
                    }
                    WireEvent::Configure {
                        window_index,
                        serial,
                        width,
                        height,
                        ..
                    } if *window_index == window.index => {
                        if !window.configure_ack(&mut client, *serial, *width, *height) {
                            exit_process(5);
                        }
                        dirty = true;
                    }
                    WireEvent::Key { key, .. } => match *key {
                        KEY_ESCAPE => {
                            window.destroy(&mut client);
                            state.close_all();
                            runtime_log("package-manager", LOG_LEVEL_INFO, "Closed by Escape");
                            log_text("[PKG-MGR] Closed by Escape.\n");
                            exit_process(0);
                        }
                        KEY_UP => {
                            state.selected = state.selected.saturating_sub(1);
                            dirty = true;
                        }
                        KEY_DOWN => {
                            if state.selected + 1 < state.line_count {
                                state.selected += 1;
                                dirty = true;
                            }
                        }
                        code if key_letter(code) == Some(b'r') => {
                            runtime_log("package-manager", LOG_LEVEL_INFO, "Refreshing package list");
                            state.refresh();
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b'q') => {
                            window.destroy(&mut client);
                            state.close_all();
                            runtime_log("package-manager", LOG_LEVEL_INFO, "Closed by keyboard");
                            exit_process(0);
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        if dirty {
            render(&mut window, &state);
            if !window.commit(&mut client) {
                exit_process(6);
            }
            dirty = false;
        }
        yield_now();
    }
}
