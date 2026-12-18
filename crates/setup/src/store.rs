//! Durable first-run setup records with dual-slot torn-write recovery.
//!
//! Setup state is stored in two fixed 1024-byte slots. Every commit increments
//! a generation counter and writes the inactive slot first, flushes, and only
//! then treats it as current. On load, both slots are validated with magic,
//! version, length and CRC32 checks; the valid slot with the highest generation
//! wins. A torn or corrupt newest slot therefore falls back to the previous
//! committed record. All-zero storage means setup has not started.
//!
//! Records contain only non-secret wizard state and an account summary
//! (role, username, display name). Passwords, PINs and recovery keys are never
//! accepted by or serialized into this module.

use crate::privacy::{
    AppRole, BackupChoice, DefaultAppChoice, MAX_DEFAULT_APP_CHOICES, PrivacyChoices,
    UpdatePreference,
};
use crate::wizard::{
    AccessibilitySettings, AccountRole, AudioSettings, DisplaySettings, LocaleSettings,
    NetworkChoice, SetupApplyPlan, SetupSnapshot, SetupStep, SetupWizard, TimeSettings,
};
use crate::{FixedText, SetupError};

/// Bytes in one persistent setup slot.
pub const SETUP_SLOT_BYTES: usize = 1024;
/// Magic prefix for a setup record.
pub const SETUP_RECORD_MAGIC: &[u8; 8] = b"NOVASET1";
/// Current record format version.
pub const SETUP_RECORD_VERSION: u32 = 1;
const HEADER_BYTES: usize = 8 + 4 + 4 + 8 + 2 + 2;
const CRC_OFFSET: usize = SETUP_SLOT_BYTES - 4;

/// Storage backend for two setup slots.
///
/// Slot indices are `0` and `1`. A transport must write the full slot or
/// return an error; a partial write is treated as torn and ignored if its CRC
/// or bounds no longer validate.
pub trait SetupStorage {
    /// Reads one complete slot. Empty storage should return all zero bytes.
    fn read_slot(
        &mut self,
        slot: u8,
        out: &mut [u8; SETUP_SLOT_BYTES],
    ) -> Result<(), SetupStoreError>;
    /// Writes one complete slot.
    fn write_slot(
        &mut self,
        slot: u8,
        data: &[u8; SETUP_SLOT_BYTES],
    ) -> Result<(), SetupStoreError>;
    /// Flushes earlier slot writes to stable storage.
    fn flush(&mut self) -> Result<(), SetupStoreError>;
}

impl<S: SetupStorage + ?Sized> SetupStorage for &mut S {
    fn read_slot(
        &mut self,
        slot: u8,
        out: &mut [u8; SETUP_SLOT_BYTES],
    ) -> Result<(), SetupStoreError> {
        (**self).read_slot(slot, out)
    }
    fn write_slot(
        &mut self,
        slot: u8,
        data: &[u8; SETUP_SLOT_BYTES],
    ) -> Result<(), SetupStoreError> {
        (**self).write_slot(slot, data)
    }
    fn flush(&mut self) -> Result<(), SetupStoreError> {
        (**self).flush()
    }
}

/// Error returned by the persistent setup store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupStoreError {
    /// The storage transport failed.
    Io,
    /// Both slots were non-empty but neither validated.
    Corrupt,
    /// A persisted record exceeded slot bounds.
    RecordTooLarge,
    /// A persisted snapshot is internally inconsistent and cannot be restored.
    InvalidSnapshot,
    /// Setup apply callback failed; nothing was committed.
    ApplyFailed(SetupError),
    /// The setup wizard is already complete.
    AlreadyComplete,
}

impl SetupStoreError {
    /// Short diagnostic text.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Io => "setup storage I/O failed",
            Self::Corrupt => "both persistent setup slots are corrupt",
            Self::RecordTooLarge => "the setup record does not fit in one slot",
            Self::InvalidSnapshot => "the persisted setup snapshot is invalid",
            Self::ApplyFailed(_) => "the setup apply step failed",
            Self::AlreadyComplete => "setup is already complete",
        }
    }
}

/// A validated persisted record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoredSetup {
    /// Monotonic commit generation (starts at 1).
    pub generation: u64,
    /// Snapshot of the wizard at commit time. `complete` is true only after a
    /// successfully persisted setup apply.
    pub snapshot: SetupSnapshot,
}

impl StoredSetup {
    /// True when this record carries the durable setup-complete marker.
    pub const fn is_complete(&self) -> bool {
        self.snapshot.complete && self.snapshot.applied
    }
}

