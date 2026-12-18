//! Service lifecycle, health and bounded restart policy.

use crate::ids::ServiceId;
use crate::{
    ATTEMPT_TIMEOUT_MS, MAX_ATTEMPTS_PER_START, MAX_RESTARTS, RESTART_BACKOFF_MS,
    SLOW_START_WARNING_MS, STABLE_RUN_MS, ServiceError,
};

/// Managed service lifecycle state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleState {
    Stopped,
    Starting,
    Ready,
    Failed,
    Stopping,
    Backoff,
}

impl LifecycleState {
    /// Returns the stable lowercase status name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Stopping => "stopping",
            Self::Backoff => "backoff",
        }
    }
}

/// Service health reported by readiness probes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HealthState {
    Unknown,
    Healthy,
    Unhealthy,
    TimedOut,
}

impl HealthState {
    /// Returns the stable lowercase health name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Healthy => "healthy",
            Self::Unhealthy => "unhealthy",
            Self::TimedOut => "timed-out",
        }
    }
}

/// Why a service left the Ready or Starting path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureReason {
    TimedOut,
    Crashed,
    StartFailed,
    Stopped,
}

/// Result of a failed start attempt or a crash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttemptOutcome {
    /// A second start attempt is allowed within this start cycle.
    RetryStarted,
    /// A bounded backoff has started before an automatic restart.
    BackoffScheduled,
    /// All retries and restarts are exhausted.
    Failed,
}

/// Result of one timing update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TickOutcome {
    None,
    RetryStarted,
    BackoffScheduled,
    BackoffElapsed,
    StableRunReset,
    Failed,
}

/// Per-service lifecycle record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceRuntime {
    id: ServiceId,
    state: LifecycleState,
    health: HealthState,
    ready: bool,
    attempt: u8,
    restarts: u8,
    attempt_started_ms: Option<u64>,
    ready_since_ms: Option<u64>,
    backoff_until_ms: Option<u64>,
    failure_reason: Option<FailureReason>,
}

impl ServiceRuntime {
    /// Creates a stopped runtime record.
    pub const fn new(id: ServiceId) -> Self {
        Self {
            id,
            state: LifecycleState::Stopped,
            health: HealthState::Unknown,
            ready: false,
            attempt: 0,
            restarts: 0,
            attempt_started_ms: None,
            ready_since_ms: None,
            backoff_until_ms: None,
            failure_reason: None,
        }
    }

    pub const fn id(&self) -> ServiceId {
        self.id
    }

    pub const fn state(&self) -> LifecycleState {
        self.state
    }

    pub const fn health(&self) -> HealthState {
        self.health
    }

    pub const fn is_ready(&self) -> bool {
        self.ready
    }

    pub const fn restarts(&self) -> u8 {
        self.restarts
    }

    pub const fn attempt(&self) -> u8 {
        self.attempt
    }

    pub const fn failure_reason(&self) -> Option<FailureReason> {
        self.failure_reason
    }

    pub const fn backoff_until_ms(&self) -> Option<u64> {
        self.backoff_until_ms
    }

    /// Returns true when the service can serve requests.
    pub const fn can_serve(&self) -> bool {
        matches!(self.state, LifecycleState::Ready)
            && self.ready
            && matches!(self.health, HealthState::Healthy)
    }

    /// Starts a stopped, failed or elapsed-backoff service.
    pub fn begin_start(&mut self, now: u64) -> Result<(), ServiceError> {
        match self.state {
            LifecycleState::Stopped | LifecycleState::Failed => {
                if self.state == LifecycleState::Failed {
                    self.restarts = 0;
                }
            }
            LifecycleState::Backoff => {
                if self.backoff_until_ms.is_none_or(|until| now < until) {
                    return Err(ServiceError::InvalidState);
                }
            }
            LifecycleState::Starting | LifecycleState::Ready | LifecycleState::Stopping => {
                return Err(ServiceError::AlreadyActive);
            }
        }

        self.state = LifecycleState::Starting;
        self.health = HealthState::Unknown;
        self.ready = false;
        self.attempt = 1;
        self.attempt_started_ms = Some(now);
        self.ready_since_ms = None;
        self.backoff_until_ms = None;
        self.failure_reason = None;
        Ok(())
    }

    /// Marks a starting service ready and healthy.
    pub fn mark_ready(&mut self, now: u64) -> Result<(), ServiceError> {
        if self.state != LifecycleState::Starting {
            return Err(ServiceError::InvalidState);
        }
        if self.attempt_started_ms.is_none_or(|started| now < started) {
            return Err(ServiceError::InvalidInput);
        }
        self.state = LifecycleState::Ready;
        self.health = HealthState::Healthy;
        self.ready = true;
        self.attempt = 0;
        self.attempt_started_ms = None;
        self.ready_since_ms = Some(now);
        self.backoff_until_ms = None;
        self.failure_reason = None;
        Ok(())
    }

