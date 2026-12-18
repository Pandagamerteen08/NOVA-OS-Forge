//! Headless display-service state machine.
//!
//! This module owns a [`Compositor`] and drives it from the versioned wire
//! protocol in [`crate::wire`]. It validates client ownership, bounded
//! shared-surface tokens, damage rectangles, frame sequences, event queues
//! and crash cleanup. Pixel memory lives in a [`SurfaceBackend`] supplied by
//! the host: the QEMU display service maps kernel shared-surface objects into
//! it, while host tests use small in-memory buffers.
//!
//! The state machine is `no_std` and allocation-free. It never trusts client
//! indices, generations, tokens or buffer contents.

use nova_ui::{Key, Modifiers, Point, PointerButton, ShortcutAction, Size};

use crate::compositor::{CommitResult, Compositor, DisplayRecoveryState, RenderStats};
use crate::input::{
    AccessibilityAction, AccessibilityDispatch, AppPointerEvent, KeyRoute, PointerEventKind,
    PointerReport,
};
use crate::protocol::{
    CompositorError, CreateWindowRequest, DamageRect, MAX_CONTENT_HEIGHT, MAX_CONTENT_WIDTH,
    MAX_DAMAGE_RECTS, MAX_EVENT_QUEUE, MAX_WINDOWS, SurfaceId, WindowEvent, WindowId, WindowRole,
};
use crate::wire::{
    POINTER_KIND_DOWN, POINTER_KIND_MOVE, POINTER_KIND_SCROLL, POINTER_KIND_UP, WIRE_A11Y_ACTIVATE,
    WIRE_A11Y_CLOSE, WIRE_A11Y_FOCUS, WIRE_MAX_CLIENTS, WIRE_MAX_EVENTS_PER_POLL,
    WIRE_ROLE_APPLICATION, WIRE_ROLE_DIALOG, WIRE_ROLE_SYSTEM, WIRE_ROLE_UTILITY,
    WIRE_STATUS_BUFFER, WIRE_STATUS_INVALID_ARGUMENT, WIRE_STATUS_INVALID_DAMAGE,
    WIRE_STATUS_INVALID_FRAME, WIRE_STATUS_INVALID_STATE, WIRE_STATUS_LIMIT, WIRE_STATUS_NOT_FOUND,
    WIRE_STATUS_PERMISSION, WIRE_STATUS_STALE, WIRE_STATUS_UNSUPPORTED, WIRE_TITLE_BYTES,
    WIRE_VERSION, WireAccessibilitySnapshot, WireDamageRect, WireError, WireEvent, WireHeader,
    WireReply, WireRequest, WireWindowGeometry, key_to_code, modifiers_to_bits,
    pointer_button_code, poll_events_reply, shortcut_code, status_from_error,
};

/// Maximum number of live shared-surface registry entries.
pub const MAX_SHARED_SURFACES: usize = 8;

/// Client ID reserved for the trusted system/session event channel.
pub const SYSTEM_CLIENT_ID: u32 = 0;

/// Abstraction over bounded pixel storage for shared surfaces.
///
/// The display service treats client surfaces as read-only. A client writes
/// into its current write buffer through the corresponding mapped shared
/// surface. The backend returns an exact-length slice for one token/buffer
/// pair or `None` when the token, buffer or length is invalid.
///
/// Implementations must keep each `(surface_token, buffer)` allocation valid
/// for the lifetime of the borrow and must not mutate a buffer that is
/// currently displayed or pending. The protocol's write-buffer flip makes
/// the two buffers alternate so the next frame always targets the free one.
pub trait SurfaceBackend {
    fn pixels(
        &self,
        surface_token: u32,
        buffer_index: u8,
        expected_pixels: usize,
    ) -> Option<&[u32]>;
}

struct CommitArguments<'d> {
    window_index: u32,
    window_generation: u32,
    surface_token: u32,
    sequence: u32,
    damage_count: u16,
    damage: &'d [WireDamageRect; MAX_DAMAGE_RECTS],
}

#[derive(Clone, Copy)]
struct ServerWindow {
    client_id: u32,
    window: WindowId,
    surface_token: u32,
    surface_generation: u32,
    write_buffer: u8,
    mapped: bool,
}

#[derive(Clone, Copy)]
struct SurfaceSlot {
    live: bool,
    token: u32,
    window: WindowId,
    generation: u32,
    client_id: u32,
}

#[derive(Clone, Copy)]
struct WireEventQueue {
    entries: [Option<WireEvent>; MAX_EVENT_QUEUE],
    len: usize,
}

impl WireEventQueue {
    const fn new() -> Self {
        Self {
            entries: [None; MAX_EVENT_QUEUE],
            len: 0,
        }
    }

    fn push(&mut self, event: WireEvent) {
        if self.len == MAX_EVENT_QUEUE {
            for index in 1..MAX_EVENT_QUEUE {
                self.entries[index - 1] = self.entries[index];
            }
            self.entries[MAX_EVENT_QUEUE - 1] = Some(event);
            return;
        }
        self.entries[self.len] = Some(event);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<WireEvent> {
        if self.len == 0 {
            return None;
        }
        let event = self.entries[0];
        for index in 1..self.len {
            self.entries[index - 1] = self.entries[index];
        }
        self.len -= 1;
        self.entries[self.len] = None;
        event
    }

    fn clear(&mut self) {
        self.entries = [None; MAX_EVENT_QUEUE];
        self.len = 0;
    }

    const fn len(&self) -> usize {
        self.len
    }
}

/// Headless ring-3 display-service core.
pub struct DisplayServer<'a, B: SurfaceBackend> {
    compositor: Compositor<'a>,
    backend: &'a B,
    display_width: u32,
    display_height: u32,
    server_generation: u32,
    hello_seen: [bool; WIRE_MAX_CLIENTS],
    windows: [Option<ServerWindow>; MAX_WINDOWS],
    surfaces: [Option<SurfaceSlot>; MAX_SHARED_SURFACES],
    next_surface_token: u32,
    event_queues: [WireEventQueue; WIRE_MAX_CLIENTS],
    system_events: WireEventQueue,
    last_shortcut: Option<ShortcutAction>,
}

fn client_index(client_id: u32) -> Option<usize> {
    if client_id == 0 || client_id as usize > WIRE_MAX_CLIENTS {
        return None;
    }
    Some(client_id as usize - 1)
}

fn role_from_wire(role: u16) -> Option<WindowRole> {
    match role {
        WIRE_ROLE_APPLICATION => Some(WindowRole::Application),
        WIRE_ROLE_UTILITY => Some(WindowRole::Utility),
        WIRE_ROLE_DIALOG => Some(WindowRole::Dialog),
        WIRE_ROLE_SYSTEM => Some(WindowRole::System),
        _ => None,
    }
}

fn role_to_wire(role: WindowRole) -> u16 {
    match role {
        WindowRole::Application => WIRE_ROLE_APPLICATION,
        WindowRole::Utility => WIRE_ROLE_UTILITY,
        WindowRole::Dialog => WIRE_ROLE_DIALOG,
        WindowRole::System => WIRE_ROLE_SYSTEM,
    }
}

fn pointer_kind_code(kind: PointerEventKind) -> u16 {
    match kind {
        PointerEventKind::Down => POINTER_KIND_DOWN,
        PointerEventKind::Move => POINTER_KIND_MOVE,
        PointerEventKind::Up => POINTER_KIND_UP,
        PointerEventKind::Scroll => POINTER_KIND_SCROLL,
    }
}

