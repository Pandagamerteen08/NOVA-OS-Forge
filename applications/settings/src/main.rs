//! NOVA Settings — pre-desktop settings client.
//!
//! Connects to the trusted settings service through the service-manager
//! registry. Shows only implemented, persisted settings: startup sound,
//! display theme, text scale and runtime log verbosity. Changes are sent with
//! the real service SET operation and are reflected only after the service
//! accepts them. When storage or the service is unavailable, the app says so
//! truthfully.

#![no_std]
#![no_main]

#[path = "../../pre-desktop-common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    AppWindow, COLOR_ACCENT, COLOR_ERROR, COLOR_MUTED, COLOR_OK, COLOR_SELECTED, COLOR_TEXT,
    DisplayClient, KEY_DOWN, KEY_ENTER, KEY_ESCAPE, KEY_HOME, KEY_SPACE, KEY_UP, call_endpoint,
    draw_chrome, draw_rect_outline, draw_text, exit_process, key_letter, log_text, poll_display,
    registry_get_service, runtime_log, yield_now, LOG_LEVEL_ERROR, LOG_LEVEL_INFO,
    LOG_LEVEL_WARNING,
};
use nova_compositor::wire::WireEvent;
use nova_syscall::{SERVICE_ID_DISPLAY, SERVICE_ID_SETTINGS};

const WINDOW_WIDTH: u32 = 600;
const WINDOW_HEIGHT: u32 = 400;
const SETTINGS_MAGIC: u32 = 0x5345_5431;
const SETTINGS_VERSION: u32 = 1;
const OP_GET: u32 = 1;
const OP_SET: u32 = 2;
const OP_STATUS: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct SettingsRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    key: [u8; 64],
    key_len: u32,
    value: [u8; 128],
    value_len: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SettingsReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    kind: u32,
    value: [u8; 128],
    value_len: u32,
    reserved: u32,
}

struct SettingsState {
    endpoint: u64,
    connected: bool,
    writable: bool,
    sequence: u32,
    startup_sound: bool,
    theme: [u8; 16],
    theme_len: usize,
    text_scale: u32,
    log_level: [u8; 8],
    log_level_len: usize,
    selected: usize,
    status: [u8; 96],
    status_len: usize,
    status_error: bool,
}

impl SettingsState {
    const fn new() -> Self {
        Self {
            endpoint: 0,
            connected: false,
            writable: false,
            sequence: 1,
            startup_sound: false,
            theme: *b"dark\0\0\0\0\0\0\0\0\0\0\0\0",
            theme_len: 4,
            text_scale: 100,
            log_level: *b"Info\0\0\0\0",
            log_level_len: 4,
            selected: 0,
            status: *b"Connecting...\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            status_len: 13,
            status_error: false,
        }
    }

    fn status_text(&self) -> &str {
        core::str::from_utf8(&self.status[..self.status_len]).unwrap_or("")
    }

    fn theme_text(&self) -> &str {
        core::str::from_utf8(&self.theme[..self.theme_len]).unwrap_or("dark")
    }

    fn log_level_text(&self) -> &str {
        core::str::from_utf8(&self.log_level[..self.log_level_len]).unwrap_or("Info")
    }

    fn set_status(&mut self, text: &str, error: bool) {
        self.status = [0u8; 96];
        let bytes = text.as_bytes();
        let take = bytes.len().min(self.status.len());
        self.status[..take].copy_from_slice(&bytes[..take]);
        self.status_len = take;
        self.status_error = error;
    }

