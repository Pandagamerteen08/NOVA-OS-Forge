//! Application audio grants, recording-indicator policy and startup-chime
//! gating.
//!
//! Playback and capture are separate explicit grants. Capture is denied by
//! default. Every active capture stream is owned by one application and is
//! readable only by that application while its capture grant remains present.
//! Revoking a capture grant immediately blocks reads and removes the
//! application's capture streams.

use crate::mixer::Volume;

/// Maximum number of applications tracked in one grant table.
pub const MAX_AUDIO_APPS: usize = 16;
/// Maximum number of simultaneous capture streams.
pub const MAX_CAPTURE_STREAMS: usize = 8;
/// Required startup-chime level in percent.
pub const STARTUP_CHIME_VOLUME_PERCENT: u8 = 40;

/// One application audio permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioPermission {
    Playback,
    Capture,
}

/// A policy rejection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PolicyError {
    /// The application grant table is full.
    GrantTableFull,
    /// The capture-stream table is full.
    CaptureTableFull,
    /// The application does not hold the required permission.
    PermissionDenied,
    /// The capture stream identifier is zero or already active.
    InvalidStream,
    /// The stream belongs to another application.
    StreamNotOwned,
    /// The stream was not found.
    StreamNotFound,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AppGrant {
    app_id: u32,
    playback: bool,
    capture: bool,
}

impl AppGrant {
    const EMPTY: Self = Self {
        app_id: 0,
        playback: false,
        capture: false,
    };
}

/// Fixed-capacity table of per-application audio grants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioGrantTable {
    entries: [AppGrant; MAX_AUDIO_APPS],
}

impl AudioGrantTable {
    /// Creates an empty table where every permission is denied.
    pub const fn new() -> Self {
        Self {
            entries: [AppGrant::EMPTY; MAX_AUDIO_APPS],
        }
    }

    fn entry_index(&self, app_id: u32) -> Option<usize> {
        self.entries.iter().position(|entry| entry.app_id == app_id)
    }

    fn slot_for(&mut self, app_id: u32) -> Result<usize, PolicyError> {
        if let Some(index) = self.entry_index(app_id) {
            return Ok(index);
        }
        let free = self
            .entries
            .iter()
            .position(|entry| entry.app_id == 0)
            .ok_or(PolicyError::GrantTableFull)?;
        self.entries[free] = AppGrant {
            app_id,
            playback: false,
            capture: false,
        };
        Ok(free)
    }

    /// Grants playback to one application.
    pub fn grant_playback(&mut self, app_id: u32) -> Result<(), PolicyError> {
        if app_id == 0 {
            return Err(PolicyError::PermissionDenied);
        }
        let index = self.slot_for(app_id)?;
        self.entries[index].playback = true;
        Ok(())
    }

    /// Grants capture to one application.
    pub fn grant_capture(&mut self, app_id: u32) -> Result<(), PolicyError> {
        if app_id == 0 {
            return Err(PolicyError::PermissionDenied);
        }
        let index = self.slot_for(app_id)?;
        self.entries[index].capture = true;
        Ok(())
    }

    /// Removes one permission from one application.
    ///
    /// Returns true when an existing grant was removed.
    pub fn revoke(&mut self, app_id: u32, permission: AudioPermission) -> bool {
        let Some(index) = self.entry_index(app_id) else {
            return false;
        };
        let slot = &mut self.entries[index];
        let was_set = match permission {
            AudioPermission::Playback => {
                let value = slot.playback;
                slot.playback = false;
                value
            }
            AudioPermission::Capture => {
                let value = slot.capture;
                slot.capture = false;
                value
            }
        };
        if !slot.playback && !slot.capture {
            *slot = AppGrant::EMPTY;
        }
        was_set
    }

    /// Returns true only when the application holds this permission.
    pub fn allowed(&self, app_id: u32, permission: AudioPermission) -> bool {
        let Some(index) = self.entry_index(app_id) else {
            return false;
        };
        match permission {
            AudioPermission::Playback => self.entries[index].playback,
            AudioPermission::Capture => self.entries[index].capture,
        }
    }

    /// Removes every grant from every application.
    pub fn clear(&mut self) {
        self.entries = [AppGrant::EMPTY; MAX_AUDIO_APPS];
    }
}