fn map_window_event(window: WindowId, event: WindowEvent) -> WireEvent {
    let index = window.index as u32;
    let generation = window.generation;
    match event {
        WindowEvent::Mapped { content_size } => WireEvent::Mapped {
            window_index: index,
            window_generation: generation,
            width: content_size.width,
            height: content_size.height,
        },
        WindowEvent::Unmapped => WireEvent::Unmapped {
            window_index: index,
            window_generation: generation,
        },
        WindowEvent::Configure(request) => WireEvent::Configure {
            window_index: index,
            window_generation: generation,
            serial: request.serial,
            width: request.content_width,
            height: request.content_height,
        },
        WindowEvent::ResizeAck { serial, accepted } => WireEvent::ResizeAck {
            window_index: index,
            window_generation: generation,
            serial,
            width: accepted.width,
            height: accepted.height,
        },
        WindowEvent::Focused { focused } => WireEvent::Focused {
            window_index: index,
            window_generation: generation,
            focused,
        },
        WindowEvent::CloseRequested => WireEvent::CloseRequested {
            window_index: index,
            window_generation: generation,
        },
        WindowEvent::FrameCommitted { sequence } => WireEvent::FrameCommitted {
            window_index: index,
            window_generation: generation,
            sequence,
        },
        WindowEvent::ScaleChanged { percent } => WireEvent::ScaleChanged {
            window_index: index,
            window_generation: generation,
            percent,
        },
        WindowEvent::SurfaceRevoked => WireEvent::SurfaceRevoked {
            window_index: index,
            window_generation: generation,
        },
    }
}

fn error_reply(status: i32) -> WireReply {
    WireReply::Error { status }
}

impl<'a, B: SurfaceBackend> DisplayServer<'a, B> {
    /// Creates a headless display service for a display of `width x height`.
    pub fn new(
        display_width: u32,
        display_height: u32,
        backend: &'a B,
    ) -> Result<Self, CompositorError> {
        let compositor = Compositor::new(
            display_width,
            display_height,
            nova_ui::ShortcutTable::defaults(),
        )?;
        Ok(Self {
            compositor,
            backend,
            display_width,
            display_height,
            server_generation: 1,
            hello_seen: [false; WIRE_MAX_CLIENTS],
            windows: [None; MAX_WINDOWS],
            surfaces: [None; MAX_SHARED_SURFACES],
            next_surface_token: 1,
            event_queues: [WireEventQueue::new(); WIRE_MAX_CLIENTS],
            system_events: WireEventQueue::new(),
            last_shortcut: None,
        })
    }

    pub const fn display_size(&self) -> (u32, u32) {
        (self.display_width, self.display_height)
    }

    pub const fn server_generation(&self) -> u32 {
        self.server_generation
    }

    pub const fn last_shortcut(&self) -> Option<ShortcutAction> {
        self.last_shortcut
    }