    /// Records a failed start attempt, either scheduling attempt two or the
    /// bounded restart backoff.
    pub fn fail_start_attempt(
        &mut self,
        now: u64,
        reason: FailureReason,
    ) -> Result<AttemptOutcome, ServiceError> {
        if self.state != LifecycleState::Starting {
            return Err(ServiceError::InvalidState);
        }
        if self.attempt == 0 || self.attempt > MAX_ATTEMPTS_PER_START {
            return Err(ServiceError::InvalidState);
        }
        self.failure_reason = Some(reason);
        if self.attempt < MAX_ATTEMPTS_PER_START {
            self.attempt += 1;
            self.attempt_started_ms = Some(now);
            self.health = match reason {
                FailureReason::TimedOut => HealthState::TimedOut,
                _ => HealthState::Unhealthy,
            };
            return Ok(AttemptOutcome::RetryStarted);
        }
        self.schedule_restart(now, reason)
    }

    /// Handles a crash or health failure while the service is Ready.
    pub fn on_crash(&mut self, now: u64) -> Result<AttemptOutcome, ServiceError> {
        if self.state != LifecycleState::Ready {
            return Err(ServiceError::InvalidState);
        }
        let started = self.ready_since_ms.ok_or(ServiceError::InvalidState)?;
        if now < started {
            return Err(ServiceError::InvalidInput);
        }
        if now - started >= STABLE_RUN_MS {
            self.restarts = 0;
        }
        self.schedule_restart(now, FailureReason::Crashed)
    }

    /// Advances timers and automatic lifecycle transitions at time `now`.
    pub fn tick(&mut self, now: u64) -> Result<TickOutcome, ServiceError> {
        match self.state {
            LifecycleState::Starting => {
                let started = self.attempt_started_ms.ok_or(ServiceError::InvalidState)?;
                if now < started {
                    return Err(ServiceError::InvalidInput);
                }
                if now - started >= ATTEMPT_TIMEOUT_MS {
                    let outcome = self.fail_start_attempt(now, FailureReason::TimedOut)?;
                    return Ok(match outcome {
                        AttemptOutcome::RetryStarted => TickOutcome::RetryStarted,
                        AttemptOutcome::BackoffScheduled => TickOutcome::BackoffScheduled,
                        AttemptOutcome::Failed => TickOutcome::Failed,
                    });
                }
                Ok(TickOutcome::None)
            }
            LifecycleState::Backoff => {
                let until = self.backoff_until_ms.ok_or(ServiceError::InvalidState)?;
                if now < until {
                    return Ok(TickOutcome::None);
                }
                self.state = LifecycleState::Starting;
                self.health = HealthState::Unknown;
                self.ready = false;
                self.attempt = 1;
                self.attempt_started_ms = Some(now);
                self.ready_since_ms = None;
                self.backoff_until_ms = None;
                Ok(TickOutcome::BackoffElapsed)
            }
            LifecycleState::Ready => {
                if self.restarts > 0
                    && self
                        .ready_since_ms
                        .is_some_and(|started| now.saturating_sub(started) >= STABLE_RUN_MS)
                {
                    self.restarts = 0;
                    return Ok(TickOutcome::StableRunReset);
                }
                Ok(TickOutcome::None)
            }
            LifecycleState::Stopped | LifecycleState::Failed | LifecycleState::Stopping => {
                Ok(TickOutcome::None)
            }
        }
    }

    /// Requests a graceful stop from any non-stopped state.
    pub fn request_stop(&mut self) -> Result<(), ServiceError> {
        match self.state {
            LifecycleState::Stopped => Ok(()),
            LifecycleState::Stopping => Ok(()),
            LifecycleState::Starting
            | LifecycleState::Ready
            | LifecycleState::Backoff
            | LifecycleState::Failed => {
                self.state = LifecycleState::Stopping;
                self.ready = false;
                self.health = HealthState::Unknown;
                self.attempt = 0;
                self.attempt_started_ms = None;
                self.ready_since_ms = None;
                self.backoff_until_ms = None;
                self.failure_reason = Some(FailureReason::Stopped);
                Ok(())
            }
        }
    }

    /// Marks a stopped or starting service failed without scheduling another
    /// start. Used when a required dependency failed so the service cannot be
    /// started, or when a service has exhausted its bounded retry budget.
    pub fn fail_without_start(&mut self, reason: FailureReason) -> Result<(), ServiceError> {
        if matches!(
            self.state,
            LifecycleState::Stopped | LifecycleState::Starting | LifecycleState::Failed
        ) {
            self.state = LifecycleState::Failed;
            self.health = match reason {
                FailureReason::TimedOut => HealthState::TimedOut,
                _ => HealthState::Unhealthy,
            };
            self.ready = false;
            self.attempt = 0;
            self.attempt_started_ms = None;
            self.ready_since_ms = None;
            self.backoff_until_ms = None;
            self.failure_reason = Some(reason);
            Ok(())
        } else {
            Err(ServiceError::InvalidState)
        }
    }

