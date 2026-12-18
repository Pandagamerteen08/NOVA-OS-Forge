//! Bounded software compositor and window-manager policy core.
//!
//! This crate is `no_std`, allocation-free and contains no unsafe code or
//! hardware access. It owns the portable window protocol, isolated client
//! surfaces, software composition, focus and input routing, neutral window
//! decorations and lifecycle recovery. A ring-3 display service supplies the
//! actual shared surfaces, framebuffer and input devices.
//!
//! The compositor is not a desktop shell. It does not draw panels, taskbars,
//! launchers or workspaces.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod compositor;
pub mod input;
pub mod protocol;
pub mod queue;
pub mod render;
pub mod server;
pub mod wire;

pub use compositor::{
    CommitResult, Compositor, ContentPoint, DisplayRecoveryState, RenderStats, WindowHandle,
    WindowSemantics, render_fallback_frame,
};
pub use input::{
    AccessibilityAction, AccessibilityDispatch, AppPointerEvent, CaptureKind, KeyRoute,
    PointerEventKind, PointerOutcome, PointerReport, PointerUpdate, WindowRegion,
};
pub use protocol::{
    CLOSE_BUTTON_WIDTH, CompositorError, ConfigureRequest, CreateWindowRequest, DamageRect,
    DestroyOutcome, MAX_CONTENT_HEIGHT, MAX_CONTENT_WIDTH, MAX_DAMAGE_RECTS, MAX_DISPLAY_HEIGHT,
    MAX_DISPLAY_WIDTH, MAX_EVENT_QUEUE, MAX_TITLE_LEN, MAX_WINDOWS, MIN_CONTENT_HEIGHT,
    MIN_CONTENT_WIDTH, OUTER_BORDER, PROTOCOL_VERSION, RESIZE_CORNER_SIZE, SurfaceId,
    TITLE_BAR_HEIGHT, WindowEvent, WindowId, WindowRole, WindowState,
};
pub use queue::EventQueue;
pub use render::{
    ACCENT_FOCUS, BACKGROUND, BORDER_UNFOCUSED, CLOSE_BUTTON, CONTENT_EMPTY, TITLE_BAR,
};
pub use server::{DisplayServer, MAX_SHARED_SURFACES, SYSTEM_CLIENT_ID, SurfaceBackend};
pub use wire::{
    WIRE_MAX_RECORD_BYTES, WIRE_VERSION, WireDamageRect, WireError, WireEvent, WireHeader,
    WireReply, WireRequest, decode_reply, decode_request, encode_event, encode_reply,
    encode_request,
};