    fn call(&mut self, opcode: u32, key: &str, value: &str) -> Option<SettingsReply> {
        if self.endpoint == 0 || key.len() > 64 || value.len() > 128 {
            return None;
        }
        let mut request = SettingsRequest {
            magic: SETTINGS_MAGIC,
            version: SETTINGS_VERSION,
            opcode,
            sequence: self.sequence,
            key: [0u8; 64],
            key_len: key.len() as u32,
            value: [0u8; 128],
            value_len: value.len() as u32,
        };
        self.sequence = self.sequence.wrapping_add(1).max(1);
        request.key[..key.len()].copy_from_slice(key.as_bytes());
        request.value[..value.len()].copy_from_slice(value.as_bytes());
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const SettingsRequest as *const u8,
                size_of::<SettingsRequest>(),
            )
        };
        let mut reply_bytes = [0u8; 256];
        let len = call_endpoint(self.endpoint, request_bytes, &[], &mut reply_bytes)?;
        if len < size_of::<SettingsReply>() {
            return None;
        }
        let reply =
            unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<SettingsReply>()) };
        if reply.magic != SETTINGS_MAGIC
            || reply.version != SETTINGS_VERSION
            || reply.opcode != opcode
        {
            return None;
        }
        Some(reply)
    }

    fn refresh_status(&mut self) {
        let Some(reply) = self.call(OP_STATUS, "", "") else {
            self.connected = false;
            self.writable = false;
            self.set_status("Settings service unavailable", true);
            return;
        };
        if reply.status != 0 {
            self.connected = false;
            self.writable = false;
            self.set_status("Settings status request rejected", true);
            return;
        }
        let text_len = (reply.value_len as usize).min(reply.value.len());
        let text = core::str::from_utf8(&reply.value[..text_len]).unwrap_or("");
        self.connected = true;
        self.writable = text.contains("writable=true");
        self.set_status(text, !self.writable);
    }

    fn load_value(&mut self, key: &str, target: usize) {
        let Some(reply) = self.call(OP_GET, key, "") else {
            return;
        };
        if reply.status != 0 {
            return;
        }
        let len = (reply.value_len as usize).min(reply.value.len());
        let Ok(value) = core::str::from_utf8(&reply.value[..len]) else {
            return;
        };
        match target {
            0 => self.startup_sound = value == "true" || value == "on" || value == "1",
            1 => {
                let bytes = value.as_bytes();
                let take = bytes.len().min(self.theme.len());
                self.theme = [0u8; 16];
                self.theme[..take].copy_from_slice(&bytes[..take]);
                self.theme_len = take;
            }
            2 => self.text_scale = value.parse::<u32>().unwrap_or(100),
            _ => {
                let bytes = value.as_bytes();
                let take = bytes.len().min(self.log_level.len());
                self.log_level = [0u8; 8];
                self.log_level[..take].copy_from_slice(&bytes[..take]);
                self.log_level_len = take;
            }
        }
    }

    fn connect(&mut self, endpoint: u64) {
        self.endpoint = endpoint;
        if endpoint == 0 {
            self.connected = false;
            self.writable = false;
            self.set_status("Settings service unavailable from registry", true);
            return;
        }
        self.refresh_status();
        if !self.connected {
            return;
        }
        self.load_value("startup.sound", 0);
        self.load_value("theme", 1);
        self.load_value("text_scale", 2);
        self.load_value("runtime_log_level", 3);
        if self.writable {
            self.set_status("Changes are persisted by the settings service", false);
        }
    }

    fn apply_change(&mut self, key: &str, value: &str, success: &str) {
        if !self.writable {
            self.set_status("Settings are read-only: storage unavailable", true);
            return;
        }
        match self.call(OP_SET, key, value) {
            Some(reply) if reply.status == 0 => {
                self.set_status(success, false);
                log_text("[SETTINGS-APP] persisted ");
                log_text(key);
                log_text("\n");
            }
            Some(reply) => {
                let mut line = [0u8; 96];
                let prefix = b"Settings service rejected change, status ";
                let mut length = 0usize;
                line[..prefix.len()].copy_from_slice(prefix);
                length += prefix.len();
                let mut value = reply.status.max(0) as u64;
                let mut digits = [0u8; 12];
                let mut start = digits.len();
                if value == 0 {
                    start -= 1;
                    digits[start] = b'0';
                } else {
                    while value > 0 {
                        start -= 1;
                        digits[start] = b'0' + (value % 10) as u8;
                        value /= 10;
                    }
                }
                line[length..length + digits.len() - start].copy_from_slice(&digits[start..]);
                length += digits.len() - start;
                if let Ok(text) = core::str::from_utf8(&line[..length]) {
                    self.set_status(text, true);
                }
            }
            None => self.set_status("Settings service call failed", true),
        }
    }

    fn activate(&mut self) {
        match self.selected {
            0 => {
                let next = !self.startup_sound;
                let value = if next { "true" } else { "false" };
                let success = if next {
                    "Startup sound enabled (off by default)"
                } else {
                    "Startup sound disabled"
                };
                runtime_log("settings-app", LOG_LEVEL_INFO, "Startup sound setting changed");
                self.apply_change("startup.sound", value, success);
                if !self.status_error {
                    self.startup_sound = next;
                }
            }
            1 => {
                let themes: [&str; 4] = ["dark", "light", "high-contrast", "oled"];
                let current = self.theme_text();
                let index = themes
                    .iter()
                    .position(|theme| *theme == current)
                    .unwrap_or(0);
                let next = themes[(index + 1) % themes.len()];
                let success = match next {
                    "dark" => "Theme applied: dark",
                    "light" => "Theme applied: light",
                    "high-contrast" => "Theme applied: high contrast",
                    _ => "Theme applied: oled",
                };
                self.apply_change("theme", next, success);
                if !self.status_error {
                    self.theme = [0u8; 16];
                    self.theme[..next.len()].copy_from_slice(next.as_bytes());
                    self.theme_len = next.len();
                }
            }
            2 => {
                let scales = [100u32, 125, 150, 175, 200];
                let index = scales
                    .iter()
                    .position(|scale| *scale == self.text_scale)
                    .unwrap_or(0);
                let next = scales[(index + 1) % scales.len()];
                let mut buffer = [0u8; 8];
                let text = format_u32(next, &mut buffer);
                let success = if next == 100 {
                    "Text scale applied: 100 percent"
                } else if next == 125 {
                    "Text scale applied: 125 percent"
                } else if next == 150 {
                    "Text scale applied: 150 percent"
                } else if next == 175 {
                    "Text scale applied: 175 percent"
                } else {
                    "Text scale applied: 200 percent"
                };
                self.apply_change("text_scale", text, success);
                if !self.status_error {
                    self.text_scale = next;
                }
            }
            _ => {
                let levels: [&str; 4] = ["Error", "Warning", "Info", "Debug"];
                let current = self.log_level_text();
                let index = levels
                    .iter()
                    .position(|level| *level == current)
                    .unwrap_or(2);
                let next = levels[(index + 1) % levels.len()];
                let success = match next {
                    "Error" => "Runtime log level set: Error",
                    "Warning" => "Runtime log level set: Warning",
                    "Info" => "Runtime log level set: Info",
                    _ => "Runtime log level set: Debug",
                };
                runtime_log("settings-app", LOG_LEVEL_INFO, "Requesting runtime log level change");
                self.apply_change("runtime_log_level", next, success);
                if !self.status_error {
                    let bytes = next.as_bytes();
                    self.log_level = [0u8; 8];
                    self.log_level[..bytes.len()].copy_from_slice(bytes);
                    self.log_level_len = bytes.len();
                }
            }
        }
    }
}

