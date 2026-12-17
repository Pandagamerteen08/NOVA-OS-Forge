//! Input events, system shortcuts and trusted credential routing.

use crate::geometry::Point;

/// Logical key identity independent of the active keyboard layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Tab,
    Enter,
    Space,
    Escape,
    Backspace,
    Delete,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    /// Zero-based physical letter key index, 0 = A through 25 = Z.
    Letter(u8),
    /// Zero-based number-row key index, 0 = 0 through 9 = 9.
    Digit(u8),
    Punctuation(PunctuationKey),
    /// Function key number, 1..=12.
    Function(u8),
}

impl Key {
    /// Builds a letter key from an ASCII letter, ignoring case.
    pub const fn letter(character: char) -> Option<Self> {
        let upper = if character >= 'a' && character <= 'z' {
            (character as u8) - 32
        } else {
            character as u8
        };
        if upper >= b'A' && upper <= b'Z' {
            Some(Self::Letter(upper - b'A'))
        } else {
            None
        }
    }

    /// Builds a number-row key from an ASCII digit.
    pub const fn digit(character: char) -> Option<Self> {
        if character >= '0' && character <= '9' {
            Some(Self::Digit((character as u8) - b'0'))
        } else {
            None
        }
    }
}

/// Non-alphanumeric keys on the US English row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PunctuationKey {
    Minus,
    Equal,
    LeftBracket,
    RightBracket,
    Backslash,
    Semicolon,
    Apostrophe,
    Grave,
    Comma,
    Period,
    Slash,
}

/// Held and toggled modifier state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub caps_lock: bool,
}

impl Modifiers {
    pub const fn none() -> Self {
        Self {
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            caps_lock: false,
        }
    }

    pub const fn shift() -> Self {
        Self {
            shift: true,
            ..Self::none()
        }
    }

    pub const fn ctrl() -> Self {
        Self {
            ctrl: true,
            ..Self::none()
        }
    }

    pub const fn alt() -> Self {
        Self {
            alt: true,
            ..Self::none()
        }
    }

    pub const fn ctrl_alt() -> Self {
        Self {
            ctrl: true,
            alt: true,
            ..Self::none()
        }
    }

    pub const fn ctrl_shift() -> Self {
        Self {
            ctrl: true,
            shift: true,
            ..Self::none()
        }
    }

    fn matches_shortcut(self, required: Self) -> bool {
        self.shift == required.shift
            && self.ctrl == required.ctrl
            && self.alt == required.alt
            && self.meta == required.meta
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// One bounded input event delivered through the router.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiEvent {
    Key {
        key: Key,
        modifiers: Modifiers,
    },
    PointerMove {
        position: Point,
    },
    PointerDown {
        button: PointerButton,
        position: Point,
    },
    PointerUp {
        button: PointerButton,
        position: Point,
    },
    Scroll {
        delta_y: i32,
    },
}

/// System-level actions resolved before application input handling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShortcutAction {
    OpenTerminal,
    LockSession,
    OpenSettings,
    OpenDiagnostics,
    SwitchKeyboardLayout,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortcutBinding {
    pub key: Key,
    pub modifiers: Modifiers,
    pub action: ShortcutAction,
}

const EMPTY_BINDING: ShortcutBinding = ShortcutBinding {
    key: Key::Function(0),
    modifiers: Modifiers::none(),
    action: ShortcutAction::OpenTerminal,
};

/// Fixed-capacity table of global system shortcuts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortcutTable {
    bindings: [ShortcutBinding; 16],
    len: usize,
}

impl Default for ShortcutTable {
    fn default() -> Self {
        Self::defaults()
    }
}

impl ShortcutTable {
    pub const fn empty() -> Self {
        Self {
            bindings: [EMPTY_BINDING; 16],
            len: 0,
        }
    }

    /// Baseline system shortcuts. System shortcuts always resolve before
    /// application handlers unless trusted credential input is active.
    pub fn defaults() -> Self {
        let mut table = Self::empty();
        let _ = table.push(ShortcutBinding {
            key: Key::Letter(19), // T
            modifiers: Modifiers::ctrl_alt(),
            action: ShortcutAction::OpenTerminal,
        });
        let _ = table.push(ShortcutBinding {
            key: Key::Letter(11), // L
            modifiers: Modifiers::ctrl_alt(),
            action: ShortcutAction::LockSession,
        });
        let _ = table.push(ShortcutBinding {
            key: Key::Letter(18), // S
            modifiers: Modifiers::ctrl_alt(),
            action: ShortcutAction::OpenSettings,
        });
        let _ = table.push(ShortcutBinding {
            key: Key::Letter(3), // D
            modifiers: Modifiers::ctrl_shift(),
            action: ShortcutAction::OpenDiagnostics,
        });
        let _ = table.push(ShortcutBinding {
            key: Key::Letter(10), // K
            modifiers: Modifiers::ctrl_alt(),
            action: ShortcutAction::SwitchKeyboardLayout,
        });
        table
    }

