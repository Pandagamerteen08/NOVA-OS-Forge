//! Input and accessibility routing result types.

use nova_ui::{Key, Modifiers, PointerButton, ShortcutAction};

use crate::protocol::{ContentPoint, WindowId};

/// Region of a window under the pointer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowRegion {
    Content,
    TitleBar,
    CloseButton,
    ResizeCorner,
    Border,
}

/// Active pointer capture owned by one window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureKind {
    Move,
    Resize,
    ContentPointer { button: PointerButton },
    CloseButton,
}

/// Result of routing a keyboard event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyRoute {
    TrustedCredential,
    SystemShortcut(ShortcutAction),
    Application {
        window: WindowId,
        key: Key,
        modifiers: Modifiers,
    },
    Unrouted,
}

/// Phase of an application pointer event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerEventKind {
    Down,
    Move,
    Up,
    Scroll,
}

/// Pointer event delivered only to the owning window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppPointerEvent {
    pub window: WindowId,
    pub kind: PointerEventKind,
    pub button: Option<PointerButton>,
    pub point: ContentPoint,
    /// Vertical wheel delta for [`PointerEventKind::Scroll`], zero otherwise.
    pub scroll_delta: i32,
}

/// Unified result of pointer down, move and up routing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerReport {
    pub window: Option<WindowId>,
    pub region: Option<WindowRegion>,
    pub focus_changed: bool,
    pub app_event: Option<AppPointerEvent>,
    pub close_requested: bool,
    pub captured_released: bool,
}

/// Pointer-down outcome.
pub type PointerOutcome = PointerReport;
/// Pointer-move/up update.
pub type PointerUpdate = PointerReport;

impl PointerReport {
    pub const fn empty() -> Self {
        Self {
            window: None,
            region: None,
            focus_changed: false,
            app_event: None,
            close_requested: false,
            captured_released: false,
        }
    }
}

/// Accessibility actions accepted by the compositor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessibilityAction {
    Focus,
    Activate,
    Close,
}

/// Result of an accessibility action on a window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessibilityDispatch {
    Focused(WindowId),
    CloseRequested(WindowId),
    AppActivate(WindowId),
    Unhandled,
}
