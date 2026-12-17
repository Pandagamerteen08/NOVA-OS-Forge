//! Startup failure-screen policy.

use nova_ui::StringKey;

use crate::engine::ServiceClass;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureAction {
    Retry,
    Recovery,
    SafeMode,
    Diagnostics,
    Continue,
}

const CRITICAL_ACTIONS: &[FailureAction] = &[
    FailureAction::Retry,
    FailureAction::Recovery,
    FailureAction::SafeMode,
    FailureAction::Diagnostics,
];

const OPTIONAL_ACTIONS: &[FailureAction] = &[
    FailureAction::Continue,
    FailureAction::Retry,
    FailureAction::Diagnostics,
];

/// Returns the localized button key for a failure action.
pub const fn action_label_key(action: FailureAction) -> StringKey {
    match action {
        FailureAction::Retry => StringKey::Retry,
        FailureAction::Recovery => StringKey::Recovery,
        FailureAction::SafeMode => StringKey::SafeMode,
        FailureAction::Diagnostics => StringKey::Diagnostics,
        FailureAction::Continue => StringKey::Continue,
    }
}

/// Returns why an action is blocked, if it is not allowed by the failure
/// screen.
pub const fn blocked_continue_reason(allowed: bool) -> Option<&'static str> {
    if allowed {
        None
    } else {
        Some("A required component failed; Continue is disabled.")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FailureScreen {
    pub failed_component: &'static str,
    pub cause: &'static str,
    pub class: ServiceClass,
    /// Optional failures are warnings; critical failures block Continue.
    pub warning_only: bool,
    allowed: &'static [FailureAction],
}

impl FailureScreen {
    pub const fn for_service(
        failed_component: &'static str,
        cause: &'static str,
        class: ServiceClass,
    ) -> Self {
        let (allowed, warning_only) = match class {
            ServiceClass::Critical => (CRITICAL_ACTIONS, false),
            ServiceClass::Optional => (OPTIONAL_ACTIONS, true),
        };
        Self {
            failed_component,
            cause,
            class,
            warning_only,
            allowed,
        }
    }

    pub const fn allowed_actions(&self) -> &'static [FailureAction] {
        self.allowed
    }

    pub fn allows(&self, action: FailureAction) -> bool {
        self.allowed.contains(&action)
    }

    pub const fn continue_allowed(&self) -> bool {
        !matches!(self.class, ServiceClass::Critical)
    }

    pub const fn continue_blocked_reason(&self) -> Option<&'static str> {
        blocked_continue_reason(self.continue_allowed())
    }

    pub const fn message_key(&self) -> StringKey {
        StringKey::StartupFailed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn critical_failure_blocks_continue_and_offers_recovery_paths() {
        let screen = FailureScreen::for_service(
            "org.nova.storage",
            "filesystem verification failed",
            ServiceClass::Critical,
        );
        assert!(!screen.warning_only);
        assert!(!screen.continue_allowed());
        assert!(!screen.allows(FailureAction::Continue));
        assert!(screen.continue_blocked_reason().is_some());
        for action in [
            FailureAction::Retry,
            FailureAction::Recovery,
            FailureAction::SafeMode,
            FailureAction::Diagnostics,
        ] {
            assert!(screen.allows(action));
        }
        assert_eq!(screen.message_key(), StringKey::StartupFailed);
        assert_eq!(screen.failed_component, "org.nova.storage");
        assert_eq!(screen.cause, "filesystem verification failed");
    }

    #[test]
    fn optional_failure_is_a_warning_and_allows_continue() {
        let screen = FailureScreen::for_service(
            "org.nova.audio",
            "no supported codec",
            ServiceClass::Optional,
        );
        assert!(screen.warning_only);
        assert!(screen.continue_allowed());
        assert!(screen.allows(FailureAction::Continue));
        assert!(screen.allows(FailureAction::Retry));
        assert!(screen.allows(FailureAction::Diagnostics));
        assert!(!screen.allows(FailureAction::Recovery));
        assert!(!screen.allows(FailureAction::SafeMode));
        assert_eq!(screen.continue_blocked_reason(), None);
    }

    #[test]
    fn action_labels_are_localized_keys() {
        assert_eq!(action_label_key(FailureAction::Retry), StringKey::Retry);
        assert_eq!(
            action_label_key(FailureAction::Recovery),
            StringKey::Recovery
        );
        assert_eq!(
            action_label_key(FailureAction::SafeMode),
            StringKey::SafeMode
        );
        assert_eq!(
            action_label_key(FailureAction::Diagnostics),
            StringKey::Diagnostics
        );
        assert_eq!(
            action_label_key(FailureAction::Continue),
            StringKey::Continue
        );
        assert_eq!(blocked_continue_reason(true), None);
        assert!(blocked_continue_reason(false).is_some());
    }
}
