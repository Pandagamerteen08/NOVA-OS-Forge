//! Persistent boot-attempt marker policy.

/// Boot entries offered by the boot menu after failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootEntry {
    Normal,
    SafeMode,
    Recovery,
    Retry,
    Diagnostic,
}

const NORMAL_ENTRIES: &[BootEntry] = &[BootEntry::Normal];

const ONE_FAILURE_ENTRIES: &[BootEntry] = &[
    BootEntry::SafeMode,
    BootEntry::Recovery,
    BootEntry::Retry,
    BootEntry::Normal,
];

const TWO_FAILURE_ENTRIES: &[BootEntry] = &[
    BootEntry::Recovery,
    BootEntry::SafeMode,
    BootEntry::Normal,
    BootEntry::Retry,
    BootEntry::Diagnostic,
];

/// Result of evaluating the stored boot-attempt count.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootMenu {
    pub default_entry: BootEntry,
    pub entries: &'static [BootEntry],
    pub show_menu: bool,
    pub auto_boot: bool,
    pub normal_selectable: bool,
}

/// Persisted failure counter is capped at two so a corrupt or repeated failure
/// cannot cause a boot loop or counter wrap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BootAttemptPolicy {
    failed_boots: u8,
}

/// Alias for callers that describe the evaluated outcome.
pub type BootDecision = BootMenu;

impl BootAttemptPolicy {
    pub const MAX_RECORDED_FAILURES: u8 = 2;

    pub const fn new() -> Self {
        Self { failed_boots: 0 }
    }

    /// Loads a stored marker value. Values above two are clamped.
    pub const fn from_stored(failed_boots: u8) -> Self {
        Self {
            failed_boots: if failed_boots > Self::MAX_RECORDED_FAILURES {
                Self::MAX_RECORDED_FAILURES
            } else {
                failed_boots
            },
        }
    }

    pub const fn failed_boots(&self) -> u8 {
        self.failed_boots
    }

    /// A healthy boot clears the failure counter.
    pub fn record_healthy_boot(&mut self) {
        self.failed_boots = 0;
    }

    /// Records a failed or interrupted boot, saturating at two.
    pub fn record_failed_boot(&mut self) {
        self.failed_boots = self
            .failed_boots
            .saturating_add(1)
            .min(Self::MAX_RECORDED_FAILURES);
    }

    /// Returns the boot menu policy for the current failure count.
    ///
    /// * 0 failures: quiet auto-boot of Normal.
    /// * 1 failure: menu shown, default Normal, Safe mode/Recovery/Retry offered.
    /// * 2+ failures: menu shown, Recovery default, Normal still selectable.
    pub const fn decision(&self) -> BootMenu {
        if self.failed_boots == 0 {
            BootMenu {
                default_entry: BootEntry::Normal,
                entries: NORMAL_ENTRIES,
                show_menu: false,
                auto_boot: true,
                normal_selectable: true,
            }
        } else if self.failed_boots == 1 {
            BootMenu {
                default_entry: BootEntry::Normal,
                entries: ONE_FAILURE_ENTRIES,
                show_menu: true,
                auto_boot: false,
                normal_selectable: true,
            }
        } else {
            BootMenu {
                default_entry: BootEntry::Recovery,
                entries: TWO_FAILURE_ENTRIES,
                show_menu: true,
                auto_boot: false,
                normal_selectable: true,
            }
        }
    }

    pub const fn offers(&self, entry: BootEntry) -> bool {
        let menu = self.decision();
        let mut index = 0usize;
        while index < menu.entries.len() {
            if matches!(
                (&menu.entries[index], &entry),
                (BootEntry::Normal, BootEntry::Normal)
                    | (BootEntry::SafeMode, BootEntry::SafeMode)
                    | (BootEntry::Recovery, BootEntry::Recovery)
                    | (BootEntry::Retry, BootEntry::Retry)
                    | (BootEntry::Diagnostic, BootEntry::Diagnostic)
            ) {
                return true;
            }
            index += 1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthy_boot_auto_boots_normal() {
        let mut policy = BootAttemptPolicy::new();
        policy.record_failed_boot();
        assert_eq!(policy.failed_boots(), 1);
        policy.record_healthy_boot();
        assert_eq!(policy.failed_boots(), 0);
        let menu = policy.decision();
        assert!(menu.auto_boot);
        assert!(!menu.show_menu);
        assert_eq!(menu.default_entry, BootEntry::Normal);
        assert_eq!(menu.entries, NORMAL_ENTRIES);
    }

    #[test]
    fn one_failure_offers_safe_recovery_and_retry() {
        let mut policy = BootAttemptPolicy::new();
        policy.record_failed_boot();
        let menu = policy.decision();
        assert!(!menu.auto_boot);
        assert!(menu.show_menu);
        assert_eq!(menu.default_entry, BootEntry::Normal);
        assert!(menu.normal_selectable);
        assert!(policy.offers(BootEntry::SafeMode));
        assert!(policy.offers(BootEntry::Recovery));
        assert!(policy.offers(BootEntry::Retry));
        assert!(policy.offers(BootEntry::Normal));
    }

    #[test]
    fn two_failures_make_recovery_default_and_keep_normal_selectable() {
        let mut policy = BootAttemptPolicy::new();
        policy.record_failed_boot();
        policy.record_failed_boot();
        let menu = policy.decision();
        assert!(menu.show_menu);
        assert!(!menu.auto_boot);
        assert_eq!(menu.default_entry, BootEntry::Recovery);
        assert_eq!(menu.entries[0], BootEntry::Recovery);
        assert!(menu.normal_selectable);
        assert!(policy.offers(BootEntry::Normal));
        assert!(policy.offers(BootEntry::SafeMode));
        assert!(policy.offers(BootEntry::Diagnostic));
    }

    #[test]
    fn failure_counter_saturates_and_never_boot_loops() {
        let mut policy = BootAttemptPolicy::new();
        for _ in 0..100 {
            policy.record_failed_boot();
        }
        assert_eq!(policy.failed_boots(), 2);
        let stored = BootAttemptPolicy::from_stored(200);
        assert_eq!(stored.failed_boots(), 2);
        assert_eq!(stored.decision().default_entry, BootEntry::Recovery);
        assert!(!stored.decision().auto_boot);
        assert!(stored.decision().normal_selectable);
        let recovered = BootAttemptPolicy::from_stored(2);
        assert!(recovered.decision().normal_selectable);
    }

    #[test]
    fn diagnostic_is_not_offered_for_a_single_failure() {
        let mut policy = BootAttemptPolicy::new();
        policy.record_failed_boot();
        assert!(!policy.offers(BootEntry::Diagnostic));
        assert!(!policy.decision().auto_boot);
        assert!(policy.decision().show_menu);
    }
}
