//! Bounded compositor, window manager and surface policy.

use nova_ui::semantic::ACTION_CLOSE;
use nova_ui::{
    ACTION_ACTIVATE, ACTION_FOCUS, Key, Modifiers, Point, PointerButton, Rect, ShortcutTable, Size,
};

use crate::input::{
    AccessibilityAction, AccessibilityDispatch, AppPointerEvent, CaptureKind, KeyRoute,
    PointerEventKind, PointerReport, WindowRegion,
};
use crate::protocol::{
    CLOSE_BUTTON_WIDTH, CompositorError, ConfigureRequest, CreateWindowRequest, DamageRect,
    DestroyOutcome, MAX_CONTENT_HEIGHT, MAX_CONTENT_WIDTH, MAX_DAMAGE_RECTS, MAX_DISPLAY_HEIGHT,
    MAX_DISPLAY_WIDTH, MAX_TITLE_LEN, MAX_WINDOWS, MIN_CONTENT_HEIGHT, MIN_CONTENT_WIDTH,
    OUTER_BORDER, PROTOCOL_VERSION, RESIZE_CORNER_SIZE, SurfaceId, TITLE_BAR_HEIGHT, WindowEvent,
    WindowId, WindowRole, WindowState,
};
use crate::queue::EventQueue;
use crate::render;

pub use crate::protocol::ContentPoint;

/// One queued client frame. The pixel slice is borrowed from the client's
/// bounded surface backing storage.
#[derive(Clone, Copy)]
struct Frame<'a> {
    sequence: u32,
    pixels: &'a [u32],
    width: u32,
    height: u32,
    damage: [DamageRect; MAX_DAMAGE_RECTS],
    damage_count: usize,
}

/// Live window state.
struct Window<'a> {
    id: WindowId,
    surface_generation: u32,
    role: WindowRole,
    title: [u8; MAX_TITLE_LEN],
    title_len: usize,
    state: WindowState,
    outer: Rect,
    content_width: u32,
    content_height: u32,
    pending: Option<Frame<'a>>,
    displayed: Option<Frame<'a>>,
    submitted_sequence: u32,
    committed_sequence: u32,
    configure_serial: u32,
    close_requested_at: Option<u64>,
    scale_percent: u32,
    events: EventQueue,
}

impl<'a> Window<'a> {
    fn title(&self) -> &str {
        core::str::from_utf8(&self.title[..self.title_len]).unwrap_or("")
    }

    fn surface_id(&self) -> SurfaceId {
        SurfaceId {
            window: self.id,
            generation: self.surface_generation,
        }
    }

    fn content_rect(&self) -> Rect {
        Rect::new(
            self.outer.x + OUTER_BORDER as i32,
            self.outer.y + OUTER_BORDER as i32 + TITLE_BAR_HEIGHT as i32,
            self.content_width,
            self.content_height,
        )
    }

    fn title_bar_rect(&self) -> Rect {
        Rect::new(
            self.outer.x + OUTER_BORDER as i32,
            self.outer.y + OUTER_BORDER as i32,
            self.outer
                .width
                .saturating_sub(OUTER_BORDER.saturating_mul(2)),
            TITLE_BAR_HEIGHT,
        )
    }

    fn close_button_rect(&self) -> Rect {
        let bar = self.title_bar_rect();
        let width = CLOSE_BUTTON_WIDTH.min(bar.width);
        Rect::new(
            bar.x + bar.width as i32 - width as i32,
            bar.y,
            width,
            TITLE_BAR_HEIGHT,
        )
    }

    fn resize_corner_rect(&self) -> Rect {
        let width = RESIZE_CORNER_SIZE.min(self.outer.width);
        let height = RESIZE_CORNER_SIZE.min(self.outer.height);
        Rect::new(
            self.outer.x + self.outer.width as i32 - width as i32,
            self.outer.y + self.outer.height as i32 - height as i32,
            width,
            height,
        )
    }

    fn region_at(&self, point: Point) -> Option<WindowRegion> {
        if !self.outer.contains(point) {
            return None;
        }
        if self.close_button_rect().contains(point) {
            Some(WindowRegion::CloseButton)
        } else if self.resize_corner_rect().contains(point) {
            Some(WindowRegion::ResizeCorner)
        } else if self.title_bar_rect().contains(point) {
            Some(WindowRegion::TitleBar)
        } else if self.content_rect().contains(point) {
            Some(WindowRegion::Content)
        } else {
            Some(WindowRegion::Border)
        }
    }
}

/// Active pointer capture owned by one window.
#[derive(Clone, Copy)]
struct Capture {
    window: WindowId,
    kind: CaptureKind,
    start_pointer: Point,
    start_outer: Rect,
    start_content_width: u32,
    start_content_height: u32,
}

/// Result of creating and initially configuring a window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowHandle {
    pub window: WindowId,
    pub surface: SurfaceId,
    pub outer: Rect,
    pub content: Rect,
}

/// Result of one successful atomic frame commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommitResult {
    pub window: WindowId,
    pub sequence: u32,
    pub damage_count: usize,
}

/// Bounded render statistics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderStats {
    pub windows_visible: usize,
    pub regions_redrawn: usize,
}

/// Bounded accessibility view of one window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowSemantics {
    pub window: WindowId,
    pub role: WindowRole,
    title: [u8; MAX_TITLE_LEN],
    title_len: usize,
    pub outer: Rect,
    pub content: Rect,
    pub actions: u16,
    pub focused: bool,
}

impl WindowSemantics {
    pub fn title(&self) -> &str {
        core::str::from_utf8(&self.title[..self.title_len]).unwrap_or("")
    }
}

/// Display-service recovery state after a compositor failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayRecoveryState {
    Normal,
    RestartPending,
    LoginScreen,
    FramebufferFallback,
}

/// Bounded software compositor and window manager.
pub struct Compositor<'a> {
    display_width: u32,
    display_height: u32,
    shortcuts: ShortcutTable,
    windows: [Option<Window<'a>>; MAX_WINDOWS],
    generations: [u32; MAX_WINDOWS],
    stack: [Option<WindowId>; MAX_WINDOWS],
    stack_len: usize,
    focused: Option<WindowId>,
    capture: Option<Capture>,
    trusted_credential_input: bool,
    recovery_state: DisplayRecoveryState,
}

fn checked_outer(content_width: u32, content_height: u32) -> Result<Size, CompositorError> {
    if !(MIN_CONTENT_WIDTH..=MAX_CONTENT_WIDTH).contains(&content_width)
        || !(MIN_CONTENT_HEIGHT..=MAX_CONTENT_HEIGHT).contains(&content_height)
    {
        return Err(CompositorError::InvalidSize);
    }
    let width = content_width
        .checked_add(OUTER_BORDER * 2)
        .ok_or(CompositorError::InvalidSize)?;
    let height = content_height
        .checked_add(OUTER_BORDER * 2)
        .and_then(|v| v.checked_add(TITLE_BAR_HEIGHT))
        .ok_or(CompositorError::InvalidSize)?;
    Ok(Size::new(width, height))
}

fn clamp_position(
    display_width: u32,
    display_height: u32,
    outer: Size,
    x: i32,
    y: i32,
) -> (i32, i32) {
    let max_x = display_width.saturating_sub(outer.width) as i32;
    let max_y = display_height.saturating_sub(outer.height) as i32;
    let clamped_x = if outer.width <= display_width {
        x.clamp(0, max_x)
    } else {
        0
    };
    let clamped_y = if outer.height <= display_height {
        y.clamp(0, max_y)
    } else {
        0
    };
    (clamped_x, clamped_y)
}

fn damage_within(damage: DamageRect, width: u32, height: u32) -> bool {
    if damage.width == 0 || damage.height == 0 {
        return false;
    }
    u64::from(damage.x) + u64::from(damage.width) <= u64::from(width)
        && u64::from(damage.y) + u64::from(damage.height) <= u64::from(height)
}

impl<'a> Compositor<'a> {
    /// Creates a compositor for a validated display size.
    pub fn new(
        display_width: u32,
        display_height: u32,
        shortcuts: ShortcutTable,
    ) -> Result<Self, CompositorError> {
        if display_width == 0
            || display_height == 0
            || display_width > MAX_DISPLAY_WIDTH
            || display_height > MAX_DISPLAY_HEIGHT
        {
            return Err(CompositorError::InvalidSize);
        }
        Ok(Self {
            display_width,
            display_height,
            shortcuts,
            windows: [None, None, None, None],
            generations: [1; MAX_WINDOWS],
            stack: [None; MAX_WINDOWS],
            stack_len: 0,
            focused: None,
            capture: None,
            trusted_credential_input: false,
            recovery_state: DisplayRecoveryState::Normal,
        })
    }

    pub const fn display_size(&self) -> Size {
        Size::new(self.display_width, self.display_height)
    }

    pub const fn focused_window(&self) -> Option<WindowId> {
        self.focused
    }

    pub const fn recovery_state(&self) -> DisplayRecoveryState {
        self.recovery_state
    }

    pub const fn trusted_credential_active(&self) -> bool {
        self.trusted_credential_input
    }

    pub fn begin_trusted_credential_input(&mut self) {
        self.trusted_credential_input = true;
        self.capture = None;
    }

    pub fn end_trusted_credential_input(&mut self) {
        self.trusted_credential_input = false;
    }

    pub fn window_count(&self) -> usize {
        self.windows.iter().filter(|entry| entry.is_some()).count()
    }

    pub fn mapped_count(&self) -> usize {
        self.windows
            .iter()
            .filter_map(|entry| entry.as_ref())
            .filter(|window| window.state == WindowState::Mapped)
            .count()
    }

    fn window_index(&self, id: WindowId) -> Option<usize> {
        let index = usize::from(id.index);
        if index >= MAX_WINDOWS {
            return None;
        }
        let window = self.windows[index].as_ref()?;
        if window.id == id { Some(index) } else { None }
    }