impl Default for AudioGrantTable {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CaptureStream {
    stream_id: u32,
    app_id: u32,
}

impl CaptureStream {
    const EMPTY: Self = Self {
        stream_id: 0,
        app_id: 0,
    };
}

/// Tracks active capture streams and the mandatory recording indicator.
///
/// The indicator is visible whenever at least one capture stream is active.
/// No application can hide it. A capture stream is readable only by its owner
/// and only while the owner still holds [`AudioPermission::Capture`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecordingIndicator {
    streams: [CaptureStream; MAX_CAPTURE_STREAMS],
}

impl RecordingIndicator {
    /// Creates an idle indicator with no capture streams.
    pub const fn new() -> Self {
        Self {
            streams: [CaptureStream::EMPTY; MAX_CAPTURE_STREAMS],
        }
    }

    /// Returns true when the visible recording indicator must be shown.
    pub fn is_visible(&self) -> bool {
        self.active_count() > 0
    }

    /// Returns the number of active capture streams.
    pub fn active_count(&self) -> usize {
        self.streams
            .iter()
            .filter(|stream| stream.stream_id != 0)
            .count()
    }

    /// Starts a capture stream for an application that holds a capture grant.
    pub fn start_capture(
        &mut self,
        grants: &AudioGrantTable,
        app_id: u32,
        stream_id: u32,
    ) -> Result<(), PolicyError> {
        if stream_id == 0 {
            return Err(PolicyError::InvalidStream);
        }
        if !grants.allowed(app_id, AudioPermission::Capture) {
            return Err(PolicyError::PermissionDenied);
        }
        if self
            .streams
            .iter()
            .any(|stream| stream.stream_id == stream_id)
        {
            return Err(PolicyError::InvalidStream);
        }
        let free = self
            .streams
            .iter()
            .position(|stream| stream.stream_id == 0)
            .ok_or(PolicyError::CaptureTableFull)?;
        self.streams[free] = CaptureStream { stream_id, app_id };
        Ok(())
    }

    /// Stops one capture stream. Only its owning application may stop it.
    pub fn stop_capture(&mut self, app_id: u32, stream_id: u32) -> Result<(), PolicyError> {
        let Some(index) = self
            .streams
            .iter()
            .position(|stream| stream.stream_id == stream_id)
        else {
            return Err(PolicyError::StreamNotFound);
        };
        if self.streams[index].app_id != app_id {
            return Err(PolicyError::StreamNotOwned);
        }
        self.streams[index] = CaptureStream::EMPTY;
        Ok(())
    }

    /// Returns true when `app_id` may read `stream_id`.
    ///
    /// The stream must exist, belong to the caller, and the caller must still
    /// hold a capture grant. This prevents one application from reading
    /// another application's capture and makes revocation immediate.
    pub fn can_read_capture(&self, grants: &AudioGrantTable, app_id: u32, stream_id: u32) -> bool {
        if !grants.allowed(app_id, AudioPermission::Capture) {
            return false;
        }
        self.streams
            .iter()
            .any(|stream| stream.stream_id == stream_id && stream.app_id == app_id)
    }

    /// Stops all capture streams owned by an application.
    ///
    /// Call this when [`AudioGrantTable::revoke`] removes a capture grant.
    /// Returns the number of streams stopped.
    pub fn revoke_capture(&mut self, app_id: u32) -> usize {
        let mut stopped = 0usize;
        for stream in self.streams.iter_mut() {
            if stream.stream_id != 0 && stream.app_id == app_id {
                *stream = CaptureStream::EMPTY;
                stopped += 1;
            }
        }
        stopped
    }

    /// Removes every active capture stream.
    pub fn clear(&mut self) {
        self.streams = [CaptureStream::EMPTY; MAX_CAPTURE_STREAMS];
    }
}

impl Default for RecordingIndicator {
    fn default() -> Self {
        Self::new()
    }
}

/// Input readiness reported by the audio service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioReadiness {
    /// An output device is initialized and ready.
    Ready,
    /// No usable output is available.
    Unavailable,
}

/// Persisted startup-chime preferences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupChimeSettings {
    /// Chime is disabled by default and requires explicit opt-in.
    pub enabled: bool,
    /// Required playback level. The policy always uses 40 percent.
    pub volume_percent: u8,
}

impl StartupChimeSettings {
    /// Default settings: disabled, 40 percent if later enabled.
    pub const fn default_settings() -> Self {
        Self {
            enabled: false,
            volume_percent: STARTUP_CHIME_VOLUME_PERCENT,
        }
    }

