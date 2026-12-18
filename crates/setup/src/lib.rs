//! Native NOVA first-run setup policy core.
//!
//! The crate is `no_std`, allocation-free and contains no syscall or storage
//! access. It defines the resumable first-run wizard, privacy defaults,
//! default-app rules, display/audio preview timeouts and the setup-complete
//! marker logic used by the ring-3 setup application.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod preview;
pub mod privacy;
pub mod store;
pub mod wizard;

/// Errors returned by setup policy operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupError {
    /// A supplied value is invalid or empty.
    InvalidArgument,
    /// A bounded text buffer is too small.
    TooSmall,
    /// The current step requires an earlier step or confirmation first.
    StepIncomplete,
    /// The requested transition is not valid in the current state.
    InvalidState,
    /// Privacy network export was enabled without separate consent/state.
    ConsentRequired,
    /// A default application is not installed or a role has no choice.
    InvalidDefaultApp,
    /// The account draft violates account policy.
    InvalidAccount,
    /// Applying the setup transaction failed.
    ApplyFailed,
    /// The setup is already complete.
    AlreadyComplete,
}

const fn is_valid_tag_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
}

/// Bounded UTF-8/ASCII text used for setup fields. No password or secret is
/// ever stored in this type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FixedText<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> FixedText<N> {
    /// Empty text.
    pub const fn empty() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    /// Creates text from UTF-8 bytes. Rejects NUL, non-UTF-8 and overlength.
    pub fn new(text: &str) -> Result<Self, SetupError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() || bytes.len() > N || bytes.len() > u8::MAX as usize {
            return Err(SetupError::InvalidArgument);
        }
        if bytes.contains(&0) {
            return Err(SetupError::InvalidArgument);
        }
        let mut value = Self::empty();
        value.bytes[..bytes.len()].copy_from_slice(bytes);
        value.len = bytes.len() as u8;
        Ok(value)
    }

    /// Creates a locale/keyboard/time-zone tag made of ASCII alphanumerics,
    /// `-`, `_` or `.`.
    pub fn new_tag(text: &str) -> Result<Self, SetupError> {
        let value = Self::new(text)?;
        if !value.as_str().bytes().all(is_valid_tag_byte) {
            return Err(SetupError::InvalidArgument);
        }
        Ok(value)
    }

    /// Text view.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }

    /// True when empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Length in bytes.
    pub const fn len(&self) -> usize {
        self.len as usize
    }
}

pub use preview::{PREVIEW_TIMEOUT_MS, Preview, PreviewEvent};
pub use privacy::{
    AppRole, BackupChoice, DefaultAppChoice, MAX_DEFAULT_APP_CHOICES, PrivacyChoices,
    TelemetryCategory, UpdatePreference, default_app_choice, validate_default_app,
};
pub use store::{
    PersistentSetupStore, SETUP_RECORD_MAGIC, SETUP_RECORD_VERSION, SETUP_SLOT_BYTES, SetupStorage,
    SetupStoreError, StoredSetup,
};
pub use wizard::{
    AccessibilitySettings, AccountDraft, AccountRole, AudioSettings, DisplaySettings,
    LocaleSettings, NetworkChoice, SETUP_COMPLETE_MARKER, SETUP_STEP_COUNT, SetupApplyPlan,
    SetupExit, SetupSnapshot, SetupStep, SetupWizard, TimeSettings,
};

#[cfg(test)]
mod tests;