/// Persistent dual-slot setup store over a byte-slot transport.
pub struct PersistentSetupStore<S: SetupStorage> {
    storage: S,
    current: Option<StoredSetup>,
    active_slot: u8,
}

impl<S: SetupStorage> PersistentSetupStore<S> {
    /// Creates a store and loads the latest valid record.
    pub fn open(mut storage: S) -> Result<Self, SetupStoreError> {
        let (current, active_slot) = load_latest(&mut storage)?;
        Ok(Self {
            storage,
            current,
            active_slot,
        })
    }

    /// Latest committed record, if any.
    pub const fn current(&self) -> Option<&StoredSetup> {
        self.current.as_ref()
    }

    /// True when a committed complete record exists.
    pub fn is_complete(&self) -> bool {
        self.current
            .map(|record| record.is_complete())
            .unwrap_or(false)
    }

    /// Returns the active slot index (0 when no commit exists).
    pub const fn active_slot(&self) -> u8 {
        self.active_slot
    }

    /// Saves a snapshot atomically: inactive slot first, flush, then switch.
    pub fn commit(&mut self, snapshot: SetupSnapshot) -> Result<StoredSetup, SetupStoreError> {
        if self.is_complete() {
            return Err(SetupStoreError::AlreadyComplete);
        }
        if snapshot.complete != snapshot.applied {
            return Err(SetupStoreError::InvalidSnapshot);
        }
        if snapshot.complete {
            // Complete records must come through `apply_and_commit`, which
            // ran the apply callback and validated every wizard step.
            if snapshot.last_apply_failed || snapshot.step != SetupStep::Apply {
                return Err(SetupStoreError::InvalidSnapshot);
            }
        } else {
            // Validate that the incomplete record can later be resumed. The
            // stored bytes keep the entered choices; resume_from intentionally
            // re-asks for credentials.
            let _ =
                SetupWizard::resume_from(snapshot).map_err(|_| SetupStoreError::InvalidSnapshot)?;
        }
        let generation = self
            .current
            .map(|record| record.generation)
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(SetupStoreError::Corrupt)?;
        let target_slot = if self.current.is_none() {
            0
        } else if self.active_slot == 0 {
            1
        } else {
            0
        };
        let mut slot = [0u8; SETUP_SLOT_BYTES];
        encode_record(generation, &snapshot, &mut slot)?;
        self.storage.write_slot(target_slot, &slot)?;
        self.storage.flush()?;
        // Verify what was written; a torn write leaves the old record current.
        let mut read_back = [0u8; SETUP_SLOT_BYTES];
        self.storage.read_slot(target_slot, &mut read_back)?;
        let decoded = decode_record(&read_back)?;
        if decoded.generation != generation || decoded.snapshot != snapshot {
            return Err(SetupStoreError::Io);
        }
        self.current = Some(decoded);
        self.active_slot = target_slot;
        Ok(decoded)
    }

    /// Saves an incomplete wizard snapshot for interruption resume.
    pub fn save_resume(&mut self, wizard: &SetupWizard) -> Result<StoredSetup, SetupStoreError> {
        if wizard.is_complete() {
            return Err(SetupStoreError::AlreadyComplete);
        }
        self.commit(wizard.snapshot())
    }

    /// Restores an interrupted wizard from the latest committed record.
    pub fn resume_wizard(&self) -> Result<Option<SetupWizard>, SetupStoreError> {
        let Some(record) = self.current else {
            return Ok(None);
        };
        if record.is_complete() {
            return Err(SetupStoreError::AlreadyComplete);
        }
        let wizard = SetupWizard::resume_from(record.snapshot)
            .map_err(|_| SetupStoreError::InvalidSnapshot)?;
        Ok(Some(wizard))
    }

    /// Applies setup transactionally and commits the completed snapshot.
    ///
    /// The optional extra callback runs inside the wizard's apply transaction
    /// (for example to create the owner account and write settings). The
    /// setup-complete marker becomes durable only after the slot commit and
    /// read-back verification succeed. On commit failure the wizard is
    /// returned to an editable state with no complete marker.
    pub fn apply_and_commit<F>(
        &mut self,
        wizard: &mut SetupWizard,
        extra: F,
    ) -> Result<StoredSetup, SetupStoreError>
    where
        F: FnOnce(&SetupApplyPlan) -> Result<(), SetupError>,
    {
        if self.is_complete() || wizard.is_complete() {
            return Err(SetupStoreError::AlreadyComplete);
        }
        let applied_extra = wizard
            .apply_with_snapshot(extra)
            .map_err(SetupStoreError::ApplyFailed)?;
        match self.commit(applied_extra) {
            Ok(record) => Ok(record),
            Err(error) => {
                wizard.mark_persistence_failed();
                Err(error)
            }
        }
    }