    /// Completes a graceful stop.
    pub fn mark_stopped(&mut self) -> Result<(), ServiceError> {
        if self.state != LifecycleState::Stopping {
            return Err(ServiceError::InvalidState);
        }
        self.state = LifecycleState::Stopped;
        self.health = HealthState::Unknown;
        self.ready = false;
        self.attempt = 0;
        self.restarts = 0;
        self.attempt_started_ms = None;
        self.ready_since_ms = None;
        self.backoff_until_ms = None;
        self.failure_reason = Some(FailureReason::Stopped);
        Ok(())
    }

    fn schedule_restart(
        &mut self,
        now: u64,
        reason: FailureReason,
    ) -> Result<AttemptOutcome, ServiceError> {
        if self.restarts >= MAX_RESTARTS {
            self.state = LifecycleState::Failed;
            self.health = HealthState::Unhealthy;
            self.ready = false;
            self.attempt = 0;
            self.attempt_started_ms = None;
            self.ready_since_ms = None;
            self.backoff_until_ms = None;
            self.failure_reason = Some(reason);
            return Ok(AttemptOutcome::Failed);
        }
        let delay = RESTART_BACKOFF_MS
            .get(self.restarts as usize)
            .copied()
            .ok_or(ServiceError::InvalidState)?;
        let until = now.checked_add(delay).ok_or(ServiceError::InvalidInput)?;
        self.restarts += 1;
        self.state = LifecycleState::Backoff;
        self.health = HealthState::Unhealthy;
        self.ready = false;
        self.attempt = 0;
        self.attempt_started_ms = None;
        self.ready_since_ms = None;
        self.backoff_until_ms = Some(until);
        self.failure_reason = Some(reason);
        Ok(AttemptOutcome::BackoffScheduled)
    }
}

