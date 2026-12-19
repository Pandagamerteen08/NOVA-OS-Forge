//! NOVA Files — pre-desktop file browser window.
//!
//! The app resolves the display, storage and service-manager endpoints through
//! the real service registry. It lists the root directory of the first
//! mounted storage volume through the storage service protocol, shows real
//! directory/file metadata, and opens selected files for a bounded text
//! preview with the real READ operation. When storage is unavailable the
//! window states that truthfully instead of showing invented entries.

#![no_std]
#![no_main]

#[path = "../../pre-desktop-common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    AppWindow, COLOR_ACCENT, COLOR_ERROR, COLOR_MUTED, COLOR_OK, COLOR_SELECTED, COLOR_TEXT,
    DisplayClient, KEY_DOWN, KEY_ENTER, KEY_ESCAPE, KEY_HOME, KEY_UP, call_endpoint, draw_chrome,
    draw_rect_outline, draw_text, draw_u64, exit_process, key_letter, log_text, poll_display,
    registry_get_service, runtime_log, yield_now, LOG_LEVEL_ERROR, LOG_LEVEL_INFO,
    LOG_LEVEL_WARNING,
};
use nova_compositor::wire::WireEvent;
use nova_syscall::SERVICE_ID_DISPLAY;
use nova_syscall::storage::{
    CloseDirRequest, CloseFileRequest, DirEntry, ListDirReply, ListDirRequest, OpenDirReply,
    OpenDirRequest, OpenFileReply, OpenFileRequest, ReadFileReply, ReadFileRequest,
    STORAGE_OP_CLOSE, STORAGE_OP_CLOSE_DIR, STORAGE_OP_LIST_DIR, STORAGE_OP_OPEN,
    STORAGE_OP_OPEN_DIR, STORAGE_OP_READ, STORAGE_OP_VOLUMES, StorageRequestHeader, VolumesReply,
    VolumesRequest,
};

const WINDOW_WIDTH: u32 = 620;
const WINDOW_HEIGHT: u32 = 430;
const SERVICE_STORAGE: u32 = 1;
const MAX_ITEMS: usize = 24;
const MAX_NAME: usize = 64;
const PREVIEW_BYTES: usize = 160;

#[derive(Clone, Copy)]
struct FileItem {
    name: [u8; MAX_NAME],
    name_len: usize,
    is_dir: bool,
    size: u64,
}

impl FileItem {
    const EMPTY: Self = Self {
        name: [0u8; MAX_NAME],
        name_len: 0,
        is_dir: false,
        size: 0,
    };
    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len]).unwrap_or("?")
    }
}

struct FilesState {
    storage_endpoint: u64,
    connected: bool,
    sequence: u32,
    volume_index: u32,
    volume_count: u32,
    dir_handle: u64,
    items: [FileItem; MAX_ITEMS],
    item_count: usize,
    selected: usize,
    scroll: usize,
    preview_name: [u8; MAX_NAME],
    preview_name_len: usize,
    preview: [u8; PREVIEW_BYTES],
    preview_len: usize,
    status: [u8; 128],
    status_len: usize,
    status_error: bool,
}

impl FilesState {
    const fn new() -> Self {
        Self {
            storage_endpoint: 0,
            connected: false,
            sequence: 1,
            volume_index: 0,
            volume_count: 0,
            dir_handle: 0,
            items: [FileItem::EMPTY; MAX_ITEMS],
            item_count: 0,
            selected: 0,
            scroll: 0,
            preview_name: [0u8; MAX_NAME],
            preview_name_len: 0,
            preview: [0u8; PREVIEW_BYTES],
            preview_len: 0,
            status: [0u8; 128],
            status_len: 0,
            status_error: true,
        }
    }

    fn next_sequence(&mut self) -> u32 {
        let value = self.sequence;
        self.sequence = self.sequence.wrapping_add(1).max(1);
        value
    }