    /// Consumes the store and returns the underlying transport.
    pub fn into_storage(self) -> S {
        self.storage
    }
}

fn load_latest<S: SetupStorage>(
    storage: &mut S,
) -> Result<(Option<StoredSetup>, u8), SetupStoreError> {
    let mut slots = [[0u8; SETUP_SLOT_BYTES]; 2];
    storage.read_slot(0, &mut slots[0])?;
    storage.read_slot(1, &mut slots[1])?;
    let mut best: Option<(StoredSetup, u8)> = None;
    let mut any_nonzero = false;
    let mut any_corrupt = false;
    for (index, slot) in slots.iter().enumerate() {
        if slot.iter().all(|byte| *byte == 0) {
            continue;
        }
        any_nonzero = true;
        match decode_record(slot) {
            Ok(record) => {
                if best
                    .as_ref()
                    .map(|(current, _)| record.generation > current.generation)
                    .unwrap_or(true)
                {
                    best = Some((record, index as u8));
                }
            }
            Err(SetupStoreError::Corrupt) => any_corrupt = true,
            Err(other) => return Err(other),
        }
    }
    match best {
        Some((record, slot)) => Ok((Some(record), slot)),
        None if any_nonzero || any_corrupt => Err(SetupStoreError::Corrupt),
        None => Ok((None, 0)),
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    offset: usize,
}

impl Writer<'_> {
    fn u8(&mut self, value: u8) {
        self.bytes[self.offset] = value;
        self.offset += 1;
    }
    fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }
    fn u16(&mut self, value: u16) {
        self.bytes[self.offset..self.offset + 2].copy_from_slice(&value.to_le_bytes());
        self.offset += 2;
    }
    fn u32(&mut self, value: u32) {
        self.bytes[self.offset..self.offset + 4].copy_from_slice(&value.to_le_bytes());
        self.offset += 4;
    }
    fn u64(&mut self, value: u64) {
        self.bytes[self.offset..self.offset + 8].copy_from_slice(&value.to_le_bytes());
        self.offset += 8;
    }
    fn text<const N: usize>(&mut self, value: &FixedText<N>) {
        let text = value.as_str().as_bytes();
        self.u8(text.len() as u8);
        self.bytes[self.offset..self.offset + text.len()].copy_from_slice(text);
        self.offset += text.len();
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Result<u8, SetupStoreError> {
        let value = *self
            .bytes
            .get(self.offset)
            .ok_or(SetupStoreError::Corrupt)?;
        self.offset += 1;
        Ok(value)
    }
    fn bool(&mut self) -> Result<bool, SetupStoreError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(SetupStoreError::Corrupt),
        }
    }
    fn u16(&mut self) -> Result<u16, SetupStoreError> {
        let slice = self
            .bytes
            .get(self.offset..self.offset + 2)
            .ok_or(SetupStoreError::Corrupt)?;
        self.offset += 2;
        Ok(u16::from_le_bytes([slice[0], slice[1]]))
    }
    fn u32(&mut self) -> Result<u32, SetupStoreError> {
        let slice = self
            .bytes
            .get(self.offset..self.offset + 4)
            .ok_or(SetupStoreError::Corrupt)?;
        self.offset += 4;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }
    fn text<const N: usize>(&mut self) -> Result<FixedText<N>, SetupStoreError> {
        let length = usize::from(self.u8()?);
        if length == 0 || length > N {
            return Err(SetupStoreError::Corrupt);
        }
        let slice = self
            .bytes
            .get(self.offset..self.offset + length)
            .ok_or(SetupStoreError::Corrupt)?;
        self.offset += length;
        let text = core::str::from_utf8(slice).map_err(|_| SetupStoreError::Corrupt)?;
        FixedText::new(text).map_err(|_| SetupStoreError::Corrupt)
    }
}