    pub fn push(&mut self, binding: ShortcutBinding) -> Result<(), crate::UiError> {
        if self.len >= self.bindings.len() {
            return Err(crate::UiError::Capacity);
        }
        if binding.modifiers.shift
            && !binding.modifiers.ctrl
            && !binding.modifiers.alt
            && !binding.modifiers.meta
            && matches!(binding.key, Key::Tab)
        {
            // Tab traversal is handled by the semantic tree; no duplicate
            // system shortcut is needed here.
            return Ok(());
        }
        for existing in &self.bindings[..self.len] {
            if existing.key == binding.key && existing.modifiers.matches_shortcut(binding.modifiers)
            {
                return Err(crate::UiError::InvalidArgument);
            }
        }
        self.bindings[self.len] = binding;
        self.len += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn bindings(&self) -> &[ShortcutBinding] {
        &self.bindings[..self.len]
    }

    pub fn lookup(&self, key: Key, modifiers: Modifiers) -> Option<ShortcutAction> {
        for binding in &self.bindings[..self.len] {
            if binding.key == key && modifiers.matches_shortcut(binding.modifiers) {
                return Some(binding.action);
            }
        }
        None
    }
}

/// Destination selected by the input router.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputTarget {
    /// Trusted system credential prompt. Applications never receive these
    /// events and cannot consume or spoof them.
    TrustedCredential,
    /// Global system shortcut handled before application input.
    System(ShortcutAction),
    /// Focused application process or window identifier.
    Application(u32),
    /// No eligible target.
    None,
}

/// Routed input together with the security decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RoutedInput {
    pub target: InputTarget,
    pub event: UiEvent,
    /// True when application handlers are bypassed for this event.
    pub application_handlers_blocked: bool,
}

impl RoutedInput {
    pub const fn application_receives(&self) -> bool {
        matches!(self.target, InputTarget::Application(_))
    }
}

/// Routes input to the trusted credential path, system shortcuts or the
/// focused application. Trusted capture cannot be intercepted by apps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputRouter {
    focused_application: u32,
    trusted_credential_active: bool,
    shortcuts: ShortcutTable,
}

impl InputRouter {
    pub const fn new(focused_application: u32, shortcuts: ShortcutTable) -> Self {
        Self {
            focused_application,
            trusted_credential_active: false,
            shortcuts,
        }
    }

    pub fn defaults(focused_application: u32) -> Self {
        Self::new(focused_application, ShortcutTable::defaults())
    }

    pub const fn focused_application(&self) -> u32 {
        self.focused_application
    }

    pub fn set_focused_application(&mut self, application: u32) {
        self.focused_application = application;
    }

    pub const fn trusted_credential_active(&self) -> bool {
        self.trusted_credential_active
    }

    /// Enters trusted credential input mode. Only the trusted prompt receives
    /// keyboard events until this ends.
    pub fn begin_trusted_credential_input(&mut self) {
        self.trusted_credential_active = true;
    }

    pub fn end_trusted_credential_input(&mut self) {
        self.trusted_credential_active = false;
    }