/// Returns true when an overall startup duration crosses the warning limit.
pub const fn startup_warning(elapsed_ms: u64) -> bool {
    elapsed_ms >= SLOW_START_WARNING_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> ServiceRuntime {
        ServiceRuntime::new(ServiceId::parse("org.nova.example").unwrap())
    }

    #[test]
    fn start_ready_and_serve_path() {
        let mut service = runtime();
        assert_eq!(service.state(), LifecycleState::Stopped);
        service.begin_start(100).unwrap();
        assert_eq!(service.state(), LifecycleState::Starting);
        assert!(!service.can_serve());
        service.mark_ready(150).unwrap();
        assert_eq!(service.state(), LifecycleState::Ready);
        assert!(service.can_serve());
        assert_eq!(service.begin_start(200), Err(ServiceError::AlreadyActive));
    }

    #[test]
    fn two_attempt_timeouts_then_backoff_one_second() {
        let mut service = runtime();
        service.begin_start(0).unwrap();
        assert_eq!(service.tick(9_999), Ok(TickOutcome::None));
        assert_eq!(service.tick(10_000), Ok(TickOutcome::RetryStarted));
        assert_eq!(service.attempt(), 2);
        assert_eq!(service.health(), HealthState::TimedOut);
        assert_eq!(service.tick(19_999), Ok(TickOutcome::None));
        assert_eq!(service.tick(20_000), Ok(TickOutcome::BackoffScheduled));
        assert_eq!(service.state(), LifecycleState::Backoff);
        assert_eq!(service.restarts(), 1);
        assert_eq!(service.backoff_until_ms(), Some(21_000));
        assert_eq!(service.tick(20_999), Ok(TickOutcome::None));
        assert_eq!(service.tick(21_000), Ok(TickOutcome::BackoffElapsed));
        assert_eq!(service.state(), LifecycleState::Starting);
        assert_eq!(service.attempt(), 1);
    }

    #[test]
    fn three_bounded_backoffs_then_failed() {
        let mut service = runtime();
        let expected_delays = [1_000u64, 2_000, 4_000];
        let mut now = 0u64;
        service.begin_start(now).unwrap();
        for (index, delay) in expected_delays.iter().enumerate() {
            assert_eq!(
                service.fail_start_attempt(now + 100, FailureReason::StartFailed),
                Ok(AttemptOutcome::RetryStarted)
            );
            assert_eq!(
                service.fail_start_attempt(now + 200, FailureReason::StartFailed),
                Ok(AttemptOutcome::BackoffScheduled)
            );
            assert_eq!(service.restarts(), (index + 1) as u8);
            assert_eq!(service.backoff_until_ms(), Some(now + 200 + *delay));
            now += 200 + *delay;
            assert_eq!(service.tick(now), Ok(TickOutcome::BackoffElapsed));
        }
        assert_eq!(
            service.fail_start_attempt(now + 100, FailureReason::TimedOut),
            Ok(AttemptOutcome::RetryStarted)
        );
        assert_eq!(
            service.fail_start_attempt(now + 200, FailureReason::TimedOut),
            Ok(AttemptOutcome::Failed)
        );
        assert_eq!(service.state(), LifecycleState::Failed);
        assert!(!service.can_serve());
        assert_eq!(service.tick(now + 100_000), Ok(TickOutcome::None));
    }

    #[test]
    fn stable_run_resets_restart_counter() {
        let mut service = runtime();
        service.begin_start(0).unwrap();
        service
            .fail_start_attempt(10, FailureReason::StartFailed)
            .unwrap();
        service
            .fail_start_attempt(20, FailureReason::StartFailed)
            .unwrap();
        assert_eq!(service.restarts(), 1);
        service.tick(1_020).unwrap();
        service.mark_ready(2_000).unwrap();
        assert_eq!(
            service.tick(2_000 + STABLE_RUN_MS - 1),
            Ok(TickOutcome::None)
        );
        assert_eq!(
            service.tick(2_000 + STABLE_RUN_MS),
            Ok(TickOutcome::StableRunReset)
        );
        assert_eq!(service.restarts(), 0);
        assert_eq!(
            service.on_crash(40_000),
            Ok(AttemptOutcome::BackoffScheduled)
        );
        assert_eq!(service.backoff_until_ms(), Some(41_000));

        let mut direct = runtime();
        direct.begin_start(0).unwrap();
        direct.mark_ready(100).unwrap();
        assert_eq!(direct.on_crash(50), Err(ServiceError::InvalidInput));
        assert_eq!(
            direct.on_crash(100 + STABLE_RUN_MS),
            Ok(AttemptOutcome::BackoffScheduled)
        );
        assert_eq!(direct.restarts(), 1);
        assert_eq!(direct.backoff_until_ms(), Some(100 + STABLE_RUN_MS + 1_000));
    }

    #[test]
    fn crashes_use_same_backoff_and_fail_bound() {
        let delays = [1_000u64, 2_000, 4_000];
        let mut service = runtime();
        service.begin_start(0).unwrap();
        service.mark_ready(10).unwrap();
        let mut now = 20u64;
        for (index, delay) in delays.iter().enumerate() {
            assert_eq!(service.on_crash(now), Ok(AttemptOutcome::BackoffScheduled));
            assert_eq!(service.restarts(), (index + 1) as u8);
            assert_eq!(service.state(), LifecycleState::Backoff);
            assert_eq!(service.backoff_until_ms(), Some(now + *delay));
            now += *delay;
            assert_eq!(service.tick(now), Ok(TickOutcome::BackoffElapsed));
            service.mark_ready(now + 10).unwrap();
            now += 20;
        }
        assert_eq!(service.on_crash(now), Ok(AttemptOutcome::Failed));
    }

    #[test]
    fn stop_path_is_bounded_and_resets_runtime() {
        let mut service = runtime();
        service.begin_start(0).unwrap();
        service.mark_ready(10).unwrap();
        service.request_stop().unwrap();
        assert_eq!(service.state(), LifecycleState::Stopping);
        assert!(!service.can_serve());
        assert_eq!(service.mark_stopped(), Ok(()));
        assert_eq!(service.state(), LifecycleState::Stopped);
        assert_eq!(service.restarts(), 0);
        assert_eq!(service.mark_stopped(), Err(ServiceError::InvalidState));
        service.request_stop().unwrap();
        assert_eq!(service.state(), LifecycleState::Stopped);
    }

    #[test]
    fn backoff_cannot_be_bypassed_early() {
        let mut service = runtime();
        service.begin_start(0).unwrap();
        service
            .fail_start_attempt(10, FailureReason::StartFailed)
            .unwrap();
        service
            .fail_start_attempt(20, FailureReason::StartFailed)
            .unwrap();
        assert_eq!(service.begin_start(500), Err(ServiceError::InvalidState));
        assert_eq!(service.begin_start(1_020), Ok(()));
    }

    #[test]
    fn invalid_transitions_and_time_order_are_rejected() {
        let mut service = runtime();
        assert_eq!(service.mark_ready(0), Err(ServiceError::InvalidState));
        assert_eq!(service.tick(0), Ok(TickOutcome::None));
        service.begin_start(100).unwrap();
        assert_eq!(service.mark_ready(99), Err(ServiceError::InvalidInput));
        assert_eq!(service.tick(99), Err(ServiceError::InvalidInput));
        assert!(!startup_warning(24_999));
        assert!(startup_warning(25_000));
    }
}