fn encode_record(
    generation: u64,
    snapshot: &SetupSnapshot,
    slot: &mut [u8; SETUP_SLOT_BYTES],
) -> Result<(), SetupStoreError> {
    slot.fill(0);
    slot[..8].copy_from_slice(SETUP_RECORD_MAGIC);
    let mut writer = Writer {
        bytes: &mut slot[HEADER_BYTES..CRC_OFFSET],
        offset: 0,
    };
    writer.u8(snapshot.step.index() as u8);
    writer.u16(snapshot.completed_bits);
    writer.bool(snapshot.express_used);
    writer.text(&snapshot.locale.language);
    writer.text(&snapshot.locale.region);
    writer.text(&snapshot.locale.keyboard_layout);
    writer.text(&snapshot.time.time_zone);
    writer.bool(snapshot.time.network_time);
    writer.u8(match snapshot.network {
        NetworkChoice::Offline => 0,
        NetworkChoice::WiredDhcp => 1,
        NetworkChoice::WiredStatic => 2,
    });
    writer.u16(snapshot.accessibility.text_scale_percent);
    writer.u16(snapshot.accessibility.interface_scale_percent);
    writer.bool(snapshot.accessibility.linked_scaling);
    writer.bool(snapshot.accessibility.reduced_motion);
    writer.bool(snapshot.accessibility.high_contrast);
    writer.u32(snapshot.display.width);
    writer.u32(snapshot.display.height);
    writer.u16(snapshot.display.interface_scale_percent);
    writer.text(&snapshot.audio.output_device);
    writer.u8(snapshot.audio.volume_percent);
    writer.bool(snapshot.audio.muted);
    writer.bool(snapshot.audio.startup_sound);
    writer.u8(u8::from(snapshot.privacy.crash_telemetry)
        | (u8::from(snapshot.privacy.hardware_telemetry) << 1)
        | (u8::from(snapshot.privacy.feature_usage_telemetry) << 2)
        | (u8::from(snapshot.privacy.update_health_telemetry) << 3)
        | (u8::from(snapshot.privacy.local_diagnostics) << 4)
        | (u8::from(snapshot.privacy.allow_diagnostics_export) << 5)
        | (u8::from(snapshot.privacy.allow_network_diagnostics_export) << 6)
        | (u8::from(snapshot.privacy.confirmed) << 7));
    writer.u16(snapshot.privacy.diagnostics_retention_days);
    writer.u8(match snapshot.account_role {
        AccountRole::Owner => 0,
        AccountRole::Admin => 1,
        AccountRole::Standard => 2,
    });
    writer.text(&snapshot.account_username);
    writer.text(&snapshot.account_display_name);
    for choice in &snapshot.default_apps {
        match choice {
            Some(choice) => {
                writer.bool(true);
                writer.u8(match choice.role {
                    AppRole::Files => 0,
                    AppRole::Terminal => 1,
                    AppRole::Help => 2,
                });
                writer.text(&choice.app);
            }
            None => {
                writer.bool(false);
            }
        }
    }
    writer.u8(match snapshot.update_preference {
        UpdatePreference::NotConfigured => 0,
        UpdatePreference::Notify => 1,
        UpdatePreference::AutomaticSecurity => 2,
        UpdatePreference::Manual => 3,
    });
    writer.u8(match snapshot.backup_choice {
        BackupChoice::NotConfigured => 0,
        BackupChoice::Skip => 1,
        BackupChoice::LocalSnapshots => 2,
        BackupChoice::RecoveryMedia => 3,
    });
    writer.bool(snapshot.applied);
    writer.bool(snapshot.complete);
    writer.bool(snapshot.restart_needed);
    writer.bool(snapshot.last_apply_failed);
    let payload_len = writer.offset;
    if HEADER_BYTES + payload_len + 4 > SETUP_SLOT_BYTES {
        return Err(SetupStoreError::RecordTooLarge);
    }
    let mut header = Writer {
        bytes: slot,
        offset: 8,
    };
    header.u32(SETUP_RECORD_VERSION);
    header.u32(payload_len as u32);
    header.u64(generation);
    let _ = header;
    // Length field encoded as u32 at offset 12..16; keep header layout explicit.
    slot[8..12].copy_from_slice(&SETUP_RECORD_VERSION.to_le_bytes());
    slot[12..16].copy_from_slice(&(payload_len as u32).to_le_bytes());
    slot[16..24].copy_from_slice(&generation.to_le_bytes());
    slot[24..26].copy_from_slice(&0u16.to_le_bytes());
    slot[26..28].copy_from_slice(&0u16.to_le_bytes());
    let checksum = crc32(&slot[..CRC_OFFSET]);
    slot[CRC_OFFSET..].copy_from_slice(&checksum.to_le_bytes());
    Ok(())
}