    fn window(&self, id: WindowId) -> Option<&Window<'a>> {
        let index = self.window_index(id)?;
        self.windows[index].as_ref()
    }

    fn window_mut(&mut self, id: WindowId) -> Option<&mut Window<'a>> {
        let index = self.window_index(id)?;
        self.windows[index].as_mut()
    }

    fn require_window(&self, id: WindowId) -> Result<&Window<'a>, CompositorError> {
        self.window(id).ok_or(CompositorError::StaleWindow)
    }

    fn require_window_mut(&mut self, id: WindowId) -> Result<&mut Window<'a>, CompositorError> {
        self.window_mut(id).ok_or(CompositorError::StaleWindow)
    }

    fn stack_remove(&mut self, id: WindowId) {
        let mut write = 0usize;
        let old = self.stack;
        for entry in old.into_iter().take(self.stack_len) {
            if entry == Some(id) {
                continue;
            }
            if write < MAX_WINDOWS {
                self.stack[write] = entry;
                write += 1;
            }
        }
        for slot in self.stack.iter_mut().skip(write) {
            *slot = None;
        }
        self.stack_len = write;
    }

    fn stack_raise(&mut self, id: WindowId) {
        self.stack_remove(id);
        if self.stack_len < MAX_WINDOWS {
            self.stack[self.stack_len] = Some(id);
            self.stack_len += 1;
        }
    }

    /// Returns live windows in bottom-to-top stacking order.
    pub fn stacking_order(&self) -> ([Option<WindowId>; MAX_WINDOWS], usize) {
        (self.stack, self.stack_len)
    }

    fn topmost_at(&self, point: Point) -> Option<(WindowId, WindowRegion)> {
        for index in (0..self.stack_len).rev() {
            let Some(id) = self.stack[index] else {
                continue;
            };
            let Some(window) = self.window(id) else {
                continue;
            };
            if window.state == WindowState::Mapped
                && let Some(region) = window.region_at(point)
            {
                return Some((id, region));
            }
        }
        None
    }

    /// Creates an unmapped window and its first bounded surface identity.
    pub fn create_window(
        &mut self,
        request: CreateWindowRequest,
    ) -> Result<WindowHandle, CompositorError> {
        if request.version != PROTOCOL_VERSION {
            return Err(CompositorError::InvalidVersion);
        }
        if request.flags != 0 || request.reserved != 0 {
            return Err(CompositorError::InvalidArgument);
        }
        let title_len = usize::from(request.title_len);
        if title_len == 0 || title_len > MAX_TITLE_LEN {
            return Err(CompositorError::InvalidTitle);
        }
        let title_bytes = &request.title[..title_len];
        if title_bytes.contains(&0) || core::str::from_utf8(title_bytes).is_err() {
            return Err(CompositorError::InvalidTitle);
        }
        let outer_size = checked_outer(request.content_width, request.content_height)?;
        let slot = self
            .windows
            .iter()
            .position(|entry| entry.is_none())
            .ok_or(CompositorError::WindowLimit)?;
        let generation = self.generations[slot].max(1);
        let id = WindowId {
            index: slot as u16,
            generation,
        };
        let (x, y) = clamp_position(
            self.display_width,
            self.display_height,
            outer_size,
            request.initial_x,
            request.initial_y,
        );
        let outer = Rect::new(x, y, outer_size.width, outer_size.height);
        let mut title = [0u8; MAX_TITLE_LEN];
        title[..title_len].copy_from_slice(title_bytes);
        let window = Window {
            id,
            surface_generation: 1,
            role: request.role,
            title,
            title_len,
            state: WindowState::Unmapped,
            outer,
            content_width: request.content_width,
            content_height: request.content_height,
            pending: None,
            displayed: None,
            submitted_sequence: 0,
            committed_sequence: 0,
            configure_serial: 0,
            close_requested_at: None,
            scale_percent: 100,
            events: EventQueue::new(),
        };
        let surface = window.surface_id();
        let content = window.content_rect();
        self.windows[slot] = Some(window);
        self.recovery_state = DisplayRecoveryState::Normal;
        Ok(WindowHandle {
            window: id,
            surface,
            outer,
            content,
        })
    }

    /// Maps an unmapped window and returns its current surface identity.
    /// Mapping never steals focus from an already-focused window.
    pub fn map_window(&mut self, id: WindowId) -> Result<SurfaceId, CompositorError> {
        let (surface, first_focus) = {
            let window = self.require_window_mut(id)?;
            if window.state == WindowState::Mapped {
                return Err(CompositorError::InvalidState);
            }
            window.state = WindowState::Mapped;
            window.events.push(WindowEvent::Mapped {
                content_size: Size::new(window.content_width, window.content_height),
            });
            (window.surface_id(), self.focused.is_none())
        };
        self.stack_raise(id);
        if first_focus {
            self.focus_window_internal(id, true);
        }
        Ok(surface)
    }

    /// Unmaps a window, revokes its surface and drops pending/displayed frames.
    pub fn unmap_window(&mut self, id: WindowId) -> Result<Option<WindowId>, CompositorError> {
        {
            let window = self.require_window_mut(id)?;
            if window.state != WindowState::Mapped {
                return Err(CompositorError::InvalidState);
            }
            window.state = WindowState::Unmapped;
            window.pending = None;
            window.displayed = None;
            window.close_requested_at = None;
            window.surface_generation = window.surface_generation.wrapping_add(1).max(1);
            window.events.push(WindowEvent::Unmapped);
            window.events.push(WindowEvent::SurfaceRevoked);
        }
        self.stack_remove(id);
        if self.capture.is_some_and(|capture| capture.window == id) {
            self.capture = None;
        }
        let new_focus = if self.focused == Some(id) {
            self.focused = None;
            let next = self.top_mapped_excluding(id);
            if let Some(next_id) = next {
                self.focus_window_internal(next_id, false);
            }
            next
        } else {
            self.focused
        };
        Ok(new_focus)
    }

    fn top_mapped_excluding(&self, excluded: WindowId) -> Option<WindowId> {
        for index in (0..self.stack_len).rev() {
            let Some(id) = self.stack[index] else {
                continue;
            };
            if id == excluded {
                continue;
            }
            if let Some(window) = self.window(id)
                && window.state == WindowState::Mapped
            {
                return Some(id);
            }
        }
        None
    }

    fn focus_window_internal(&mut self, id: WindowId, raise: bool) -> bool {
        if self.focused == Some(id) {
            if raise {
                self.stack_raise(id);
            }
            return false;
        }
        let previous = self.focused;
        self.capture = None;
        if let Some(previous_id) = previous
            && let Some(window) = self.window_mut(previous_id)
        {
            window.events.push(WindowEvent::Focused { focused: false });
        }
        self.focused = Some(id);
        if raise {
            self.stack_raise(id);
        }
        if let Some(window) = self.window_mut(id) {
            window.events.push(WindowEvent::Focused { focused: true });
        }
        true
    }

    /// Raises and focuses a mapped window. Returns true when focus changed.
    pub fn focus_window(&mut self, id: WindowId) -> Result<bool, CompositorError> {
        {
            let window = self.require_window(id)?;
            if window.state != WindowState::Mapped {
                return Err(CompositorError::InvalidState);
            }
        }
        Ok(self.focus_window_internal(id, true))
    }

    /// Cycles focus in top-to-bottom stacking order.
    pub fn focus_next(&mut self) -> Option<WindowId> {
        self.cycle_focus(true)
    }

    /// Cycles focus in reverse stacking order.
    pub fn focus_previous(&mut self) -> Option<WindowId> {
        self.cycle_focus(false)
    }

    fn cycle_focus(&mut self, forward: bool) -> Option<WindowId> {
        let mut mapped = [None; MAX_WINDOWS];
        let mut count = 0usize;
        // Build top-to-bottom list.
        for index in (0..self.stack_len).rev() {
            let Some(id) = self.stack[index] else {
                continue;
            };
            if let Some(window) = self.window(id)
                && window.state == WindowState::Mapped
                && count < MAX_WINDOWS
            {
                mapped[count] = Some(id);
                count += 1;
            }
        }
        if count == 0 {
            if self.focused.is_some() {
                let old = self.focused.take();
                if let Some(old_id) = old
                    && let Some(window) = self.window_mut(old_id)
                {
                    window.events.push(WindowEvent::Focused { focused: false });
                }
            }
            return None;
        }
        let current = self.focused.and_then(|focused| {
            mapped[..count]
                .iter()
                .position(|entry| *entry == Some(focused))
        });
        let next_index = match (current, forward) {
            (Some(index), true) => (index + 1) % count,
            (Some(index), false) => (index + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        let next = mapped[next_index]?;
        self.focus_window_internal(next, false);
        Some(next)
    }

    /// Destroys a window, revoking surfaces and releasing any capture.
    pub fn destroy_window(&mut self, id: WindowId) -> Result<DestroyOutcome, CompositorError> {
        let slot = self.window_index(id).ok_or(CompositorError::StaleWindow)?;
        let captured_released = self.capture.is_some_and(|capture| capture.window == id);
        self.stack_remove(id);
        let was_focused = self.focused == Some(id);
        let new_focus = if was_focused {
            self.focused = None;
            let next = self.top_mapped_excluding(id);
            if let Some(next_id) = next {
                self.focus_window_internal(next_id, false);
            }
            next
        } else {
            self.focused
        };
        self.windows[slot] = None;
        self.generations[slot] = self.generations[slot].wrapping_add(1).max(1);
        if self.capture.is_some_and(|capture| capture.window == id) {
            self.capture = None;
        }
        Ok(DestroyOutcome {
            focus_changed: if was_focused { new_focus } else { None },
            captured_released,
        })
    }

    /// Requests that a client close its window. The client must destroy it or
    /// the compositor force-closes it after the timeout.
    pub fn request_close(&mut self, id: WindowId, now_ms: u64) -> Result<(), CompositorError> {
        let window = self.require_window_mut(id)?;
        if window.state != WindowState::Mapped {
            return Err(CompositorError::InvalidState);
        }
        window.close_requested_at = Some(now_ms);
        window.events.push(WindowEvent::CloseRequested);
        Ok(())
    }

    /// Force-closes windows that ignored a close request for `timeout_ms`.
    pub fn tick(&mut self, now_ms: u64, timeout_ms: u64) -> Result<usize, CompositorError> {
        let mut expire = [None; MAX_WINDOWS];
        let mut count = 0usize;
        for entry in self.windows.iter().flatten() {
            if let Some(since) = entry.close_requested_at
                && now_ms.saturating_sub(since) >= timeout_ms
            {
                expire[count] = Some(entry.id);
                count += 1;
            }
        }
        for id in expire.into_iter().take(count).flatten() {
            let _ = self.destroy_window(id)?;
        }
        Ok(count)
    }

    /// Changes a window's content size and emits a configure request.
    pub fn configure_window(
        &mut self,
        id: WindowId,
        content_width: u32,
        content_height: u32,
    ) -> Result<ConfigureRequest, CompositorError> {
        let outer_size = checked_outer(content_width, content_height)?;
        let display_width = self.display_width;
        let display_height = self.display_height;
        {
            let window = self.require_window_mut(id)?;
            let (x, y) = clamp_position(
                display_width,
                display_height,
                outer_size,
                window.outer.x,
                window.outer.y,
            );
            window.outer = Rect::new(x, y, outer_size.width, outer_size.height);
            window.content_width = content_width;
            window.content_height = content_height;
            window.configure_serial = window.configure_serial.wrapping_add(1).max(1);
            let request = ConfigureRequest {
                serial: window.configure_serial,
                content_width,
                content_height,
            };
            window.events.push(WindowEvent::Configure(request));
            Ok(request)
        }
    }

    /// Acknowledges the latest configure serial.
    pub fn ack_configure(
        &mut self,
        id: WindowId,
        serial: u32,
        accepted_width: u32,
        accepted_height: u32,
    ) -> Result<(), CompositorError> {
        let window = self.require_window_mut(id)?;
        if serial != window.configure_serial {
            return Err(CompositorError::StaleFrame);
        }
        if accepted_width != window.content_width || accepted_height != window.content_height {
            return Err(CompositorError::InvalidSize);
        }
        window.events.push(WindowEvent::ResizeAck {
            serial,
            accepted: Size::new(accepted_width, accepted_height),
        });
        Ok(())
    }

    /// Changes the advertised scale factor in whole percent.
    pub fn set_scale(&mut self, id: WindowId, percent: u32) -> Result<(), CompositorError> {
        if !(50..=400).contains(&percent) {
            return Err(CompositorError::InvalidArgument);
        }
        let window = self.require_window_mut(id)?;
        window.scale_percent = percent;
        window.events.push(WindowEvent::ScaleChanged { percent });
        Ok(())
    }

    /// Submits one pending frame for a window. Only one pending frame is
    /// allowed; stale sequences and invalid damage are rejected.
    pub fn submit_frame(
        &mut self,
        id: WindowId,
        surface: SurfaceId,
        sequence: u32,
        damage: &[DamageRect],
        pixels: &'a [u32],
    ) -> Result<(), CompositorError> {
        if surface.window != id {
            return Err(CompositorError::StaleSurface);
        }
        let window = self.require_window_mut(id)?;
        if surface != window.surface_id() {
            return Err(CompositorError::StaleSurface);
        }
        if window.pending.is_some() {
            return Err(CompositorError::PendingFrame);
        }
        if sequence == 0
            || sequence <= window.submitted_sequence
            || sequence <= window.committed_sequence
        {
            return Err(CompositorError::StaleFrame);
        }
        if damage.is_empty() || damage.len() > MAX_DAMAGE_RECTS {
            return Err(CompositorError::InvalidDamage);
        }
        let expected = (window.content_width as usize)
            .checked_mul(window.content_height as usize)
            .ok_or(CompositorError::InvalidFrame)?;
        if pixels.len() != expected {
            return Err(CompositorError::InvalidFrame);
        }
        let mut stored = [DamageRect::new(0, 0, 0, 0); MAX_DAMAGE_RECTS];
        for (slot, &entry) in stored.iter_mut().zip(damage.iter()) {
            if !damage_within(entry, window.content_width, window.content_height) {
                return Err(CompositorError::InvalidDamage);
            }
            *slot = entry;
        }
        window.pending = Some(Frame {
            sequence,
            pixels,
            width: window.content_width,
            height: window.content_height,
            damage: stored,
            damage_count: damage.len(),
        });
        window.submitted_sequence = sequence;
        Ok(())
    }

    /// Atomically presents the pending frame. Unmapped windows are allowed to
    /// prepare an offscreen frame; it becomes visible when mapped.
    pub fn commit_frame(
        &mut self,
        id: WindowId,
        surface: SurfaceId,
    ) -> Result<CommitResult, CompositorError> {
        if surface.window != id {
            return Err(CompositorError::StaleSurface);
        }
        let window = self.require_window_mut(id)?;
        if surface != window.surface_id() {
            return Err(CompositorError::StaleSurface);
        }
        let pending = window.pending.take().ok_or(CompositorError::InvalidState)?;
        window.displayed = Some(pending);
        window.committed_sequence = pending.sequence;
        window.events.push(WindowEvent::FrameCommitted {
            sequence: pending.sequence,
        });
        Ok(CommitResult {
            window: id,
            sequence: pending.sequence,
            damage_count: pending.damage_count,
        })
    }

    /// Tears down a crashed window exactly like a deterministic close.
    pub fn crash_window(&mut self, id: WindowId) -> Result<DestroyOutcome, CompositorError> {
        self.destroy_window(id)
    }

    /// Pops the next protocol event for a client.
    pub fn take_event(&mut self, id: WindowId) -> Result<Option<WindowEvent>, CompositorError> {
        Ok(self.require_window_mut(id)?.events.pop())
    }

    /// Returns the number of queued client events.
    pub fn event_count(&self, id: WindowId) -> Result<usize, CompositorError> {
        Ok(self.require_window(id)?.events.len())
    }

    pub fn content_rect(&self, id: WindowId) -> Option<Rect> {
        self.window(id).map(Window::content_rect)
    }

    pub fn outer_rect(&self, id: WindowId) -> Option<Rect> {
        self.window(id).map(|window| window.outer)
    }

    /// Returns the title text of one live window, or `None` if it is gone.
    pub fn window_title(&self, id: WindowId) -> Option<&str> {
        self.window(id).map(Window::title)
    }

    /// Returns the damage rectangles carried by the currently displayed frame.
    pub fn displayed_damage(&self, id: WindowId) -> Option<&[DamageRect]> {
        let window = self.window(id)?;
        let frame = window.displayed.as_ref()?;
        Some(&frame.damage[..frame.damage_count])
    }

    pub fn content_point(&self, id: WindowId, display_point: Point) -> Option<ContentPoint> {
        let window = self.window(id)?;
        let content = window.content_rect();
        if !content.contains(display_point) {
            return None;
        }
        Some(ContentPoint::new(
            display_point.x - content.x,
            display_point.y - content.y,
        ))
    }

    pub fn semantics(&self, id: WindowId) -> Result<WindowSemantics, CompositorError> {
        let window = self.require_window(id)?;
        let actions = ACTION_FOCUS | ACTION_ACTIVATE | ACTION_CLOSE;
        Ok(WindowSemantics {
            window: id,
            role: window.role,
            title: window.title,
            title_len: window.title_len,
            outer: window.outer,
            content: window.content_rect(),
            actions,
            focused: self.focused == Some(id),
        })
    }

    pub fn focused_semantics(&self) -> Option<WindowSemantics> {
        self.focused.and_then(|id| self.semantics(id).ok())
    }

    /// Routes an accessibility action to the focused or specified window.
    pub fn dispatch_accessibility(
        &mut self,
        id: WindowId,
        action: AccessibilityAction,
    ) -> Result<AccessibilityDispatch, CompositorError> {
        self.require_window(id)?;
        match action {
            AccessibilityAction::Focus => {
                self.focus_window(id)?;
                Ok(AccessibilityDispatch::Focused(id))
            }
            AccessibilityAction::Activate => Ok(AccessibilityDispatch::AppActivate(id)),
            AccessibilityAction::Close => {
                let window = self.require_window_mut(id)?;
                if window.state != WindowState::Mapped {
                    return Err(CompositorError::InvalidState);
                }
                window.close_requested_at = Some(0);
                window.events.push(WindowEvent::CloseRequested);
                Ok(AccessibilityDispatch::CloseRequested(id))
            }
        }
    }

    /// Routes a keyboard event to trusted credentials, system shortcuts or
    /// the focused window, in that security order.
    pub fn route_key(&self, key: Key, modifiers: Modifiers) -> KeyRoute {
        if self.trusted_credential_input {
            return KeyRoute::TrustedCredential;
        }
        if let Some(action) = self.shortcuts.lookup(key, modifiers) {
            return KeyRoute::SystemShortcut(action);
        }
        match self.focused {
            Some(window)
                if self
                    .window(window)
                    .is_some_and(|w| w.state == WindowState::Mapped) =>
            {
                KeyRoute::Application {
                    window,
                    key,
                    modifiers,
                }
            }
            _ => KeyRoute::Unrouted,
        }
    }

    fn begin_capture(&mut self, id: WindowId, kind: CaptureKind, point: Point) {
        if let Some(window) = self.window(id) {
            self.capture = Some(Capture {
                window: id,
                kind,
                start_pointer: point,
                start_outer: window.outer,
                start_content_width: window.content_width,
                start_content_height: window.content_height,
            });
        }
    }

    fn local_content_point(&self, id: WindowId, point: Point) -> Option<Point> {
        let window = self.window(id)?;
        let content = window.content_rect();
        Some(Point::new(point.x - content.x, point.y - content.y))
    }

    /// Routes a pointer press. Clicks focus and raise the hit window; content
    /// events go only to that window. Window-manager drags are captured.
    pub fn pointer_down(&mut self, point: Point, button: PointerButton) -> PointerReport {
        let mut report = PointerReport::empty();
        let hit = self.topmost_at(point);
        let Some((id, region)) = hit else {
            if let Some(old) = self.focused.take() {
                if let Some(window) = self.window_mut(old) {
                    window.events.push(WindowEvent::Focused { focused: false });
                }
                report.focus_changed = true;
            }
            return report;
        };
        report.window = Some(id);
        report.region = Some(region);
        self.stack_raise(id);
        if self.focus_window_internal(id, false) {
            report.focus_changed = true;
        }
        let content_point = self.local_content_point(id, point);
        let (kind, app_event) = match region {
            WindowRegion::Content => {
                let capture = CaptureKind::ContentPointer { button };
                let event = content_point.map(|local| AppPointerEvent {
                    window: id,
                    kind: PointerEventKind::Down,
                    button: Some(button),
                    point: ContentPoint::new(local.x, local.y),
                    scroll_delta: 0,
                });
                (capture, event)
            }
            WindowRegion::TitleBar | WindowRegion::Border => (CaptureKind::Move, None),
            WindowRegion::ResizeCorner => (CaptureKind::Resize, None),
            WindowRegion::CloseButton => (CaptureKind::CloseButton, None),
        };
        self.begin_capture(id, kind, point);
        report.app_event = app_event;
        report
    }

    /// Routes pointer movement. With no capture, no application sees a move.
    pub fn pointer_move(&mut self, point: Point) -> PointerReport {
        let Some(capture) = self.capture else {
            let mut report = PointerReport::empty();
            if let Some((id, region)) = self.topmost_at(point) {
                report.window = Some(id);
                report.region = Some(region);
            }
            return report;
        };
        let id = capture.window;
        if self.window(id).is_none() {
            self.capture = None;
            let mut report = PointerReport::empty();
            report.captured_released = true;
            return report;
        }
        let mut report = PointerReport::empty();
        report.window = Some(id);
        match capture.kind {
            CaptureKind::Move => {
                let dx = point.x.saturating_sub(capture.start_pointer.x);
                let dy = point.y.saturating_sub(capture.start_pointer.y);
                let outer_size = Size::new(capture.start_outer.width, capture.start_outer.height);
                let (x, y) = clamp_position(
                    self.display_width,
                    self.display_height,
                    outer_size,
                    capture.start_outer.x.saturating_add(dx),
                    capture.start_outer.y.saturating_add(dy),
                );
                if let Some(window) = self.window_mut(id) {
                    window.outer.x = x;
                    window.outer.y = y;
                    report.region = window.region_at(point);
                }
            }
            CaptureKind::Resize => {
                let window = self.window(id);
                if let Some(win) = window {
                    let dx = point.x.saturating_sub(capture.start_pointer.x);
                    let dy = point.y.saturating_sub(capture.start_pointer.y);
                    let max_width = MAX_CONTENT_WIDTH.min(
                        self.display_width
                            .saturating_sub(OUTER_BORDER * 2)
                            .max(MIN_CONTENT_WIDTH),
                    );
                    let max_height = MAX_CONTENT_HEIGHT.min(
                        self.display_height
                            .saturating_sub(OUTER_BORDER * 2 + TITLE_BAR_HEIGHT)
                            .max(MIN_CONTENT_HEIGHT),
                    );
                    let width = (capture.start_content_width as i64 + i64::from(dx))
                        .clamp(i64::from(MIN_CONTENT_WIDTH), i64::from(max_width))
                        as u32;
                    let height = (capture.start_content_height as i64 + i64::from(dy))
                        .clamp(i64::from(MIN_CONTENT_HEIGHT), i64::from(max_height))
                        as u32;
                    let outer_size = checked_outer(width, height)
                        .unwrap_or(Size::new(win.outer.width, win.outer.height));
                    let (x, y) = clamp_position(
                        self.display_width,
                        self.display_height,
                        outer_size,
                        capture.start_outer.x,
                        capture.start_outer.y,
                    );
                    let changed = width != win.content_width || height != win.content_height;
                    let serial = win.configure_serial.wrapping_add(1).max(1);
                    let request = ConfigureRequest {
                        serial,
                        content_width: width,
                        content_height: height,
                    };
                    if let Some(win) = self.window_mut(id) {
                        win.outer = Rect::new(x, y, outer_size.width, outer_size.height);
                        win.content_width = width;
                        win.content_height = height;
                        if changed {
                            win.configure_serial = serial;
                            win.events.push(WindowEvent::Configure(request));
                        }
                    }
                    report.region = Some(WindowRegion::ResizeCorner);
                }
            }
            CaptureKind::ContentPointer { button } => {
                report.region = Some(WindowRegion::Content);
                if let Some(local) = self.local_content_point(id, point) {
                    report.app_event = Some(AppPointerEvent {
                        window: id,
                        kind: PointerEventKind::Move,
                        button: Some(button),
                        point: ContentPoint::new(local.x, local.y),
                        scroll_delta: 0,
                    });
                }
            }
            CaptureKind::CloseButton => {
                if let Some(win) = self.window(id) {
                    report.region = win.region_at(point);
                }
            }
        }
        report
    }

    /// Releases pointer capture and delivers the final event only to the
    /// owning window. A close-button release queues CloseRequested.
    pub fn pointer_up(
        &mut self,
        point: Point,
        button: PointerButton,
        now_ms: u64,
    ) -> PointerReport {
        let Some(capture) = self.capture else {
            return PointerReport::empty();
        };
        self.capture = None;
        let id = capture.window;
        let mut report = PointerReport::empty();
        report.window = Some(id);
        report.captured_released = true;
        if self.window(id).is_none() {
            return report;
        }
        match capture.kind {
            CaptureKind::ContentPointer { button: captured } => {
                report.region = Some(WindowRegion::Content);
                if let Some(local) = self.local_content_point(id, point) {
                    report.app_event = Some(AppPointerEvent {
                        window: id,
                        kind: PointerEventKind::Up,
                        button: Some(captured),
                        point: ContentPoint::new(local.x, local.y),
                        scroll_delta: 0,
                    });
                }
                let _ = button;
            }
            CaptureKind::CloseButton => {
                let still_over = self
                    .window(id)
                    .is_some_and(|window| window.close_button_rect().contains(point));
                report.region = Some(WindowRegion::CloseButton);
                if still_over && let Some(window) = self.window_mut(id) {
                    window.close_requested_at = Some(now_ms);
                    window.events.push(WindowEvent::CloseRequested);
                    report.close_requested = true;
                }
            }
            CaptureKind::Move => {
                report.region = self.window(id).and_then(|w| w.region_at(point));
            }
            CaptureKind::Resize => {
                report.region = Some(WindowRegion::ResizeCorner);
            }
        }
        report
    }

    /// Routes a vertical wheel event to the captured content window or to
    /// the content window under the pointer. Wheel input never changes focus
    /// or stacking order.
    pub fn pointer_scroll(&mut self, point: Point, delta_y: i32) -> PointerReport {
        if delta_y == 0 {
            return PointerReport::empty();
        }
        if let Some(capture) = self.capture {
            let id = capture.window;
            if self.window(id).is_none() {
                self.capture = None;
                let mut report = PointerReport::empty();
                report.captured_released = true;
                return report;
            }
            let mut report = PointerReport::empty();
            report.window = Some(id);
            match capture.kind {
                CaptureKind::ContentPointer { .. } => {
                    report.region = Some(WindowRegion::Content);
                    if let Some(local) = self.local_content_point(id, point) {
                        report.app_event = Some(AppPointerEvent {
                            window: id,
                            kind: PointerEventKind::Scroll,
                            button: None,
                            point: ContentPoint::new(local.x, local.y),
                            scroll_delta: delta_y,
                        });
                    }
                }
                CaptureKind::Move | CaptureKind::Resize | CaptureKind::CloseButton => {
                    report.region = self.window(id).and_then(|w| w.region_at(point));
                }
            }
            return report;
        }
        let Some((id, region)) = self.topmost_at(point) else {
            return PointerReport::empty();
        };
        let mut report = PointerReport::empty();
        report.window = Some(id);
        report.region = Some(region);
        if region == WindowRegion::Content
            && let Some(local) = self.local_content_point(id, point)
        {
            report.app_event = Some(AppPointerEvent {
                window: id,
                kind: PointerEventKind::Scroll,
                button: None,
                point: ContentPoint::new(local.x, local.y),
                scroll_delta: delta_y,
            });
        }
        report
    }

    /// Aborts pointer capture without delivering an application event.
    pub fn cancel_pointer_capture(&mut self) -> bool {
        self.capture.take().is_some()
    }

    pub const fn pointer_captured_by(&self) -> Option<WindowId> {
        match self.capture {
            Some(capture) => Some(capture.window),
            None => None,
        }
    }

    /// Handles a compositor/display-service crash: all window surfaces are
    /// revoked and the service enters LoginScreen recovery.
    pub fn display_service_crash(&mut self) -> DisplayRecoveryState {
        for slot in 0..MAX_WINDOWS {
            if let Some(window) = self.windows[slot].take() {
                let _ = window.id;
                self.generations[slot] = self.generations[slot].wrapping_add(1).max(1);
            }
        }
        self.stack = [None; MAX_WINDOWS];
        self.stack_len = 0;
        self.focused = None;
        self.capture = None;
        self.trusted_credential_input = false;
        self.recovery_state = DisplayRecoveryState::LoginScreen;
        self.recovery_state
    }

    /// Chooses framebuffer fallback: all client windows are closed.
    pub fn fallback_to_framebuffer(&mut self) -> DisplayRecoveryState {
        let _ = self.display_service_crash();
        self.recovery_state = DisplayRecoveryState::FramebufferFallback;
        self.recovery_state
    }

    /// Returns to normal window service after recovery.
    pub fn recover_display_service(&mut self) -> Result<(), CompositorError> {
        if self.recovery_state == DisplayRecoveryState::Normal {
            return Err(CompositorError::InvalidState);
        }
        self.recovery_state = DisplayRecoveryState::Normal;
        Ok(())
    }

    fn draw_scene(&self, output: &mut [u32], clip: Rect) -> RenderStats {
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            clip,
            clip,
            render::BACKGROUND,
        );
        let mut visible = 0usize;
        let focused = self.focused;
        for index in 0..self.stack_len {
            let Some(id) = self.stack[index] else {
                continue;
            };
            let Some(window) = self.window(id) else {
                continue;
            };
            if window.state != WindowState::Mapped {
                continue;
            }
            let focused_window = focused == Some(id);
            self.draw_window(output, window, focused_window, clip);
            visible += 1;
        }
        RenderStats {
            windows_visible: visible,
            regions_redrawn: 1,
        }
    }

    fn draw_window(&self, output: &mut [u32], window: &Window<'a>, focused: bool, clip: Rect) {
        let outer = window.outer;
        let border_color = if focused {
            render::ACCENT_FOCUS
        } else {
            render::BORDER_UNFOCUSED
        };
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            outer,
            clip,
            border_color,
        );
        let title_bar = window.title_bar_rect();
        let content = window.content_rect();
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            title_bar,
            clip,
            render::TITLE_BAR,
        );
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            content,
            clip,
            render::CONTENT_EMPTY,
        );
        // Neutral NOVA mark and title plate in the title bar (text shaping is
        // supplied by the shared UI/font layer; this is the bounded mark).
        let mark_x = title_bar.x + 8;
        let mark_y = title_bar.y + 8;
        let mark_color = if focused {
            render::TITLE_MARK_FOCUSED
        } else {
            render::TITLE_MARK_UNFOCUSED
        };
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            Rect::new(mark_x, mark_y, 12, 2),
            clip,
            mark_color,
        );
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            Rect::new(mark_x + 5, mark_y, 2, 12),
            clip,
            mark_color,
        );
        let plate_width = title_bar.width.saturating_sub(56).min(120);
        if plate_width > 8 {
            render::fill_rect(
                output,
                self.display_width,
                self.display_height,
                Rect::new(title_bar.x + 26, title_bar.y + 11, plate_width, 5),
                clip,
                mark_color,
            );
        }
        let close = window.close_button_rect();
        render::fill_rect(
            output,
            self.display_width,
            self.display_height,
            close,
            clip,
            render::CLOSE_BUTTON,
        );
        render::draw_close_glyph(
            output,
            self.display_width,
            self.display_height,
            close,
            clip,
            0x00_FF_FF_FF,
        );
        if let Some(frame) = window.displayed {
            render::blit_content(
                output,
                self.display_width,
                self.display_height,
                content,
                clip,
                frame.pixels,
                frame.width,
                frame.height,
            );
        }
        // Neutral resize grip in the bottom-right corner.
        render::draw_resize_marks(
            output,
            self.display_width,
            self.display_height,
            outer,
            clip,
            mark_color,
        );
        // Focus indicator: inner accent line along the content bottom edge.
        if focused && content.height > 0 {
            render::fill_rect(
                output,
                self.display_width,
                self.display_height,
                Rect::new(
                    content.x,
                    content.y + content.height as i32 - 1,
                    content.width,
                    1,
                ),
                clip,
                render::ACCENT_FOCUS,
            );
        }
    }

    /// Renders the whole scene into an exact-size canonical XRGB8888 buffer.
    pub fn render(&self, output: &mut [u32]) -> Result<RenderStats, CompositorError> {
        render::validate_output(output, self.display_width, self.display_height)
            .map_err(|_| CompositorError::BufferTooSmall)?;
        let screen = Rect::new(0, 0, self.display_width, self.display_height);
        Ok(self.draw_scene(output, screen))
    }

    /// Redraws only the clipped damage rectangles. Pixels outside them are
    /// untouched. Rectangles are in display coordinates.
    pub fn render_damage(
        &self,
        output: &mut [u32],
        damage: &[Rect],
    ) -> Result<RenderStats, CompositorError> {
        render::validate_output(output, self.display_width, self.display_height)
            .map_err(|_| CompositorError::BufferTooSmall)?;
        if damage.is_empty() || damage.len() > MAX_DAMAGE_RECTS {
            return Err(CompositorError::InvalidDamage);
        }
        // Validate every rectangle before touching output so one malformed
        // later rectangle cannot leave a partially redrawn frame behind.
        for rect in damage {
            if rect.is_empty() || rect.x < 0 || rect.y < 0 {
                return Err(CompositorError::InvalidDamage);
            }
        }
        let screen = Rect::new(0, 0, self.display_width, self.display_height);
        let mut windows_visible = 0usize;
        let mut regions = 0usize;
        for rect in damage {
            let clipped = rect.clip(screen);
            if clipped.is_empty() {
                continue;
            }
            let stats = self.draw_scene(output, clipped);
            windows_visible = windows_visible.max(stats.windows_visible);
            regions += 1;
        }
        Ok(RenderStats {
            windows_visible,
            regions_redrawn: regions,
        })
    }
}

