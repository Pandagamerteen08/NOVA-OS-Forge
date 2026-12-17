//! Transactional preview with a fixed automatic revert timeout.

use crate::SetupError;

/// Display and audio previews revert automatically after ten seconds.
pub const PREVIEW_TIMEOUT_MS: u32 = 10_000;

/// Result of polling a preview.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewEvent {
    /// No active preview.
    Idle,
    /// Preview is still active with the pending value.
    Active,
    /// The timeout passed and the original value was restored.
    Reverted,
    /// The pending value was explicitly applied.
    Applied,
}

/// One pending configuration preview.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Preview<T: Copy + Eq> {
    original: T,
    pending: T,
    started_ms: u32,
    deadline_ms: u32,
    active: bool,
}

impl<T: Copy + Eq> Preview<T> {
    /// Creates an inactive preview.
    pub const fn new(original: T) -> Self {
        Self {
            original,
            pending: original,
            started_ms: 0,
            deadline_ms: 0,
            active: false,
        }
    }

    /// Starts a preview of `pending` at `now_ms`. The deadline is ten seconds
    /// later, saturating at `u32::MAX` for very large clocks.
    pub fn start(&mut self, pending: T, now_ms: u32) -> Result<(), SetupError> {
        if self.active {
            return Err(SetupError::InvalidState);
        }
        self.pending = pending;
        self.started_ms = now_ms;
        self.deadline_ms = now_ms.saturating_add(PREVIEW_TIMEOUT_MS);
        self.active = true;
        Ok(())
    }

    /// True while the preview is active.
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Original value to restore on revert.
    pub const fn original(&self) -> T {
        self.original
    }

    /// Pending preview value.
    pub const fn pending(&self) -> T {
        self.pending
    }

    /// Remaining milliseconds before automatic revert, or zero when inactive.
    pub fn remaining_ms(&self, now_ms: u32) -> u32 {
        if !self.active {
            return 0;
        }
        self.deadline_ms.saturating_sub(now_ms)
    }

    /// Polls the preview at `now_ms`. If the deadline elapsed, the pending
    /// value is discarded and the original is restored.
    pub fn poll(&mut self, now_ms: u32) -> PreviewEvent {
        if !self.active {
            return PreviewEvent::Idle;
        }
        if now_ms >= self.deadline_ms {
            self.active = false;
            self.pending = self.original;
            return PreviewEvent::Reverted;
        }
        PreviewEvent::Active
    }

    /// Explicitly accepts the pending value before the deadline.
    pub fn apply(&mut self) -> Result<T, SetupError> {
        if !self.active {
            return Err(SetupError::InvalidState);
        }
        self.original = self.pending;
        self.active = false;
        Ok(self.original)
    }

    /// Explicitly cancels the preview and restores the original value.
    pub fn revert(&mut self) -> Result<T, SetupError> {
        if !self.active {
            return Err(SetupError::InvalidState);
        }
        self.pending = self.original;
        self.active = false;
        Ok(self.original)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_reverts_automatically_after_ten_seconds() {
        let mut preview = Preview::new((800u32, 600u32));
        preview.start((1024, 768), 1000).unwrap();
        assert_eq!(preview.poll(1000), PreviewEvent::Active);
        assert_eq!(preview.remaining_ms(1000), 10_000);
        assert_eq!(preview.poll(10_999), PreviewEvent::Active);
        assert_eq!(preview.poll(11_000), PreviewEvent::Reverted);
        assert!(!preview.is_active());
        assert_eq!(preview.original(), (800, 600));
        assert_eq!(preview.pending(), (800, 600));
        assert_eq!(preview.poll(12_000), PreviewEvent::Idle);
    }

    #[test]
    fn preview_can_be_applied_or_reverted_before_deadline() {
        let mut preview = Preview::new(40u32);
        preview.start(75, 0).unwrap();
        assert_eq!(preview.poll(9999), PreviewEvent::Active);
        assert_eq!(preview.apply().unwrap(), 75);
        assert_eq!(preview.original(), 75);
        assert!(!preview.is_active());
        assert_eq!(preview.apply(), Err(SetupError::InvalidState));

        preview.start(60, 0).unwrap();
        assert_eq!(preview.revert().unwrap(), 75);
        assert_eq!(preview.original(), 75);
        assert!(!preview.is_active());
    }

    #[test]
    fn overlapping_preview_starts_are_rejected() {
        let mut preview = Preview::new(false);
        preview.start(true, 500).unwrap();
        assert_eq!(preview.start(true, 600), Err(SetupError::InvalidState));
    }

    #[test]
    fn deadline_saturates_instead_of_overflowing() {
        let mut preview = Preview::new(0u32);
        preview.start(1, u32::MAX - 10).unwrap();
        assert_eq!(preview.remaining_ms(u32::MAX - 10), 10);
        assert_eq!(preview.poll(u32::MAX), PreviewEvent::Active);
        assert_eq!(preview.remaining_ms(u32::MAX), 0);
        assert_eq!(preview.poll(u32::MAX), PreviewEvent::Reverted);
        assert_eq!(preview.original(), 0);
    }
}
