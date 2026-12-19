//! NOVA System Monitor — real kernel-provided pre-desktop metrics.
//!
//! Every value shown comes from a kernel information syscall:
//! `SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO`, `SYS_UPTIME_INFO`
//! and `SYS_DEVICE_LIST`. No CPU percentage or temperature is invented. The
//! window refreshes about once per second and closes cleanly on Escape or a
//! window close request.

#![no_std]
#![no_main]

#[path = "../../pre-desktop-common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    AppWindow, DisplayClient, KEY_ESCAPE, draw_chrome, draw_text, draw_u64, exit_process,
    key_letter, log_text, poll_display, registry_get_service, runtime_log, yield_now, zeroed,
    LOG_LEVEL_ERROR, LOG_LEVEL_INFO,
};
use nova_compositor::wire::WireEvent;
use nova_syscall::{
    DeviceListRequest, DeviceListResponse, MAX_DEVICE_RECORDS, MemoryInfo, ProcessSnapshot,
    RecordHeader, SERVICE_ID_DISPLAY, STATUS_OK, SYS_DEVICE_LIST, SYS_MEMORY_INFO,
    SYS_PROCESS_INFO, SYS_SYSTEM_INFO, SYS_UPTIME_INFO, SystemInfo, UptimeInfo, is_error,
};

const WINDOW_WIDTH: u32 = 600;
const WINDOW_HEIGHT: u32 = 470;

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log("system-monitor", LOG_LEVEL_ERROR, "System Monitor application panic");
    log_text("[SYS-MON] FAILED: panic\n");
    exit_process(1)
}

struct Metrics {
    system_ok: bool,
    system: SystemInfo,
    memory_ok: bool,
    memory: MemoryInfo,
    process_ok: bool,
    processes: ProcessSnapshot,
    uptime_ok: bool,
    uptime: UptimeInfo,
    devices_ok: bool,
    device_count: u32,
    devices_bound: u32,
    devices_failed: u32,
    devices_unsupported: u32,
    first_device_vendor: u32,
    first_device_device: u32,
    first_device_state: u32,
}

fn info_call<T: Copy>(number: u64, out: &mut T) -> bool {
    let length = size_of::<T>() as u64;
    let result = unsafe {
        common::syscall4(
            number,
            out as *mut T as u64,
            length,
            out as *mut T as u64,
            length,
        )
    };
    !is_error(result)
}

fn collect() -> Metrics {
    let mut metrics = Metrics {
        system_ok: false,
        system: zeroed::<SystemInfo>(),
        memory_ok: false,
        memory: zeroed::<MemoryInfo>(),
        process_ok: false,
        processes: zeroed::<ProcessSnapshot>(),
        uptime_ok: false,
        uptime: zeroed::<UptimeInfo>(),
        devices_ok: false,
        device_count: 0,
        devices_bound: 0,
        devices_failed: 0,
        devices_unsupported: 0,
        first_device_vendor: 0,
        first_device_device: 0,
        first_device_state: 0,
    };
    metrics.system_ok = info_call(SYS_SYSTEM_INFO, &mut metrics.system);
    metrics.memory_ok = info_call(SYS_MEMORY_INFO, &mut metrics.memory);
    metrics.process_ok = info_call(SYS_PROCESS_INFO, &mut metrics.processes);
    metrics.uptime_ok = info_call(SYS_UPTIME_INFO, &mut metrics.uptime);
    let request = DeviceListRequest {
        header: RecordHeader::new(size_of::<DeviceListRequest>() as u32),
    };
    let mut response = zeroed::<DeviceListResponse>();
    if common::record_call(SYS_DEVICE_LIST, &request, &mut response).is_ok()
        && response.header.status == STATUS_OK
    {
        metrics.devices_ok = true;
        metrics.device_count = response.count.min(MAX_DEVICE_RECORDS as u32);
        for device in response.devices.iter().take(metrics.device_count as usize) {
            match device.state {
                1 => metrics.devices_bound += 1,
                2 => metrics.devices_failed += 1,
                3 => metrics.devices_unsupported += 1,
                _ => {}
            }
        }
        if let Some(first) = response.devices.first() {
            metrics.first_device_vendor = first.vendor;
            metrics.first_device_device = first.device;
            metrics.first_device_state = first.state;
        }
    }
    metrics
}

fn status_text(ok: bool) -> &'static str {
    if ok { "available" } else { "unavailable" }
}