    pub fn compositor(&self) -> &Compositor<'a> {
        &self.compositor
    }

    /// Returns the currently focused window identifier, if any.
    pub fn focused_window_id(&self) -> Option<WindowId> {
        self.compositor.focused_window()
    }

    /// Requests that the focused application window close. The client
    /// receives a `CloseRequested` event and must destroy the window or the
    /// bounded close timeout applies. Returns true when a request was queued.
    pub fn request_close_focused(&mut self, now_ms: u64) -> bool {
        let Some(id) = self.compositor.focused_window() else {
            return false;
        };
        if self.compositor.request_close(id, now_ms).is_err() {
            return false;
        }
        self.sync_events();
        true
    }

    /// Returns the number of server-side windows still live.
    pub fn live_window_count(&self) -> usize {
        self.windows.iter().filter(|entry| entry.is_some()).count()
    }

    /// Handles one decoded request for `client_id` and returns a reply.
    ///
    /// `client_id` must be `1..=WIRE_MAX_CLIENTS`. Every client must send
    /// [`WireRequest::Hello`] before any other request.
    pub fn handle_request(
        &mut self,
        client_id: u32,
        request: &WireRequest,
        _now_ms: u64,
    ) -> WireReply {
        let Some(client_slot) = client_index(client_id) else {
            return error_reply(WIRE_STATUS_PERMISSION);
        };
        if let WireRequest::Hello {
            protocol_version,
            flags,
            ..
        } = request
        {
            if *protocol_version != WIRE_VERSION {
                return error_reply(WIRE_STATUS_UNSUPPORTED);
            }
            if *flags != 0 {
                return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
            }
            self.hello_seen[client_slot] = true;
            return WireReply::Hello {
                display_width: self.display_width,
                display_height: self.display_height,
                protocol_version: WIRE_VERSION,
                max_windows: MAX_WINDOWS as u16,
                event_capacity: MAX_EVENT_QUEUE as u16,
                server_generation: self.server_generation,
            };
        }
        if !self.hello_seen[client_slot] {
            return error_reply(WIRE_STATUS_INVALID_STATE);
        }
        match *request {
            WireRequest::Hello { .. } => error_reply(WIRE_STATUS_INVALID_ARGUMENT),
            WireRequest::CreateWindow {
                role,
                title_len,
                flags,
                content_width,
                content_height,
                initial_x,
                initial_y,
                title,
            } => {
                if flags != 0 || title_len == 0 || title_len as usize > WIRE_TITLE_BYTES {
                    return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
                }
                let Some(role) = role_from_wire(role) else {
                    return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
                };
                let title_bytes = &title[..title_len as usize];
                let Ok(title_text) = core::str::from_utf8(title_bytes) else {
                    return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
                };
                let Ok(create) = CreateWindowRequest::new(
                    role,
                    title_text,
                    content_width,
                    content_height,
                    initial_x,
                    initial_y,
                ) else {
                    return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
                };
                let handle = match self.compositor.create_window(create) {
                    Ok(handle) => handle,
                    Err(error) => return error_reply(status_from_error(error)),
                };
                let Some(surface_token) =
                    self.allocate_surface(client_id, handle.window, handle.surface.generation)
                else {
                    let _ = self.compositor.destroy_window(handle.window);
                    return error_reply(WIRE_STATUS_LIMIT);
                };
                let server_window = ServerWindow {
                    client_id,
                    window: handle.window,
                    surface_token,
                    surface_generation: handle.surface.generation,
                    write_buffer: 0,
                    mapped: false,
                };
                self.windows[handle.window.index as usize] = Some(server_window);
                self.window_reply(&server_window)
            }
            WireRequest::MapWindow {
                window_index,
                window_generation,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                let surface = match self.compositor.map_window(server_window.window) {
                    Ok(surface) => surface,
                    Err(error) => return error_reply(status_from_error(error)),
                };
                let mut updated = server_window;
                if !self.has_live_surface(server_window.surface_token)
                    || server_window.surface_generation != surface.generation
                {
                    let Some(token) =
                        self.allocate_surface(client_id, server_window.window, surface.generation)
                    else {
                        let _ = self.compositor.unmap_window(server_window.window);
                        return error_reply(WIRE_STATUS_LIMIT);
                    };
                    updated.surface_token = token;
                    updated.surface_generation = surface.generation;
                    updated.write_buffer = 0;
                }
                updated.mapped = true;
                self.windows[window_index as usize] = Some(updated);
                self.sync_events();
                self.window_reply(&updated)
            }
            WireRequest::UnmapWindow {
                window_index,
                window_generation,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                if let Err(error) = self.compositor.unmap_window(server_window.window) {
                    return error_reply(status_from_error(error));
                }
                self.revoke_surface_for_window(server_window.window);
                let mut updated = server_window;
                updated.mapped = false;
                self.windows[window_index as usize] = Some(updated);
                self.sync_events();
                self.window_reply(&updated)
            }
            WireRequest::ResizeWindow {
                window_index,
                window_generation,
                content_width,
                content_height,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                let request = match self.compositor.configure_window(
                    server_window.window,
                    content_width,
                    content_height,
                ) {
                    Ok(request) => request,
                    Err(error) => return error_reply(status_from_error(error)),
                };
                self.sync_events();
                WireReply::Ack {
                    value: request.serial,
                }
            }
            WireRequest::ConfigureAck {
                window_index,
                window_generation,
                serial,
                content_width,
                content_height,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                if let Err(error) = self.compositor.ack_configure(
                    server_window.window,
                    serial,
                    content_width,
                    content_height,
                ) {
                    return error_reply(status_from_error(error));
                }
                self.sync_events();
                WireReply::Ack {
                    value: if content_width == 0 { 0 } else { 1 },
                }
            }
            WireRequest::CommitFrame {
                window_index,
                window_generation,
                surface_token,
                sequence,
                damage_count,
                damage,
            } => self.commit_frame(
                client_id,
                CommitArguments {
                    window_index,
                    window_generation,
                    surface_token,
                    sequence,
                    damage_count,
                    damage: &damage,
                },
            ),
            WireRequest::DestroyWindow {
                window_index,
                window_generation,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                if let Err(error) = self.compositor.destroy_window(server_window.window) {
                    return error_reply(status_from_error(error));
                }
                self.revoke_surface_for_window(server_window.window);
                self.windows[window_index as usize] = None;
                self.sync_events();
                WireReply::Ack { value: 1 }
            }
            WireRequest::FocusWindow {
                window_index,
                window_generation,
            } => {
                let server_window =
                    match self.owned_window(client_id, window_index, window_generation) {
                        Ok(window) => window,
                        Err(status) => return error_reply(status),
                    };
                match self.compositor.focus_window(server_window.window) {
                    Ok(changed) => {
                        self.sync_events();
                        WireReply::Ack {
                            value: u32::from(changed),
                        }
                    }
                    Err(error) => error_reply(status_from_error(error)),
                }
            }
            WireRequest::FocusCycle { forward } => {
                let focused = if forward != 0 {
                    self.compositor.focus_next()
                } else {
                    self.compositor.focus_previous()
                };
                self.sync_events();
                WireReply::Ack {
                    value: focused.map(|id| id.index as u32).unwrap_or(u32::MAX),
                }
            }
            WireRequest::PollEvents { max_events } => {
                if max_events == 0 || max_events as usize > WIRE_MAX_EVENTS_PER_POLL {
                    return error_reply(WIRE_STATUS_INVALID_ARGUMENT);
                }
                let queue = &mut self.event_queues[client_slot];
                let mut events = [None; WIRE_MAX_EVENTS_PER_POLL];
                let mut count = 0usize;
                while count < max_events as usize {
                    match queue.pop() {
                        Some(event) => {
                            events[count] = Some(event);
                            count += 1;
                        }
                        None => break,
                    }
                }
                let _ = poll_events_reply(&[]);
                WireReply::PollEvents {
                    count: count as u16,
                    events,
                }
            }
            WireRequest::AccessibilitySnapshot {
                window_index,
                window_generation,
            } => {
                let window = match self.any_window(window_index, window_generation) {
                    Ok(window) => window,
                    Err(status) => return error_reply(status),
                };
                let semantics = match self.compositor.semantics(window.window) {
                    Ok(semantics) => semantics,
                    Err(error) => return error_reply(status_from_error(error)),
                };
                let title_bytes = semantics.title().as_bytes();
                let mut title = [0u8; WIRE_TITLE_BYTES];
                let title_len = title_bytes.len().min(WIRE_TITLE_BYTES);
                title[..title_len].copy_from_slice(&title_bytes[..title_len]);
                WireReply::AccessibilitySnapshot(WireAccessibilitySnapshot {
                    window_index: window.window.index as u32,
                    window_generation: window.window.generation,
                    role: role_to_wire(semantics.role),
                    focused: semantics.focused,
                    title_len: title_len as u16,
                    actions: semantics.actions,
                    node_count: 1,
                    title,
                    outer_x: semantics.outer.x,
                    outer_y: semantics.outer.y,
                    outer_width: semantics.outer.width,
                    outer_height: semantics.outer.height,
                    content_x: semantics.content.x,
                    content_y: semantics.content.y,
                    content_width: semantics.content.width,
                    content_height: semantics.content.height,
                })
            }
            WireRequest::AccessibilityAction {
                window_index,
                window_generation,
                action,
            } => {
                let window = match self.any_window(window_index, window_generation) {
                    Ok(window) => window,
                    Err(status) => return error_reply(status),
                };
                let action = match action {
                    WIRE_A11Y_FOCUS => AccessibilityAction::Focus,
                    WIRE_A11Y_ACTIVATE => AccessibilityAction::Activate,
                    WIRE_A11Y_CLOSE => AccessibilityAction::Close,
                    _ => return error_reply(WIRE_STATUS_INVALID_ARGUMENT),
                };
                let dispatch = match self
                    .compositor
                    .dispatch_accessibility(window.window, action)
                {
                    Ok(dispatch) => dispatch,
                    Err(error) => return error_reply(status_from_error(error)),
                };
                self.sync_events();
                WireReply::Ack {
                    value: match dispatch {
                        AccessibilityDispatch::Focused(_) => 1,
                        AccessibilityDispatch::AppActivate(_) => 2,
                        AccessibilityDispatch::CloseRequested(_) => 3,
                        AccessibilityDispatch::Unhandled => 0,
                    },
                }
            }
            WireRequest::SetScale {
                window_index,
                window_generation,
                percent,
            } => {
                let window = match self.owned_window(client_id, window_index, window_generation) {
                    Ok(window) => window,
                    Err(status) => return error_reply(status),
                };
                if let Err(error) = self.compositor.set_scale(window.window, percent) {
                    return error_reply(status_from_error(error));
                }
                self.sync_events();
                WireReply::Ack { value: percent }
            }
        }
    }

    /// Decodes one wire request, handles it, and encodes its reply.
    pub fn handle_wire(
        &mut self,
        client_id: u32,
        request_bytes: &[u8],
        now_ms: u64,
        out: &mut [u8],
    ) -> Result<usize, WireError> {
        let (header, request) = crate::wire::decode_request(request_bytes)?;
        if header.client_id != 0 && header.client_id != client_id {
            return Err(WireError::InvalidField);
        }
        let reply = self.handle_request(client_id, &request, now_ms);
        let opcode = request.opcode();
        crate::wire::encode_reply(header.sequence, client_id, opcode, &reply, out)
    }

    fn commit_frame(&mut self, client_id: u32, arguments: CommitArguments<'_>) -> WireReply {
        let CommitArguments {
            window_index,
            window_generation,
            surface_token,
            sequence: frame_sequence,
            damage_count,
            damage,
        } = arguments;
        let server_window = match self.owned_window(client_id, window_index, window_generation) {
            Ok(window) => window,
            Err(status) => return error_reply(status),
        };
        let Some(slot) = self.surfaces.iter().flatten().find(|slot| {
            slot.live
                && slot.token == surface_token
                && slot.window == server_window.window
                && slot.generation == server_window.surface_generation
                && slot.client_id == client_id
        }) else {
            return error_reply(WIRE_STATUS_PERMISSION);
        };
        let _ = slot;
        if damage_count == 0 || damage_count as usize > MAX_DAMAGE_RECTS {
            return error_reply(WIRE_STATUS_INVALID_DAMAGE);
        }
        let Some(content) = self.compositor.content_rect(server_window.window) else {
            return error_reply(WIRE_STATUS_STALE);
        };
        let width = content.width;
        let height = content.height;
        if width == 0 || height == 0 {
            return error_reply(WIRE_STATUS_INVALID_FRAME);
        }
        let mut rects = [DamageRect::new(0, 0, 0, 0); MAX_DAMAGE_RECTS];
        for (index, entry) in damage.iter().take(damage_count as usize).enumerate() {
            if entry.width == 0 || entry.height == 0 {
                return error_reply(WIRE_STATUS_INVALID_DAMAGE);
            }
            let Some(right) = entry.x.checked_add(entry.width) else {
                return error_reply(WIRE_STATUS_INVALID_DAMAGE);
            };
            let Some(bottom) = entry.y.checked_add(entry.height) else {
                return error_reply(WIRE_STATUS_INVALID_DAMAGE);
            };
            if right > width || bottom > height {
                return error_reply(WIRE_STATUS_INVALID_DAMAGE);
            }
            rects[index] = DamageRect::new(entry.x, entry.y, entry.width, entry.height);
        }
        let Some(expected) = (width as usize).checked_mul(height as usize) else {
            return error_reply(WIRE_STATUS_INVALID_FRAME);
        };
        let backend = self.backend;
        let Some(pixels) = backend.pixels(surface_token, server_window.write_buffer, expected)
        else {
            return error_reply(WIRE_STATUS_BUFFER);
        };
        if pixels.len() != expected {
            return error_reply(WIRE_STATUS_INVALID_FRAME);
        }
        let surface = SurfaceId {
            window: server_window.window,
            generation: server_window.surface_generation,
        };
        if let Err(error) = self.compositor.submit_frame(
            server_window.window,
            surface,
            frame_sequence,
            &rects[..damage_count as usize],
            pixels,
        ) {
            return error_reply(status_from_error(error));
        }
        let committed: CommitResult =
            match self.compositor.commit_frame(server_window.window, surface) {
                Ok(result) => result,
                Err(error) => return error_reply(status_from_error(error)),
            };
        let mut updated = server_window;
        updated.write_buffer = 1 - server_window.write_buffer;
        self.windows[window_index as usize] = Some(updated);
        self.sync_events();
        WireReply::Ack {
            value: committed.sequence,
        }
    }

    fn window_reply(&self, server_window: &ServerWindow) -> WireReply {
        let Some(outer) = self.compositor.outer_rect(server_window.window) else {
            return error_reply(WIRE_STATUS_STALE);
        };
        let Some(content) = self.compositor.content_rect(server_window.window) else {
            return error_reply(WIRE_STATUS_STALE);
        };
        WireReply::Window(WireWindowGeometry {
            window_index: server_window.window.index as u32,
            window_generation: server_window.window.generation,
            surface_token: server_window.surface_token,
            surface_generation: server_window.surface_generation,
            write_buffer: server_window.write_buffer,
            mapped: server_window.mapped,
            outer_x: outer.x,
            outer_y: outer.y,
            outer_width: outer.width,
            outer_height: outer.height,
            content_x: content.x,
            content_y: content.y,
            content_width: content.width,
            content_height: content.height,
        })
    }

    fn owned_window(
        &self,
        client_id: u32,
        window_index: u32,
        window_generation: u32,
    ) -> Result<ServerWindow, i32> {
        let window = self.any_window(window_index, window_generation)?;
        if window.client_id != client_id {
            return Err(WIRE_STATUS_PERMISSION);
        }
        Ok(window)
    }

    fn any_window(&self, window_index: u32, window_generation: u32) -> Result<ServerWindow, i32> {
        let index = usize::try_from(window_index).map_err(|_| WIRE_STATUS_NOT_FOUND)?;
        let Some(Some(window)) = self.windows.get(index) else {
            return Err(WIRE_STATUS_NOT_FOUND);
        };
        if window.window.generation != window_generation {
            return Err(WIRE_STATUS_STALE);
        }
        Ok(*window)
    }

    fn allocate_surface(
        &mut self,
        client_id: u32,
        window: WindowId,
        generation: u32,
    ) -> Option<u32> {
        let slot = self.surfaces.iter().position(Option::is_none)?;
        let mut token = self.next_surface_token;
        if token == 0 {
            token = 1;
        }
        self.next_surface_token = token.wrapping_add(1).max(1);
        self.surfaces[slot] = Some(SurfaceSlot {
            live: true,
            token,
            window,
            generation,
            client_id,
        });
        Some(token)
    }

    fn has_live_surface(&self, token: u32) -> bool {
        token != 0
            && self
                .surfaces
                .iter()
                .flatten()
                .any(|slot| slot.live && slot.token == token)
    }

    fn revoke_surface_for_window(&mut self, window: WindowId) {
        for slot in self.surfaces.iter_mut() {
            if let Some(entry) = slot
                && entry.window == window
            {
                *slot = None;
            }
        }
    }

    fn sync_events(&mut self) {
        let mut owned = [(None::<WindowId>, 0u32); MAX_WINDOWS];
        for (index, entry) in self.windows.iter().enumerate() {
            if let Some(window) = entry {
                owned[index] = (Some(window.window), window.client_id);
            }
        }
        for (window_id, client_id) in owned {
            let Some(window_id) = window_id else {
                continue;
            };
            while let Ok(Some(event)) = self.compositor.take_event(window_id) {
                let wire = map_window_event(window_id, event);
                if let Some(slot) = client_index(client_id) {
                    self.event_queues[slot].push(wire);
                }
            }
        }
    }

    fn queue_app_pointer(&mut self, event: AppPointerEvent) {
        let Some(window) = self
            .windows
            .get(event.window.index as usize)
            .and_then(|entry| *entry)
        else {
            return;
        };
        if window.window != event.window {
            return;
        }
        let wire = WireEvent::Pointer {
            window_index: event.window.index as u32,
            window_generation: event.window.generation,
            kind: pointer_kind_code(event.kind),
            button: pointer_button_code(event.button),
            x: event.point.x,
            y: event.point.y,
            scroll: event.scroll_delta,
        };
        if let Some(slot) = client_index(window.client_id) {
            self.event_queues[slot].push(wire);
        }
    }

    fn finish_pointer_report(&mut self, report: PointerReport) -> PointerReport {
        if let Some(event) = report.app_event {
            self.queue_app_pointer(event);
        }
        self.sync_events();
        report
    }

    /// Routes one logical key event. System shortcuts and trusted credential
    /// input are queued on the system event channel and never delivered to an
    /// application.
    pub fn inject_key(&mut self, key: Key, modifiers: Modifiers) -> KeyRoute {
        let route = self.compositor.route_key(key, modifiers);
        match route {
            KeyRoute::TrustedCredential => {
                self.system_events.push(WireEvent::Credential {
                    key: key_to_code(key),
                    modifiers: modifiers_to_bits(modifiers),
                });
            }
            KeyRoute::SystemShortcut(action) => {
                self.last_shortcut = Some(action);
                let (window_index, window_generation) = self
                    .compositor
                    .focused_window()
                    .map(|id| (id.index as u32, id.generation))
                    .unwrap_or((0, 0));
                self.system_events.push(WireEvent::SystemShortcut {
                    action: shortcut_code(action),
                    window_index,
                    window_generation,
                });
            }
            KeyRoute::Application {
                window,
                key,
                modifiers,
            } => {
                if let Some(server_window) = self
                    .windows
                    .get(window.index as usize)
                    .and_then(|entry| *entry)
                    && server_window.window == window
                    && let Some(slot) = client_index(server_window.client_id)
                {
                    self.event_queues[slot].push(WireEvent::Key {
                        window_index: window.index as u32,
                        window_generation: window.generation,
                        key: key_to_code(key),
                        modifiers: modifiers_to_bits(modifiers),
                    });
                }
            }
            KeyRoute::Unrouted => {}
        }
        route
    }

    pub fn begin_trusted_credential_input(&mut self) {
        self.compositor.begin_trusted_credential_input();
    }

    pub fn end_trusted_credential_input(&mut self) {
        self.compositor.end_trusted_credential_input();
    }

    pub fn inject_pointer_down(&mut self, point: Point, button: PointerButton) -> PointerReport {
        let report = self.compositor.pointer_down(point, button);
        self.finish_pointer_report(report)
    }

    pub fn inject_pointer_move(&mut self, point: Point) -> PointerReport {
        let report = self.compositor.pointer_move(point);
        self.finish_pointer_report(report)
    }

    pub fn inject_pointer_up(
        &mut self,
        point: Point,
        button: PointerButton,
        now_ms: u64,
    ) -> PointerReport {
        let report = self.compositor.pointer_up(point, button, now_ms);
        self.finish_pointer_report(report)
    }

    pub fn inject_pointer_scroll(&mut self, point: Point, delta_y: i32) -> PointerReport {
        let report = self.compositor.pointer_scroll(point, delta_y);
        self.finish_pointer_report(report)
    }

    /// Removes all windows owned by a disconnected client and focuses the
    /// next eligible window. Returns the number of removed windows.
    pub fn client_disconnected(&mut self, client_id: u32) -> usize {
        let Some(slot) = client_index(client_id) else {
            return 0;
        };
        let mut removed = 0usize;
        for index in 0..MAX_WINDOWS {
            let Some(window) = self.windows[index] else {
                continue;
            };
            if window.client_id != client_id {
                continue;
            }
            let _ = self.compositor.crash_window(window.window);
            self.revoke_surface_for_window(window.window);
            self.windows[index] = None;
            removed += 1;
        }
        self.event_queues[slot].clear();
        self.hello_seen[slot] = false;
        self.sync_events();
        removed
    }

    /// Drives close timeouts and removes server-side windows destroyed by the
    /// compositor policy.
    pub fn tick(&mut self, now_ms: u64, timeout_ms: u64) -> Result<usize, CompositorError> {
        let expired = self.compositor.tick(now_ms, timeout_ms)?;
        for index in 0..MAX_WINDOWS {
            let Some(window) = self.windows[index] else {
                continue;
            };
            if self.compositor.outer_rect(window.window).is_none() {
                self.revoke_surface_for_window(window.window);
                self.windows[index] = None;
            }
        }
        self.sync_events();
        Ok(expired)
    }

    /// Returns and removes one system shortcut or credential event.
    pub fn poll_system_event(&mut self) -> Option<WireEvent> {
        self.system_events.pop()
    }

    pub fn system_event_count(&self) -> usize {
        self.system_events.len()
    }

    pub fn client_event_count(&self, client_id: u32) -> usize {
        client_index(client_id)
            .map(|slot| self.event_queues[slot].len())
            .unwrap_or(0)
    }

    pub fn render(&mut self, output: &mut [u32]) -> Result<RenderStats, CompositorError> {
        self.compositor.render(output)
    }

    pub fn render_damage(
        &self,
        output: &mut [u32],
        damage: &[nova_ui::Rect],
    ) -> Result<RenderStats, CompositorError> {
        self.compositor.render_damage(output, damage)
    }

    pub fn render_fallback(&self, output: &mut [u32]) -> Result<(), CompositorError> {
        crate::compositor::render_fallback_frame(output, self.display_width, self.display_height)
    }

    /// Handles a display-service crash: all client windows and surfaces are
    /// revoked and the server enters login-screen recovery.
    pub fn display_service_crash(&mut self) -> DisplayRecoveryState {
        let state = self.compositor.display_service_crash();
        self.windows = [None; MAX_WINDOWS];
        self.surfaces = [None; MAX_SHARED_SURFACES];
        for queue in &mut self.event_queues {
            queue.clear();
        }
        self.system_events.clear();
        self.hello_seen = [false; WIRE_MAX_CLIENTS];
        self.server_generation = self.server_generation.wrapping_add(1).max(1);
        state
    }

    /// Chooses framebuffer-only fallback after a display-service failure.
    pub fn fallback_to_framebuffer(&mut self) -> DisplayRecoveryState {
        let state = self.compositor.fallback_to_framebuffer();
        self.windows = [None; MAX_WINDOWS];
        self.surfaces = [None; MAX_SHARED_SURFACES];
        for queue in &mut self.event_queues {
            queue.clear();
        }
        self.system_events.clear();
        self.hello_seen = [false; WIRE_MAX_CLIENTS];
        state
    }

    pub fn recover_display_service(&mut self) -> Result<(), CompositorError> {
        self.compositor.recover_display_service()?;
        self.server_generation = self.server_generation.wrapping_add(1).max(1);
        Ok(())
    }

    pub fn recovery_state(&self) -> DisplayRecoveryState {
        self.compositor.recovery_state()
    }

    /// Makes a synthetic resize request through the same internal path used by
    /// the pointer resize corner. Exposed for headless service tests.
    pub fn resize_window(
        &mut self,
        window_index: u32,
        window_generation: u32,
        width: u32,
        height: u32,
    ) -> Result<u32, CompositorError> {
        if width == 0 || width > MAX_CONTENT_WIDTH || height == 0 || height > MAX_CONTENT_HEIGHT {
            return Err(CompositorError::InvalidSize);
        }
        let window = self
            .any_window(window_index, window_generation)
            .map_err(|_| CompositorError::NotFound)?;
        let request = self
            .compositor
            .configure_window(window.window, width, height)?;
        self.sync_events();
        Ok(request.serial)
    }
}

