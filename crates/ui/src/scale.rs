//! Scaling, motion preferences and sound-cue accessibility helpers.

/// Minimum text scale percentage.
pub const MIN_TEXT_SCALE_PERCENT: u16 = 75;
/// Maximum text scale percentage.
pub const MAX_TEXT_SCALE_PERCENT: u16 = 200;
/// Minimum interface scale percentage.
pub const MIN_INTERFACE_SCALE_PERCENT: u16 = 100;
/// Maximum interface scale percentage.
pub const MAX_INTERFACE_SCALE_PERCENT: u16 = 200;

/// Global reduced-motion preference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MotionPreference {
    Full,
    Reduced,
}

/// Separate text and interface scaling with an optional linked toggle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scaling {
    text_percent: u16,
    interface_percent: u16,
    linked: bool,
}

impl Default for Scaling {
    fn default() -> Self {
        Self::new(100, 100, false)
    }
}

impl Scaling {
    /// Creates a scaling configuration, clamping both values into range.
    /// When `linked` is true, both values are aligned to a common value in
    /// the interface range.
    pub fn new(text_percent: u16, interface_percent: u16, linked: bool) -> Self {
        let text = text_percent.clamp(MIN_TEXT_SCALE_PERCENT, MAX_TEXT_SCALE_PERCENT);
        let interface =
            interface_percent.clamp(MIN_INTERFACE_SCALE_PERCENT, MAX_INTERFACE_SCALE_PERCENT);
        let mut result = Self {
            text_percent: text,
            interface_percent: interface,
            linked,
        };
        if linked {
            result.align_linked();
        }
        result
    }

    pub const fn text_percent(self) -> u16 {
        self.text_percent
    }

    pub const fn interface_percent(self) -> u16 {
        self.interface_percent
    }

    pub const fn is_linked(self) -> bool {
        self.linked
    }

    fn align_linked(&mut self) {
        let common = self
            .text_percent
            .max(self.interface_percent)
            .clamp(MIN_INTERFACE_SCALE_PERCENT, MAX_INTERFACE_SCALE_PERCENT);
        self.text_percent = common;
        self.interface_percent = common;
    }

    /// Sets the text scale. When linked, the interface scale follows.
    pub fn set_text_percent(&mut self, percent: u16) {
        self.text_percent = percent.clamp(MIN_TEXT_SCALE_PERCENT, MAX_TEXT_SCALE_PERCENT);
        if self.linked {
            self.interface_percent = self
                .text_percent
                .clamp(MIN_INTERFACE_SCALE_PERCENT, MAX_INTERFACE_SCALE_PERCENT);
        }
    }

    /// Sets the interface scale. When linked, the text scale follows.
    pub fn set_interface_percent(&mut self, percent: u16) {
        self.interface_percent =
            percent.clamp(MIN_INTERFACE_SCALE_PERCENT, MAX_INTERFACE_SCALE_PERCENT);
        if self.linked {
            self.text_percent = self.interface_percent;
        }
    }

    /// Enables or disables linked scaling. Enabling aligns the two scales.
    pub fn set_linked(&mut self, linked: bool) {
        self.linked = linked;
        if linked {
            self.align_linked();
        }
    }

    /// Scales a text metric using the text scale.
    pub const fn text_metric(self, base: u32) -> u32 {
        scale_metric(base, self.text_percent)
    }

    /// Scales an interface metric using the interface scale.
    pub const fn interface_metric(self, base: u32) -> u32 {
        scale_metric(base, self.interface_percent)
    }
}

/// Scales a non-negative metric by an integer percentage, rounded half up.
///
/// Percentages above 1000 are clamped to 1000 to keep arithmetic bounded.
pub const fn scale_metric(base: u32, percent: u16) -> u32 {
    let bounded = if percent > 1000 { 1000 } else { percent } as u64;
    let scaled = (base as u64).saturating_mul(bounded).saturating_add(50) / 100;
    if scaled > u32::MAX as u64 {
        u32::MAX
    } else {
        scaled as u32
    }
}

/// Returns an animation duration in milliseconds. Reduced motion uses zero so
/// the UI transitions instantly and keeps the static state.
pub const fn motion_duration_ms(base_ms: u32, preference: MotionPreference) -> u32 {
    match preference {
        MotionPreference::Full => base_ms,
        MotionPreference::Reduced => 0,
    }
}

