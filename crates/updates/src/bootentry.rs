//! Limine A/B boot-entry configuration on the installed ESP.
//!
//! The installed system keeps two Limine entries and two separate kernel files
//! on the FAT32 ESP. The `default_entry` line selects which kernel Limine
//! loads. The update and recovery services rewrite only that line after
//! validating the complete two-entry layout; entry order, kernel paths and all
//! other settings are preserved.
//!
//! All functions are `no_std`, allocation-free and bounded. The installed
//! configuration is fixed-format ASCII; the parser rejects any file that does
//! not have exactly the two NOVA entries, both kernel paths and the required
//! boot settings.

use crate::version::Slot;

/// Volume-absolute path of the Limine configuration on the ESP.
pub const BOOT_CONFIG_PATH: &str = "/boot/limine/limine.conf";
/// Kernel file loaded by slot A's Limine entry.
pub const KERNEL_A_PATH: &str = "/boot/limine/nova-kernel";
/// Kernel file loaded by slot B's Limine entry.
pub const KERNEL_B_PATH: &str = "/boot/limine/nova-kernel-b";
/// Maximum bytes of a validated A/B boot configuration.
pub const MAX_BOOT_CONFIG_BYTES: usize = 1024;

/// Errors for A/B boot-entry configuration handling.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootEntryError {
    /// The output buffer is smaller than the configuration.
    BufferTooSmall,
    /// The configuration is not a valid two-entry A/B configuration.
    InvalidConfig,
}

impl BootEntryError {
    /// Short diagnostic text.
    pub const fn description(self) -> &'static str {
        match self {
            Self::BufferTooSmall => "boot configuration buffer is too small",
            Self::InvalidConfig => "boot configuration is not a valid A/B layout",
        }
    }
}

const ENTRY_A_HEADER: &str = "/NOVA OS";
const ENTRY_B_HEADER: &str = "/NOVA OS Slot B";
const ENTRY_A_KERNEL: &str = "boot():/boot/limine/nova-kernel";
const ENTRY_B_KERNEL: &str = "boot():/boot/limine/nova-kernel-b";

const HEADER: &str = concat!(
    "# NOVA OS Limine A/B boot configuration\n",
    "# Written by the NOVA installer; the update and recovery services change only\n",
    "# the default_entry line. Slot A and slot B each have one entry and one kernel\n",
    "# file on the ESP.\n",
    "\n",
    "timeout: 0\n",
    "default_entry: ",
);

const BODY: &str = concat!(
    "\n",
    "verbose: yes\n",
    "graphics: yes\n",
    "serial: yes\n",
    "\n",
    "/NOVA OS\n",
    "    protocol: limine\n",
    "    path: boot():/boot/limine/nova-kernel\n",
    "    comment: NOVA OS slot A kernel\n",
    "    resolution: 1024x768x32\n",
    "    paging_mode: 4level\n",
    "    kaslr: no\n",
    "    randomise_hhdm_base: no\n",
    "\n",
    "/NOVA OS Slot B\n",
    "    protocol: limine\n",
    "    path: boot():/boot/limine/nova-kernel-b\n",
    "    comment: NOVA OS slot B kernel\n",
    "    resolution: 1024x768x32\n",
    "    paging_mode: 4level\n",
    "    kaslr: no\n",
    "    randomise_hhdm_base: no\n",
);

fn slot_digit(slot: Slot) -> u8 {
    match slot {
        Slot::A => b'1',
        Slot::B => b'2',
    }
}

fn slot_from_digit(digit: u8) -> Option<Slot> {
    match digit {
        b'1' => Some(Slot::A),
        b'2' => Some(Slot::B),
        _ => None,
    }
}

