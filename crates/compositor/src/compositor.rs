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
        let screen = Rect::new(0, 0, self.display_width, self.display_height);
        let mut windows_visible = 0usize;
        let mut regions = 0usize;
        for rect in damage {
            if rect.is_empty() || rect.x < 0 || rect.y < 0 {
                return Err(CompositorError::InvalidDamage);
            }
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
