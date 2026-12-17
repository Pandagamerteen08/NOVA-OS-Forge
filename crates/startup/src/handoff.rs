//! Startup-to-session handoff policy owned by the supervisor.

use crate::engine::StartupMode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandoffTarget {
    Login,
    FirstRunSetup,
    Installer,
    Recovery,
    NormalSession,
    Halt,
}

/// Inputs supplied by the supervisor and state services. Startup does not
/// discover capabilities or start services on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandoffInput {
    pub mode: StartupMode,
    pub setup_complete: bool,
    pub accounts_exist: bool,
    /// Passwordless single-account entry is allowed only with explicit opt-in.
    pub passwordless_single_account: bool,
    pub critical_failure: bool,
}

impl HandoffInput {
    pub const fn new(mode: StartupMode) -> Self {
        Self {
            mode,
            setup_complete: false,
            accounts_exist: false,
            passwordless_single_account: false,
            critical_failure: false,
        }
    }

    pub const fn with_state(
        mut self,
        setup_complete: bool,
        accounts_exist: bool,
        passwordless_single_account: bool,
    ) -> Self {
        self.setup_complete = setup_complete;
        self.accounts_exist = accounts_exist;
        self.passwordless_single_account = passwordless_single_account;
        self
    }

    pub const fn with_critical_failure(mut self, critical_failure: bool) -> Self {
        self.critical_failure = critical_failure;
        self
    }
}

/// Handoff result. The supervisor owns orchestration; the startup process
/// never receives service-control or session-start authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HandoffDecision {
    pub target: HandoffTarget,
    pub startup_exits: bool,
    pub supervisor_owns_handoff: bool,
    pub startup_can_start_services: bool,
    pub startup_can_start_session: bool,
}

const POLICY: (bool, bool, bool) = (true, false, false);

fn decision(target: HandoffTarget, startup_exits: bool) -> HandoffDecision {
    HandoffDecision {
        target,
        startup_exits,
        supervisor_owns_handoff: POLICY.0,
        startup_can_start_services: POLICY.1,
        startup_can_start_session: POLICY.2,
    }
}

/// Decides the next environment from startup mode, setup state, account state
/// and explicit passwordless opt-in.
pub fn decide_handoff(input: HandoffInput) -> HandoffDecision {
    if input.critical_failure {
        return decision(HandoffTarget::Halt, false);
    }
    match input.mode {
        StartupMode::Installer => decision(HandoffTarget::Installer, true),
        StartupMode::Recovery => decision(HandoffTarget::Recovery, true),
        StartupMode::FirstRun => decision(HandoffTarget::FirstRunSetup, true),
        StartupMode::Normal | StartupMode::Safe | StartupMode::Diagnostic => {
            if !input.setup_complete || !input.accounts_exist {
                decision(HandoffTarget::FirstRunSetup, true)
            } else if input.passwordless_single_account {
                decision(HandoffTarget::NormalSession, true)
            } else {
                decision(HandoffTarget::Login, true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_and_recovery_modes_handoff_to_their_environments() {
        let installer = decide_handoff(HandoffInput::new(StartupMode::Installer));
        assert_eq!(installer.target, HandoffTarget::Installer);
        assert!(installer.startup_exits);
        let recovery = decide_handoff(HandoffInput::new(StartupMode::Recovery));
        assert_eq!(recovery.target, HandoffTarget::Recovery);
        assert!(recovery.startup_exits);
        let first_run = decide_handoff(HandoffInput::new(StartupMode::FirstRun));
        assert_eq!(first_run.target, HandoffTarget::FirstRunSetup);
        assert!(first_run.startup_exits);
    }

    #[test]
    fn incomplete_setup_returns_to_first_run() {
        let decision =
            decide_handoff(HandoffInput::new(StartupMode::Normal).with_state(false, true, true));
        assert_eq!(decision.target, HandoffTarget::FirstRunSetup);
        let no_accounts =
            decide_handoff(HandoffInput::new(StartupMode::Normal).with_state(true, false, true));
        assert_eq!(no_accounts.target, HandoffTarget::FirstRunSetup);
    }

    #[test]
    fn sign_in_is_required_by_default_when_accounts_exist() {
        let decision =
            decide_handoff(HandoffInput::new(StartupMode::Normal).with_state(true, true, false));
        assert_eq!(decision.target, HandoffTarget::Login);
        let safe =
            decide_handoff(HandoffInput::new(StartupMode::Safe).with_state(true, true, false));
        assert_eq!(safe.target, HandoffTarget::Login);
        let diagnostic = decide_handoff(
            HandoffInput::new(StartupMode::Diagnostic).with_state(true, true, false),
        );
        assert_eq!(diagnostic.target, HandoffTarget::Login);
    }

    #[test]
    fn passwordless_single_account_requires_explicit_opt_in() {
        let opt_in =
            decide_handoff(HandoffInput::new(StartupMode::Normal).with_state(true, true, true));
        assert_eq!(opt_in.target, HandoffTarget::NormalSession);
        assert!(opt_in.startup_exits);
    }

    #[test]
    fn critical_failure_halts_handoff_and_keeps_error_screen() {
        let decision = decide_handoff(
            HandoffInput::new(StartupMode::Normal)
                .with_state(true, true, false)
                .with_critical_failure(true),
        );
        assert_eq!(decision.target, HandoffTarget::Halt);
        assert!(!decision.startup_exits);
        assert!(decision.supervisor_owns_handoff);
        assert!(!decision.startup_can_start_services);
        assert!(!decision.startup_can_start_session);
    }

    #[test]
    fn startup_never_gains_orchestration_authority() {
        let modes = [
            StartupMode::Normal,
            StartupMode::Installer,
            StartupMode::FirstRun,
            StartupMode::Recovery,
            StartupMode::Safe,
            StartupMode::Diagnostic,
        ];
        for mode in modes {
            let decision = decide_handoff(HandoffInput::new(mode).with_state(true, true, false));
            assert!(decision.supervisor_owns_handoff);
            assert!(!decision.startup_can_start_services);
            assert!(!decision.startup_can_start_session);
        }
    }
}