    fn set_status(&mut self, text: &str, error: bool) {
        self.status = [0u8; 128];
        let bytes = text.as_bytes();
        let take = bytes.len().min(self.status.len());
        self.status[..take].copy_from_slice(&bytes[..take]);
        self.status_len = take;
        self.status_error = error;
    }

    fn status_text(&self) -> &str {
        core::str::from_utf8(&self.status[..self.status_len]).unwrap_or("")
    }

    fn close_dir(&mut self) {
        if self.dir_handle == 0 || self.storage_endpoint == 0 {
            self.dir_handle = 0;
            return;
        }
        let sequence = self.next_sequence();
        let request = CloseDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE_DIR, sequence),
            dir_handle: self.dir_handle,
        };
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const CloseDirRequest as *const u8,
                size_of::<CloseDirRequest>(),
            )
        };
        let mut reply = [0u8; 64];
        let _ = call_endpoint(self.storage_endpoint, request_bytes, &[], &mut reply);
        self.dir_handle = 0;
    }

    fn storage_open_dir(&mut self, volume_index: u32) -> Option<u64> {
        let sequence = self.next_sequence();
        let mut request = OpenDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_OPEN_DIR, sequence),
            volume_index,
            path_len: 1,
            path: [0u8; nova_syscall::storage::MAX_STORAGE_PATH_BYTES],
        };
        request.path[0] = b'/';
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const OpenDirRequest as *const u8,
                size_of::<OpenDirRequest>(),
            )
        };
        let mut reply_bytes = [0u8; 128];
        let len = call_endpoint(self.storage_endpoint, request_bytes, &[], &mut reply_bytes)?;
        if len < size_of::<OpenDirReply>() {
            return None;
        }
        let reply =
            unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<OpenDirReply>()) };
        if reply.header.status != 0 || reply.dir_handle == 0 {
            return None;
        }
        Some(reply.dir_handle)
    }

    fn list_entries(&mut self) {
        self.items = [FileItem::EMPTY; MAX_ITEMS];
        self.item_count = 0;
        self.selected = 0;
        self.scroll = 0;
        if self.dir_handle == 0 {
            return;
        }
        let mut cookie = 0u32;
        let mut guard = 0u32;
        while self.item_count < MAX_ITEMS && guard < 16 {
            guard += 1;
            let sequence = self.next_sequence();
            let request = ListDirRequest {
                header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR, sequence),
                dir_handle: self.dir_handle,
                cookie,
                max_entries: 4,
            };
            let request_bytes = unsafe {
                core::slice::from_raw_parts(
                    &request as *const ListDirRequest as *const u8,
                    size_of::<ListDirRequest>(),
                )
            };
            let mut reply_bytes = [0u8; 512];
            let Some(len) =
                call_endpoint(self.storage_endpoint, request_bytes, &[], &mut reply_bytes)
            else {
                self.set_status("Storage list request failed", true);
                break;
            };
            if len < size_of::<ListDirReply>() {
                self.set_status("Storage list reply truncated", true);
                break;
            }
            let reply =
                unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<ListDirReply>()) };
            if reply.header.status != 0 {
                self.set_status("Storage rejected directory listing", true);
                break;
            }
            let count = (reply.count as usize).min(reply.entries.len());
            if count == 0 {
                break;
            }
            let mut last_cookie = cookie;
            for entry in reply.entries.iter().take(count) {
                if self.item_count >= MAX_ITEMS {
                    break;
                }
                self.items[self.item_count] = item_from_entry(entry);
                self.item_count += 1;
                last_cookie = entry.cookie;
            }
            if count < 4 || last_cookie == cookie || last_cookie == 0 {
                break;
            }
            cookie = last_cookie;
        }
    }

    fn connect(&mut self, storage_endpoint: u64) {
        self.storage_endpoint = storage_endpoint;
        self.connected = false;
        if storage_endpoint == 0 {
            self.set_status("Storage service unavailable from registry", true);
            return;
        }
        let sequence = self.next_sequence();
        let request = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const VolumesRequest as *const u8,
                size_of::<VolumesRequest>(),
            )
        };
        let mut reply_bytes = [0u8; 512];
        let Some(len) = call_endpoint(storage_endpoint, request_bytes, &[], &mut reply_bytes)
        else {
            self.set_status("Storage service did not answer volume discovery", true);
            return;
        };
        if len < size_of::<VolumesReply>() {
            self.set_status("Storage volume reply truncated", true);
            return;
        }
        let reply =
            unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<VolumesReply>()) };
        if reply.header.status != 0 {
            self.set_status("Storage reported no readable volume", true);
            return;
        }
        self.connected = true;
        self.volume_count = reply.count.min(nova_syscall::MAX_STORAGE_VOLUMES as u32);
        if self.volume_count == 0 {
            self.set_status("No mounted volumes available", true);
            return;
        }
        let mut opened = None;
        for index in 0..self.volume_count {
            if let Some(handle) = self.storage_open_dir(index) {
                opened = Some((index, handle));
                break;
            }
        }
        let Some((volume_index, dir_handle)) = opened else {
            self.set_status("Volume root directory could not be opened", true);
            return;
        };
        self.volume_index = volume_index;
        self.dir_handle = dir_handle;
        self.list_entries();
        if self.item_count == 0 && !self.status_error {
            self.set_status("Volume root is empty", false);
        } else if !self.status_error {
            self.set_status("Root directory listed from storage service", false);
        }
    }

    fn open_selected(&mut self) {
        if self.selected >= self.item_count {
            return;
        }
        let item = self.items[self.selected];
        if item.is_dir {
            self.preview_len = 0;
            self.preview_name_len = 0;
            let mut text = [0u8; 128];
            let prefix = b"Directory selected: ";
            let name = item.name().as_bytes();
            let mut len = 0usize;
            if prefix.len() + name.len() + 16 <= text.len() {
                text[..prefix.len()].copy_from_slice(prefix);
                len += prefix.len();
                text[len..len + name.len()].copy_from_slice(name);
                len += name.len();
                if let Ok(message) = core::str::from_utf8(&text[..len]) {
                    self.set_status(message, false);
                }
            }
            return;
        }
        if self.storage_endpoint == 0 || !self.connected {
            self.set_status("Storage service unavailable", true);
            return;
        }
        let mut path = [0u8; nova_syscall::storage::MAX_STORAGE_PATH_BYTES];
        let path_len = 1 + item.name_len;
        if path_len > path.len() {
            self.set_status("Filename too long to open", true);
            return;
        }
        path[0] = b'/';
        path[1..path_len].copy_from_slice(&item.name[..item.name_len]);
        let sequence = self.next_sequence();
        let request = OpenFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_OPEN, sequence),
            volume_index: self.volume_index,
            path_len: path_len as u32,
            path,
        };
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                &request as *const OpenFileRequest as *const u8,
                size_of::<OpenFileRequest>(),
            )
        };
        let mut reply_bytes = [0u8; 96];
        let Some(len) = call_endpoint(self.storage_endpoint, request_bytes, &[], &mut reply_bytes)
        else {
            self.set_status("Open request failed", true);
            return;
        };
        if len < size_of::<OpenFileReply>() {
            self.set_status("Open reply truncated", true);
            return;
        }
        let opened =
            unsafe { core::ptr::read_unaligned(reply_bytes.as_ptr().cast::<OpenFileReply>()) };
        if opened.header.status != 0 || opened.file_handle == 0 {
            self.set_status("Storage rejected file open", true);
            return;
        }

        let sequence = self.next_sequence();
        let read_request = ReadFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_READ, sequence),
            file_handle: opened.file_handle,
            offset: 0,
            max_len: PREVIEW_BYTES as u32,
            reserved: 0,
        };
        let read_bytes = unsafe {
            core::slice::from_raw_parts(
                &read_request as *const ReadFileRequest as *const u8,
                size_of::<ReadFileRequest>(),
            )
        };
        let mut read_reply_bytes = [0u8; 320];
        let mut read_ok = false;
        if let Some(read_len) = call_endpoint(
            self.storage_endpoint,
            read_bytes,
            &[],
            &mut read_reply_bytes,
        ) && read_len >= size_of::<ReadFileReply>()
        {
            let reply = unsafe {
                core::ptr::read_unaligned(read_reply_bytes.as_ptr().cast::<ReadFileReply>())
            };
            if reply.header.status == 0 {
                let count = (reply.data_len as usize)
                    .min(reply.data.len())
                    .min(PREVIEW_BYTES);
                self.preview = [0u8; PREVIEW_BYTES];
                self.preview[..count].copy_from_slice(&reply.data[..count]);
                self.preview_len = count;
                self.preview_name = item.name;
                self.preview_name_len = item.name_len;
                read_ok = true;
            }
        }
        let sequence = self.next_sequence();
        let close = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, sequence),
            file_handle: opened.file_handle,
        };
        let close_bytes = unsafe {
            core::slice::from_raw_parts(
                &close as *const CloseFileRequest as *const u8,
                size_of::<CloseFileRequest>(),
            )
        };
        let mut close_reply = [0u8; 64];
        let _ = call_endpoint(self.storage_endpoint, close_bytes, &[], &mut close_reply);
        if read_ok {
            let mut line = [0u8; 128];
            let prefix = b"Opened ";
            let suffix = b" (preview shown)";
            let name = item.name().as_bytes();
            let mut length = 0usize;
            if prefix.len() + name.len() + suffix.len() <= line.len() {
                line[..prefix.len()].copy_from_slice(prefix);
                length += prefix.len();
                line[length..length + name.len()].copy_from_slice(name);
                length += name.len();
                line[length..length + suffix.len()].copy_from_slice(suffix);
                length += suffix.len();
                if let Ok(text) = core::str::from_utf8(&line[..length]) {
                    self.set_status(text, false);
                }
            }
        } else {
            self.set_status("File opened but preview read failed", true);
        }
    }

    fn close_all(&mut self) {
        self.close_dir();
        if self.storage_endpoint != 0 {
            common::close_handle(self.storage_endpoint);
            self.storage_endpoint = 0;
        }
    }
}

