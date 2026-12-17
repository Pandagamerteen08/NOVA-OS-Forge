//! Versioned window protocol values and validation limits.

use nova_ui::{Point, Rect, Size};

/// Protocol record version for this crate.
pub const PROTOCOL_VERSION: u16 = 1;
/// Largest number of live windows.
pub const MAX_WINDOWS: usize = 4;
/// Largest number of damage rectangles in one frame commit.
pub const MAX_DAMAGE_RECTS: usize = 8;
/// Largest number of queued events per window.
pub const MAX_EVENT_QUEUE: usize = 32;
/// Largest title length in UTF-8 bytes.
pub const MAX_TITLE_LEN: usize = 48;
/// Smallest accepted client content width in pixels.
pub const MIN_CONTENT_WIDTH: u32 = 64;
/// Smallest accepted client content height in pixels.
pub const MIN_CONTENT_HEIGHT: u32 = 48;
/// Largest accepted client content width in pixels.
pub const MAX_CONTENT_WIDTH: u32 = 1280;
/// Largest accepted client content height in pixels.
pub const MAX_CONTENT_HEIGHT: u32 = 720;
/// Largest display width supported by this policy core.
pub const MAX_DISPLAY_WIDTH: u32 = 1920;
/// Largest display height supported by this policy core.
pub const MAX_DISPLAY_HEIGHT: u32 = 1080;
/// Width of the neutral window border in pixels.
pub const OUTER_BORDER: u32 = 2;
/// Height of the neutral title bar in pixels.
pub const TITLE_BAR_HEIGHT: u32 = 28;
/// Width of the close-button hit target in pixels.
pub const CLOSE_BUTTON_WIDTH: u32 = 28;
/// Size of the bottom-right resize corner in pixels.
pub const RESIZE_CORNER_SIZE: u32 = 16;

/// Stable window identifier with a generation tag.
///
/// Reusing a slot increments its generation, so a stale identifier is
/// rejected rather than addressing a newer window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowId {
    pub index: u16,
    pub generation: u32,
}

/// Identity of one window's bounded offscreen surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceId {
    pub window: WindowId,
    pub generation: u32,
}

/// Window role carried in the creation request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowRole {
    Application,
    Utility,
    Dialog,
    System,
}

impl WindowRole {
    /// Returns a stable human-readable role label for accessibility.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Application => "application window",
            Self::Utility => "utility window",
            Self::Dialog => "dialog",
            Self::System => "system window",
        }
    }

    /// Returns true when the role may request close handling without a frame.
    pub const fn is_dialog(self) -> bool {
        matches!(self, Self::Dialog)
    }
}

/// Create-window protocol record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateWindowRequest {
    pub version: u16,
    pub role: WindowRole,
    pub title: [u8; MAX_TITLE_LEN],
    pub title_len: u8,
    pub content_width: u32,
    pub content_height: u32,
    pub initial_x: i32,
    pub initial_y: i32,
    pub flags: u32,
    pub reserved: u32,
}

impl CreateWindowRequest {
    /// Builds a version-1 request with a title copied from `title`.
    pub fn new(
        role: WindowRole,
        title: &str,
        content_width: u32,
        content_height: u32,
        initial_x: i32,
        initial_y: i32,
    ) -> Result<Self, CompositorError> {
        let bytes = title.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_TITLE_LEN || bytes.contains(&0) {
            return Err(CompositorError::InvalidTitle);
        }
        let mut stored = [0u8; MAX_TITLE_LEN];
        stored[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            version: PROTOCOL_VERSION,
            role,
            title: stored,
            title_len: bytes.len() as u8,
            content_width,
            content_height,
            initial_x,
            initial_y,
            flags: 0,
            reserved: 0,
        })
    }

    /// Returns the validated UTF-8 title.
    pub fn title(&self) -> &str {
        core::str::from_utf8(&self.title[..usize::from(self.title_len)]).unwrap_or("")
    }
}

/// Configure/resize request sent to a client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigureRequest {
    pub serial: u32,
    pub content_width: u32,
    pub content_height: u32,
}

/// A non-empty damage rectangle in content coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl DamageRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn as_rect(self) -> Rect {
        Rect::new(self.x as i32, self.y as i32, self.width, self.height)
    }
}

/// Window lifecycle state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowState {
    Unmapped,
    Mapped,
}

/// Events queued for one client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowEvent {
    Mapped { content_size: Size },
    Unmapped,
    Configure(ConfigureRequest),
    ResizeAck { serial: u32, accepted: Size },
    Focused { focused: bool },
    CloseRequested,
    FrameCommitted { sequence: u32 },
    ScaleChanged { percent: u32 },
    SurfaceRevoked,
}

/// Result of destroying a window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DestroyOutcome {
    pub focus_changed: Option<WindowId>,
    pub captured_released: bool,
}

/// Reasons a client content point or outside point is delivered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContentPoint {
    pub x: i32,
    pub y: i32,
}

impl ContentPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub const fn as_point(self) -> Point {
        Point::new(self.x, self.y)
    }
}

/// Protocol and policy errors. Input-driven failures never panic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompositorError {
    InvalidArgument,
    InvalidVersion,
    InvalidRole,
    InvalidTitle,
    InvalidSize,
    InvalidPosition,
    InvalidDamage,
    InvalidFrame,
    StaleFrame,
    PendingFrame,
    StaleWindow,
    StaleSurface,
    WindowLimit,
    EventQueueFull,
    InvalidState,
    NotFound,
    Permission,
    BufferTooSmall,
    Unsupported,
}