fn format_u32(value: u32, buffer: &mut [u8]) -> &str {
    let mut digits = [0u8; 12];
    let mut start = digits.len();
    let mut current = value;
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
    let len = digits.len() - start;
    buffer[..len].copy_from_slice(&digits[start..]);
    core::str::from_utf8(&buffer[..len]).unwrap_or("0")
}

fn render(window: &mut AppWindow, state: &SettingsState) {
    let Some(pixels) = window.pixels() else {
        return;
    };
    let width = window.width;
    let height = window.height;
    draw_chrome(
        pixels,
        width,
        height,
        "NOVA Settings",
        "Up/Down: Select   Enter/Space: Change   Esc: Close",
        if state.writable {
            COLOR_ACCENT
        } else {
            COLOR_ERROR
        },
    );

    let mut y = 48i32;
    if !state.connected {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "Settings service is unavailable.",
            COLOR_ERROR,
            1,
        );
        y += 22;
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "No values are shown as persisted.",
            COLOR_MUTED,
            1,
        );
    } else {
        let sound = if state.startup_sound {
            "On"
        } else {
            "Off (default)"
        };
        let rows = [
            ("Startup sound", sound),
            ("Theme", state.theme_text()),
            ("Text scale", ""),
            ("Runtime log level", state.log_level_text()),
        ];
        for (index, (label, value)) in rows.iter().enumerate() {
            let selected = index == state.selected;
            let row_y = 54 + index as i32 * 54;
            if selected {
                common::fill_rect(
                    pixels,
                    width,
                    height,
                    14,
                    row_y - 6,
                    width - 28,
                    44,
                    COLOR_SELECTED,
                );
                draw_rect_outline(
                    pixels,
                    width,
                    height,
                    14,
                    row_y - 6,
                    width - 28,
                    44,
                    COLOR_ACCENT,
                );
            }
            draw_text(
                pixels,
                width,
                height,
                26,
                row_y,
                label,
                if selected { COLOR_TEXT } else { COLOR_MUTED },
                1,
            );
            if index == 2 {
                let mut buffer = [0u8; 8];
                let text = format_u32(state.text_scale, &mut buffer);
                draw_text(pixels, width, height, 250, row_y, text, COLOR_TEXT, 1);
                draw_text(pixels, width, height, 290, row_y, "percent", COLOR_MUTED, 1);
            } else {
                draw_text(pixels, width, height, 250, row_y, value, COLOR_TEXT, 1);
            }
        }
    }

    let status_color = if state.status_error {
        COLOR_ERROR
    } else {
        COLOR_OK
    };
    draw_text(
        pixels,
        width,
        height,
        18,
        height as i32 - 52,
        state.status_text(),
        status_color,
        1,
    );
    let _ = COLOR_MUTED;
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log("settings-app", LOG_LEVEL_ERROR, "Settings application panic");
    log_text("[SETTINGS-APP] FAILED: panic\n");
    exit_process(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SETTINGS-APP] Starting NOVA Settings application.\n");
    runtime_log("settings-app", LOG_LEVEL_INFO, "Starting NOVA Settings application");
    let Some(display_handle) = registry_get_service(SERVICE_ID_DISPLAY) else {
        runtime_log("settings-app", LOG_LEVEL_ERROR, "Display service unavailable");
        log_text("[SETTINGS-APP] Display service unavailable.\n");
        exit_process(2);
    };
    let mut client = DisplayClient::new(display_handle);
    if !client.hello() {
        runtime_log("settings-app", LOG_LEVEL_ERROR, "Display handshake failed");
        log_text("[SETTINGS-APP] Display handshake failed.\n");
        exit_process(2);
    }
    let mut window = AppWindow::new();
    if !window.open(
        &mut client,
        "NOVA Settings",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        190,
        150,
    ) {
        runtime_log("settings-app", LOG_LEVEL_ERROR, "Window creation failed");
        log_text("[SETTINGS-APP] Window creation failed.\n");
        exit_process(3);
    }

    let mut state = SettingsState::new();
    let endpoint = registry_get_service(SERVICE_ID_SETTINGS).unwrap_or(0);
    state.connect(endpoint);
    if state.connected {
        runtime_log("settings-app", LOG_LEVEL_INFO, "Settings service connected");
        log_text("[SETTINGS-APP] Settings service connected.\n");
    } else {
        runtime_log("settings-app", LOG_LEVEL_WARNING, "Settings service unavailable");
        log_text("[SETTINGS-APP] Settings service unavailable.\n");
    }
    render(&mut window, &state);
    if !window.commit(&mut client) {
        runtime_log("settings-app", LOG_LEVEL_ERROR, "First frame commit failed");
        exit_process(4);
    }
    runtime_log("settings-app", LOG_LEVEL_INFO, "Window mapped and first frame committed");
    log_text("[SETTINGS-APP] Window mapped and first frame committed.\n");

    let mut dirty = false;
    loop {
        if let Some((events, count)) = poll_display(&mut client) {
            for event in events.iter().take(count as usize).flatten() {
                match event {
                    WireEvent::CloseRequested { window_index, .. }
                        if *window_index == window.index =>
                    {
                        window.destroy(&mut client);
                        if state.endpoint != 0 {
                            common::close_handle(state.endpoint);
                        }
                        runtime_log("settings-app", LOG_LEVEL_INFO, "Close requested; closed cleanly");
                        log_text("[SETTINGS-APP] Close requested; closed cleanly.\n");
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
                            if state.endpoint != 0 {
                                common::close_handle(state.endpoint);
                            }
                            runtime_log("settings-app", LOG_LEVEL_INFO, "Closed by Escape");
                            log_text("[SETTINGS-APP] Closed by Escape.\n");
                            exit_process(0);
                        }
                        KEY_UP => {
                            state.selected = state.selected.saturating_sub(1);
                            dirty = true;
                        }
                        KEY_DOWN => {
                            if state.selected < 3 {
                                state.selected += 1;
                            }
                            dirty = true;
                        }
                        KEY_HOME => {
                            state.selected = 0;
                            dirty = true;
                        }
                        KEY_ENTER | KEY_SPACE => {
                            state.activate();
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b's') => {
                            state.selected = 0;
                            state.activate();
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b't') => {
                            state.selected = 1;
                            state.activate();
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b'l') => {
                            state.selected = 3;
                            state.activate();
                            dirty = true;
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