fn item_from_entry(entry: &DirEntry) -> FileItem {
    let len = (entry.name_len as usize).min(MAX_NAME);
    let mut name = [0u8; MAX_NAME];
    name[..len].copy_from_slice(&entry.name[..len]);
    FileItem {
        name,
        name_len: len,
        is_dir: entry.is_dir != 0,
        size: entry.size,
    }
}

fn render(window: &mut AppWindow, state: &FilesState) {
    let Some(pixels) = window.pixels() else {
        return;
    };
    let width = window.width;
    let height = window.height;
    draw_chrome(
        pixels,
        width,
        height,
        "NOVA Files",
        "Up/Down: Select   Enter: Open   Esc: Close",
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
            "Storage service unavailable.",
            COLOR_ERROR,
            1,
        );
        draw_text(
            pixels,
            width,
            height,
            18,
            82,
            state.status_text(),
            COLOR_MUTED,
            1,
        );
        return;
    }

    draw_u64(
        pixels,
        width,
        height,
        18,
        40,
        "Volume ",
        u64::from(state.volume_index),
        "",
        COLOR_MUTED,
    );
    draw_u64(
        pixels,
        width,
        height,
        110,
        40,
        "  Entries: ",
        state.item_count as u64,
        "",
        COLOR_MUTED,
    );
    draw_text(pixels, width, height, 390, 40, "Path: /", COLOR_MUTED, 1);

    let list_top = 66i32;
    let row_height = 24i32;
    let visible = 9usize;
    if state.scroll > state.selected {
        // Rendering uses the stored scroll value; update through keyboard only.
    }
    for visible_index in 0..visible {
        let index = state.scroll + visible_index;
        if index >= state.item_count {
            break;
        }
        let item = state.items[index];
        let y = list_top + visible_index as i32 * row_height;
        if index == state.selected {
            common::fill_rect(
                pixels,
                width,
                height,
                12,
                y - 4,
                width - 24,
                row_height as u32,
                COLOR_SELECTED,
            );
            draw_rect_outline(
                pixels,
                width,
                height,
                12,
                y - 4,
                width - 24,
                row_height as u32,
                COLOR_ACCENT,
            );
        }
        let marker = if item.is_dir { "[DIR] " } else { "      " };
        let mut name_line = [0u8; 80];
        let marker_bytes = marker.as_bytes();
        name_line[..marker_bytes.len()].copy_from_slice(marker_bytes);
        let mut len = marker_bytes.len();
        let name_bytes = item.name().as_bytes();
        let take = name_bytes.len().min(name_line.len() - len);
        name_line[len..len + take].copy_from_slice(&name_bytes[..take]);
        len += take;
        if let Ok(text) = core::str::from_utf8(&name_line[..len]) {
            draw_text(
                pixels,
                width,
                height,
                22,
                y,
                text,
                if index == state.selected {
                    COLOR_TEXT
                } else {
                    COLOR_MUTED
                },
                1,
            );
        }
        if !item.is_dir {
            draw_u64(
                pixels,
                width,
                height,
                width as i32 - 110,
                y,
                "",
                item.size,
                " B",
                COLOR_MUTED,
            );
        } else {
            draw_text(
                pixels,
                width,
                height,
                width as i32 - 80,
                y,
                "<dir>",
                COLOR_MUTED,
                1,
            );
        }
    }

    let preview_top = 292i32;
    common::fill_rect(
        pixels,
        width,
        height,
        12,
        preview_top,
        width - 24,
        80,
        COLOR_SELECTED,
    );
    draw_rect_outline(
        pixels,
        width,
        height,
        12,
        preview_top,
        width - 24,
        80,
        common::COLOR_BORDER,
    );
    if state.preview_len > 0 {
        let mut title = [0u8; 80];
        let prefix = b"Preview: ";
        let name =
            core::str::from_utf8(&state.preview_name[..state.preview_name_len]).unwrap_or("");
        let mut len = 0usize;
        title[..prefix.len()].copy_from_slice(prefix);
        len += prefix.len();
        let bytes = name.as_bytes();
        let take = bytes.len().min(title.len() - len);
        title[len..len + take].copy_from_slice(&bytes[..take]);
        len += take;
        if let Ok(text) = core::str::from_utf8(&title[..len]) {
            draw_text(
                pixels,
                width,
                height,
                20,
                preview_top + 6,
                text,
                COLOR_ACCENT,
                1,
            );
        }
        let mut line = [0u8; 80];
        let mut line_len = 0usize;
        let mut row = 0i32;
        for &byte in &state.preview[..state.preview_len] {
            let printable = if byte == b'\n' || byte == b'\r' || byte == b'\t' {
                b' '
            } else if (0x20..0x7f).contains(&byte) {
                byte
            } else {
                b'.'
            };
            if line_len < line.len() {
                line[line_len] = printable;
                line_len += 1;
            }
            if line_len >= 60 || byte == b'\n' {
                if let Ok(text) = core::str::from_utf8(&line[..line_len]) {
                    draw_text(
                        pixels,
                        width,
                        height,
                        20,
                        preview_top + 24 + row * 16,
                        text,
                        COLOR_TEXT,
                        1,
                    );
                }
                row += 1;
                line_len = 0;
                if row >= 3 {
                    break;
                }
            }
        }
        if row < 3
            && line_len > 0
            && let Ok(text) = core::str::from_utf8(&line[..line_len])
        {
            draw_text(
                pixels,
                width,
                height,
                20,
                preview_top + 24 + row * 16,
                text,
                COLOR_TEXT,
                1,
            );
        }
    } else {
        draw_text(
            pixels,
            width,
            height,
            20,
            preview_top + 10,
            "Select a file and press Enter to preview it.",
            COLOR_MUTED,
            1,
        );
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
        height as i32 - 50,
        state.status_text(),
        status_color,
        1,
    );
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log("files", LOG_LEVEL_ERROR, "Files application panic");
    log_text("[FILES] FAILED: panic\n");
    exit_process(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[FILES] Starting NOVA Files application.\n");
    runtime_log("files", LOG_LEVEL_INFO, "Starting NOVA Files application");
    let Some(display_handle) = registry_get_service(SERVICE_ID_DISPLAY) else {
        runtime_log("files", LOG_LEVEL_ERROR, "Display service unavailable");
        log_text("[FILES] Display service unavailable.\n");
        exit_process(2);
    };
    let mut client = DisplayClient::new(display_handle);
    if !client.hello() {
        runtime_log("files", LOG_LEVEL_ERROR, "Display handshake failed");
        log_text("[FILES] Display handshake failed.\n");
        exit_process(2);
    }
    let mut window = AppWindow::new();
    if !window.open(
        &mut client,
        "NOVA Files",
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        180,
        140,
    ) {
        runtime_log("files", LOG_LEVEL_ERROR, "Window creation failed");
        log_text("[FILES] Window creation failed.\n");
        exit_process(3);
    }

    let mut state = FilesState::new();
    let storage_endpoint = registry_get_service(SERVICE_STORAGE).unwrap_or(0);
    state.connect(storage_endpoint);
    if state.connected {
        runtime_log("files", LOG_LEVEL_INFO, "Storage connected and root directory requested");
        log_text("[FILES] Storage connected and root directory requested.\n");
    } else {
        runtime_log("files", LOG_LEVEL_WARNING, "Storage unavailable; showing truthful empty state");
        log_text("[FILES] Storage unavailable; showing truthful empty state.\n");
    }
    render(&mut window, &state);
    if !window.commit(&mut client) {
        runtime_log("files", LOG_LEVEL_ERROR, "First frame commit failed");
        exit_process(4);
    }
    runtime_log("files", LOG_LEVEL_INFO, "Window mapped and first frame committed");
    log_text("[FILES] Window mapped and first frame committed.\n");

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
                        runtime_log("files", LOG_LEVEL_INFO, "Close requested; closed cleanly");
                        log_text("[FILES] Close requested; closed cleanly.\n");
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
                            runtime_log("files", LOG_LEVEL_INFO, "Closed by Escape");
                            log_text("[FILES] Closed by Escape.\n");
                            exit_process(0);
                        }
                        KEY_UP => {
                            if state.selected > 0 {
                                state.selected -= 1;
                                if state.selected < state.scroll {
                                    state.scroll = state.selected;
                                }
                                dirty = true;
                            }
                        }
                        KEY_DOWN => {
                            if state.selected + 1 < state.item_count {
                                state.selected += 1;
                                if state.selected >= state.scroll + 9 {
                                    state.scroll = state.selected + 1 - 9;
                                }
                                dirty = true;
                            }
                        }
                        KEY_HOME => {
                            state.selected = 0;
                            state.scroll = 0;
                            dirty = true;
                        }
                        KEY_ENTER => {
                            state.open_selected();
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b'r') && state.connected => {
                            state.close_dir();
                            state.connect(state.storage_endpoint);
                            if state.storage_endpoint == 0 {
                                // connect() treats zero as unavailable and closes nothing.
                            }
                            dirty = true;
                        }
                        code if key_letter(code) == Some(b'q') => {
                            window.destroy(&mut client);
                            state.close_all();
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