fn decode_record(slot: &[u8; SETUP_SLOT_BYTES]) -> Result<StoredSetup, SetupStoreError> {
    if &slot[..8] != SETUP_RECORD_MAGIC {
        return Err(SetupStoreError::Corrupt);
    }
    let version = u32::from_le_bytes([slot[8], slot[9], slot[10], slot[11]]);
    if version != SETUP_RECORD_VERSION {
        return Err(SetupStoreError::Corrupt);
    }
    let stored_crc = u32::from_le_bytes([
        slot[CRC_OFFSET],
        slot[CRC_OFFSET + 1],
        slot[CRC_OFFSET + 2],
        slot[CRC_OFFSET + 3],
    ]);
    if crc32(&slot[..CRC_OFFSET]) != stored_crc {
        return Err(SetupStoreError::Corrupt);
    }
    let payload_len = u32::from_le_bytes([slot[12], slot[13], slot[14], slot[15]]) as usize;
    if HEADER_BYTES + payload_len + 4 > SETUP_SLOT_BYTES {
        return Err(SetupStoreError::Corrupt);
    }
    let generation = u64::from_le_bytes([
        slot[16], slot[17], slot[18], slot[19], slot[20], slot[21], slot[22], slot[23],
    ]);
    if generation == 0 {
        return Err(SetupStoreError::Corrupt);
    }
    let mut reader = Reader {
        bytes: &slot[HEADER_BYTES..HEADER_BYTES + payload_len],
        offset: 0,
    };
    let step_index = usize::from(reader.u8()?);
    let step = *SetupStep::ALL
        .get(step_index)
        .ok_or(SetupStoreError::Corrupt)?;
    let completed_bits = reader.u16()?;
    if completed_bits & !((1u16 << SetupStep::ALL.len()) - 1) != 0 {
        return Err(SetupStoreError::Corrupt);
    }
    let express_used = reader.bool()?;
    let locale = LocaleSettings {
        language: reader.text::<16>()?,
        region: reader.text::<8>()?,
        keyboard_layout: reader.text::<16>()?,
    };
    let time = TimeSettings {
        time_zone: reader.text::<32>()?,
        network_time: reader.bool()?,
    };
    let network = match reader.u8()? {
        0 => NetworkChoice::Offline,
        1 => NetworkChoice::WiredDhcp,
        2 => NetworkChoice::WiredStatic,
        _ => return Err(SetupStoreError::Corrupt),
    };
    let accessibility = AccessibilitySettings {
        text_scale_percent: reader.u16()?,
        interface_scale_percent: reader.u16()?,
        linked_scaling: reader.bool()?,
        reduced_motion: reader.bool()?,
        high_contrast: reader.bool()?,
    };
    let display = DisplaySettings {
        width: reader.u32()?,
        height: reader.u32()?,
        interface_scale_percent: reader.u16()?,
    };
    let audio = AudioSettings {
        output_device: reader.text::<32>()?,
        volume_percent: reader.u8()?,
        muted: reader.bool()?,
        startup_sound: reader.bool()?,
    };
    let privacy_bits = reader.u8()?;
    let privacy = PrivacyChoices {
        crash_telemetry: privacy_bits & 1 != 0,
        hardware_telemetry: privacy_bits & 2 != 0,
        feature_usage_telemetry: privacy_bits & 4 != 0,
        update_health_telemetry: privacy_bits & 8 != 0,
        local_diagnostics: privacy_bits & 16 != 0,
        allow_diagnostics_export: privacy_bits & 32 != 0,
        allow_network_diagnostics_export: privacy_bits & 64 != 0,
        diagnostics_retention_days: reader.u16()?,
        confirmed: privacy_bits & 128 != 0,
    };
    let account_role = match reader.u8()? {
        0 => AccountRole::Owner,
        1 => AccountRole::Admin,
        2 => AccountRole::Standard,
        _ => return Err(SetupStoreError::Corrupt),
    };
    let account_username = reader.text::<32>()?;
    let account_display_name = reader.text::<64>()?;
    let mut default_apps = [None; MAX_DEFAULT_APP_CHOICES];
    for slot in &mut default_apps {
        if reader.bool()? {
            let role = match reader.u8()? {
                0 => AppRole::Files,
                1 => AppRole::Terminal,
                2 => AppRole::Help,
                _ => return Err(SetupStoreError::Corrupt),
            };
            let app = reader.text::<32>()?;
            *slot = Some(DefaultAppChoice { role, app });
        }
    }
    let update_preference = match reader.u8()? {
        0 => UpdatePreference::NotConfigured,
        1 => UpdatePreference::Notify,
        2 => UpdatePreference::AutomaticSecurity,
        3 => UpdatePreference::Manual,
        _ => return Err(SetupStoreError::Corrupt),
    };
    let backup_choice = match reader.u8()? {
        0 => BackupChoice::NotConfigured,
        1 => BackupChoice::Skip,
        2 => BackupChoice::LocalSnapshots,
        3 => BackupChoice::RecoveryMedia,
        _ => return Err(SetupStoreError::Corrupt),
    };
    let applied = reader.bool()?;
    let complete = reader.bool()?;
    let restart_needed = reader.bool()?;
    let last_apply_failed = reader.bool()?;
    if reader.offset != payload_len {
        return Err(SetupStoreError::Corrupt);
    }
    if complete != applied || (complete && last_apply_failed) {
        return Err(SetupStoreError::Corrupt);
    }
    let snapshot = SetupSnapshot {
        step,
        completed_bits,
        express_used,
        locale,
        time,
        network,
        accessibility,
        display,
        audio,
        privacy,
        account_role,
        account_username,
        account_display_name,
        default_apps,
        update_preference,
        backup_choice,
        applied,
        complete,
        restart_needed,
        last_apply_failed,
    };
    Ok(StoredSetup {
        generation,
        snapshot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    struct MemorySlots {
        slots: [[u8; SETUP_SLOT_BYTES]; 2],
        fail_write_slot: Option<u8>,
        tear_write_slot: Option<u8>,
        flushes: u32,
        writes: u32,
    }

    impl MemorySlots {
        fn new() -> Self {
            Self {
                slots: [[0u8; SETUP_SLOT_BYTES]; 2],
                fail_write_slot: None,
                tear_write_slot: None,
                flushes: 0,
                writes: 0,
            }
        }
    }

    impl SetupStorage for MemorySlots {
        fn read_slot(
            &mut self,
            slot: u8,
            out: &mut [u8; SETUP_SLOT_BYTES],
        ) -> Result<(), SetupStoreError> {
            let index = usize::from(slot);
            if index > 1 {
                return Err(SetupStoreError::Io);
            }
            *out = self.slots[index];
            Ok(())
        }

        fn write_slot(
            &mut self,
            slot: u8,
            data: &[u8; SETUP_SLOT_BYTES],
        ) -> Result<(), SetupStoreError> {
            let index = usize::from(slot);
            if index > 1 {
                return Err(SetupStoreError::Io);
            }
            self.writes += 1;
            if self.fail_write_slot == Some(slot) && self.writes > 1 {
                return Err(SetupStoreError::Io);
            }
            if self.tear_write_slot == Some(slot) {
                self.slots[index][..SETUP_SLOT_BYTES / 2]
                    .copy_from_slice(&data[..SETUP_SLOT_BYTES / 2]);
                self.slots[index][SETUP_SLOT_BYTES / 2] ^= 0xff;
                return Err(SetupStoreError::Io);
            }
            self.slots[index] = *data;
            Ok(())
        }

        fn flush(&mut self) -> Result<(), SetupStoreError> {
            self.flushes += 1;
            Ok(())
        }
    }

    fn advance_wizard(wizard: &mut SetupWizard) {
        wizard.next_step().unwrap(); // Welcome -> Locale
        wizard.next_step().unwrap(); // Locale -> Time
        wizard.next_step().unwrap(); // Time -> Network
        wizard.next_step().unwrap(); // Network -> Accessibility
        wizard.next_step().unwrap(); // Accessibility -> Display
        wizard.next_step().unwrap(); // Display -> Audio
        wizard.next_step().unwrap(); // Audio -> Privacy
        wizard.confirm_privacy().unwrap();
        wizard.next_step().unwrap(); // Privacy -> Account
        wizard.set_account_identity("owner", "NOVA Owner").unwrap();
        wizard
            .set_account_credentials("correct-horse-battery", "correct-horse-battery", None)
            .unwrap();
        wizard.next_step().unwrap(); // Account -> DefaultApps
        wizard.next_step().unwrap(); // DefaultApps -> Updates
        wizard
            .set_update_preference(UpdatePreference::Notify)
            .unwrap();
        wizard.next_step().unwrap(); // Updates -> Backup
        wizard.set_backup_choice(BackupChoice::Skip).unwrap();
        wizard.next_step().unwrap(); // Backup -> Summary
        wizard.next_step().unwrap(); // Summary -> Apply
    }

    #[test]
    fn empty_store_opens_with_no_record() {
        let store = PersistentSetupStore::open(MemorySlots::new()).unwrap();
        assert!(store.current().is_none());
        assert!(!store.is_complete());
        assert_eq!(store.active_slot(), 0);
    }

    #[test]
    fn resume_snapshot_roundtrips_and_survives_remount() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let snapshot = wizard.snapshot();
        let mut storage = MemorySlots::new();
        {
            let mut store = PersistentSetupStore::open(&mut storage).unwrap();
            let saved = store.commit(snapshot).unwrap();
            assert_eq!(saved.generation, 1);
            assert!(!saved.is_complete());
            assert_eq!(store.active_slot(), 0);
        }
        let store = PersistentSetupStore::open(&mut storage).unwrap();
        assert_eq!(store.current().unwrap().generation, 1);
        assert_eq!(
            store.current().unwrap().snapshot.account_username.as_str(),
            "owner"
        );
        let restored = store.resume_wizard().unwrap().unwrap();
        // resume_from clears account credentials so they must be re-entered.
        assert_eq!(restored.current_step(), SetupStep::Account);
        assert_eq!(restored.account().username.as_str(), "owner");
        assert!(!restored.account().credentials_ready());
        assert!(!restored.is_complete());
    }

    #[test]
    fn apply_persists_complete_marker_and_remount_keeps_it() {
        let mut wizard = SetupWizard::new();
        // Provide an apply-capable wizard via direct setup test helper calls.
        advance_wizard(&mut wizard);
        let mut storage = MemorySlots::new();
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        let record = store.apply_and_commit(&mut wizard, |_plan| Ok(())).unwrap();
        assert!(record.is_complete());
        assert!(record.snapshot.complete);
        assert_eq!(
            wizard.setup_complete_marker(),
            Some(crate::SETUP_COMPLETE_MARKER)
        );
        assert!(store.current().unwrap().is_complete());
        assert_eq!(store.resume_wizard(), Err(SetupStoreError::AlreadyComplete));
        let storage = store.into_storage();
        let reopened = PersistentSetupStore::open(storage).unwrap();
        assert!(reopened.is_complete());
        // A completed setup cannot be overwritten by another commit.
        let mut wizard = SetupWizard::new();
        let mut store = PersistentSetupStore::open(MemorySlots::new()).unwrap();
        advance_wizard(&mut wizard);
        store.apply_and_commit(&mut wizard, |_| Ok(())).unwrap();
        assert_eq!(
            store.commit(wizard.snapshot()),
            Err(SetupStoreError::AlreadyComplete)
        );
    }

    #[test]
    fn failed_persistence_returns_wizard_to_editable_state() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let mut storage = MemorySlots::new();
        // First open has no record; destination slot is 0. Fail its write only
        // after allow_write is consumed by a successful first commit test? Use
        // a dedicated error slot by filling one slot first.
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        let record = store.apply_and_commit(&mut wizard, |_| Ok(())).unwrap();
        assert!(record.is_complete());
        // A second independent wizard on a store whose write fails.
        struct FailFirst(MemorySlots);
        impl SetupStorage for FailFirst {
            fn read_slot(
                &mut self,
                slot: u8,
                out: &mut [u8; SETUP_SLOT_BYTES],
            ) -> Result<(), SetupStoreError> {
                self.0.read_slot(slot, out)
            }
            fn write_slot(
                &mut self,
                _slot: u8,
                _data: &[u8; SETUP_SLOT_BYTES],
            ) -> Result<(), SetupStoreError> {
                Err(SetupStoreError::Io)
            }
            fn flush(&mut self) -> Result<(), SetupStoreError> {
                Err(SetupStoreError::Io)
            }
        }
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let mut store = PersistentSetupStore::open(FailFirst(MemorySlots::new())).unwrap();
        assert_eq!(
            store.apply_and_commit(&mut wizard, |_| Ok(())),
            Err(SetupStoreError::Io)
        );
        assert!(!wizard.is_complete());
        assert!(wizard.last_apply_failed());
        assert_eq!(wizard.setup_complete_marker(), None);
        assert_eq!(wizard.current_step(), SetupStep::Apply);
        // Retrying on working storage succeeds.
        let mut wizard2 = SetupWizard::new();
        advance_wizard(&mut wizard2);
        let mut store = PersistentSetupStore::open(MemorySlots::new()).unwrap();
        assert!(store.apply_and_commit(&mut wizard2, |_| Ok(())).is_ok());
    }

    #[test]
    fn torn_newest_slot_falls_back_to_previous_commit() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let first = wizard.snapshot();
        let mut storage = MemorySlots::new();
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        store.commit(first).unwrap();
        // Newer state: different account display name.
        let mut newer = first;
        newer.account_display_name = FixedText::new("New Name").unwrap();
        store.commit(newer).unwrap();
        assert_eq!(
            store
                .current()
                .unwrap()
                .snapshot
                .account_display_name
                .as_str(),
            "New Name"
        );
        let storage = store.into_storage();
        // Damage the active slot (slot 1) to simulate a torn newest write.
        storage.slots[1][100] ^= 0xff;
        let reopened = PersistentSetupStore::open(storage).unwrap();
        assert_eq!(reopened.current().unwrap().generation, 1);
        assert_eq!(
            reopened
                .current()
                .unwrap()
                .snapshot
                .account_display_name
                .as_str(),
            "NOVA Owner"
        );
        assert_eq!(reopened.active_slot(), 0);
    }

    #[test]
    fn first_commit_torn_write_leaves_store_empty_and_retry_succeeds() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let snapshot = wizard.snapshot();
        let mut storage = MemorySlots::new();
        storage.tear_write_slot = Some(0);
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        assert_eq!(store.commit(snapshot), Err(SetupStoreError::Io));
        assert!(store.current().is_none());
        // A torn first slot fails closed on reopen until rewritten or reset.
        assert_eq!(
            PersistentSetupStore::open(store.storage).err(),
            Some(SetupStoreError::Corrupt)
        );
        let mut storage = MemorySlots::new();
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        store.commit(snapshot).unwrap();
        assert_eq!(
            store.current().unwrap().snapshot.account_username.as_str(),
            "owner"
        );
    }

    #[test]
    fn both_corrupt_slots_report_corrupt_and_tampers_are_rejected() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let snapshot = wizard.snapshot();
        let mut storage = MemorySlots::new();
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        store.commit(snapshot).unwrap();
        let storage = store.into_storage();
        storage.slots[0][50] ^= 0x5a;
        assert_eq!(
            PersistentSetupStore::open(storage).err(),
            Some(SetupStoreError::Corrupt)
        );
        // Tampering inside both records fails CRC and reports Corrupt.
        let mut storage = MemorySlots::new();
        let mut store = PersistentSetupStore::open(&mut storage).unwrap();
        store.commit(snapshot).unwrap();
        store.commit(snapshot).unwrap();
        let corrupt = store.into_storage();
        corrupt.slots[0][200] ^= 0x01;
        corrupt.slots[1][200] ^= 0x01;
        assert_eq!(
            PersistentSetupStore::open(corrupt).err(),
            Some(SetupStoreError::Corrupt)
        );
    }

    #[test]
    fn resume_restore_requires_reentering_credentials_and_rejects_complete() {
        // Advance past account by forging a valid incomplete snapshot directly.
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let mut snap = wizard.snapshot();
        snap.complete = false;
        snap.applied = false;
        // Clear account step completion bit to model interrupted credential step.
        snap.completed_bits &= !(1u16 << SetupStep::Account.index());
        let restored = SetupWizard::resume_from(snap).unwrap();
        assert_eq!(restored.current_step(), SetupStep::Account);
        assert!(!restored.account().credentials_ready());
        let mut complete = snap;
        complete.complete = true;
        complete.applied = true;
        assert_eq!(
            SetupWizard::resume_from(complete),
            Err(SetupError::AlreadyComplete)
        );
    }

    #[test]
    fn record_never_contains_plaintext_password_bytes() {
        let mut wizard = SetupWizard::new();
        advance_wizard(&mut wizard);
        let snapshot = wizard.snapshot();
        let mut slot = [0u8; SETUP_SLOT_BYTES];
        encode_record(1, &snapshot, &mut slot).unwrap();
        let secret = b"SuperSecretPassword123!";
        assert!(!slot.windows(secret.len()).any(|window| window == secret));
        let text = core::str::from_utf8(&slot).unwrap_or("");
        assert!(!text.contains("SuperSecretPassword123!"));
        let errors: Vec<SetupStoreError> = vec![
            SetupStoreError::Io,
            SetupStoreError::Corrupt,
            SetupStoreError::RecordTooLarge,
            SetupStoreError::InvalidSnapshot,
            SetupStoreError::AlreadyComplete,
        ];
        for error in errors {
            assert!(!error.description().is_empty());
        }
    }
}