pub const fn should_animate(preference: MotionPreference) -> bool {
    matches!(preference, MotionPreference::Full)
}

/// Kinds of system sound that always have a visual equivalent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SoundCueKind {
    StartupChime,
    Alert,
    RecordingStarted,
    TestTone,
}

/// A captioned visual cue paired with a sound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisualCue {
    pub message_key: &'static str,
    pub persistent_until_dismissed: bool,
    pub importance: CueImportance,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CueImportance {
    Info,
    Warning,
    Error,
}

/// Returns the visual cue that accompanies a sound event.
pub const fn visual_cue(kind: SoundCueKind) -> VisualCue {
    match kind {
        SoundCueKind::StartupChime => VisualCue {
            message_key: "startup.chime_cue",
            persistent_until_dismissed: false,
            importance: CueImportance::Info,
        },
        SoundCueKind::Alert => VisualCue {
            message_key: "cue.alert",
            persistent_until_dismissed: true,
            importance: CueImportance::Warning,
        },
        SoundCueKind::RecordingStarted => VisualCue {
            message_key: "cue.recording",
            persistent_until_dismissed: true,
            importance: CueImportance::Info,
        },
        SoundCueKind::TestTone => VisualCue {
            message_key: "cue.test_tone",
            persistent_until_dismissed: false,
            importance: CueImportance::Info,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_ranges_are_clamped() {
        let low = Scaling::new(10, 20, false);
        assert_eq!(low.text_percent(), MIN_TEXT_SCALE_PERCENT);
        assert_eq!(low.interface_percent(), MIN_INTERFACE_SCALE_PERCENT);
        let high = Scaling::new(500, 500, false);
        assert_eq!(high.text_percent(), MAX_TEXT_SCALE_PERCENT);
        assert_eq!(high.interface_percent(), MAX_INTERFACE_SCALE_PERCENT);
    }

    #[test]
    fn separate_scales_change_independently_when_unlinked() {
        let mut s = Scaling::default();
        s.set_text_percent(175);
        s.set_interface_percent(150);
        assert_eq!(s.text_percent(), 175);
        assert_eq!(s.interface_percent(), 150);
        assert_eq!(s.text_metric(16), 28);
        assert_eq!(s.interface_metric(40), 60);
    }

    #[test]
    fn linked_scale_updates_both_values_and_clamps_text_to_interface_range() {
        let mut s = Scaling::new(75, 100, true);
        assert_eq!(s.text_percent(), 100);
        assert_eq!(s.interface_percent(), 100);
        s.set_text_percent(150);
        assert_eq!(s.text_percent(), 150);
        assert_eq!(s.interface_percent(), 150);
        s.set_interface_percent(200);
        assert_eq!(s.text_percent(), 200);
        s.set_linked(false);
        s.set_interface_percent(120);
        assert_eq!(s.text_percent(), 200);
        assert_eq!(s.interface_percent(), 120);
        s.set_linked(true);
        assert_eq!(s.text_percent(), 200);
        assert_eq!(s.interface_percent(), 200);
    }

    #[test]
    fn metric_scaling_rounds_and_saturates() {
        assert_eq!(scale_metric(16, 75), 12);
        assert_eq!(scale_metric(15, 50), 8);
        assert_eq!(scale_metric(u32::MAX, 200), u32::MAX);
        assert_eq!(scale_metric(10, 5000), 100);
    }

    #[test]
    fn reduced_motion_uses_zero_duration() {
        assert_eq!(motion_duration_ms(180, MotionPreference::Full), 180);
        assert_eq!(motion_duration_ms(180, MotionPreference::Reduced), 0);
        assert!(should_animate(MotionPreference::Full));
        assert!(!should_animate(MotionPreference::Reduced));
    }

    #[test]
    fn every_sound_has_a_visual_cue() {
        for kind in [
            SoundCueKind::StartupChime,
            SoundCueKind::Alert,
            SoundCueKind::RecordingStarted,
            SoundCueKind::TestTone,
        ] {
            let cue = visual_cue(kind);
            assert!(!cue.message_key.is_empty());
        }
        let alert = visual_cue(SoundCueKind::Alert);
        assert!(alert.persistent_until_dismissed);
        assert_eq!(alert.importance, CueImportance::Warning);
    }
}