/// Renders the installed-system two-entry Limine configuration.
///
/// `default_slot` becomes the `default_entry` value (`1` for slot A, `2` for
/// slot B). The result is validated before it is returned.
pub fn render_boot_config(default_slot: Slot, out: &mut [u8]) -> Result<usize, BootEntryError> {
    let total = HEADER.len() + 1 + BODY.len();
    if out.len() < total {
        return Err(BootEntryError::BufferTooSmall);
    }
    out[..HEADER.len()].copy_from_slice(HEADER.as_bytes());
    out[HEADER.len()] = slot_digit(default_slot);
    let body_start = HEADER.len() + 1;
    out[body_start..body_start + BODY.len()].copy_from_slice(BODY.as_bytes());
    if default_entry_slot(&out[..total])? != default_slot {
        return Err(BootEntryError::InvalidConfig);
    }
    Ok(total)
}

#[derive(Clone, Copy)]
struct EntryState {
    protocol: bool,
    path_count: u8,
    paging_mode: bool,
    kaslr: bool,
    randomise_hhdm_base: bool,
}

impl EntryState {
    const fn new() -> Self {
        Self {
            protocol: false,
            path_count: 0,
            paging_mode: false,
            kaslr: false,
            randomise_hhdm_base: false,
        }
    }

    fn apply(&mut self, key: &str, value: &str, expected_path: &str) -> Result<(), BootEntryError> {
        match key {
            "protocol" => {
                if value != "limine" {
                    return Err(BootEntryError::InvalidConfig);
                }
                self.protocol = true;
            }
            "path" => {
                if value != expected_path {
                    return Err(BootEntryError::InvalidConfig);
                }
                self.path_count = self
                    .path_count
                    .checked_add(1)
                    .ok_or(BootEntryError::InvalidConfig)?;
                if self.path_count > 1 {
                    return Err(BootEntryError::InvalidConfig);
                }
            }
            "paging_mode" => {
                if value != "4level" {
                    return Err(BootEntryError::InvalidConfig);
                }
                self.paging_mode = true;
            }
            "kaslr" => {
                if value != "no" {
                    return Err(BootEntryError::InvalidConfig);
                }
                self.kaslr = true;
            }
            "randomise_hhdm_base" => {
                if value != "no" {
                    return Err(BootEntryError::InvalidConfig);
                }
                self.randomise_hhdm_base = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn complete(self) -> bool {
        self.protocol
            && self.path_count == 1
            && self.paging_mode
            && self.kaslr
            && self.randomise_hhdm_base
    }
}

struct ParsedConfig {
    slot: Slot,
    value_start: usize,
    value_end: usize,
}

fn parse_config(config: &[u8]) -> Result<ParsedConfig, BootEntryError> {
    if config.is_empty()
        || config.len() > MAX_BOOT_CONFIG_BYTES
        || !config.is_ascii()
        || config.contains(&0)
    {
        return Err(BootEntryError::InvalidConfig);
    }
    let mut timeout_zero = false;
    let mut default_seen = false;
    let mut slot = Slot::A;
    let mut value_start = 0usize;
    let mut value_end = 0usize;
    let mut entry_index = 0usize;
    let mut entry_a = EntryState::new();
    let mut entry_b = EntryState::new();

    let mut cursor = 0usize;
    while cursor < config.len() {
        let start = cursor;
        while cursor < config.len() && config[cursor] != b'\n' && config[cursor] != b'\r' {
            cursor += 1;
        }
        let line = core::str::from_utf8(&config[start..cursor])
            .map_err(|_| BootEntryError::InvalidConfig)?;
        if cursor < config.len() && config[cursor] == b'\r' {
            cursor += 1;
        }
        if cursor < config.len() && config[cursor] == b'\n' {
            cursor += 1;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('/') {
            entry_index = entry_index
                .checked_add(1)
                .ok_or(BootEntryError::InvalidConfig)?;
            let expected = match entry_index {
                1 => ENTRY_A_HEADER,
                2 => ENTRY_B_HEADER,
                _ => return Err(BootEntryError::InvalidConfig),
            };
            if trimmed != expected {
                return Err(BootEntryError::InvalidConfig);
            }
            continue;
        }
        let (key, value) = trimmed
            .split_once(':')
            .ok_or(BootEntryError::InvalidConfig)?;
        let key = key.trim();
        let value = value.trim();
        match entry_index {
            0 => match key {
                "timeout" => {
                    if value != "0" || timeout_zero {
                        return Err(BootEntryError::InvalidConfig);
                    }
                    timeout_zero = true;
                }
                "default_entry" => {
                    if default_seen {
                        return Err(BootEntryError::InvalidConfig);
                    }
                    let bytes = value.as_bytes();
                    if bytes.len() != 1 {
                        return Err(BootEntryError::InvalidConfig);
                    }
                    slot = slot_from_digit(bytes[0]).ok_or(BootEntryError::InvalidConfig)?;
                    let leading = line.len() - line.trim_start().len();
                    let key_offset = trimmed
                        .find("default_entry")
                        .ok_or(BootEntryError::InvalidConfig)?;
                    let colon = trimmed[key_offset + "default_entry".len()..]
                        .find(':')
                        .ok_or(BootEntryError::InvalidConfig)?
                        + key_offset
                        + "default_entry".len();
                    let mut value_offset = colon + 1;
                    while value_offset < trimmed.len()
                        && trimmed.as_bytes()[value_offset].is_ascii_whitespace()
                    {
                        value_offset += 1;
                    }
                    let value_end_offset = value_offset + 1;
                    if value_end_offset > trimmed.len()
                        || &trimmed[value_offset..value_end_offset] != value
                    {
                        return Err(BootEntryError::InvalidConfig);
                    }
                    value_start = start + leading + value_offset;
                    value_end = value_start + 1;
                    default_seen = true;
                }
                _ => {}
            },
            1 => entry_a.apply(key, value, ENTRY_A_KERNEL)?,
            2 => entry_b.apply(key, value, ENTRY_B_KERNEL)?,
            _ => return Err(BootEntryError::InvalidConfig),
        }
    }

    if !timeout_zero
        || !default_seen
        || entry_index != 2
        || !entry_a.complete()
        || !entry_b.complete()
    {
        return Err(BootEntryError::InvalidConfig);
    }
    Ok(ParsedConfig {
        slot,
        value_start,
        value_end,
    })
}

/// Returns the slot selected by a validated A/B, two-entry configuration.
pub fn default_entry_slot(config: &[u8]) -> Result<Slot, BootEntryError> {
    Ok(parse_config(config)?.slot)
}

/// Returns a copy of `config` with `default_entry` changed to `slot`.
///
/// Only the single default-entry digit changes; every other byte is
/// preserved. The input and output are both validated as complete A/B
/// configurations.
pub fn set_default_entry(
    config: &[u8],
    slot: Slot,
    out: &mut [u8],
) -> Result<usize, BootEntryError> {
    let parsed = parse_config(config)?;
    if out.len() < config.len() {
        return Err(BootEntryError::BufferTooSmall);
    }
    out[..config.len()].copy_from_slice(config);
    if parsed.value_end != parsed.value_start + 1 || parsed.value_end > config.len() {
        return Err(BootEntryError::InvalidConfig);
    }
    out[parsed.value_start] = slot_digit(slot);
    if default_entry_slot(&out[..config.len()])? != slot {
        return Err(BootEntryError::InvalidConfig);
    }
    Ok(config.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::string::{String, ToString};
    use std::vec;
    use std::vec::Vec;

    fn rendered(slot: Slot) -> Vec<u8> {
        let mut buffer = [0u8; MAX_BOOT_CONFIG_BYTES];
        let length = render_boot_config(slot, &mut buffer).unwrap();
        buffer[..length].to_vec()
    }

    fn text(bytes: &[u8]) -> String {
        core::str::from_utf8(bytes).unwrap().into()
    }

    #[test]
    fn rendered_configs_select_the_requested_slot() {
        let a = rendered(Slot::A);
        let b = rendered(Slot::B);
        assert_eq!(default_entry_slot(&a).unwrap(), Slot::A);
        assert_eq!(default_entry_slot(&b).unwrap(), Slot::B);
        let a_text = text(&a);
        let b_text = text(&b);
        assert!(a_text.contains("timeout: 0\ndefault_entry: 1\n"));
        assert!(b_text.contains("timeout: 0\ndefault_entry: 2\n"));
        assert!(a_text.contains("\n/NOVA OS\n"));
        assert!(a_text.contains("\n/NOVA OS Slot B\n"));
        assert!(a_text.contains("path: boot():/boot/limine/nova-kernel\n"));
        assert!(a_text.contains("path: boot():/boot/limine/nova-kernel-b\n"));
        assert_eq!(ENTRY_A_HEADER, "/NOVA OS");
        assert_eq!(ENTRY_B_HEADER, "/NOVA OS Slot B");
        assert!(a_text.contains(KERNEL_A_PATH));
        assert!(a_text.contains(KERNEL_B_PATH));
        // Only the default-entry digit differs between the two renders.
        assert_eq!(a.len(), b.len());
        let differences = a.iter().zip(b.iter()).filter(|(x, y)| x != y).count();
        assert_eq!(differences, 1);
    }

    #[test]
    fn switching_default_entry_roundtrips_and_preserves_every_other_byte() {
        let a = rendered(Slot::A);
        let mut switched = [0u8; MAX_BOOT_CONFIG_BYTES];
        let length = set_default_entry(&a, Slot::B, &mut switched).unwrap();
        assert_eq!(length, a.len());
        assert_eq!(default_entry_slot(&switched[..length]).unwrap(), Slot::B);
        let b = rendered(Slot::B);
        assert_eq!(&switched[..length], b.as_slice());
        let mut back = [0u8; MAX_BOOT_CONFIG_BYTES];
        let back_len = set_default_entry(&switched[..length], Slot::A, &mut back).unwrap();
        assert_eq!(&back[..back_len], a.as_slice());
        // Selecting the already active slot keeps the bytes identical.
        let mut same = [0u8; MAX_BOOT_CONFIG_BYTES];
        let same_len = set_default_entry(&a, Slot::A, &mut same).unwrap();
        assert_eq!(&same[..same_len], a.as_slice());
        // Buffer bounds are enforced.
        assert_eq!(
            render_boot_config(Slot::A, &mut [0u8; 32]),
            Err(BootEntryError::BufferTooSmall)
        );
        let mut tiny = [0u8; 10];
        assert_eq!(
            set_default_entry(&a, Slot::B, &mut tiny),
            Err(BootEntryError::BufferTooSmall)
        );
        assert_eq!(
            BootEntryError::BufferTooSmall.description(),
            "boot configuration buffer is too small"
        );
        assert_eq!(
            BootEntryError::InvalidConfig.description(),
            "boot configuration is not a valid A/B layout"
        );
    }

    #[test]
    fn crlf_configuration_is_validated_and_switched() {
        let a = text(&rendered(Slot::A)).replace('\n', "\r\n");
        let bytes = a.as_bytes();
        assert_eq!(default_entry_slot(bytes).unwrap(), Slot::A);
        let mut out = [0u8; MAX_BOOT_CONFIG_BYTES];
        let length = set_default_entry(bytes, Slot::B, &mut out).unwrap();
        let switched = core::str::from_utf8(&out[..length]).unwrap();
        assert_eq!(switched, a.replace("default_entry: 1", "default_entry: 2"));
        assert_eq!(default_entry_slot(&out[..length]).unwrap(), Slot::B);
    }

    #[test]
    fn extra_settings_comments_and_order_are_preserved() {
        let config = text(&rendered(Slot::A)).replace(
            "resolution: 1024x768x32",
            "# keep this comment\n    resolution: 800x600x32",
        );
        let mut out = [0u8; MAX_BOOT_CONFIG_BYTES];
        let length = set_default_entry(config.as_bytes(), Slot::B, &mut out).unwrap();
        assert_eq!(
            core::str::from_utf8(&out[..length]).unwrap(),
            config.replace("default_entry: 1", "default_entry: 2")
        );
    }

    #[test]
    fn malformed_configurations_are_rejected() {
        let a = text(&rendered(Slot::A));
        let cases = [
            String::new(),
            "timeout: 0\n".into(),
            a.replace("default_entry: 1\n", ""),
            a.replace("default_entry: 1", "default_entry: 0"),
            a.replace("default_entry: 1", "default_entry: 3"),
            a.replace("default_entry: 1", "default_entry: yes"),
            a.replace("timeout: 0", "timeout: 5"),
            a.replace("default_entry: 1", "default_entry: 1\ndefault_entry: 2"),
            a.replace("path: boot():/boot/limine/nova-kernel\n", ""),
            a.replace(
                "path: boot():/boot/limine/nova-kernel\n",
                "path: boot():/boot/limine/other\n",
            ),
            a.replace(
                "path: boot():/boot/limine/nova-kernel-b\n",
                "path: boot():/boot/limine/nova-kernel\n",
            ),
            a.replace("kaslr: no", "kaslr: yes"),
            a.replace("paging_mode: 4level", "paging_mode: 5level"),
            a.replace("protocol: limine", "protocol: linux"),
            a.replace(
                "randomise_hhdm_base: no",
                "randomise_hhdm_base: yes",
            ),
            format!("{}/NOVA OS Extra\n    protocol: limine\n", a),
            // Missing the second entry entirely.
            a.split("\n/NOVA OS Slot B").next().unwrap().to_string() + "\n",
            // Duplicate kernel path within one entry.
            a.replace(
                "    comment: NOVA OS slot A kernel\n",
                "    path: boot():/boot/limine/nova-kernel\n",
            ),
            // Wrong entry order.
            a.replace("/NOVA OS Slot B", "/TEMP").replace("/NOVA OS\n", "/NOVA OS Slot B\n").replace("/TEMP", "/NOVA OS"),
            // Two `path:` lines in slot B.
            a.replace(
                "    comment: NOVA OS slot B kernel\n",
                "    path: boot():/boot/limine/nova-kernel-b\n",
            ),
            a.replace("default_entry: 1", "default_entry: unknown"),
            "timeout: 0\ndefault_entry: 1\n/NOVA OS\n    protocol: limine\n    path: boot():/boot/limine/nova-kernel\n    paging_mode: 4level\n    kaslr: no\n    randomise_hhdm_base: no\n".to_string(),
        ];
        for (index, case) in cases.iter().enumerate() {
            assert!(
                default_entry_slot(case.as_bytes()).is_err(),
                "case {} unexpectedly accepted: {:?}",
                index,
                case
            );
        }
        let mut out = [0u8; MAX_BOOT_CONFIG_BYTES];
        assert_eq!(
            set_default_entry(&rendered(Slot::A), Slot::B, &mut out[..4]),
            Err(BootEntryError::BufferTooSmall)
        );
        // Non-UTF8 and NUL bytes are rejected.
        let mut bad = rendered(Slot::A);
        bad[0] = 0;
        assert_eq!(default_entry_slot(&bad), Err(BootEntryError::InvalidConfig));
        let mut non_utf8 = rendered(Slot::A);
        non_utf8[1] = 0xff;
        assert_eq!(
            default_entry_slot(&non_utf8),
            Err(BootEntryError::InvalidConfig)
        );
        // Oversized configuration is rejected.
        let mut huge = vec![b'#'; MAX_BOOT_CONFIG_BYTES + 1];
        assert_eq!(
            default_entry_slot(&huge),
            Err(BootEntryError::InvalidConfig)
        );
        huge[0] = b'\n';
        assert_eq!(
            default_entry_slot(&huge),
            Err(BootEntryError::InvalidConfig)
        );
    }
}
