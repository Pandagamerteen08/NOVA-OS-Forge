//! NOVA Help — offline pre-desktop help window.
//!
//! This is a real ring-3 graphical application. It acquires the display
//! service through the service-manager registry, owns one double-buffered
//! window backed by kernel graphics shared surfaces, renders only truthful
//! shortcuts and current milestone limits, and closes cleanly on Escape,
//! Enter, or a window close request.

#![no_std]
#![no_main]

#[path = "../../pre-desktop-common.rs"]
mod common;

use core::panic::PanicInfo;

use common::{
    AppWindow, DisplayClient, KEY_ENTER, KEY_ESCAPE, draw_chrome, draw_text, exit_process,
    key_letter, log_text, poll_display, registry_get_service, runtime_log, yield_now,
    LOG_LEVEL_ERROR, LOG_LEVEL_INFO,
};
use nova_compositor::wire::WireEvent;
use nova_syscall::SERVICE_ID_DISPLAY;

const WINDOW_WIDTH: u32 = 600;
const WINDOW_HEIGHT: u32 = 400;

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log("help", LOG_LEVEL_ERROR, "Help application panic");
    log_text("[HELP] FAILED: panic\n");
    exit_process(1)
}

fn render(window: &mut AppWindow) {
    let Some(pixels) = window.pixels() else {
        return;
    };
    let width = window.width;
    let height = window.height;
    draw_chrome(
        pixels,
        width,
        height,
        "NOVA Help",
        "Esc or Enter: Close   Offline help",
        common::COLOR_ACCENT,
    );
    let lines = [
        ("PRE-DESKTOP SHORTCUTS", common::COLOR_ACCENT),
        (
            "Ctrl+Alt+T  Open Terminal in the neutral session",
            common::COLOR_TEXT,
        ),
        (
            "Ctrl+Alt+Q  Close Terminal or request window close",
            common::COLOR_TEXT,
        ),
        ("", common::COLOR_TEXT),
        ("WINDOW TEST", common::COLOR_ACCENT),
        (
            "Arrows/Focus cycle, buttons, text field, resize",
            common::COLOR_TEXT,
        ),
        ("", common::COLOR_TEXT),
        ("APPLICATIONS", common::COLOR_ACCENT),
        (
            "Up/Down  Select item     Enter/Space  Activate",
            common::COLOR_TEXT,
        ),
        (
            "Esc or close request  Close the focused app",
            common::COLOR_TEXT,
        ),
        ("", common::COLOR_TEXT),
        ("CURRENT LIMITS", common::COLOR_ACCENT),
        (
            "English (US) baseline; no desktop shell yet",
            common::COLOR_MUTED,
        ),
        (
            "QEMU/OVMF is the runtime test platform",
            common::COLOR_MUTED,
        ),
        ("Physical hardware is not validated", common::COLOR_MUTED),
    ];
    let mut y = 46i32;
    for (line, color) in lines {
        draw_text(pixels, width, height, 18, y, line, color, 1);
        y += 20;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[HELP] Starting NOVA Help application.\n");
    runtime_log("help", LOG_LEVEL_INFO, "Starting NOVA Help application");
    let Some(display_handle) = registry_get_service(SERVICE_ID_DISPLAY) else {
        runtime_log("help", LOG_LEVEL_ERROR, "Display service unavailable");
        log_text("[HELP] Display service unavailable.\n");
        exit_process(2);
    };
    let mut client = DisplayClient::new(display_handle);
    if !client.hello() {
        runtime_log("help", LOG_LEVEL_ERROR, "Display handshake failed");
        log_text("[HELP] Display handshake failed.\n");
        exit_process(2);
    }
    let mut window = AppWindow::new();
    if !window.open(
        &mut client,
        "NOVA Help",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        190,
        150,
    ) {
        runtime_log("help", LOG_LEVEL_ERROR, "Window creation failed");
        log_text("[HELP] Window creation failed.\n");
        exit_process(3);
    }
    render(&mut window);
    if !window.commit(&mut client) {
        runtime_log("help", LOG_LEVEL_ERROR, "First frame commit failed");
        exit_process(4);
    }
    runtime_log("help", LOG_LEVEL_INFO, "Window mapped and first frame committed");
    log_text("[HELP] Window mapped and first frame committed.\n");

    loop {
        if let Some((events, count)) = poll_display(&mut client) {
            let mut dirty = false;
            for event in events.iter().take(count as usize).flatten() {
                match event {
                    WireEvent::CloseRequested { window_index, .. }
                        if *window_index == window.index =>
                    {
                        window.destroy(&mut client);
                        runtime_log("help", LOG_LEVEL_INFO, "Close requested; closed cleanly");
                        log_text("[HELP] Close requested; closed cleanly.\n");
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
                    WireEvent::Key { key, .. } => {
                        if *key == KEY_ESCAPE || *key == KEY_ENTER || key_letter(*key) == Some(b'q')
                        {
                            window.destroy(&mut client);
                            runtime_log("help", LOG_LEVEL_INFO, "Help closed by keyboard");
                            log_text("[HELP] Help closed by keyboard.\n");
                            exit_process(0);
                        }
                    }
                    WireEvent::SurfaceRevoked { window_index, .. }
                        if *window_index == window.index =>
                    {
                        runtime_log("help", LOG_LEVEL_ERROR, "Surface revoked");
                        log_text("[HELP] Surface revoked.\n");
                        window.destroy(&mut client);
                        exit_process(0);
                    }
                    _ => {}
                }
            }
            if dirty {
                render(&mut window);
                if !window.commit(&mut client) {
                    exit_process(6);
                }
            }
        }
        yield_now();
    }
}
