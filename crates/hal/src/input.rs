//! Input-device abstraction for keyboard and pointer hardware.

use crate::Result;

/// Modifier state snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    /// Shift is held.
    pub const SHIFT: Self = Self(1 << 0);
    /// Control is held.
    pub const CONTROL: Self = Self(1 << 1);
    /// Alt is held.
    pub const ALT: Self = Self(1 << 2);
    /// Caps Lock is toggled.
    pub const CAPS_LOCK: Self = Self(1 << 3);

    /// Builds a modifier snapshot from known bits only.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits & !0x0f != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    /// Raw modifier bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns true when every bit in `other` is present.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns the union of two snapshots.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One normalized input event delivered by a driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputEvent {
    /// A key changed state. `code` is a layout-independent physical key code.
    Key {
        /// Physical key code.
        code: u16,
        /// True for press, false for release.
        pressed: bool,
        /// Modifier state after the change.
        modifiers: KeyModifiers,
    },
    /// Relative pointer movement.
    PointerMotion {
        /// Horizontal delta.
        dx: i32,
        /// Vertical delta.
        dy: i32,
    },
    /// Pointer button changed state.
    PointerButton {
        /// Button index starting at zero.
        button: u8,
        /// True for press, false for release.
        pressed: bool,
    },
    /// Pointer wheel or axis movement.
    PointerAxis {
        /// Vertical delta.
        vertical: i32,
        /// Horizontal delta.
        horizontal: i32,
    },
    /// Focus ownership changed, for example when a window closes.
    FocusChanged {
        /// Whether the device now owns keyboard focus.
        focused: bool,
    },
}

/// Numeric limits for pointer deltas.
pub const MAX_POINTER_DELTA: i32 = 32767;

/// Validates normalized pointer motion and axis events.
pub fn validate_event(event: &InputEvent) -> bool {
    match event {
        InputEvent::Key { .. } | InputEvent::PointerButton { .. } => true,
        InputEvent::PointerMotion { dx, dy }
        | InputEvent::PointerAxis {
            vertical: dx,
            horizontal: dy,
        } => {
            dx.unsigned_abs() <= MAX_POINTER_DELTA as u32
                && dy.unsigned_abs() <= MAX_POINTER_DELTA as u32
        }
        InputEvent::FocusChanged { .. } => true,
    }
}

/// Input device that yields ordered events.
pub trait InputDevice {
    /// Returns the next event, or `None` when the queue is empty.
    fn poll_event(&mut self) -> Result<Option<InputEvent>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_reject_unknown_bits() {
        let shift = KeyModifiers::SHIFT;
        let combined = shift.union(KeyModifiers::CONTROL);
        assert!(combined.contains(shift));
        assert!(combined.contains(KeyModifiers::CONTROL));
        assert!(!combined.contains(KeyModifiers::ALT));
        assert_eq!(KeyModifiers::from_bits(0x0f).unwrap().bits(), 0x0f);
        assert!(KeyModifiers::from_bits(0x10).is_none());
    }

    #[test]
    fn events_validate_delta_limits() {
        assert!(validate_event(&InputEvent::Key {
            code: 1,
            pressed: true,
            modifiers: KeyModifiers::SHIFT,
        }));
        assert!(validate_event(&InputEvent::PointerMotion {
            dx: MAX_POINTER_DELTA,
            dy: -MAX_POINTER_DELTA,
        }));
        assert!(!validate_event(&InputEvent::PointerMotion {
            dx: MAX_POINTER_DELTA + 1,
            dy: 0,
        }));
        assert!(!validate_event(&InputEvent::PointerAxis {
            vertical: 0,
            horizontal: i32::MIN,
        }));
    }
}