/// Fills `output` with the compositor background colour when no window service
/// is available. Used by the framebuffer/login fallback path.
pub fn render_fallback_frame(
    output: &mut [u32],
    width: u32,
    height: u32,
) -> Result<(), CompositorError> {
    render::validate_output(output, width, height).map_err(|_| CompositorError::BufferTooSmall)?;
    let screen = Rect::new(0, 0, width, height);
    render::fill_rect(output, width, height, screen, screen, render::BACKGROUND);
    let mark = Rect::new(
        (width / 2).saturating_sub(24) as i32,
        (height / 2).saturating_sub(24) as i32,
        48,
        48,
    );
    render::fill_rect(output, width, height, mark, screen, render::ACCENT_FOCUS);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{AccessibilityAction, AccessibilityDispatch, PointerEventKind};
    use crate::protocol::{MAX_DAMAGE_RECTS, WindowEvent, WindowRole};
    use nova_ui::{Key, Modifiers, Point, PointerButton, Rect, ShortcutAction, ShortcutTable};
    use std::vec::Vec;

    fn compositor(width: u32, height: u32) -> Compositor<'static> {
        Compositor::new(width, height, ShortcutTable::defaults()).unwrap()
    }

    fn request(title: &str, width: u32, height: u32, x: i32, y: i32) -> CreateWindowRequest {
        CreateWindowRequest::new(WindowRole::Application, title, width, height, x, y).unwrap()
    }

    fn create(
        compositor: &mut Compositor<'_>,
        title: &str,
        width: u32,
        height: u32,
        x: i32,
        y: i32,
    ) -> WindowHandle {
        compositor
            .create_window(request(title, width, height, x, y))
            .unwrap()
    }

    fn create_mapped(
        compositor: &mut Compositor<'_>,
        title: &str,
        width: u32,
        height: u32,
        x: i32,
        y: i32,
    ) -> WindowHandle {
        let handle = create(compositor, title, width, height, x, y);
        assert_eq!(
            compositor.map_window(handle.window).unwrap(),
            handle.surface
        );
        handle
    }

    fn drain_events(compositor: &mut Compositor<'_>, id: WindowId) -> Vec<WindowEvent> {
        let mut events = Vec::new();
        while let Some(event) = compositor.take_event(id).unwrap() {
            events.push(event);
        }
        events
    }

    fn stack_ids(compositor: &Compositor<'_>) -> Vec<WindowId> {
        let (stack, len) = compositor.stacking_order();
        stack[..len].iter().flatten().copied().collect()
    }

    fn live_handle(compositor: &Compositor<'_>, handle: WindowHandle) -> WindowHandle {
        WindowHandle {
            window: handle.window,
            surface: handle.surface,
            outer: compositor.outer_rect(handle.window).unwrap(),
            content: compositor.content_rect(handle.window).unwrap(),
        }
    }

    fn content_point(handle: WindowHandle, x: i32, y: i32) -> Point {
        Point::new(handle.content.x + x, handle.content.y + y)
    }

    fn title_point(handle: WindowHandle) -> Point {
        Point::new(handle.outer.x + 12, handle.outer.y + 10)
    }

    fn close_point(handle: WindowHandle) -> Point {
        Point::new(
            handle.outer.x + handle.outer.width as i32 - OUTER_BORDER as i32 - 2,
            handle.outer.y + OUTER_BORDER as i32 + 2,
        )
    }

    fn resize_point(handle: WindowHandle) -> Point {
        Point::new(
            handle.outer.x + handle.outer.width as i32 - 2,
            handle.outer.y + handle.outer.height as i32 - 2,
        )
    }

    #[test]
    fn mapping_and_clicking_manage_stacking_order_and_focus() {
        let mut compositor = compositor(640, 480);
        let first = create_mapped(&mut compositor, "First", 200, 120, 20, 20);
        let first_events = drain_events(&mut compositor, first.window);
        assert_eq!(
            first_events,
            [
                WindowEvent::Mapped {
                    content_size: Size::new(200, 120)
                },
                WindowEvent::Focused { focused: true },
            ]
        );
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(stack_ids(&compositor), [first.window]);

        let second = create_mapped(&mut compositor, "Second", 200, 120, 80, 60);
        assert_eq!(
            drain_events(&mut compositor, second.window),
            [WindowEvent::Mapped {
                content_size: Size::new(200, 120)
            }]
        );
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(stack_ids(&compositor), [first.window, second.window]);
        assert_eq!(compositor.window_count(), 2);
        assert_eq!(compositor.mapped_count(), 2);

        let empty_click = compositor.pointer_down(Point::new(600, 400), PointerButton::Primary);
        assert_eq!(empty_click.window, None);
        assert_eq!(empty_click.region, None);
        assert!(empty_click.focus_changed);
        assert_eq!(compositor.focused_window(), None);
        assert_eq!(
            drain_events(&mut compositor, first.window),
            [WindowEvent::Focused { focused: false }]
        );
        assert_eq!(
            compositor.route_key(Key::Letter(0), Modifiers::none()),
            KeyRoute::Unrouted
        );

        // The overlapping point is inside both windows; the topmost window wins.
        let click = compositor.pointer_down(content_point(second, 8, 10), PointerButton::Primary);
        assert_eq!(click.window, Some(second.window));
        assert_eq!(click.region, Some(WindowRegion::Content));
        assert!(click.focus_changed);
        assert_eq!(
            click.app_event,
            Some(AppPointerEvent {
                window: second.window,
                kind: PointerEventKind::Down,
                button: Some(PointerButton::Primary),
                point: ContentPoint::new(8, 10),
                scroll_delta: 0,
            })
        );
        assert_eq!(compositor.focused_window(), Some(second.window));
        assert!(drain_events(&mut compositor, first.window).is_empty());
        assert_eq!(
            drain_events(&mut compositor, second.window),
            [WindowEvent::Focused { focused: true }]
        );
        assert_eq!(
            compositor.route_key(Key::Letter(7), Modifiers::none()),
            KeyRoute::Application {
                window: second.window,
                key: Key::Letter(7),
                modifiers: Modifiers::none(),
            }
        );

        let up = compositor.pointer_up(content_point(second, 8, 10), PointerButton::Primary, 10);
        assert!(up.captured_released);
        assert_eq!(compositor.pointer_captured_by(), None);

        // Click an exposed part of the first window: focus and z-order change.
        let click_first =
            compositor.pointer_down(content_point(first, 4, 20), PointerButton::Primary);
        assert_eq!(click_first.window, Some(first.window));
        assert!(click_first.focus_changed);
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(stack_ids(&compositor), [second.window, first.window]);
        assert_eq!(
            drain_events(&mut compositor, second.window),
            [WindowEvent::Focused { focused: false }]
        );
        assert_eq!(
            drain_events(&mut compositor, first.window),
            [WindowEvent::Focused { focused: true }]
        );

        // Clicking the already-focused window does not repeat focus events.
        let again = compositor.pointer_down(content_point(first, 5, 20), PointerButton::Primary);
        assert!(!again.focus_changed);
        assert!(drain_events(&mut compositor, first.window).is_empty());

        assert!(compositor.focus_window(second.window).unwrap());
        assert_eq!(stack_ids(&compositor), [first.window, second.window]);
        assert!(!compositor.focus_window(second.window).unwrap());
        assert_eq!(compositor.focused_window(), Some(second.window));
    }

    #[test]
    fn focus_cycling_walks_stacking_order_and_cancels_capture() {
        let mut compositor = compositor(640, 480);
        assert_eq!(compositor.focus_next(), None);
        let first = create_mapped(&mut compositor, "One", 120, 80, 10, 10);
        let second = create_mapped(&mut compositor, "Two", 120, 80, 40, 40);
        let third = create_mapped(&mut compositor, "Three", 120, 80, 70, 70);
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(
            stack_ids(&compositor),
            [first.window, second.window, third.window]
        );

        // Stack order top-to-bottom is Three, Two, One; focus starts at One.
        assert_eq!(compositor.focus_next(), Some(third.window));
        assert_eq!(compositor.focused_window(), Some(third.window));
        assert_eq!(compositor.focus_next(), Some(second.window));
        assert_eq!(compositor.focus_previous(), Some(third.window));
        assert_eq!(compositor.focus_previous(), Some(first.window));
        assert_eq!(compositor.focus_next(), Some(third.window));

        let click = compositor.pointer_down(content_point(first, 3, 3), PointerButton::Primary);
        assert_eq!(click.window, Some(first.window));
        compositor.pointer_up(content_point(first, 3, 3), PointerButton::Primary, 20);
        let _ = drain_events(&mut compositor, first.window);
        assert!(compositor.pointer_captured_by().is_none());
        compositor.pointer_down(content_point(first, 4, 4), PointerButton::Primary);
        assert_eq!(compositor.pointer_captured_by(), Some(first.window));
        assert_eq!(compositor.focus_next(), Some(third.window));
        assert_eq!(compositor.pointer_captured_by(), None);
        assert_eq!(compositor.focus_next(), Some(second.window));
    }

    #[test]
    fn window_creation_validates_requests_and_clamps_position() {
        assert_eq!(
            Compositor::new(0, 10, ShortcutTable::defaults()).err(),
            Some(CompositorError::InvalidSize)
        );
        assert_eq!(
            Compositor::new(MAX_DISPLAY_WIDTH + 1, 10, ShortcutTable::defaults()).err(),
            Some(CompositorError::InvalidSize)
        );
        assert_eq!(
            CreateWindowRequest::new(WindowRole::Application, "", 64, 48, 0, 0),
            Err(CompositorError::InvalidTitle)
        );
        let mut compositor = compositor(320, 240);
        assert_eq!(
            compositor.create_window(request(
                "Small",
                MIN_CONTENT_WIDTH - 1,
                MIN_CONTENT_HEIGHT,
                0,
                0
            )),
            Err(CompositorError::InvalidSize)
        );
        let mut bad = request("Bad", 64, 48, 0, 0);
        bad.version = PROTOCOL_VERSION + 1;
        assert_eq!(
            compositor.create_window(bad),
            Err(CompositorError::InvalidVersion)
        );
        let mut bad = request("Bad", 64, 48, 0, 0);
        bad.flags = 1;
        assert_eq!(
            compositor.create_window(bad),
            Err(CompositorError::InvalidArgument)
        );
        let mut bad = request("Bad", 64, 48, 0, 0);
        bad.reserved = 1;
        assert_eq!(
            compositor.create_window(bad),
            Err(CompositorError::InvalidArgument)
        );
        let mut bad = request("Bad", 64, 48, 0, 0);
        bad.title[1] = 0;
        assert_eq!(
            compositor.create_window(bad),
            Err(CompositorError::InvalidTitle)
        );
        assert_eq!(
            compositor.create_window(request("Too Big", MAX_CONTENT_WIDTH + 1, 48, 0, 0)),
            Err(CompositorError::InvalidSize)
        );

        let clamped = create(&mut compositor, "Clamped", 100, 80, -500, -500);
        assert_eq!(clamped.window.index, 0);
        assert_eq!(clamped.window.generation, 1);
        assert_eq!(clamped.surface.generation, 1);
        assert_eq!(clamped.outer, Rect::new(0, 0, 104, 112));
        assert_eq!(clamped.content, Rect::new(2, 30, 100, 80));
        assert_eq!(compositor.window_title(clamped.window), Some("Clamped"));

        let far = create(&mut compositor, "Far", 100, 80, 1000, 1000);
        assert_eq!(far.outer, Rect::new(216, 128, 104, 112));
        let huge = create(&mut compositor, "Huge", 500, 300, 50, 50);
        assert_eq!(huge.outer, Rect::new(0, 0, 504, 332));
        let _fourth = create(&mut compositor, "Fourth", 64, 48, 0, 0);
        assert_eq!(
            compositor.create_window(request("Fifth", 64, 48, 0, 0)),
            Err(CompositorError::WindowLimit)
        );
        assert_eq!(compositor.window_count(), MAX_WINDOWS);
    }

    #[test]
    fn window_lifecycle_configures_acknowledges_and_revokes_surfaces() {
        let mut compositor = compositor(640, 480);
        let handle = create(&mut compositor, "Lifecycle", 200, 120, 30, 40);
        assert_eq!(compositor.mapped_count(), 0);
        assert_eq!(
            compositor.unmap_window(handle.window),
            Err(CompositorError::InvalidState)
        );
        let surface = compositor.map_window(handle.window).unwrap();
        assert_eq!(surface, handle.surface);
        assert_eq!(
            compositor.map_window(handle.window),
            Err(CompositorError::InvalidState)
        );
        let _ = drain_events(&mut compositor, handle.window);

        let configure = compositor
            .configure_window(handle.window, 300, 200)
            .unwrap();
        assert_eq!(
            configure,
            ConfigureRequest {
                serial: 1,
                content_width: 300,
                content_height: 200,
            }
        );
        assert_eq!(
            compositor.outer_rect(handle.window),
            Some(Rect::new(30, 40, 304, 232))
        );
        assert_eq!(
            compositor.content_rect(handle.window),
            Some(Rect::new(32, 70, 300, 200))
        );
        compositor
            .ack_configure(handle.window, 1, 300, 200)
            .unwrap();
        let second = compositor
            .configure_window(handle.window, 200, 120)
            .unwrap();
        assert_eq!(second.serial, 2);
        assert_eq!(
            compositor.ack_configure(handle.window, 1, 200, 120),
            Err(CompositorError::StaleFrame)
        );
        assert_eq!(
            compositor.ack_configure(handle.window, 2, 201, 120),
            Err(CompositorError::InvalidSize)
        );
        assert_eq!(
            compositor.configure_window(handle.window, MIN_CONTENT_WIDTH - 1, 120),
            Err(CompositorError::InvalidSize)
        );
        compositor.set_scale(handle.window, 150).unwrap();
        assert_eq!(
            compositor.set_scale(handle.window, 49),
            Err(CompositorError::InvalidArgument)
        );
        assert_eq!(
            compositor.set_scale(handle.window, 401),
            Err(CompositorError::InvalidArgument)
        );
        let events = drain_events(&mut compositor, handle.window);
        assert!(events.contains(&WindowEvent::Configure(configure)));
        assert!(events.contains(&WindowEvent::Configure(second)));
        assert!(events.contains(&WindowEvent::ResizeAck {
            serial: 1,
            accepted: Size::new(300, 200),
        }));
        assert!(events.contains(&WindowEvent::ScaleChanged { percent: 150 }));

        // A close request timer does not survive unmap and remap.
        compositor.request_close(handle.window, 1_000).unwrap();
        let _ = drain_events(&mut compositor, handle.window);
        assert_eq!(compositor.unmap_window(handle.window).unwrap(), None);
        assert_eq!(compositor.mapped_count(), 0);
        assert_eq!(compositor.focused_window(), None);
        let remapped_surface = compositor.map_window(handle.window).unwrap();
        assert_ne!(remapped_surface.generation, surface.generation);
        assert_eq!(
            compositor.submit_frame(
                handle.window,
                surface,
                1,
                &[DamageRect::new(0, 0, 1, 1)],
                &[0u32; 200 * 120]
            ),
            Err(CompositorError::StaleSurface)
        );
        assert_eq!(compositor.tick(5_000, 1_000).unwrap(), 0);
        compositor.request_close(handle.window, 5_000).unwrap();
        assert_eq!(compositor.tick(5_999, 1_000).unwrap(), 0);
        assert_eq!(compositor.tick(6_000, 1_000).unwrap(), 1);
        assert_eq!(compositor.window_count(), 0);
        assert_eq!(compositor.mapped_count(), 0);
        assert_eq!(compositor.focused_window(), None);
        assert_eq!(compositor.outer_rect(handle.window), None);
        assert_eq!(
            compositor.take_event(handle.window),
            Err(CompositorError::StaleWindow)
        );

        let replacement = create(&mut compositor, "Replacement", 100, 80, 10, 10);
        assert_eq!(replacement.window.index, handle.window.index);
        assert_ne!(replacement.window.generation, handle.window.generation);
        assert_eq!(
            compositor.map_window(handle.window),
            Err(CompositorError::StaleWindow)
        );
        assert_eq!(
            compositor.ack_configure(handle.window, 1, 100, 80),
            Err(CompositorError::StaleWindow)
        );
    }

    #[test]
    fn pointer_hit_regions_cover_title_content_border_close_and_resize() {
        let mut compositor = compositor(400, 300);
        let window = create_mapped(&mut compositor, "Regions", 120, 90, 10, 20);
        let _ = drain_events(&mut compositor, window.window);

        let border = compositor.pointer_down(
            Point::new(window.outer.x, window.outer.y + 60),
            PointerButton::Primary,
        );
        assert_eq!(border.region, Some(WindowRegion::Border));
        assert_eq!(border.window, Some(window.window));
        compositor.cancel_pointer_capture();

        let title = compositor.pointer_down(title_point(window), PointerButton::Primary);
        assert_eq!(title.region, Some(WindowRegion::TitleBar));
        compositor.pointer_up(title_point(window), PointerButton::Primary, 1);
        assert!(compositor.pointer_captured_by().is_none());

        let content = compositor.pointer_down(content_point(window, 1, 1), PointerButton::Primary);
        assert_eq!(content.region, Some(WindowRegion::Content));
        assert!(content.app_event.is_some());
        compositor.pointer_up(content_point(window, 1, 1), PointerButton::Primary, 2);

        let resize = compositor.pointer_down(resize_point(window), PointerButton::Primary);
        assert_eq!(resize.region, Some(WindowRegion::ResizeCorner));
        compositor.cancel_pointer_capture();

        let close = compositor.pointer_down(close_point(window), PointerButton::Primary);
        assert_eq!(close.region, Some(WindowRegion::CloseButton));
        let close_up = compositor.pointer_up(close_point(window), PointerButton::Primary, 3);
        assert!(close_up.close_requested);
        assert_eq!(close_up.region, Some(WindowRegion::CloseButton));
        let events = drain_events(&mut compositor, window.window);
        assert!(events.contains(&WindowEvent::CloseRequested));

        // Clicking outside the window clears focus and returns an empty report.
        let outside = compositor.pointer_down(Point::new(390, 290), PointerButton::Primary);
        assert_eq!(outside.window, None);
        assert_eq!(outside.region, None);
        assert!(outside.focus_changed);
        assert_eq!(compositor.focused_window(), None);
        assert!(compositor.pointer_captured_by().is_none());
    }

    #[test]
    fn pointer_capture_supports_move_resize_buttons_and_cancellation() {
        let mut compositor = compositor(400, 300);
        let window = create_mapped(&mut compositor, "Capture", 120, 90, 50, 50);
        let _ = drain_events(&mut compositor, window.window);

        // Drag the title bar 30x30 and verify clamping and capture release.
        let start = title_point(window);
        let down = compositor.pointer_down(start, PointerButton::Primary);
        assert_eq!(down.region, Some(WindowRegion::TitleBar));
        assert_eq!(compositor.pointer_captured_by(), Some(window.window));
        let moved = compositor.pointer_move(Point::new(start.x + 30, start.y + 30));
        assert_eq!(moved.window, Some(window.window));
        assert_eq!(
            compositor.outer_rect(window.window),
            Some(Rect::new(80, 80, 124, 122))
        );
        let moved_far = compositor.pointer_move(Point::new(100_000, 100_000));
        assert_eq!(moved_far.window, Some(window.window));
        assert_eq!(
            compositor.outer_rect(window.window),
            Some(Rect::new(400 - 124, 300 - 122, 124, 122))
        );
        let up = compositor.pointer_up(Point::new(100_000, 100_000), PointerButton::Primary, 10);
        assert!(up.captured_released);
        assert_eq!(compositor.pointer_captured_by(), None);
        assert_eq!(compositor.pointer_move(start).window, None);

        // Reset the size, then resize with both growth and clamping.
        compositor.configure_window(window.window, 120, 90).unwrap();
        let _ = drain_events(&mut compositor, window.window);
        let handle = live_handle(&compositor, window);
        let corner = resize_point(handle);
        let down = compositor.pointer_down(corner, PointerButton::Primary);
        assert_eq!(down.region, Some(WindowRegion::ResizeCorner));
        let resized = compositor.pointer_move(Point::new(corner.x + 40, corner.y + 30));
        assert_eq!(resized.region, Some(WindowRegion::ResizeCorner));
        assert_eq!(
            compositor.content_rect(window.window),
            Some(Rect::new(
                400 - (160 + OUTER_BORDER * 2) as i32 + OUTER_BORDER as i32,
                300 - (120 + OUTER_BORDER * 2 + TITLE_BAR_HEIGHT) as i32
                    + OUTER_BORDER as i32
                    + TITLE_BAR_HEIGHT as i32,
                160,
                120
            ))
        );
        let events = drain_events(&mut compositor, window.window);
        assert!(events.contains(&WindowEvent::Configure(ConfigureRequest {
            serial: 2,
            content_width: 160,
            content_height: 120,
        })));
        let shrunk = compositor.pointer_move(Point::new(corner.x - 1_000, corner.y - 1_000));
        assert_eq!(shrunk.region, Some(WindowRegion::ResizeCorner));
        assert_eq!(
            compositor
                .content_rect(window.window)
                .map(|r| (r.width, r.height)),
            Some((MIN_CONTENT_WIDTH, MIN_CONTENT_HEIGHT))
        );
        let events = drain_events(&mut compositor, window.window);
        assert_eq!(
            events,
            [WindowEvent::Configure(ConfigureRequest {
                serial: 3,
                content_width: MIN_CONTENT_WIDTH,
                content_height: MIN_CONTENT_HEIGHT,
            })]
        );
        assert!(
            compositor
                .pointer_move(Point::new(corner.x - 1_000, corner.y - 1_000))
                .region
                .is_some()
        );
        assert!(drain_events(&mut compositor, window.window).is_empty());
        compositor.pointer_up(
            Point::new(corner.x - 1_000, corner.y - 1_000),
            PointerButton::Primary,
            20,
        );
        assert_eq!(compositor.pointer_captured_by(), None);

        // Every button propagates down/move/up to the captured content window.
        let handle = live_handle(&compositor, window);
        for button in [
            PointerButton::Primary,
            PointerButton::Secondary,
            PointerButton::Middle,
        ] {
            let point = content_point(handle, 10, 12);
            let down = compositor.pointer_down(point, button);
            assert_eq!(down.region, Some(WindowRegion::Content));
            let event = down.app_event.unwrap();
            assert_eq!(event.kind, PointerEventKind::Down);
            assert_eq!(event.button, Some(button));
            assert_eq!(event.point, ContentPoint::new(10, 12));
            assert_eq!(event.scroll_delta, 0);
            let moved = compositor.pointer_move(Point::new(handle.outer.x + 1, handle.outer.y + 1));
            let event = moved.app_event.unwrap();
            assert_eq!(event.kind, PointerEventKind::Move);
            assert_eq!(event.button, Some(button));
            assert!(event.point.x < 0 && event.point.y < 0);
            let up = compositor.pointer_up(content_point(handle, 11, 13), button, 30);
            assert!(up.captured_released);
            let event = up.app_event.unwrap();
            assert_eq!(event.kind, PointerEventKind::Up);
            assert_eq!(event.button, Some(button));
            assert_eq!(event.point, ContentPoint::new(11, 13));
        }

        // Focus changes, credential mode and explicit cancellation abort capture.
        let point = content_point(handle, 2, 2);
        compositor.pointer_down(point, PointerButton::Primary);
        compositor.begin_trusted_credential_input();
        assert!(compositor.trusted_credential_active());
        assert!(compositor.pointer_captured_by().is_none());
        compositor.end_trusted_credential_input();
        compositor.pointer_down(point, PointerButton::Primary);
        assert!(compositor.cancel_pointer_capture());
        assert!(!compositor.cancel_pointer_capture());
        assert!(
            compositor
                .pointer_up(point, PointerButton::Primary, 40)
                .window
                .is_none()
        );
    }

    #[test]
    fn pointer_scroll_routes_to_content_or_capture_without_changing_focus() {
        let mut compositor = compositor(400, 300);
        let first = create_mapped(&mut compositor, "First", 160, 100, 20, 20);
        let second = create_mapped(&mut compositor, "Second", 160, 100, 70, 70);
        let _ = drain_events(&mut compositor, first.window);
        let _ = drain_events(&mut compositor, second.window);
        assert_eq!(compositor.focused_window(), Some(first.window));
        let order_before = stack_ids(&compositor);

        let point = content_point(second, 15, 16);
        let scroll = compositor.pointer_scroll(point, -120);
        assert_eq!(scroll.window, Some(second.window));
        assert_eq!(scroll.region, Some(WindowRegion::Content));
        let event = scroll.app_event.unwrap();
        assert_eq!(event.kind, PointerEventKind::Scroll);
        assert_eq!(event.button, None);
        assert_eq!(event.scroll_delta, -120);
        assert_eq!(event.point, ContentPoint::new(15, 16));
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(stack_ids(&compositor), order_before);

        let title_scroll = compositor.pointer_scroll(title_point(second), 120);
        assert_eq!(title_scroll.window, Some(second.window));
        assert_eq!(title_scroll.region, Some(WindowRegion::TitleBar));
        assert!(title_scroll.app_event.is_none());
        assert_eq!(
            compositor.pointer_scroll(Point::new(390, 290), 120),
            PointerReport::empty()
        );
        assert_eq!(compositor.pointer_scroll(point, 0), PointerReport::empty());

        // Captured content receives wheel events even outside its rectangle.
        let first_point = content_point(first, 10, 10);
        compositor.pointer_down(first_point, PointerButton::Primary);
        let captured = compositor.pointer_scroll(Point::new(350, 250), 240);
        assert_eq!(captured.window, Some(first.window));
        assert_eq!(captured.region, Some(WindowRegion::Content));
        let event = captured.app_event.unwrap();
        assert_eq!(event.kind, PointerEventKind::Scroll);
        assert_eq!(event.scroll_delta, 240);
        assert!(event.point.x > first.content.width as i32);
        assert_eq!(compositor.pointer_captured_by(), Some(first.window));
        assert_eq!(compositor.focused_window(), Some(first.window));
        compositor.pointer_up(first_point, PointerButton::Primary, 50);
    }

    #[test]
    fn keyboard_routing_prefers_credentials_then_shortcuts_then_focused_window() {
        let mut compositor = compositor(400, 300);
        let first = create_mapped(&mut compositor, "First", 100, 80, 10, 10);
        let _ = drain_events(&mut compositor, first.window);
        let shortcut = compositor.route_key(Key::Letter(19), Modifiers::ctrl_alt());
        assert_eq!(
            shortcut,
            KeyRoute::SystemShortcut(ShortcutAction::OpenTerminal)
        );
        let ordinary = compositor.route_key(Key::Letter(19), Modifiers::ctrl());
        assert_eq!(
            ordinary,
            KeyRoute::Application {
                window: first.window,
                key: Key::Letter(19),
                modifiers: Modifiers::ctrl(),
            }
        );
        compositor.begin_trusted_credential_input();
        assert_eq!(
            compositor.route_key(Key::Letter(19), Modifiers::ctrl_alt()),
            KeyRoute::TrustedCredential
        );
        assert_eq!(
            compositor.route_key(Key::Enter, Modifiers::none()),
            KeyRoute::TrustedCredential
        );
        compositor.end_trusted_credential_input();
        assert_eq!(
            compositor.route_key(Key::Letter(19), Modifiers::ctrl_alt()),
            KeyRoute::SystemShortcut(ShortcutAction::OpenTerminal)
        );

        // Removing focus leaves shortcuts active but ordinary keys unrouted.
        compositor.pointer_down(Point::new(390, 290), PointerButton::Primary);
        assert_eq!(
            compositor.route_key(Key::Letter(0), Modifiers::none()),
            KeyRoute::Unrouted
        );
        assert_eq!(
            compositor.route_key(Key::Letter(11), Modifiers::ctrl_alt()),
            KeyRoute::SystemShortcut(ShortcutAction::LockSession)
        );

        // A custom empty table lets the focused application receive every key.
        let mut custom = Compositor::new(400, 300, ShortcutTable::empty()).unwrap();
        let only = create_mapped(&mut custom, "Only", 100, 80, 10, 10);
        assert_eq!(
            custom.route_key(Key::Letter(19), Modifiers::ctrl_alt()),
            KeyRoute::Application {
                window: only.window,
                key: Key::Letter(19),
                modifiers: Modifiers::ctrl_alt(),
            }
        );
        custom.unmap_window(only.window).unwrap();
        assert_eq!(
            custom.route_key(Key::Letter(0), Modifiers::none()),
            KeyRoute::Unrouted
        );
    }

    #[test]
    fn damage_validation_and_partial_rendering_preserve_other_pixels() {
        let width = 240u32;
        let height = 180u32;
        let mut compositor = Compositor::new(width, height, ShortcutTable::defaults()).unwrap();
        let window = create_mapped(&mut compositor, "Paint", 100, 80, 10, 10);
        let mut pixels = [0u32; 100 * 80];
        for y in 0..80usize {
            for x in 0..100usize {
                pixels[y * 100 + x] = (y * 100 + x + 1) as u32;
            }
        }
        let surface = SurfaceId {
            window: window.window,
            generation: 1,
        };
        let content = window.content;
        assert_eq!(content, Rect::new(12, 40, 100, 80));

        assert_eq!(
            compositor.submit_frame(
                window.window,
                surface,
                0,
                &[DamageRect::new(0, 0, 1, 1)],
                &pixels
            ),
            Err(CompositorError::StaleFrame)
        );
        assert_eq!(
            compositor.submit_frame(window.window, surface, 1, &[], &pixels),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(
            compositor.submit_frame(
                window.window,
                surface,
                1,
                &[DamageRect::new(0, 0, 0, 1)],
                &pixels
            ),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(
            compositor.submit_frame(
                window.window,
                surface,
                1,
                &[DamageRect::new(99, 0, 2, 1)],
                &pixels
            ),
            Err(CompositorError::InvalidDamage)
        );
        let too_many = [DamageRect::new(0, 0, 1, 1); MAX_DAMAGE_RECTS + 1];
        assert_eq!(
            compositor.submit_frame(window.window, surface, 1, &too_many, &pixels),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(
            compositor.submit_frame(
                window.window,
                surface,
                1,
                &[DamageRect::new(0, 0, 1, 1)],
                &pixels[..100]
            ),
            Err(CompositorError::InvalidFrame)
        );

        let full_damage = [DamageRect::new(0, 0, 100, 80)];
        compositor
            .submit_frame(window.window, surface, 1, &full_damage, &pixels)
            .unwrap();
        assert_eq!(
            compositor.submit_frame(window.window, surface, 2, &full_damage, &pixels),
            Err(CompositorError::PendingFrame)
        );
        let commit = compositor.commit_frame(window.window, surface).unwrap();
        assert_eq!(commit.sequence, 1);
        assert_eq!(commit.damage_count, 1);
        assert_eq!(
            compositor.displayed_damage(window.window),
            Some(&full_damage[..])
        );
        assert_eq!(
            compositor.commit_frame(window.window, surface),
            Err(CompositorError::InvalidState)
        );
        assert_eq!(
            compositor.submit_frame(window.window, surface, 1, &full_damage, &pixels),
            Err(CompositorError::StaleFrame)
        );
        assert!(
            drain_events(&mut compositor, window.window)
                .contains(&WindowEvent::FrameCommitted { sequence: 1 })
        );

        // Full rendering draws the frame and window decorations.
        let mut output = [0x00AA_00AAu32; 240 * 180];
        let stats = compositor.render(&mut output).unwrap();
        assert_eq!(stats.windows_visible, 1);
        assert_eq!(stats.regions_redrawn, 1);
        assert_eq!(
            output[content.y as usize * width as usize + content.x as usize],
            render::pixel(1)
        );

        // Partial damage must sample the matching frame subregion, not origin.
        let mut partial = [0x00AA_00AAu32; 240 * 180];
        let damage = Rect::new(content.x + 20, content.y + 10, 10, 10);
        let stats = compositor.render_damage(&mut partial, &[damage]).unwrap();
        assert_eq!(stats.windows_visible, 1);
        assert_eq!(stats.regions_redrawn, 1);
        for row in 0..10usize {
            for column in 0..10usize {
                let output_index =
                    (damage.y as usize + row) * width as usize + damage.x as usize + column;
                let source_index = (10 + row) * 100 + 20 + column;
                assert_eq!(partial[output_index], pixels[source_index]);
            }
        }
        for y in 0..height as usize {
            for x in 0..width as usize {
                let inside = x >= damage.x as usize
                    && x < (damage.x + damage.width as i32) as usize
                    && y >= damage.y as usize
                    && y < (damage.y + damage.height as i32) as usize;
                if !inside {
                    assert_eq!(partial[y * width as usize + x], 0x00AA_00AA);
                }
            }
        }

        // Damage rectangle partially outside the display clips safely.
        let mut clipped = [0x00AA_00AAu32; 240 * 180];
        let stats = compositor
            .render_damage(&mut clipped, &[Rect::new(230, 170, 30, 30)])
            .unwrap();
        assert_eq!(stats.windows_visible, 1);
        assert_eq!(stats.regions_redrawn, 1);
        let mut untouched = [0x00AA_00AAu32; 240 * 180];
        let stats = compositor
            .render_damage(&mut untouched, &[Rect::new(250, 10, 10, 10)])
            .unwrap();
        assert_eq!(stats.regions_redrawn, 0);
        assert_eq!(untouched, [0x00AA_00AAu32; 240 * 180]);

        // A later invalid rectangle must not leave earlier pixels modified.
        let mut atomic = [0x00AA_00AAu32; 240 * 180];
        assert_eq!(
            compositor.render_damage(
                &mut atomic,
                &[Rect::new(32, 50, 10, 10), Rect::new(-1, 0, 2, 2)]
            ),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(atomic, [0x00AA_00AAu32; 240 * 180]);
        assert_eq!(
            compositor.render_damage(&mut atomic, &[]),
            Err(CompositorError::InvalidDamage)
        );
        let too_many_rects = [Rect::new(0, 0, 1, 1); MAX_DAMAGE_RECTS + 1];
        assert_eq!(
            compositor.render_damage(&mut atomic, &too_many_rects),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(
            compositor.render_damage(&mut atomic, &[Rect::new(0, 0, 0, 1)]),
            Err(CompositorError::InvalidDamage)
        );
        assert_eq!(
            compositor.render(&mut atomic[..10]),
            Err(CompositorError::BufferTooSmall)
        );
        assert_eq!(
            compositor.render_damage(&mut atomic[..10], &[Rect::new(0, 0, 1, 1)]),
            Err(CompositorError::BufferTooSmall)
        );

        compositor.unmap_window(window.window).unwrap();
        assert_eq!(compositor.displayed_damage(window.window), None);
        assert_eq!(
            compositor.commit_frame(window.window, surface),
            Err(CompositorError::StaleSurface)
        );
    }

    #[test]
    fn close_controls_request_close_and_tick_destroys_ignoring_clients() {
        let mut compositor = compositor(400, 300);
        let window = create_mapped(&mut compositor, "Close", 120, 90, 20, 20);
        let _ = drain_events(&mut compositor, window.window);
        let close = close_point(window);

        // Releasing outside the close control cancels the close request.
        let down = compositor.pointer_down(close, PointerButton::Primary);
        assert_eq!(down.region, Some(WindowRegion::CloseButton));
        let outside = compositor.pointer_move(Point::new(5, 5));
        assert_ne!(outside.region, Some(WindowRegion::CloseButton));
        let up = compositor.pointer_up(Point::new(5, 5), PointerButton::Primary, 10);
        assert!(up.captured_released);
        assert!(!up.close_requested);
        assert!(drain_events(&mut compositor, window.window).is_empty());

        // Releasing on the close control queues CloseRequested.
        compositor.pointer_down(close, PointerButton::Primary);
        let up = compositor.pointer_up(close, PointerButton::Primary, 100);
        assert!(up.close_requested);
        assert_eq!(
            drain_events(&mut compositor, window.window),
            [WindowEvent::CloseRequested]
        );
        assert_eq!(compositor.tick(599, 500).unwrap(), 0);
        assert_eq!(compositor.tick(600, 500).unwrap(), 1);
        assert_eq!(compositor.window_count(), 0);

        // Explicit close request follows the same bounded timeout.
        let second = create_mapped(&mut compositor, "Second", 100, 80, 10, 10);
        let _ = drain_events(&mut compositor, second.window);
        compositor.request_close(second.window, 1_000).unwrap();
        assert_eq!(
            drain_events(&mut compositor, second.window),
            [WindowEvent::CloseRequested]
        );
        let unmapped = compositor.unmap_window(second.window).unwrap();
        assert_eq!(unmapped, None);
        assert_eq!(
            compositor.request_close(second.window, 2_000),
            Err(CompositorError::InvalidState)
        );
    }

    #[test]
    fn accessibility_semantics_and_actions_cover_focus_activate_and_close() {
        let mut compositor = compositor(400, 300);
        let dialog = compositor
            .create_window(
                CreateWindowRequest::new(WindowRole::Dialog, "Confirm", 120, 80, 20, 20).unwrap(),
            )
            .unwrap();
        assert_eq!(
            compositor.dispatch_accessibility(dialog.window, AccessibilityAction::Focus),
            Err(CompositorError::InvalidState)
        );
        compositor.map_window(dialog.window).unwrap();
        let _ = drain_events(&mut compositor, dialog.window);
        assert_eq!(WindowRole::Dialog.label(), "dialog");
        assert!(WindowRole::Dialog.is_dialog());
        assert!(!WindowRole::Application.is_dialog());

        let semantics = compositor.focused_semantics().unwrap();
        assert_eq!(semantics.window, dialog.window);
        assert_eq!(semantics.title(), "Confirm");
        assert_eq!(semantics.role, WindowRole::Dialog);
        assert!(semantics.focused);
        assert!(semantics.actions & nova_ui::ACTION_FOCUS != 0);
        assert!(semantics.actions & nova_ui::ACTION_ACTIVATE != 0);
        assert!(semantics.actions & nova_ui::semantic::ACTION_CLOSE != 0);
        assert_eq!(
            compositor.dispatch_accessibility(dialog.window, AccessibilityAction::Activate),
            Ok(AccessibilityDispatch::AppActivate(dialog.window))
        );
        assert_eq!(
            compositor.dispatch_accessibility(dialog.window, AccessibilityAction::Close),
            Ok(AccessibilityDispatch::CloseRequested(dialog.window))
        );
        assert!(
            drain_events(&mut compositor, dialog.window).contains(&WindowEvent::CloseRequested)
        );
        assert_eq!(compositor.tick(1_000, 1_000).unwrap(), 1);

        let other = create_mapped(&mut compositor, "Other", 100, 80, 40, 40);
        let _ = drain_events(&mut compositor, other.window);
        let first = create_mapped(&mut compositor, "First", 100, 80, 80, 80);
        let _ = drain_events(&mut compositor, first.window);
        assert_eq!(
            compositor.dispatch_accessibility(other.window, AccessibilityAction::Focus),
            Ok(AccessibilityDispatch::Focused(other.window))
        );
        assert_eq!(compositor.focused_window(), Some(other.window));
        assert_eq!(compositor.focused_semantics().unwrap().title(), "Other");
        compositor.focus_window(first.window).unwrap();
        assert_eq!(compositor.focused_semantics().unwrap().window, first.window);
    }

    #[test]
    fn client_crash_and_display_failure_cleanup_and_recover() {
        let mut compositor = compositor(400, 300);
        let first = create_mapped(&mut compositor, "First", 120, 90, 10, 10);
        let second = create_mapped(&mut compositor, "Second", 120, 90, 80, 70);
        let _ = drain_events(&mut compositor, first.window);
        let _ = drain_events(&mut compositor, second.window);
        compositor.focus_window(second.window).unwrap();
        compositor.pointer_down(content_point(second, 5, 5), PointerButton::Primary);
        assert_eq!(compositor.pointer_captured_by(), Some(second.window));

        let outcome = compositor.crash_window(second.window).unwrap();
        assert!(outcome.captured_released);
        assert_eq!(outcome.focus_changed, Some(first.window));
        assert_eq!(compositor.focused_window(), Some(first.window));
        assert_eq!(compositor.window_count(), 1);
        assert_eq!(compositor.mapped_count(), 1);
        assert_eq!(compositor.pointer_captured_by(), None);
        assert_eq!(
            compositor.crash_window(second.window),
            Err(CompositorError::StaleWindow)
        );
        let _ = drain_events(&mut compositor, first.window);
        let handle = WindowHandle {
            window: first.window,
            surface: SurfaceId {
                window: first.window,
                generation: 1,
            },
            outer: first.outer,
            content: first.content,
        };
        let down = compositor.pointer_down(content_point(handle, 1, 1), PointerButton::Primary);
        assert_eq!(down.window, Some(first.window));
        compositor.pointer_up(content_point(handle, 1, 1), PointerButton::Primary, 5);

        // A display-service crash revokes every live window and enters login.
        let third = create_mapped(&mut compositor, "Third", 100, 80, 50, 50);
        let _ = drain_events(&mut compositor, third.window);
        compositor.begin_trusted_credential_input();
        assert_eq!(
            compositor.display_service_crash(),
            DisplayRecoveryState::LoginScreen
        );
        assert_eq!(
            compositor.recovery_state(),
            DisplayRecoveryState::LoginScreen
        );
        assert_eq!(compositor.window_count(), 0);
        assert_eq!(compositor.mapped_count(), 0);
        assert_eq!(compositor.focused_window(), None);
        assert_eq!(compositor.pointer_captured_by(), None);
        assert!(!compositor.trusted_credential_active());
        assert_eq!(compositor.outer_rect(first.window), None);
        assert_eq!(compositor.tick(1_000, 100), Ok(0));
        compositor.recover_display_service().unwrap();
        assert_eq!(compositor.recovery_state(), DisplayRecoveryState::Normal);
        assert_eq!(
            compositor.recover_display_service(),
            Err(CompositorError::InvalidState)
        );
        let fresh = create_mapped(&mut compositor, "Fresh", 100, 80, 10, 10);
        assert!(fresh.window.generation > 1 || fresh.window.index != first.window.index);
        assert_eq!(compositor.window_count(), 1);

        assert_eq!(
            compositor.fallback_to_framebuffer(),
            DisplayRecoveryState::FramebufferFallback
        );
        assert_eq!(compositor.window_count(), 0);
        compositor.recover_display_service().unwrap();

        let mut frame = [0u32; 64 * 64];
        assert_eq!(
            render_fallback_frame(&mut frame[..10], 64, 64),
            Err(CompositorError::BufferTooSmall)
        );
        render_fallback_frame(&mut frame, 64, 64).unwrap();
        assert_eq!(frame[0], render::pixel(render::BACKGROUND));
        assert_eq!(frame[32 * 64 + 32], render::pixel(render::ACCENT_FOCUS));
    }
}
