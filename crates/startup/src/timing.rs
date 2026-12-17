//! Startup deadline and slow-start warning timing policy.

use crate::StartupError;

/// First startup screen must appear within this time from handoff.
pub const FIRST_SCREEN_DEADLINE_MS: u64 = 1_000;
/// Usable session target in QEMU.
pub const USABLE_SESSION_TARGET_MS: u64 = 15_000;
/// "Still starting" warning threshold.
pub const STILL_STARTING_WARN_MS: u64 = 25_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeadlineStatus {
    Pending,
    Met,
    Missed,
}

/// Monotonic startup timing record. The clock is supplied by the caller so
/// this policy is fully testable on the host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupTiming {
    handoff_ms: u64,
    first_screen_ms: Option<u64>,
    usable_session_ms: Option<u64>,
}

impl StartupTiming {
    pub const fn new(handoff_ms: u64) -> Self {
        Self {
            handoff_ms,
            first_screen_ms: None,
            usable_session_ms: None,
        }
    }

    pub const fn handoff_ms(&self) -> u64 {
        self.handoff_ms
    }

    pub const fn first_screen_ms(&self) -> Option<u64> {
        self.first_screen_ms
    }

    pub const fn usable_session_ms(&self) -> Option<u64> {
        self.usable_session_ms
    }

    fn validate_now(&self, now_ms: u64) -> Result<u64, StartupError> {
        if now_ms < self.handoff_ms {
            return Err(StartupError::InvalidArgument);
        }
        Ok(now_ms.saturating_sub(self.handoff_ms))
    }

    /// Records the first visible startup frame relative to handoff.
    pub fn record_first_screen(&mut self, now_ms: u64) -> Result<(), StartupError> {
        let elapsed = self.validate_now(now_ms)?;
        if self.first_screen_ms.is_some() {
            return Err(StartupError::InvalidTransition);
        }
        self.first_screen_ms = Some(elapsed);
        Ok(())
    }

    /// Records the point where the session is usable.
    pub fn record_session_ready(&mut self, now_ms: u64) -> Result<(), StartupError> {
        let elapsed = self.validate_now(now_ms)?;
        if self.usable_session_ms.is_some() {
            return Err(StartupError::InvalidTransition);
        }
        self.usable_session_ms = Some(elapsed);
        Ok(())
    }

    pub fn elapsed_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.handoff_ms)
    }

    /// Evaluates the one-second first-screen deadline at `now_ms`.
    pub fn first_screen_status(&self, now_ms: u64) -> DeadlineStatus {
        if let Some(elapsed) = self.first_screen_ms {
            if elapsed <= FIRST_SCREEN_DEADLINE_MS {
                DeadlineStatus::Met
            } else {
                DeadlineStatus::Missed
            }
        } else if self.elapsed_ms(now_ms) > FIRST_SCREEN_DEADLINE_MS {
            DeadlineStatus::Missed
        } else {
            DeadlineStatus::Pending
        }
    }

    /// Evaluates the 15-second usable-session target at `now_ms`.
    pub fn usable_session_status(&self, now_ms: u64) -> DeadlineStatus {
        if let Some(elapsed) = self.usable_session_ms {
            if elapsed <= USABLE_SESSION_TARGET_MS {
                DeadlineStatus::Met
            } else {
                DeadlineStatus::Missed
            }
        } else if self.elapsed_ms(now_ms) > USABLE_SESSION_TARGET_MS {
            DeadlineStatus::Missed
        } else {
            DeadlineStatus::Pending
        }
    }

    /// True after 25 seconds while the session is still not usable. The
    /// warning never triggers an automatic reboot.
    pub fn should_show_slow_warning(&self, now_ms: u64) -> bool {
        self.usable_session_ms.is_none() && self.elapsed_ms(now_ms) >= STILL_STARTING_WARN_MS
    }

    /// Startup policy never auto-reboots on a slow start.
    pub const fn auto_reboot(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_screen_deadline_is_one_second_inclusive() {
        let mut timing = StartupTiming::new(5_000);
        assert_eq!(timing.first_screen_status(5_500), DeadlineStatus::Pending);
        timing.record_first_screen(6_000).unwrap();
        assert_eq!(timing.first_screen_status(6_100), DeadlineStatus::Met);
        assert_eq!(timing.first_screen_ms(), Some(1_000));

        let late = startup_with_first_screen(5_000, 6_001);
        assert_eq!(late.first_screen_status(6_100), DeadlineStatus::Missed);

        let mut missing = StartupTiming::new(1_000);
        assert_eq!(missing.first_screen_status(2_000), DeadlineStatus::Pending);
        assert_eq!(missing.first_screen_status(2_001), DeadlineStatus::Missed);
        assert_eq!(
            missing.record_first_screen(999),
            Err(StartupError::InvalidArgument)
        );
        missing.record_first_screen(2_001).unwrap();
        assert_eq!(
            missing.record_first_screen(2_100),
            Err(StartupError::InvalidTransition)
        );
    }

    fn startup_with_first_screen(handoff: u64, first: u64) -> StartupTiming {
        let mut timing = StartupTiming::new(handoff);
        timing.record_first_screen(first).unwrap();
        timing
    }

    #[test]
    fn usable_session_target_is_fifteen_seconds() {
        let mut timing = StartupTiming::new(100);
        assert_eq!(
            timing.usable_session_status(15_100),
            DeadlineStatus::Pending
        );
        assert_eq!(timing.usable_session_status(15_101), DeadlineStatus::Missed);
        timing.record_session_ready(15_100).unwrap();
        assert_eq!(timing.usable_session_status(20_000), DeadlineStatus::Met);
        assert_eq!(
            timing.record_session_ready(16_000),
            Err(StartupError::InvalidTransition)
        );

        let mut slow = StartupTiming::new(0);
        slow.record_session_ready(15_001).unwrap();
        assert_eq!(slow.usable_session_status(20_000), DeadlineStatus::Missed);
    }

    #[test]
    fn no_slow_warning_before_twenty_five_seconds() {
        let timing = StartupTiming::new(1_000);
        assert!(!timing.should_show_slow_warning(25_999));
        assert!(timing.should_show_slow_warning(26_000));
        assert!(timing.should_show_slow_warning(40_000));
        assert!(!timing.auto_reboot());
    }

    #[test]
    fn slow_warning_does_not_auto_reboot_and_clears_after_ready() {
        let mut timing = StartupTiming::new(0);
        assert!(timing.should_show_slow_warning(STILL_STARTING_WARN_MS));
        assert!(!timing.auto_reboot());
        timing
            .record_session_ready(STILL_STARTING_WARN_MS + 2_000)
            .unwrap();
        assert!(!timing.should_show_slow_warning(STILL_STARTING_WARN_MS + 3_000));
        assert_eq!(timing.elapsed_ms(100), 100);
        assert_eq!(timing.elapsed_ms(0), 0);
    }

    #[test]
    fn warning_text_does_not_trigger_recovery_by_itself() {
        let timing = StartupTiming::new(10);
        assert!(timing.should_show_slow_warning(25_010));
        assert_eq!(timing.first_screen_status(2_000), DeadlineStatus::Missed);
        assert_eq!(timing.usable_session_status(25_000), DeadlineStatus::Missed);
        assert!(!timing.auto_reboot());
    }
}
