//! Bounded retry policy for startup storage discovery.
//!
//! `find_writable_volume` in the ring-3 service manager wraps storage volume
//! discovery in this state machine so a transient busy, state or timeout
//! answer from the storage service during concurrent startup does not hide
//! writable storage for the rest of the boot. The policy is pure and
//! host-tested: it owns the retry limit, the wall-clock window, the no-clock
//! fallback limit and the number of scheduler yields between attempts.

#![allow(clippy::module_name_repetitions)]

/// Maximum number of retries after the first transient failure. The total
/// number of discovery attempts is one plus this value.
pub const MAX_DISCOVERY_RETRIES: u32 = 64;
/// Wall-clock window for transient retries, in milliseconds.
pub const DISCOVERY_RETRY_WINDOW_MS: u64 = 15_000;
/// Retry limit when no monotonic uptime reading is available.
pub const CLOCKLESS_DISCOVERY_RETRIES: u32 = 16;
/// Scheduler yields between two discovery attempts.
pub const DISCOVERY_YIELD_STRIDES: u32 = 64;

/// Decision for one failed discovery attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscoveryDecision {
    /// Retry after yielding; the retry count has been incremented.
    Retry,
    /// Stop retrying: the retry count or time window is exhausted.
    GiveUp,
    /// The failure is not transient; stop immediately.
    Stop,
}

/// Bounded retry state for `storage_volumes`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiscoveryRetry {
    retries: u32,
    started_at_ms: Option<u64>,
}

impl DiscoveryRetry {
    /// Creates a new retry state. `started_at_ms` is the uptime read before
    /// the first attempt, or `None` when the uptime clock is unavailable.
    pub const fn new(started_at_ms: Option<u64>) -> Self {
        Self {
            retries: 0,
            started_at_ms,
        }
    }

    /// Number of retries already granted.
    pub const fn retries(&self) -> u32 {
        self.retries
    }

    /// Classifies one failure and returns whether to retry.
    ///
    /// `transient` must be true only for `STATUS_BUSY`, `STATUS_STATE` and
    /// `STATUS_TIMEOUT`. A non-transient failure returns
    /// [`DiscoveryDecision::Stop`] immediately and never consumes retry
    /// budget. A transient failure returns [`DiscoveryDecision::Retry`] while
    /// fewer than [`MAX_DISCOVERY_RETRIES`] retries were granted and the
    /// elapsed time at `now_ms` is below [`DISCOVERY_RETRY_WINDOW_MS`].
    /// Without a usable clock pair the limit is
    /// [`CLOCKLESS_DISCOVERY_RETRIES`] retries. When the bound is reached the
    /// decision is [`DiscoveryDecision::GiveUp`] and the retry count does not
    /// grow further.
    pub fn on_failure(&mut self, transient: bool, now_ms: Option<u64>) -> DiscoveryDecision {
        if !transient {
            return DiscoveryDecision::Stop;
        }
        if self.retries >= MAX_DISCOVERY_RETRIES {
            return DiscoveryDecision::GiveUp;
        }
        let expired = match (self.started_at_ms, now_ms) {
            (Some(start), Some(now)) => now.saturating_sub(start) >= DISCOVERY_RETRY_WINDOW_MS,
            _ => self.retries >= CLOCKLESS_DISCOVERY_RETRIES,
        };
        if expired {
            return DiscoveryDecision::GiveUp;
        }
        self.retries += 1;
        DiscoveryDecision::Retry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_failures_retry_exactly_sixty_four_times_then_give_up() {
        let mut retry = DiscoveryRetry::new(Some(1_000));
        for attempt in 1..=MAX_DISCOVERY_RETRIES {
            assert_eq!(
                retry.on_failure(true, Some(1_000)),
                DiscoveryDecision::Retry,
                "attempt {attempt} must retry"
            );
            assert_eq!(retry.retries(), attempt);
        }
        assert_eq!(
            retry.on_failure(true, Some(1_000)),
            DiscoveryDecision::GiveUp
        );
        assert_eq!(retry.retries(), MAX_DISCOVERY_RETRIES);
        // Repeated failures stay exhausted and never grant another retry.
        assert_eq!(
            retry.on_failure(true, Some(1_000)),
            DiscoveryDecision::GiveUp
        );
        assert_eq!(retry.retries(), MAX_DISCOVERY_RETRIES);
    }

    #[test]
    fn retry_window_ends_at_fifteen_seconds() {
        let mut retry = DiscoveryRetry::new(Some(5_000));
        assert_eq!(
            retry.on_failure(true, Some(5_000 + DISCOVERY_RETRY_WINDOW_MS - 1)),
            DiscoveryDecision::Retry
        );
        assert_eq!(retry.retries(), 1);
        assert_eq!(
            retry.on_failure(true, Some(5_000 + DISCOVERY_RETRY_WINDOW_MS)),
            DiscoveryDecision::GiveUp
        );
        assert_eq!(retry.retries(), 1);

        // A window that is already exhausted before the first failure does
        // not grant any retry.
        let mut expired = DiscoveryRetry::new(Some(100));
        assert_eq!(
            expired.on_failure(true, Some(100 + DISCOVERY_RETRY_WINDOW_MS + 1)),
            DiscoveryDecision::GiveUp
        );
        assert_eq!(expired.retries(), 0);
    }

    #[test]
    fn clock_going_backwards_does_not_expire_the_window() {
        let mut retry = DiscoveryRetry::new(Some(20_000));
        assert_eq!(
            retry.on_failure(true, Some(19_000)),
            DiscoveryDecision::Retry
        );
        assert_eq!(retry.retries(), 1);
    }

    #[test]
    fn missing_clock_falls_back_to_sixteen_retries() {
        for started in [None, Some(1_000)] {
            let mut retry = DiscoveryRetry::new(started);
            for attempt in 1..=CLOCKLESS_DISCOVERY_RETRIES {
                assert_eq!(
                    retry.on_failure(true, None),
                    DiscoveryDecision::Retry,
                    "attempt {attempt} must retry"
                );
                assert_eq!(retry.retries(), attempt);
            }
            assert_eq!(retry.on_failure(true, None), DiscoveryDecision::GiveUp);
            assert_eq!(retry.retries(), CLOCKLESS_DISCOVERY_RETRIES);
        }
        // A start reading without a current reading is also clockless.
        let mut retry = DiscoveryRetry::new(Some(1_000));
        for _ in 0..CLOCKLESS_DISCOVERY_RETRIES {
            assert_eq!(retry.on_failure(true, None), DiscoveryDecision::Retry);
        }
        assert_eq!(retry.on_failure(true, None), DiscoveryDecision::GiveUp);
    }

    #[test]
    fn non_transient_failure_stops_immediately_without_consuming_budget() {
        let mut retry = DiscoveryRetry::new(Some(1_000));
        assert_eq!(
            retry.on_failure(false, Some(1_000)),
            DiscoveryDecision::Stop
        );
        assert_eq!(retry.retries(), 0);
        assert_eq!(
            retry.on_failure(true, Some(1_000)),
            DiscoveryDecision::Retry
        );
        assert_eq!(retry.retries(), 1);
        assert_eq!(
            retry.on_failure(false, Some(1_000)),
            DiscoveryDecision::Stop
        );
        assert_eq!(retry.retries(), 1);
    }
}
