//! Optional startup sound gating. The chime never blocks startup and always
//! has a visual cue.

/// Canonical startup chime asset path on every ISO and installed system.
pub const STARTUP_CHIME_PATH: &str = "/assets/audio/startup/startup-chime.wav";
pub const STARTUP_CHIME_VOLUME_PERCENT: u8 = 40;
pub const STARTUP_CHIME_DURATION_MS: u16 = 10_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChimePolicy {
    enabled: bool,
    audio_ready: bool,
    volume_percent: u8,
}

impl Default for ChimePolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl ChimePolicy {
    /// Startup sound is off by default.
    pub const fn new() -> Self {
        Self {
            enabled: false,
            audio_ready: false,
            volume_percent: STARTUP_CHIME_VOLUME_PERCENT,
        }
    }

    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub const fn with_audio_ready(mut self, audio_ready: bool) -> Self {
        self.audio_ready = audio_ready;
        self
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_audio_ready(&mut self, audio_ready: bool) {
        self.audio_ready = audio_ready;
    }

    pub fn set_volume_percent(&mut self, percent: u8) {
        self.volume_percent = percent.min(100);
    }

    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    pub const fn audio_ready(&self) -> bool {
        self.audio_ready
    }

    pub const fn volume_percent(&self) -> u8 {
        self.volume_percent
    }

    pub const fn evaluate(&self) -> ChimeDecision {
        let play_audio = self.enabled && self.audio_ready && self.volume_percent > 0;
        ChimeDecision {
            play_audio,
            show_visual_cue: true,
            blocks_startup: false,
            asset_path: STARTUP_CHIME_PATH,
            volume_percent: self.volume_percent,
            duration_ms: STARTUP_CHIME_DURATION_MS,
            caption_key: "startup.chime_cue",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChimeDecision {
    pub play_audio: bool,
    pub show_visual_cue: bool,
    pub blocks_startup: bool,
    pub asset_path: &'static str,
    pub volume_percent: u8,
    pub duration_ms: u16,
    pub caption_key: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_is_off_by_default() {
        let policy = ChimePolicy::new();
        assert!(!policy.enabled());
        assert!(!policy.audio_ready());
        assert_eq!(policy.volume_percent(), 40);
        let decision = policy.evaluate();
        assert!(!decision.play_audio);
        assert!(decision.show_visual_cue);
        assert!(!decision.blocks_startup);
        assert_eq!(decision.volume_percent, 40);
    }

    #[test]
    fn enabled_chime_requires_audio_ready() {
        let policy = ChimePolicy::new().with_enabled(true);
        let decision = policy.evaluate();
        assert!(!decision.play_audio);
        assert!(decision.show_visual_cue);
        assert!(!decision.blocks_startup);

        let ready = ChimePolicy::new().with_enabled(true).with_audio_ready(true);
        let decision = ready.evaluate();
        assert!(decision.play_audio);
        assert!(decision.show_visual_cue);
        assert!(!decision.blocks_startup);
        assert_eq!(
            decision.asset_path,
            "/assets/audio/startup/startup-chime.wav"
        );
        assert_eq!(decision.volume_percent, 40);
        assert_eq!(decision.duration_ms, 10_000);
        assert_eq!(decision.caption_key, "startup.chime_cue");
    }

    #[test]
    fn zero_volume_or_disabled_never_plays_audio() {
        let mut policy = ChimePolicy::new().with_enabled(true).with_audio_ready(true);
        policy.set_volume_percent(0);
        assert!(!policy.evaluate().play_audio);
        policy.set_volume_percent(101);
        assert_eq!(policy.volume_percent(), 100);
        policy.set_enabled(false);
        assert!(!policy.evaluate().play_audio);
    }

    #[test]
    fn chime_decision_always_has_visual_cue_and_never_blocks() {
        for enabled in [false, true] {
            for ready in [false, true] {
                let policy = ChimePolicy::new()
                    .with_enabled(enabled)
                    .with_audio_ready(ready);
                let decision = policy.evaluate();
                assert!(decision.show_visual_cue);
                assert!(!decision.blocks_startup);
            }
        }
    }
}
