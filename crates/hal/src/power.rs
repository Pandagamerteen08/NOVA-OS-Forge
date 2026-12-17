//! Power, battery, AC and thermal read-only contracts.

use crate::{Error, Result};

/// Maximum batteries reported in one snapshot.
pub const MAX_BATTERIES: usize = 4;
/// Maximum thermal zones reported in one snapshot.
pub const MAX_THERMAL_ZONES: usize = 8;
/// Temperature value that marks an unknown reading.
pub const TEMPERATURE_UNAVAILABLE: i32 = i32::MIN;

/// One battery or UPS source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatteryInfo {
    /// Whether a battery is present.
    pub present: bool,
    /// Charge percentage, 0..=100.
    pub charge_percent: u8,
    /// True when external power is charging the battery.
    pub charging: bool,
    /// Health percentage, 0..=100, or zero when unavailable.
    pub health_percent: u8,
    /// Design capacity in milliwatt-hours, or zero when unavailable.
    pub design_capacity_mwh: u32,
    /// Remaining capacity in milliwatt-hours, or zero when unavailable.
    pub remaining_capacity_mwh: u32,
}

impl BatteryInfo {
    /// Validates percentage and capacity fields.
    pub fn validate(&self) -> Result<()> {
        if self.charge_percent > 100 || self.health_percent > 100 {
            return Err(Error::InvalidArgument);
        }
        if self.present
            && self.design_capacity_mwh > 0
            && self.remaining_capacity_mwh > self.design_capacity_mwh
        {
            return Err(Error::InvalidArgument);
        }
        if !self.present
            && (self.charge_percent != 0
                || self.charging
                || self.health_percent != 0
                || self.design_capacity_mwh != 0
                || self.remaining_capacity_mwh != 0)
        {
            return Err(Error::InvalidArgument);
        }
        Ok(())
    }
}

/// One read-only thermal zone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThermalZone {
    /// Stable ACPI thermal-zone identifier.
    pub zone_id: u32,
    /// Temperature in millidegrees Celsius, or [`TEMPERATURE_UNAVAILABLE`].
    pub temperature_millicelsius: i32,
    /// True when firmware marks the zone critical.
    pub critical: bool,
}

impl ThermalZone {
    /// Validates the zone identifier and temperature range.
    pub fn validate(&self) -> Result<()> {
        if self.zone_id == 0 {
            return Err(Error::InvalidArgument);
        }
        if self.temperature_millicelsius != TEMPERATURE_UNAVAILABLE
            && !(-100_000..=200_000).contains(&self.temperature_millicelsius)
        {
            return Err(Error::InvalidArgument);
        }
        Ok(())
    }
}

/// Bounded snapshot of platform power and thermal state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerSnapshot {
    /// External AC state, or `None` when firmware provides no power source.
    pub ac_online: Option<bool>,
    /// Fixed battery slots; only `batteries[..battery_count]` are valid.
    pub batteries: [BatteryInfo; MAX_BATTERIES],
    /// Number of valid battery entries.
    pub battery_count: u8,
    /// Fixed thermal slots; only `thermal_zones[..thermal_count]` are valid.
    pub thermal_zones: [ThermalZone; MAX_THERMAL_ZONES],
    /// Number of valid thermal-zone entries.
    pub thermal_count: u8,
    /// True only when a validated implementation supports suspend.
    pub suspend_supported: bool,
    /// True only when a validated implementation supports hibernation.
    pub hibernate_supported: bool,
    /// True only when a validated implementation supports frequency scaling.
    pub frequency_scaling_supported: bool,
}

impl PowerSnapshot {
    /// Returns an empty snapshot with every deferred capability disabled.
    pub const fn empty() -> Self {
        Self {
            ac_online: None,
            batteries: [BatteryInfo {
                present: false,
                charge_percent: 0,
                charging: false,
                health_percent: 0,
                design_capacity_mwh: 0,
                remaining_capacity_mwh: 0,
            }; MAX_BATTERIES],
            battery_count: 0,
            thermal_zones: [ThermalZone {
                zone_id: 0,
                temperature_millicelsius: TEMPERATURE_UNAVAILABLE,
                critical: false,
            }; MAX_THERMAL_ZONES],
            thermal_count: 0,
            suspend_supported: false,
            hibernate_supported: false,
            frequency_scaling_supported: false,
        }
    }