fn render(window: &mut AppWindow, metrics: &Metrics) {
    let Some(pixels) = window.pixels() else {
        return;
    };
    let width = window.width;
    let height = window.height;
    draw_chrome(
        pixels,
        width,
        height,
        "NOVA System Monitor",
        "Esc: Close   Kernel information is read only",
        common::COLOR_ACCENT,
    );

    let mut y = 44i32;
    draw_text(
        pixels,
        width,
        height,
        18,
        y,
        "SYSTEM",
        common::COLOR_ACCENT,
        1,
    );
    y += 20;
    if metrics.system_ok {
        let name = core::str::from_utf8(&metrics.system.kernel_name)
            .unwrap_or("NOVA")
            .trim_end_matches('\0');
        let release = core::str::from_utf8(&metrics.system.os_release)
            .unwrap_or("?")
            .trim_end_matches('\0');
        let arch = core::str::from_utf8(&metrics.system.architecture)
            .unwrap_or("?")
            .trim_end_matches('\0');
        let mut line = [0u8; 96];
        let mut len = 0usize;
        for part in [name, " ", release, " ", arch] {
            let bytes = part.as_bytes();
            if len + bytes.len() <= line.len() {
                line[len..len + bytes.len()].copy_from_slice(bytes);
                len += bytes.len();
            }
        }
        if let Ok(text) = core::str::from_utf8(&line[..len]) {
            draw_text(pixels, width, height, 18, y, text, common::COLOR_TEXT, 1);
        }
    } else {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "System information unavailable",
            common::COLOR_ERROR,
            1,
        );
    }
    y += 20;
    if metrics.uptime_ok && metrics.uptime.available != 0 {
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Uptime: ",
            metrics.uptime.seconds,
            " s",
            common::COLOR_TEXT,
        );
    } else {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "Uptime: unavailable (timer not calibrated)",
            common::COLOR_MUTED,
            1,
        );
    }
    y += 28;

    draw_text(
        pixels,
        width,
        height,
        18,
        y,
        "MEMORY",
        common::COLOR_ACCENT,
        1,
    );
    y += 20;
    if metrics.memory_ok && metrics.memory.flags & nova_syscall::MEMORY_FLAG_FRAMES != 0 {
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Managed: ",
            metrics.memory.total_bytes / 1024 / 1024,
            " MiB",
            common::COLOR_TEXT,
        );
        y += 18;
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Allocated: ",
            metrics.memory.allocated_bytes / 1024,
            " KiB",
            common::COLOR_TEXT,
        );
        y += 18;
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Available: ",
            metrics.memory.available_bytes / 1024,
            " KiB",
            common::COLOR_TEXT,
        );
        y += 18;
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Kernel heap used: ",
            metrics.memory.heap_used_bytes / 1024,
            " KiB",
            common::COLOR_TEXT,
        );
    } else {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "Frame allocator statistics unavailable",
            common::COLOR_ERROR,
            1,
        );
        y += 18;
    }
    y += 10;

    draw_text(
        pixels,
        width,
        height,
        18,
        y,
        "PROCESSES",
        common::COLOR_ACCENT,
        1,
    );
    y += 20;
    if metrics.process_ok {
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Records: ",
            u64::from(metrics.processes.count),
            "",
            common::COLOR_TEXT,
        );
        y += 18;
        for record in metrics.processes.processes.iter().take(
            metrics
                .processes
                .count
                .min(nova_syscall::MAX_PROCESS_SNAPSHOT as u32) as usize,
        ) {
            let mut line = [0u8; 80];
            let prefix = b"PID ";
            line[..4].copy_from_slice(prefix);
            let mut len = 4usize;
            let pid = record.pid;
            let mut digits = [0u8; 20];
            let mut start = digits.len();
            let mut value = pid;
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
            line[len..len + (digits.len() - start)].copy_from_slice(&digits[start..]);
            len += digits.len() - start;
            let state = match record.state {
                1 => " created",
                2 => " ready",
                3 => " running",
                4 => " exited",
                5 => " faulted",
                _ => " unknown",
            };
            line[len..len + state.len()].copy_from_slice(state.as_bytes());
            len += state.len();
            if let Ok(text) = core::str::from_utf8(&line[..len]) {
                draw_text(pixels, width, height, 18, y, text, common::COLOR_MUTED, 1);
            }
            y += 17;
        }
    } else {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "Process snapshot unavailable",
            common::COLOR_ERROR,
            1,
        );
        y += 18;
    }
    y += 8;

    draw_text(
        pixels,
        width,
        height,
        18,
        y,
        "DEVICES",
        common::COLOR_ACCENT,
        1,
    );
    y += 20;
    if metrics.devices_ok {
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "PCI records: ",
            u64::from(metrics.device_count),
            "",
            common::COLOR_TEXT,
        );
        y += 18;
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Bound ",
            u64::from(metrics.devices_bound),
            "  failed ",
            common::COLOR_OK,
        );
        // Second status on the same conceptual line would overlap; print it below.
        y += 18;
        draw_u64(
            pixels,
            width,
            height,
            18,
            y,
            "Failed: ",
            u64::from(metrics.devices_failed),
            "",
            common::COLOR_ERROR,
        );
        // Show totals for unsupported and first device compactly.
        let mut line = [0u8; 96];
        let mut len = 0usize;
        let push = |part: &str, line: &mut [u8; 96], len: &mut usize| {
            let bytes = part.as_bytes();
            if *len + bytes.len() <= line.len() {
                line[*len..*len + bytes.len()].copy_from_slice(bytes);
                *len += bytes.len();
            }
        };
        push("Unsupported/deferred: ", &mut line, &mut len);
        let mut digits = [0u8; 12];
        let mut start = digits.len();
        let mut value = metrics.devices_unsupported as u64;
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
        if let Ok(text) = core::str::from_utf8(&digits[start..]) {
            push(text, &mut line, &mut len);
        }
        y += 18;
        if let Ok(text) = core::str::from_utf8(&line[..len]) {
            draw_text(pixels, width, height, 18, y, text, common::COLOR_MUTED, 1);
        }
        if metrics.device_count > 0 {
            y += 18;
            draw_u64(
                pixels,
                width,
                height,
                18,
                y,
                "First PCI vendor/device: ",
                u64::from(metrics.first_device_vendor) << 16
                    | u64::from(metrics.first_device_device),
                "",
                common::COLOR_MUTED,
            );
            let _ = metrics.first_device_state;
        }
    } else {
        draw_text(
            pixels,
            width,
            height,
            18,
            y,
            "Device list unavailable",
            common::COLOR_ERROR,
            1,
        );
    }
    let _ = status_text;
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SYS-MON] Starting NOVA System Monitor application.\n");
    runtime_log("system-monitor", LOG_LEVEL_INFO, "Starting NOVA System Monitor application");
    let Some(display_handle) = registry_get_service(SERVICE_ID_DISPLAY) else {
        runtime_log("system-monitor", LOG_LEVEL_ERROR, "Display service unavailable");
        log_text("[SYS-MON] Display service unavailable.\n");
        exit_process(2);
    };
    let mut client = DisplayClient::new(display_handle);
    if !client.hello() {
        runtime_log("system-monitor", LOG_LEVEL_ERROR, "Display handshake failed");
        log_text("[SYS-MON] Display handshake failed.\n");
        exit_process(2);
    }
    let mut window = AppWindow::new();
    if !window.open(
        &mut client,
        "NOVA System Monitor",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        160,
        90,
    ) {
        runtime_log("system-monitor", LOG_LEVEL_ERROR, "Window creation failed");
        log_text("[SYS-MON] Window creation failed.\n");
        exit_process(3);
    }
    let mut metrics = collect();
    render(&mut window, &metrics);
    if !window.commit(&mut client) {
        runtime_log("system-monitor", LOG_LEVEL_ERROR, "First frame commit failed");
        exit_process(4);
    }
    runtime_log("system-monitor", LOG_LEVEL_INFO, "Window mapped and first frame committed");
    log_text("[SYS-MON] Window mapped and first frame committed.\n");

    let mut last_seconds = metrics.uptime.seconds;
    let mut poll_rounds = 0u32;
    loop {
        if let Some((events, count)) = poll_display(&mut client) {
            for event in events.iter().take(count as usize).flatten() {
                match event {
                    WireEvent::CloseRequested { window_index, .. }
                        if *window_index == window.index =>
                    {
                        window.destroy(&mut client);
                        runtime_log("system-monitor", LOG_LEVEL_INFO, "Close requested; closed cleanly");
                        log_text("[SYS-MON] Close requested; closed cleanly.\n");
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
                        render(&mut window, &metrics);
                        if !window.commit(&mut client) {
                            exit_process(6);
                        }
                    }
                    WireEvent::Key { key, .. } => {
                        if *key == KEY_ESCAPE || key_letter(*key) == Some(b'q') {
                            window.destroy(&mut client);
                            runtime_log("system-monitor", LOG_LEVEL_INFO, "Closed by keyboard");
                            log_text("[SYS-MON] Closed by keyboard.\n");
                            exit_process(0);
                        }
                    }
                    _ => {}
                }
            }
        }
        poll_rounds = poll_rounds.wrapping_add(1);
        if poll_rounds % 80 == 0 {
            metrics = collect();
            let now = if metrics.uptime_ok {
                metrics.uptime.seconds
            } else {
                last_seconds
            };
            if now != last_seconds || poll_rounds % 200 == 0 {
                last_seconds = now;
                render(&mut window, &metrics);
                if !window.commit(&mut client) {
                    exit_process(6);
                }
            }
        }
        yield_now();
    }
}