    /// Creates settings with the required 40 percent level.
    pub const fn enabled(enabled: bool) -> Self {
        Self {
            enabled,
            volume_percent: STARTUP_CHIME_VOLUME_PERCENT,
        }
    }
}

impl Default for StartupChimeSettings {
    fn default() -> Self {
        Self::default_settings()
    }
}

/// Reason the startup chime was skipped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChimeSkipReason {
    Disabled,
    AudioUnavailable,
    MasterMuted,
}

/// Startup-chime decision for one boot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupChimeDecision {
    /// True only when enabled, audio ready and not muted.
    pub play_sound: bool,
    /// Effective output level (always 40 percent for an enabled chime).
    pub volume: Volume,
    /// Visual cue is always required, even when audio is skipped.
    pub visual_cue: bool,
    /// True when the decision must never delay startup.
    pub non_blocking: bool,
    pub skip_reason: Option<ChimeSkipReason>,
}

/// Decides whether the startup chime may play.
///
/// The chime never blocks startup and always keeps a visual cue. A missing
/// device, mute or disabled setting skips only the sound.
pub fn plan_startup_chime(
    settings: StartupChimeSettings,
    readiness: AudioReadiness,
    master_muted: bool,
) -> StartupChimeDecision {
    let volume = Volume::from_percent(STARTUP_CHIME_VOLUME_PERCENT).unwrap_or(Volume::ZERO);
    let (play_sound, skip_reason) = if !settings.enabled {
        (false, Some(ChimeSkipReason::Disabled))
    } else if readiness != AudioReadiness::Ready {
        (false, Some(ChimeSkipReason::AudioUnavailable))
    } else if master_muted {
        (false, Some(ChimeSkipReason::MasterMuted))
    } else {
        (true, None)
    };
    StartupChimeDecision {
        play_sound,
        volume,
        visual_cue: true,
        non_blocking: true,
        skip_reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_denied_by_default() {
        let grants = AudioGrantTable::new();
        assert!(!grants.allowed(7, AudioPermission::Playback));
        assert!(!grants.allowed(7, AudioPermission::Capture));
        assert!(!grants.allowed(0, AudioPermission::Playback));
    }

    #[test]
    fn playback_and_capture_are_separate_grants() {
        let mut grants = AudioGrantTable::new();
        grants.grant_playback(10).expect("playback");
        assert!(grants.allowed(10, AudioPermission::Playback));
        assert!(!grants.allowed(10, AudioPermission::Capture));
        grants.grant_capture(10).expect("capture");
        assert!(grants.allowed(10, AudioPermission::Capture));
        assert!(grants.revoke(10, AudioPermission::Playback));
        assert!(!grants.allowed(10, AudioPermission::Playback));
        assert!(grants.allowed(10, AudioPermission::Capture));
        assert!(grants.revoke(10, AudioPermission::Capture));
        assert!(!grants.revoke(10, AudioPermission::Capture));
        assert!(!grants.allowed(10, AudioPermission::Capture));
    }

    #[test]
    fn grants_reject_zero_application_and_respect_capacity() {
        let mut grants = AudioGrantTable::new();
        assert_eq!(grants.grant_playback(0), Err(PolicyError::PermissionDenied));
        assert_eq!(grants.grant_capture(0), Err(PolicyError::PermissionDenied));
        for app_id in 1..=MAX_AUDIO_APPS as u32 {
            grants.grant_playback(app_id).expect("capacity");
        }
        assert_eq!(
            grants.grant_playback(MAX_AUDIO_APPS as u32 + 1),
            Err(PolicyError::GrantTableFull)
        );
        // Existing entries can still receive another permission at capacity.
        grants.grant_capture(3).expect("existing entry");
        grants.clear();
        assert!(!grants.allowed(3, AudioPermission::Playback));
    }

    #[test]
    fn capture_requires_grant_and_stream_visibility() {
        let mut grants = AudioGrantTable::new();
        let mut indicator = RecordingIndicator::new();
        assert_eq!(
            indicator.start_capture(&grants, 1, 1),
            Err(PolicyError::PermissionDenied)
        );
        assert!(!indicator.is_visible());

        grants.grant_playback(1).expect("playback");
        assert_eq!(
            indicator.start_capture(&grants, 1, 1),
            Err(PolicyError::PermissionDenied)
        );

        grants.grant_capture(1).expect("capture");
        indicator.start_capture(&grants, 1, 1).expect("start");
        assert!(indicator.is_visible());
        assert_eq!(indicator.active_count(), 1);
        assert!(indicator.can_read_capture(&grants, 1, 1));
    }

    #[test]
    fn duplicate_zero_and_full_capture_tables_are_rejected() {
        let mut grants = AudioGrantTable::new();
        grants.grant_capture(1).expect("capture");
        grants.grant_capture(2).expect("capture");
        let mut indicator = RecordingIndicator::new();
        assert_eq!(
            indicator.start_capture(&grants, 1, 0),
            Err(PolicyError::InvalidStream)
        );
        indicator.start_capture(&grants, 1, 10).expect("first");
        assert_eq!(
            indicator.start_capture(&grants, 2, 10),
            Err(PolicyError::InvalidStream)
        );
        for stream in 1..MAX_CAPTURE_STREAMS as u32 {
            indicator
                .start_capture(&grants, 1, stream)
                .expect("capacity");
        }
        assert_eq!(
            indicator.start_capture(&grants, 2, 99),
            Err(PolicyError::CaptureTableFull)
        );
    }

    #[test]
    fn app_cannot_read_or_stop_another_apps_capture() {
        let mut grants = AudioGrantTable::new();
        grants.grant_capture(1).expect("capture 1");
        grants.grant_capture(2).expect("capture 2");
        let mut indicator = RecordingIndicator::new();
        indicator.start_capture(&grants, 1, 42).expect("stream");
        assert!(!indicator.can_read_capture(&grants, 2, 42));
        assert_eq!(
            indicator.stop_capture(2, 42),
            Err(PolicyError::StreamNotOwned)
        );
        assert_eq!(
            indicator.stop_capture(1, 99),
            Err(PolicyError::StreamNotFound)
        );
        assert!(indicator.can_read_capture(&grants, 1, 42));
        indicator.stop_capture(1, 42).expect("owner stops");
        assert!(!indicator.is_visible());
        assert!(!indicator.can_read_capture(&grants, 1, 42));
    }

    #[test]
    fn revoking_capture_stops_streams_and_blocks_reads() {
        let mut grants = AudioGrantTable::new();
        grants.grant_capture(5).expect("capture");
        let mut indicator = RecordingIndicator::new();
        indicator.start_capture(&grants, 5, 1).expect("stream 1");
        indicator.start_capture(&grants, 5, 2).expect("stream 2");
        assert!(indicator.can_read_capture(&grants, 5, 1));
        grants.revoke(5, AudioPermission::Capture);
        assert!(!indicator.can_read_capture(&grants, 5, 1));
        let stopped = indicator.revoke_capture(5);
        assert_eq!(stopped, 2);
        assert!(!indicator.is_visible());
        assert_eq!(indicator.active_count(), 0);
    }

    #[test]
    fn startup_chime_is_disabled_by_default() {
        let settings = StartupChimeSettings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.volume_percent, 40);
        let decision = plan_startup_chime(settings, AudioReadiness::Ready, false);
        assert!(!decision.play_sound);
        assert_eq!(decision.skip_reason, Some(ChimeSkipReason::Disabled));
        assert!(decision.visual_cue);
        assert!(decision.non_blocking);
        assert_eq!(decision.volume.percent(), 40);
    }

    #[test]
    fn startup_chime_requires_enabled_ready_and_unmuted() {
        let enabled = StartupChimeSettings::enabled(true);
        let play = plan_startup_chime(enabled, AudioReadiness::Ready, false);
        assert!(play.play_sound);
        assert_eq!(play.skip_reason, None);
        assert_eq!(play.volume.percent(), 40);
        assert!(play.visual_cue);
        assert!(play.non_blocking);

        let unavailable = plan_startup_chime(enabled, AudioReadiness::Unavailable, false);
        assert!(!unavailable.play_sound);
        assert_eq!(
            unavailable.skip_reason,
            Some(ChimeSkipReason::AudioUnavailable)
        );
        assert!(unavailable.visual_cue);
        assert!(unavailable.non_blocking);

        let muted = plan_startup_chime(enabled, AudioReadiness::Ready, true);
        assert!(!muted.play_sound);
        assert_eq!(muted.skip_reason, Some(ChimeSkipReason::MasterMuted));
        assert!(muted.visual_cue);
        assert!(muted.non_blocking);

        let disabled_ready = plan_startup_chime(
            StartupChimeSettings::enabled(false),
            AudioReadiness::Ready,
            false,
        );
        assert!(!disabled_ready.play_sound);
        assert_eq!(disabled_ready.skip_reason, Some(ChimeSkipReason::Disabled));
    }
}