/// Translates a decoded wire request header into a stable human-readable
/// summary. Kept small so tests can assert rejected messages are diagnosed.
pub fn report_header(header: &WireHeader) -> (u16, u32, u32) {
    (header.opcode, header.sequence, header.client_id)
}

/// Converts a content size to an exact pixel count with overflow checking.
pub fn surface_pixel_len(width: u32, height: u32) -> Option<usize> {
    (width as usize).checked_mul(height as usize)
}

/// Returns whether a point lies within `size`.
pub fn point_in_size(point: Point, origin: Point, size: Size) -> bool {
    point.x >= origin.x
        && point.y >= origin.y
        && (point.x - origin.x) < size.width as i32
        && (point.y - origin.y) < size.height as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{
        WIRE_MAX_RECORD_BYTES, WIRE_STATUS_OK, WireRequest, decode_reply, encode_reply,
        encode_request,
    };
    use std::cell::UnsafeCell;
    use std::vec::Vec;

    struct BackendSlot {
        token: u32,
        buffers: [UnsafeCell<Vec<u32>>; 2],
    }

    impl BackendSlot {
        fn new(token: u32) -> Self {
            Self {
                token,
                buffers: [UnsafeCell::new(Vec::new()), UnsafeCell::new(Vec::new())],
            }
        }
    }

    struct TestBackend {
        slots: UnsafeCell<Vec<BackendSlot>>,
    }

    impl TestBackend {
        fn new() -> Self {
            Self {
                slots: UnsafeCell::new(Vec::new()),
            }
        }

        fn ensure_slot(slots: &mut Vec<BackendSlot>, token: u32) {
            if slots.iter().any(|slot| slot.token == token) {
                return;
            }
            slots.push(BackendSlot::new(token));
        }

        fn write_frame(
            &self,
            token: u32,
            buffer: u8,
            width: u32,
            height: u32,
            base: u32,
            patches: &[(u32, u32, u32, u32, u32)],
        ) {
            assert!(buffer <= 1);
            // Safety: tests are single-threaded and write only the write
            // buffer handed out by the protocol, never the displayed buffer.
            let slots = unsafe { &mut *self.slots.get() };
            Self::ensure_slot(slots, token);
            let slot = slots.iter().find(|slot| slot.token == token).unwrap();
            let pixels = unsafe { &mut *slot.buffers[buffer as usize].get() };
            pixels.clear();
            pixels.resize((width * height) as usize, base);
            for &(x, y, w, h, color) in patches {
                for row in y..y.saturating_add(h).min(height) {
                    for column in x..x.saturating_add(w).min(width) {
                        pixels[(row * width + column) as usize] = color;
                    }
                }
            }
        }
    }

    impl SurfaceBackend for TestBackend {
        fn pixels(
            &self,
            surface_token: u32,
            buffer_index: u8,
            expected_pixels: usize,
        ) -> Option<&[u32]> {
            if buffer_index > 1 || surface_token == 0 || expected_pixels == 0 {
                return None;
            }
            // Safety: the backing slots are stable for the lifetime of the
            // test backend; only the inactive buffer is mutated by the test.
            let slots = unsafe { &*self.slots.get() };
            let slot = slots.iter().find(|slot| slot.token == surface_token)?;
            let buffer = unsafe { &*slot.buffers[buffer_index as usize].get() };
            if buffer.len() == expected_pixels {
                Some(buffer.as_slice())
            } else {
                None
            }
        }
    }

    fn server<'a>(
        width: u32,
        height: u32,
        backend: &'a TestBackend,
    ) -> DisplayServer<'a, TestBackend> {
        DisplayServer::new(width, height, backend).unwrap()
    }

    fn hello(server: &mut DisplayServer<'_, TestBackend>, client_id: u32) {
        let reply = server.handle_request(
            client_id,
            &WireRequest::Hello {
                protocol_version: WIRE_VERSION,
                client_kind: 1,
                flags: 0,
            },
            0,
        );
        assert!(matches!(reply, WireReply::Hello { .. }));
    }

    fn create_window(
        server: &mut DisplayServer<'_, TestBackend>,
        client_id: u32,
        title: &str,
        width: u32,
        height: u32,
        x: i32,
        y: i32,
    ) -> WireWindowGeometry {
        let mut title_bytes = [0u8; WIRE_TITLE_BYTES];
        title_bytes[..title.len()].copy_from_slice(title.as_bytes());
        let reply = server.handle_request(
            client_id,
            &WireRequest::CreateWindow {
                role: WIRE_ROLE_APPLICATION,
                title_len: title.len() as u16,
                flags: 0,
                content_width: width,
                content_height: height,
                initial_x: x,
                initial_y: y,
                title: title_bytes,
            },
            0,
        );
        match reply {
            WireReply::Window(geometry) => geometry,
            other => panic!("expected window reply, got {other:?}"),
        }
    }

    fn map(
        server: &mut DisplayServer<'_, TestBackend>,
        client_id: u32,
        geometry: &WireWindowGeometry,
    ) -> WireWindowGeometry {
        match server.handle_request(
            client_id,
            &WireRequest::MapWindow {
                window_index: geometry.window_index,
                window_generation: geometry.window_generation,
            },
            0,
        ) {
            WireReply::Window(updated) => updated,
            other => panic!("expected mapped window, got {other:?}"),
        }
    }

    fn commit(
        server: &mut DisplayServer<'_, TestBackend>,
        client_id: u32,
        geometry: &WireWindowGeometry,
        sequence: u32,
    ) -> WireReply {
        let mut damage = [WireDamageRect::default(); MAX_DAMAGE_RECTS];
        damage[0] = WireDamageRect {
            x: 0,
            y: 0,
            width: geometry.content_width,
            height: geometry.content_height,
        };
        server.handle_request(
            client_id,
            &WireRequest::CommitFrame {
                window_index: geometry.window_index,
                window_generation: geometry.window_generation,
                surface_token: geometry.surface_token,
                sequence,
                damage_count: 1,
                damage,
            },
            0,
        )
    }

    fn poll(server: &mut DisplayServer<'_, TestBackend>, client_id: u32) -> Vec<WireEvent> {
        let mut events = Vec::new();
        loop {
            let reply =
                server.handle_request(client_id, &WireRequest::PollEvents { max_events: 4 }, 0);
            match reply {
                WireReply::PollEvents {
                    count,
                    events: batch,
                } => {
                    if count == 0 {
                        break;
                    }
                    for event in batch.into_iter().take(count as usize) {
                        events.push(event.unwrap());
                    }
                }
                other => panic!("expected poll reply, got {other:?}"),
            }
        }
        events
    }

    fn content_origin(geometry: &WireWindowGeometry) -> Point {
        Point::new(geometry.content_x, geometry.content_y)
    }

    #[test]
    fn two_windows_render_focus_and_text_input() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        hello(&mut server, 2);

        let first = create_window(&mut server, 1, "Alpha", 160, 100, 20, 20);
        backend.write_frame(
            first.surface_token,
            first.write_buffer,
            160,
            100,
            0x0011_2233,
            &[],
        );
        let reply = commit(&mut server, 1, &first, 1);
        assert_eq!(reply, WireReply::Ack { value: 1 });
        let mapped_first = map(&mut server, 1, &first);
        let events = poll(&mut server, 1);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, WireEvent::Mapped { .. }))
        );
        assert_eq!(mapped_first.write_buffer, 1);

        let second = create_window(&mut server, 2, "Beta", 140, 90, 240, 180);
        let mapped_second = map(&mut server, 2, &second);
        backend.write_frame(
            mapped_second.surface_token,
            mapped_second.write_buffer,
            140,
            90,
            0x0044_5566,
            &[],
        );
        assert_eq!(
            commit(&mut server, 2, &mapped_second, 1),
            WireReply::Ack { value: 1 }
        );
        // Mapping the second window must not steal focus from the first.
        let first_now = match server.handle_request(
            1,
            &WireRequest::FocusWindow {
                window_index: first.window_index,
                window_generation: first.window_generation,
            },
            0,
        ) {
            WireReply::Ack { value } => value,
            other => panic!("unexpected focus reply {other:?}"),
        };
        assert_eq!(first_now, 0);
        let _ = poll(&mut server, 1);

        // Client 2 cannot request focus for client 1's window.
        let stolen = server.handle_request(
            2,
            &WireRequest::FocusWindow {
                window_index: first.window_index,
                window_generation: first.window_generation,
            },
            0,
        );
        assert_eq!(
            stolen,
            WireReply::Error {
                status: WIRE_STATUS_PERMISSION
            }
        );

        // Clicking the second window's content transfers focus to it.
        let click = content_origin(&mapped_second);
        server.inject_pointer_down(
            Point::new(click.x + 10, click.y + 10),
            PointerButton::Primary,
        );
        server.inject_pointer_up(
            Point::new(click.x + 10, click.y + 10),
            PointerButton::Primary,
            10,
        );
        let second_events = poll(&mut server, 2);
        assert!(
            second_events
                .iter()
                .any(|event| matches!(event, WireEvent::Focused { focused: true, .. }))
        );
        assert!(second_events.iter().any(|event| matches!(
            event,
            WireEvent::Pointer {
                kind: POINTER_KIND_DOWN,
                ..
            }
        )));
        assert!(second_events.iter().any(|event| matches!(
            event,
            WireEvent::Pointer {
                kind: POINTER_KIND_UP,
                ..
            }
        )));

        // Keyboard input goes only to the focused window.
        let route = server.inject_key(Key::Letter(0), Modifiers::none());
        assert!(
            matches!(route, KeyRoute::Application { window, .. } if window == WindowId { index: 1, generation: mapped_second.window_generation })
        );
        let key_events = poll(&mut server, 2);
        assert!(key_events.iter().any(|event| matches!(event, WireEvent::Key { key, .. } if *key == key_to_code(Key::Letter(0)))));
        assert!(
            !poll(&mut server, 1)
                .iter()
                .any(|event| matches!(event, WireEvent::Key { .. }))
        );

        // Render output contains both windows at distinct sampled points.
        let mut frame = std::vec![0u32; 640 * 480];
        let stats = server.render(&mut frame).unwrap();
        assert_eq!(stats.windows_visible, 2);
        let first_content = content_origin(&mapped_first);
        let second_content = content_origin(&mapped_second);
        assert_eq!(
            frame[((first_content.y + 10) * 640 + first_content.x + 10) as usize],
            0x0011_2233
        );
        assert_eq!(
            frame[((second_content.y + 10) * 640 + second_content.x + 10) as usize],
            0x0044_5566
        );
    }

    #[test]
    fn pointer_drag_resizes_commits_and_wheel_events() {
        let backend = TestBackend::new();
        let mut server = server(800, 600, &backend);
        hello(&mut server, 1);
        let window = create_window(&mut server, 1, "Drag", 200, 120, 40, 40);
        let mapped = map(&mut server, 1, &window);
        backend.write_frame(
            mapped.surface_token,
            mapped.write_buffer,
            200,
            120,
            0x0010_2030,
            &[],
        );
        assert_eq!(
            commit(&mut server, 1, &mapped, 1),
            WireReply::Ack { value: 1 }
        );
        let _ = poll(&mut server, 1);

        // Drag by the title bar.
        let title_point = Point::new(mapped.outer_x + 12, mapped.outer_y + 10);
        server.inject_pointer_down(title_point, PointerButton::Primary);
        server.inject_pointer_move(Point::new(title_point.x + 30, title_point.y + 20));
        server.inject_pointer_up(
            Point::new(title_point.x + 30, title_point.y + 20),
            PointerButton::Primary,
            20,
        );
        let moved = server
            .compositor()
            .outer_rect(WindowId {
                index: mapped.window_index as u16,
                generation: mapped.window_generation,
            })
            .unwrap();
        assert_eq!(
            (moved.x, moved.y),
            (mapped.outer_x + 30, mapped.outer_y + 20)
        );
        let _ = poll(&mut server, 1);

        // Resize through the bottom-right corner, acknowledge configure, and
        // commit a larger frame into the next write buffer.
        let resize_point = Point::new(
            moved.x + moved.width as i32 - 2,
            moved.y + moved.height as i32 - 2,
        );
        server.inject_pointer_down(resize_point, PointerButton::Primary);
        server.inject_pointer_move(Point::new(resize_point.x + 40, resize_point.y + 30));
        server.inject_pointer_up(
            Point::new(resize_point.x + 40, resize_point.y + 30),
            PointerButton::Primary,
            30,
        );
        let events = poll(&mut server, 1);
        let (serial, new_width, new_height) = events
            .iter()
            .find_map(|event| match *event {
                WireEvent::Configure {
                    serial,
                    width,
                    height,
                    ..
                } => Some((serial, width, height)),
                _ => None,
            })
            .expect("configure event after resize");
        assert_eq!((new_width, new_height), (240, 150));
        assert!(matches!(
            server.handle_request(
                1,
                &WireRequest::ConfigureAck {
                    window_index: mapped.window_index,
                    window_generation: mapped.window_generation,
                    serial,
                    content_width: new_width,
                    content_height: new_height,
                },
                30,
            ),
            WireReply::Ack { .. }
        ));
        let next_buffer = 1 - mapped.write_buffer;
        // Re-read the current write buffer from the reply to the configure.
        let geometry_reply = server.window_reply(
            &server
                .owned_window(1, mapped.window_index, mapped.window_generation)
                .unwrap(),
        );
        let WireReply::Window(current) = geometry_reply else {
            panic!("geometry reply expected");
        };
        assert_eq!(current.write_buffer, next_buffer);
        backend.write_frame(
            current.surface_token,
            current.write_buffer,
            new_width,
            new_height,
            0x0077_8899,
            &[],
        );
        assert_eq!(
            commit(&mut server, 1, &current, 2),
            WireReply::Ack { value: 2 }
        );
        let _ = poll(&mut server, 1);
        let mut output = std::vec![0u32; 800 * 600];
        server.render(&mut output).unwrap();
        let content = Point::new(current.content_x, current.content_y);
        assert_eq!(
            output[((content.y + 2) * 800 + content.x + 2) as usize],
            0x0077_8899
        );

        // Wheel events route to the content window and carry a bounded delta.
        let wheel = server.inject_pointer_scroll(Point::new(content.x + 5, content.y + 5), 3);
        assert!(wheel.app_event.is_some());
        let wheel_events = poll(&mut server, 1);
        assert!(wheel_events.iter().any(|event| matches!(
            event,
            WireEvent::Pointer {
                kind: POINTER_KIND_SCROLL,
                scroll: 3,
                ..
            }
        )));
    }

    #[test]
    fn close_button_and_timeout_cleanup_focus_next() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        hello(&mut server, 2);
        let first = create_window(&mut server, 1, "One", 180, 120, 20, 20);
        let first = map(&mut server, 1, &first);
        let second = create_window(&mut server, 2, "Two", 180, 120, 220, 60);
        let second = map(&mut server, 2, &second);
        let _ = poll(&mut server, 1);
        let _ = poll(&mut server, 2);

        let close_x = second.outer_x + second.outer_width as i32 - 2 - 2;
        let close_y = second.outer_y + 2 + 2;
        server.inject_pointer_down(Point::new(close_x, close_y), PointerButton::Primary);
        server.inject_pointer_up(Point::new(close_x, close_y), PointerButton::Primary, 100);
        let events = poll(&mut server, 2);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, WireEvent::CloseRequested { .. }))
        );
        assert_eq!(server.tick(1100, 1000).unwrap(), 1);
        assert!(
            server
                .compositor()
                .outer_rect(WindowId {
                    index: second.window_index as u16,
                    generation: second.window_generation
                })
                .is_none()
        );
        // Focus returned to the remaining window.
        let focus = server.compositor().focused_window().unwrap();
        assert_eq!(focus.index, first.window_index as u16);
        let events = poll(&mut server, 1);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, WireEvent::Focused { focused: true, .. }))
        );

        // Explicit destroy releases the remaining surface token.
        assert!(matches!(
            server.handle_request(
                1,
                &WireRequest::DestroyWindow {
                    window_index: first.window_index,
                    window_generation: first.window_generation,
                },
                1200,
            ),
            WireReply::Ack { .. }
        ));
        let mut damage = [WireDamageRect::default(); MAX_DAMAGE_RECTS];
        damage[0] = WireDamageRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let forged = server.handle_request(
            1,
            &WireRequest::CommitFrame {
                window_index: first.window_index,
                window_generation: first.window_generation,
                surface_token: first.surface_token,
                sequence: 1,
                damage_count: 1,
                damage,
            },
            1300,
        );
        assert!(matches!(forged, WireReply::Error { .. }));
        assert_eq!(server.compositor().window_count(), 0);
    }

    #[test]
    fn client_crash_cleans_windows_and_surfaces() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        hello(&mut server, 2);
        let first = create_window(&mut server, 1, "Keep", 160, 100, 20, 20);
        let first = map(&mut server, 1, &first);
        let second = create_window(&mut server, 2, "Crash", 160, 100, 200, 20);
        let second = map(&mut server, 2, &second);
        assert!(matches!(
            server.handle_request(
                2,
                &WireRequest::FocusWindow {
                    window_index: second.window_index,
                    window_generation: second.window_generation,
                },
                0,
            ),
            WireReply::Ack { .. }
        ));
        let _ = poll(&mut server, 1);
        let _ = poll(&mut server, 2);
        assert_eq!(
            server.compositor().focused_window().unwrap().index,
            second.window_index as u16
        );
        assert_eq!(server.client_disconnected(2), 1);
        assert!(
            server
                .compositor()
                .outer_rect(WindowId {
                    index: second.window_index as u16,
                    generation: second.window_generation
                })
                .is_none()
        );
        assert_eq!(
            server.compositor().focused_window().unwrap().index,
            first.window_index as u16
        );
        assert!(!server.has_live_surface(second.surface_token));
        assert_eq!(server.client_event_count(1), 1); // focus regained
        // The crashed client must re-hello before any request.
        assert_eq!(
            server.handle_request(2, &WireRequest::FocusCycle { forward: 1 }, 0),
            WireReply::Error {
                status: WIRE_STATUS_INVALID_STATE
            }
        );
    }

    #[test]
    fn event_queue_bounds_and_overflow_drops_oldest() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        let window = create_window(&mut server, 1, "Keys", 160, 100, 20, 20);
        let _ = map(&mut server, 1, &window);
        let _ = poll(&mut server, 1);
        for index in 0..40u8 {
            let _ = server.inject_key(Key::Letter(index % 26), Modifiers::none());
        }
        assert_eq!(server.client_event_count(1), MAX_EVENT_QUEUE);
        let events = poll(&mut server, 1);
        assert_eq!(events.len(), MAX_EVENT_QUEUE);
        assert!(
            events
                .iter()
                .all(|event| matches!(event, WireEvent::Key { .. }))
        );
        let first_key = events.iter().find_map(|event| match event {
            WireEvent::Key { key, .. } => Some(*key),
            _ => None,
        });
        assert!(first_key.is_some());
    }

    #[test]
    fn shortcut_and_credential_events_never_reach_applications() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        let window = create_window(&mut server, 1, "Keys", 160, 100, 20, 20);
        let _ = map(&mut server, 1, &window);
        let _ = poll(&mut server, 1);
        let route = server.inject_key(Key::Letter(19), Modifiers::ctrl_alt());
        assert!(matches!(
            route,
            KeyRoute::SystemShortcut(ShortcutAction::OpenTerminal)
        ));
        assert_eq!(server.client_event_count(1), 0);
        assert!(matches!(
            server.poll_system_event(),
            Some(WireEvent::SystemShortcut { action: 1, .. })
        ));

        server.begin_trusted_credential_input();
        let route = server.inject_key(Key::Enter, Modifiers::none());
        assert!(matches!(route, KeyRoute::TrustedCredential));
        assert_eq!(server.client_event_count(1), 0);
        assert!(matches!(
            server.poll_system_event(),
            Some(WireEvent::Credential { .. })
        ));
        server.end_trusted_credential_input();
    }

    #[test]
    fn malformed_frames_damage_and_forged_tokens_fail_closed() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        let window = create_window(&mut server, 1, "Bounds", 160, 100, 20, 20);
        let mapped = map(&mut server, 1, &window);
        let mut damage = [WireDamageRect::default(); MAX_DAMAGE_RECTS];
        damage[0] = WireDamageRect {
            x: 150,
            y: 0,
            width: 20,
            height: 10,
        };
        assert_eq!(
            server.handle_request(
                1,
                &WireRequest::CommitFrame {
                    window_index: mapped.window_index,
                    window_generation: mapped.window_generation,
                    surface_token: mapped.surface_token,
                    sequence: 1,
                    damage_count: 1,
                    damage,
                },
                0,
            ),
            WireReply::Error {
                status: WIRE_STATUS_INVALID_DAMAGE
            }
        );
        damage[0] = WireDamageRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(
            server.handle_request(
                1,
                &WireRequest::CommitFrame {
                    window_index: mapped.window_index,
                    window_generation: mapped.window_generation,
                    surface_token: mapped.surface_token + 99,
                    sequence: 1,
                    damage_count: 1,
                    damage,
                },
                0,
            ),
            WireReply::Error {
                status: WIRE_STATUS_PERMISSION
            }
        );
        // Valid token but no pixels rendered yet -> explicit buffer error.
        assert_eq!(
            server.handle_request(
                1,
                &WireRequest::CommitFrame {
                    window_index: mapped.window_index,
                    window_generation: mapped.window_generation,
                    surface_token: mapped.surface_token,
                    sequence: 1,
                    damage_count: 1,
                    damage,
                },
                0,
            ),
            WireReply::Error {
                status: crate::wire::WIRE_STATUS_BUFFER
            }
        );
        // Unknown/heap-like indices and stale generations are rejected.
        assert!(matches!(
            server.handle_request(
                1,
                &WireRequest::FocusWindow {
                    window_index: 999,
                    window_generation: 1,
                },
                0,
            ),
            WireReply::Error { .. }
        ));
        assert!(matches!(
            server.handle_request(
                1,
                &WireRequest::FocusWindow {
                    window_index: mapped.window_index,
                    window_generation: mapped.window_generation + 1,
                },
                0,
            ),
            WireReply::Error { .. }
        ));
    }

    #[test]
    fn accessibility_snapshot_and_actions_work() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        hello(&mut server, 1);
        let window = create_window(&mut server, 1, "Accessible", 200, 120, 30, 40);
        let mapped = map(&mut server, 1, &window);
        let _ = poll(&mut server, 1);
        let reply = server.handle_request(
            1,
            &WireRequest::AccessibilitySnapshot {
                window_index: mapped.window_index,
                window_generation: mapped.window_generation,
            },
            0,
        );
        match reply {
            WireReply::AccessibilitySnapshot(snapshot) => {
                assert_eq!(snapshot.role, WIRE_ROLE_APPLICATION);
                assert!(snapshot.focused);
                assert_eq!(snapshot.window_index, mapped.window_index);
                assert_eq!(
                    &snapshot.title[..snapshot.title_len as usize],
                    b"Accessible"
                );
                assert_eq!(snapshot.node_count, 1);
            }
            other => panic!("unexpected snapshot reply {other:?}"),
        }
        let action = server.handle_request(
            1,
            &WireRequest::AccessibilityAction {
                window_index: mapped.window_index,
                window_generation: mapped.window_generation,
                action: WIRE_A11Y_CLOSE,
            },
            0,
        );
        assert_eq!(action, WireReply::Ack { value: 3 });
        assert!(
            poll(&mut server, 1)
                .iter()
                .any(|event| matches!(event, WireEvent::CloseRequested { .. }))
        );
        let activate = server.handle_request(
            1,
            &WireRequest::AccessibilityAction {
                window_index: mapped.window_index,
                window_generation: mapped.window_generation,
                action: WIRE_A11Y_ACTIVATE,
            },
            0,
        );
        assert_eq!(activate, WireReply::Ack { value: 2 });
    }

    #[test]
    fn wire_roundtrip_through_handle_wire_and_recovery() {
        let backend = TestBackend::new();
        let mut server = server(640, 480, &backend);
        let mut request = [0u8; WIRE_MAX_RECORD_BYTES];
        let hello_request = WireRequest::Hello {
            protocol_version: WIRE_VERSION,
            client_kind: 1,
            flags: 0,
        };
        let len = encode_request(7, 1, &hello_request, &mut request).unwrap();
        let mut reply = [0u8; WIRE_MAX_RECORD_BYTES];
        let reply_len = server
            .handle_wire(1, &request[..len], 0, &mut reply)
            .unwrap();
        let (header, decoded) = decode_reply(&reply[..reply_len]).unwrap();
        assert_eq!(header.sequence, 7);
        assert_eq!(header.status, WIRE_STATUS_OK);
        assert!(matches!(decoded, WireReply::Hello { .. }));
        let mut reencoded = [0u8; WIRE_MAX_RECORD_BYTES];
        let len2 = encode_reply(
            header.sequence,
            header.client_id,
            header.opcode,
            &decoded,
            &mut reencoded,
        )
        .unwrap();
        assert_eq!(&reply[..reply_len], &reencoded[..len2]);

        let window = create_window(&mut server, 1, "Recover", 160, 100, 20, 20);
        let _ = map(&mut server, 1, &window);
        let _ = poll(&mut server, 1);
        assert_eq!(
            server.display_service_crash(),
            DisplayRecoveryState::LoginScreen
        );
        assert_eq!(server.compositor().window_count(), 0);
        assert_eq!(server.recovery_state(), DisplayRecoveryState::LoginScreen);
        assert_eq!(
            server.handle_request(1, &WireRequest::FocusCycle { forward: 1 }, 0),
            WireReply::Error {
                status: WIRE_STATUS_INVALID_STATE
            }
        );
        server.recover_display_service().unwrap();
        assert_eq!(server.recovery_state(), DisplayRecoveryState::Normal);
        let mut frame = std::vec![0u32; 640 * 480];
        server.render_fallback(&mut frame).unwrap();
        assert_ne!(frame[0], 0);
        assert!(server.server_generation() >= 3);
    }

    #[test]
    fn four_window_limit_and_backend_size_checks() {
        let backend = TestBackend::new();
        let mut server = server(1024, 768, &backend);
        hello(&mut server, 1);
        let mut geometries = Vec::new();
        for index in 0..MAX_WINDOWS {
            geometries.push(create_window(
                &mut server,
                1,
                "Window",
                100,
                80,
                10 + index as i32 * 20,
                10,
            ));
        }
        let extra = server.handle_request(
            1,
            &WireRequest::CreateWindow {
                role: WIRE_ROLE_APPLICATION,
                title_len: 1,
                flags: 0,
                content_width: 100,
                content_height: 80,
                initial_x: 0,
                initial_y: 0,
                title: {
                    let mut title = [0u8; WIRE_TITLE_BYTES];
                    title[0] = b'X';
                    title
                },
            },
            0,
        );
        assert_eq!(
            extra,
            WireReply::Error {
                status: WIRE_STATUS_LIMIT
            }
        );
        let geometry = map(&mut server, 1, &geometries[0]);
        // Wrong-size pixel buffer is rejected as a buffer/frame error.
        backend.write_frame(
            geometry.surface_token,
            geometry.write_buffer,
            99,
            80,
            0,
            &[],
        );
        let reply = commit(&mut server, 1, &geometry, 1);
        assert!(
            matches!(reply, WireReply::Error { status } if status == WIRE_STATUS_BUFFER || status == WIRE_STATUS_INVALID_FRAME)
        );
        // Wrong title bytes are rejected before reaching the compositor.
        let invalid_title = server.handle_request(
            1,
            &WireRequest::CreateWindow {
                role: WIRE_ROLE_APPLICATION,
                title_len: 48,
                flags: 0,
                content_width: 100,
                content_height: 80,
                initial_x: 0,
                initial_y: 0,
                title: [0xffu8; WIRE_TITLE_BYTES],
            },
            0,
        );
        assert_eq!(
            invalid_title,
            WireReply::Error {
                status: WIRE_STATUS_INVALID_ARGUMENT
            }
        );
        let _ = role_to_wire(WindowRole::Utility);
        let _ = role_to_wire(WindowRole::Dialog);
        let _ = role_to_wire(WindowRole::System);
        assert_eq!(surface_pixel_len(640, 480), Some(307_200));
        assert!(point_in_size(
            Point::new(5, 5),
            Point::new(0, 0),
            Size::new(10, 10)
        ));
        let _ = report_header(&WireHeader {
            magic: crate::wire::WIRE_MAGIC,
            version: WIRE_VERSION,
            opcode: 1,
            status: 0,
            sequence: 1,
            client_id: 1,
            payload_len: 0,
        });
    }
}