    /// Validates counts and every active entry.
    pub fn validate(&self) -> Result<()> {
        if usize::from(self.battery_count) > MAX_BATTERIES
            || usize::from(self.thermal_count) > MAX_THERMAL_ZONES
        {
            return Err(Error::LimitExceeded);
        }
        for entry in &self.batteries[..usize::from(self.battery_count)] {
            entry.validate()?;
        }
        for zone in &self.thermal_zones[..usize::from(self.thermal_count)] {
            zone.validate()?;
        }
        Ok(())
    }

    /// Returns true when at least one present battery reports charging.
    pub fn any_charging(&self) -> bool {
        self.batteries[..usize::from(self.battery_count.min(MAX_BATTERIES as u8))]
            .iter()
            .any(|battery| battery.present && battery.charging)
    }

    /// Returns true when any active thermal zone is critical.
    pub fn has_critical_thermal_zone(&self) -> bool {
        self.thermal_zones[..usize::from(self.thermal_count.min(MAX_THERMAL_ZONES as u8))]
            .iter()
            .any(|zone| zone.critical)
    }
}

/// Power management operations exposed by ACPI/platform firmware.
pub trait PowerController {
    /// Reads the current AC, battery and thermal state.
    fn snapshot(&mut self) -> Result<PowerSnapshot>;

    /// Requests an orderly ACPI shutdown.
    fn shutdown(&mut self) -> Result<()>;

    /// Requests an ACPI restart.
    fn restart(&mut self) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery() -> BatteryInfo {
        BatteryInfo {
            present: true,
            charge_percent: 80,
            charging: true,
            health_percent: 95,
            design_capacity_mwh: 50_000,
            remaining_capacity_mwh: 40_000,
        }
    }

    #[test]
    fn empty_snapshot_disables_deferred_features() {
        let snapshot = PowerSnapshot::empty();
        assert_eq!(snapshot.validate(), Ok(()));
        assert_eq!(snapshot.ac_online, None);
        assert!(!snapshot.any_charging());
        assert!(!snapshot.has_critical_thermal_zone());
        assert!(!snapshot.suspend_supported);
        assert!(!snapshot.hibernate_supported);
        assert!(!snapshot.frequency_scaling_supported);
    }

    #[test]
    fn active_entries_are_validated() {
        let mut snapshot = PowerSnapshot::empty();
        snapshot.ac_online = Some(true);
        snapshot.batteries[0] = battery();
        snapshot.battery_count = 1;
        snapshot.thermal_zones[0] = ThermalZone {
            zone_id: 1,
            temperature_millicelsius: 45_000,
            critical: false,
        };
        snapshot.thermal_count = 1;
        assert_eq!(snapshot.validate(), Ok(()));
        assert!(snapshot.any_charging());
        assert!(!snapshot.has_critical_thermal_zone());

        snapshot.thermal_zones[0].critical = true;
        assert!(snapshot.has_critical_thermal_zone());

        snapshot.battery_count = 5;
        assert_eq!(snapshot.validate(), Err(Error::LimitExceeded));
    }

    #[test]
    fn battery_and_thermal_bounds_are_checked() {
        assert_eq!(battery().validate(), Ok(()));
        assert_eq!(
            BatteryInfo {
                charge_percent: 101,
                ..battery()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            BatteryInfo {
                remaining_capacity_mwh: 60_000,
                ..battery()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            BatteryInfo {
                present: false,
                ..battery()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            ThermalZone {
                zone_id: 0,
                temperature_millicelsius: 1,
                critical: false,
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            ThermalZone {
                zone_id: 1,
                temperature_millicelsius: 999_999,
                critical: false,
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
    }
}