    pub fn route(&self, event: UiEvent) -> RoutedInput {
        if self.trusted_credential_active {
            return RoutedInput {
                target: InputTarget::TrustedCredential,
                event,
                application_handlers_blocked: true,
            };
        }

        if let UiEvent::Key { key, modifiers } = event
            && let Some(action) = self.shortcuts.lookup(key, modifiers)
        {
            return RoutedInput {
                target: InputTarget::System(action),
                event,
                application_handlers_blocked: true,
            };
        }

        let target = if self.focused_application == 0 {
            InputTarget::None
        } else {
            InputTarget::Application(self.focused_application)
        };
        RoutedInput {
            target,
            event,
            application_handlers_blocked: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key_event(key: Key, modifiers: Modifiers) -> UiEvent {
        UiEvent::Key { key, modifiers }
    }

    #[test]
    fn default_shortcuts_resolve_system_actions() {
        let router = InputRouter::defaults(7);
        let routed = router.route(key_event(Key::Letter(19), Modifiers::ctrl_alt()));
        assert_eq!(
            routed.target,
            InputTarget::System(ShortcutAction::OpenTerminal)
        );
        assert!(routed.application_handlers_blocked);
        assert!(!routed.application_receives());

        let settings = router.route(key_event(Key::Letter(18), Modifiers::ctrl_alt()));
        assert_eq!(
            settings.target,
            InputTarget::System(ShortcutAction::OpenSettings)
        );
        let layout = router.route(key_event(Key::Letter(10), Modifiers::ctrl_alt()));
        assert_eq!(
            layout.target,
            InputTarget::System(ShortcutAction::SwitchKeyboardLayout)
        );
    }

    #[test]
    fn system_shortcuts_win_over_the_focused_application() {
        let router = InputRouter::defaults(42);
        let routed = router.route(key_event(Key::Letter(19), Modifiers::ctrl_alt()));
        assert_eq!(
            routed.target,
            InputTarget::System(ShortcutAction::OpenTerminal)
        );
        let ordinary = router.route(key_event(Key::Letter(19), Modifiers::none()));
        assert_eq!(ordinary.target, InputTarget::Application(42));
        assert!(ordinary.application_receives());
    }

    #[test]
    fn trusted_credential_input_is_never_delivered_to_an_application() {
        let mut router = InputRouter::defaults(9);
        router.begin_trusted_credential_input();
        let events = [
            key_event(Key::Letter(0), Modifiers::none()),
            key_event(Key::Enter, Modifiers::none()),
            key_event(Key::Letter(19), Modifiers::ctrl_alt()),
            UiEvent::PointerDown {
                button: PointerButton::Primary,
                position: Point::new(10, 20),
            },
        ];
        for event in events {
            let routed = router.route(event);
            assert_eq!(routed.target, InputTarget::TrustedCredential);
            assert!(routed.application_handlers_blocked);
            assert!(!routed.application_receives());
        }
        router.end_trusted_credential_input();
        let routed = router.route(key_event(Key::Letter(0), Modifiers::none()));
        assert_eq!(routed.target, InputTarget::Application(9));
    }

    #[test]
    fn no_focused_application_routes_non_system_input_to_none() {
        let router = InputRouter::defaults(0);
        let routed = router.route(key_event(Key::Letter(4), Modifiers::none()));
        assert_eq!(routed.target, InputTarget::None);
        assert!(!routed.application_receives());
        let shortcut = router.route(key_event(Key::Letter(11), Modifiers::ctrl_alt()));
        assert_eq!(
            shortcut.target,
            InputTarget::System(ShortcutAction::LockSession)
        );
    }

    #[test]
    fn shortcut_table_rejects_duplicates_and_capacity_overflow() {
        let mut table = ShortcutTable::empty();
        let binding = ShortcutBinding {
            key: Key::Function(2),
            modifiers: Modifiers::ctrl(),
            action: ShortcutAction::OpenDiagnostics,
        };
        assert_eq!(table.push(binding), Ok(()));
        assert_eq!(table.push(binding), Err(crate::UiError::InvalidArgument));
        for index in 0..15u8 {
            let extra = ShortcutBinding {
                key: Key::Function(index),
                modifiers: Modifiers::alt(),
                action: ShortcutAction::OpenSettings,
            };
            let result = table.push(extra);
            if table.len() < 16 || result == Err(crate::UiError::InvalidArgument) {
                continue;
            }
        }
        while table.len() < 16 {
            let binding = ShortcutBinding {
                key: Key::Function((table.len() + 1) as u8),
                modifiers: Modifiers::ctrl_shift(),
                action: ShortcutAction::LockSession,
            };
            table.push(binding).unwrap();
        }
        let overflow = ShortcutBinding {
            key: Key::Function(12),
            modifiers: Modifiers::ctrl_shift(),
            action: ShortcutAction::LockSession,
        };
        assert_eq!(table.push(overflow), Err(crate::UiError::Capacity));
    }

    #[test]
    fn modifier_matching_is_exact() {
        let table = ShortcutTable::defaults();
        assert_eq!(
            table.lookup(Key::Letter(19), Modifiers::ctrl_alt()),
            Some(ShortcutAction::OpenTerminal)
        );
        assert_eq!(table.lookup(Key::Letter(19), Modifiers::ctrl()), None);
        let mut caps = Modifiers::ctrl_alt();
        caps.caps_lock = true;
        assert_eq!(
            table.lookup(Key::Letter(19), caps),
            Some(ShortcutAction::OpenTerminal)
        );
    }
}
