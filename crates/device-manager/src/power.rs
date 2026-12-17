//! Read-only power/battery/thermal reporting and ACPI action policy.

use crate::pci::UnsupportedReason;

/// Power request supported by the baseline system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerAction {
    /// Orderly power off.
    Shutdown,
    /// Orderly restart.
    Restart,
}

/// Features deliberately deferred in this milestone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferredPowerFeature {
    /// Suspend-to-RAM is not implemented.
    Suspend,
    /// Hibernation is not implemented.
    Hibernate,
    /// CPU frequency scaling is not implemented.
    FrequencyScaling,
}

/// Concrete action plan returned by the ACPI policy layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerPlan {
    /// Requested action.
    pub action: PowerAction,
    /// True when the firmware provided a working ACPI action path.
    pub use_acpi: bool,
    /// True when the caller must halt/reset through the fallback path.
    pub halt_fallback: bool,
    /// Stable explanation for logs and the UI.
    pub reason: &'static str,
}

/// Plans shutdown or restart, using ACPI when available and halt fallback
/// otherwise.
pub const fn power_plan(
    action: PowerAction,
    acpi_shutdown_available: bool,
    acpi_restart_available: bool,
) -> PowerPlan {
    let available = match action {
        PowerAction::Shutdown => acpi_shutdown_available,
        PowerAction::Restart => acpi_restart_available,
    };
    if available {
        PowerPlan {
            action,
            use_acpi: true,
            halt_fallback: false,
            reason: "ACPI power action available.",
        }
    } else {
        PowerPlan {
            action,
            use_acpi: false,
            halt_fallback: true,
            reason: "ACPI action unavailable; using halt fallback and advisory notice.",
        }
    }
}

/// Capability summary for Settings and System Monitor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerCapabilities {
    /// ACPI shutdown path is available.
    pub acpi_shutdown: bool,
    /// ACPI restart path is available.
    pub acpi_restart: bool,
    /// Battery state is reported by firmware.
    pub battery_reporting: bool,
    /// AC online state is reported by firmware.
    pub ac_online_reporting: bool,
    /// Thermal zones are reported by firmware.
    pub thermal_reporting: bool,
    /// Deferred capabilities never appear as supported.
    pub suspend_supported: bool,
    /// Deferred capabilities never appear as supported.
    pub hibernate_supported: bool,
    /// Deferred capabilities never appear as supported.
    pub frequency_scaling_supported: bool,
}

/// Bounded read-only power state for the milestone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PowerState {
    /// External AC state, or `None` when unavailable.
    pub ac_online: Option<bool>,
    /// Primary battery percentage, or `None` when unavailable.
    pub battery_percent: Option<u8>,
    /// True when a reported battery is charging.
    pub charging: bool,
    /// Battery health percentage, or `None` when unavailable.
    pub battery_health_percent: Option<u8>,
    /// Number of active read-only thermal zones.
    pub thermal_zone_count: u8,
    /// True when any thermal zone reports a critical condition.
    pub critical_thermal: bool,
    /// ACPI shutdown availability.
    pub acpi_shutdown_available: bool,
    /// ACPI restart availability.
    pub acpi_restart_available: bool,
}

impl PowerState {
    /// Creates a state with every read-only field unavailable and no ACPI
    /// action support.
    pub const fn unavailable() -> Self {
        Self {
            ac_online: None,
            battery_percent: None,
            charging: false,
            battery_health_percent: None,
            thermal_zone_count: 0,
            critical_thermal: false,
            acpi_shutdown_available: false,
            acpi_restart_available: false,
        }
    }

    /// Validates percentage and thermal-count limits.
    pub fn validate(&self) -> Result<(), UnsupportedReason> {
        if self.battery_percent.is_some_and(|percent| percent > 100)
            || self
                .battery_health_percent
                .is_some_and(|percent| percent > 100)
        {
            return Err(UnsupportedReason::UnknownDevice);
        }
        if self.thermal_zone_count > 8 {
            return Err(UnsupportedReason::UnknownDevice);
        }
        Ok(())
    }

    /// Returns the capability summary.
    pub const fn capabilities(&self) -> PowerCapabilities {
        PowerCapabilities {
            acpi_shutdown: self.acpi_shutdown_available,
            acpi_restart: self.acpi_restart_available,
            battery_reporting: self.battery_percent.is_some(),
            ac_online_reporting: self.ac_online.is_some(),
            thermal_reporting: self.thermal_zone_count != 0,
            suspend_supported: false,
            hibernate_supported: false,
            frequency_scaling_supported: false,
        }
    }

    /// Lists the deferred power features for honest UI/status reporting.
    pub const fn deferred_features() -> [DeferredPowerFeature; 3] {
        [
            DeferredPowerFeature::Suspend,
            DeferredPowerFeature::Hibernate,
            DeferredPowerFeature::FrequencyScaling,
        ]
    }

    /// Plans a shutdown request from the current ACPI availability.
    pub const fn plan_shutdown(&self) -> PowerPlan {
        power_plan(
            PowerAction::Shutdown,
            self.acpi_shutdown_available,
            self.acpi_restart_available,
        )
    }

    /// Plans a restart request from the current ACPI availability.
    pub const fn plan_restart(&self) -> PowerPlan {
        power_plan(
            PowerAction::Restart,
            self.acpi_shutdown_available,
            self.acpi_restart_available,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_state_reports_no_false_capabilities() {
        let state = PowerState::unavailable();
        assert_eq!(state.validate(), Ok(()));
        let caps = state.capabilities();
        assert!(!caps.acpi_shutdown);
        assert!(!caps.acpi_restart);
        assert!(!caps.battery_reporting);
        assert!(!caps.ac_online_reporting);
        assert!(!caps.thermal_reporting);
        assert!(!caps.suspend_supported);
        assert!(!caps.hibernate_supported);
        assert!(!caps.frequency_scaling_supported);
        assert_eq!(PowerState::deferred_features().len(), 3);
    }

    #[test]
    fn power_plan_uses_acpi_or_halt_fallback_per_action() {
        let shutdown = power_plan(PowerAction::Shutdown, true, false);
        assert!(shutdown.use_acpi);
        assert!(!shutdown.halt_fallback);
        let restart = power_plan(PowerAction::Restart, true, false);
        assert!(!restart.use_acpi);
        assert!(restart.halt_fallback);
        assert!(restart.reason.contains("halt fallback"));
    }

    #[test]
    fn state_reports_real_fields_and_validates_bounds() {
        let state = PowerState {
            ac_online: Some(true),
            battery_percent: Some(72),
            charging: true,
            battery_health_percent: Some(91),
            thermal_zone_count: 2,
            critical_thermal: false,
            acpi_shutdown_available: true,
            acpi_restart_available: true,
        };
        assert_eq!(state.validate(), Ok(()));
        let caps = state.capabilities();
        assert!(caps.battery_reporting);
        assert!(caps.ac_online_reporting);
        assert!(caps.thermal_reporting);
        assert!(state.plan_shutdown().use_acpi);
        assert!(state.plan_restart().use_acpi);
        let bad = PowerState {
            battery_percent: Some(101),
            ..state
        };
        assert!(bad.validate().is_err());
        let bad_thermal = PowerState {
            thermal_zone_count: 9,
            ..state
        };
        assert!(bad_thermal.validate().is_err());
    }
}
