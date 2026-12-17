//! Shared startup mode and service-stage state engine.

use crate::StartupError;

pub const MAX_SERVICES: usize = 24;
pub const MAX_HARDWARE_ENTRIES: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupMode {
    Normal,
    Installer,
    FirstRun,
    Recovery,
    Safe,
    Diagnostic,
}

impl StartupMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Installer => "Installer",
            Self::FirstRun => "First run setup",
            Self::Recovery => "Recovery",
            Self::Safe => "Safe mode",
            Self::Diagnostic => "Diagnostic",
        }
    }

    /// Safe mode keeps optional drivers, networking, audio and third-party
    /// autostart out of the boot path.
    pub const fn allows_optional_services(self) -> bool {
        !matches!(self, Self::Safe)
    }

    pub const fn shows_details_by_default(self) -> bool {
        matches!(self, Self::Diagnostic)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceClass {
    Critical,
    Optional,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceState {
    Pending,
    Starting,
    Ready,
    Failed,
}

impl ServiceState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Starting => "Starting",
            Self::Ready => "Ready",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceEntry {
    pub name: &'static str,
    pub class: ServiceClass,
    pub state: ServiceState,
}

impl ServiceEntry {
    pub const fn new(name: &'static str, class: ServiceClass, state: ServiceState) -> Self {
        Self { name, class, state }
    }

    const EMPTY: Self = Self::new("", ServiceClass::Optional, ServiceState::Pending);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareKind {
    Display,
    Storage,
    Input,
    Network,
    Audio,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareState {
    Ready,
    Absent,
    Failed,
}

impl HardwareState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready",
            Self::Absent => "Absent",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HardwareEntry {
    pub kind: HardwareKind,
    pub state: HardwareState,
    pub detail: &'static str,
}

impl HardwareEntry {
    pub const fn new(kind: HardwareKind, state: HardwareState, detail: &'static str) -> Self {
        Self {
            kind,
            state,
            detail,
        }
    }

    const EMPTY: Self = Self::new(HardwareKind::Display, HardwareState::Absent, "");
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupPhase {
    Services,
    Ready,
    Degraded,
    Failed,
}

/// Counts and flags for startup presentation. There is no synthetic
/// percentage; the caller may display stage counts or an indeterminate bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgressSummary {
    pub total: u32,
    pub pending: u32,
    pub starting: u32,
    pub ready: u32,
    pub failed: u32,
    pub critical_total: u32,
    pub critical_ready: u32,
    pub critical_failed: u32,
    pub optional_failed: u32,
    pub hardware_ready: u32,
    pub hardware_failed: u32,
    pub hardware_absent: u32,
    pub hardware_total: u32,
    pub indeterminate: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartupEngine {
    mode: StartupMode,
    services: [ServiceEntry; MAX_SERVICES],
    service_count: usize,
    hardware: [HardwareEntry; MAX_HARDWARE_ENTRIES],
    hardware_count: usize,
}

impl StartupEngine {
    pub fn new(
        mode: StartupMode,
        services: &[ServiceEntry],
        hardware: &[HardwareEntry],
    ) -> Result<Self, StartupError> {
        if services.len() > MAX_SERVICES || hardware.len() > MAX_HARDWARE_ENTRIES {
            return Err(StartupError::Capacity);
        }
        let mut engine = Self {
            mode,
            services: [ServiceEntry::EMPTY; MAX_SERVICES],
            service_count: services.len(),
            hardware: [HardwareEntry::EMPTY; MAX_HARDWARE_ENTRIES],
            hardware_count: hardware.len(),
        };
        for (index, entry) in services.iter().enumerate() {
            if entry.name.is_empty() {
                return Err(StartupError::InvalidArgument);
            }
            if services[..index]
                .iter()
                .any(|other| other.name == entry.name)
            {
                return Err(StartupError::Duplicate);
            }
            engine.services[index] = *entry;
        }
        for (index, entry) in hardware.iter().enumerate() {
            if hardware[..index]
                .iter()
                .any(|other| other.kind == entry.kind)
            {
                return Err(StartupError::Duplicate);
            }
            engine.hardware[index] = *entry;
        }
        Ok(engine)
    }

    pub const fn mode(&self) -> StartupMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: StartupMode) {
        self.mode = mode;
    }

    pub fn services(&self) -> &[ServiceEntry] {
        &self.services[..self.service_count]
    }

    pub fn hardware(&self) -> &[HardwareEntry] {
        &self.hardware[..self.hardware_count]
    }

    pub fn service(&self, name: &str) -> Option<&ServiceEntry> {
        self.services().iter().find(|entry| entry.name == name)
    }

    fn service_index(&self, name: &str) -> Option<usize> {
        self.services().iter().position(|entry| entry.name == name)
    }

    /// Applies a checked service state transition.
    pub fn set_service_state(
        &mut self,
        name: &str,
        state: ServiceState,
    ) -> Result<(), StartupError> {
        let index = self.service_index(name).ok_or(StartupError::NotFound)?;
        let current = self.services[index].state;
        if current == state {
            return Ok(());
        }
        let allowed = matches!(
            (current, state),
            (ServiceState::Pending, ServiceState::Starting)
                | (ServiceState::Pending, ServiceState::Failed)
                | (ServiceState::Starting, ServiceState::Ready)
                | (ServiceState::Starting, ServiceState::Failed)
                | (ServiceState::Ready, ServiceState::Failed)
                | (ServiceState::Failed, ServiceState::Starting)
                | (ServiceState::Failed, ServiceState::Pending)
        );
        if !allowed {
            return Err(StartupError::InvalidTransition);
        }
        self.services[index].state = state;
        Ok(())
    }

    /// Retries a failed service by moving it back to Starting.
    pub fn retry_service(&mut self, name: &str) -> Result<(), StartupError> {
        let entry = self.service(name).ok_or(StartupError::NotFound)?;
        if entry.state != ServiceState::Failed {
            return Err(StartupError::InvalidTransition);
        }
        self.set_service_state(name, ServiceState::Starting)
    }

    pub fn set_hardware_state(
        &mut self,
        kind: HardwareKind,
        state: HardwareState,
    ) -> Result<(), StartupError> {
        let entry = self
            .hardware
            .iter_mut()
            .take(self.hardware_count)
            .find(|entry| entry.kind == kind)
            .ok_or(StartupError::NotFound)?;
        entry.state = state;
        Ok(())
    }

    pub fn hardware_state(&self, kind: HardwareKind) -> Option<HardwareState> {
        self.hardware()
            .iter()
            .find(|entry| entry.kind == kind)
            .map(|entry| entry.state)
    }

    pub fn summary(&self) -> ProgressSummary {
        let mut summary = ProgressSummary {
            total: self.service_count as u32,
            pending: 0,
            starting: 0,
            ready: 0,
            failed: 0,
            critical_total: 0,
            critical_ready: 0,
            critical_failed: 0,
            optional_failed: 0,
            hardware_ready: 0,
            hardware_failed: 0,
            hardware_absent: 0,
            hardware_total: self.hardware_count as u32,
            indeterminate: false,
        };
        for entry in self.services() {
            match entry.state {
                ServiceState::Pending => summary.pending += 1,
                ServiceState::Starting => {
                    summary.starting += 1;
                    summary.indeterminate = true;
                }
                ServiceState::Ready => summary.ready += 1,
                ServiceState::Failed => {
                    summary.failed += 1;
                    if entry.class == ServiceClass::Critical {
                        summary.critical_failed += 1;
                    } else {
                        summary.optional_failed += 1;
                    }
                }
            }
            if entry.class == ServiceClass::Critical {
                summary.critical_total += 1;
                if entry.state == ServiceState::Ready {
                    summary.critical_ready += 1;
                }
            }
        }
        for entry in self.hardware() {
            match entry.state {
                HardwareState::Ready => summary.hardware_ready += 1,
                HardwareState::Failed => summary.hardware_failed += 1,
                HardwareState::Absent => summary.hardware_absent += 1,
            }
        }
        summary
    }

    /// Known completed stage fraction in whole percent, or `None` while at
    /// least one service is actively starting (indeterminate). This is derived
    /// only from real service counts, never a timed animation.
    pub fn progress_percent(&self) -> Option<u32> {
        let summary = self.summary();
        if summary.indeterminate {
            return None;
        }
        if summary.total == 0 {
            return Some(100);
        }
        Some(summary.ready.saturating_mul(100) / summary.total)
    }

    pub fn critical_failure(&self) -> Option<ServiceEntry> {
        self.services().iter().copied().find(|entry| {
            entry.class == ServiceClass::Critical && entry.state == ServiceState::Failed
        })
    }

    pub fn optional_failure(&self) -> Option<ServiceEntry> {
        self.services().iter().copied().find(|entry| {
            entry.class == ServiceClass::Optional && entry.state == ServiceState::Failed
        })
    }

    pub fn phase(&self) -> StartupPhase {
        let summary = self.summary();
        if summary.critical_failed > 0 {
            StartupPhase::Failed
        } else if summary.pending == 0 && summary.starting == 0 && summary.failed == 0 {
            StartupPhase::Ready
        } else if summary.optional_failed > 0 && summary.pending == 0 && summary.starting == 0 {
            StartupPhase::Degraded
        } else {
            StartupPhase::Services
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn services() -> [ServiceEntry; 4] {
        [
            ServiceEntry::new("storage", ServiceClass::Critical, ServiceState::Pending),
            ServiceEntry::new("display", ServiceClass::Critical, ServiceState::Pending),
            ServiceEntry::new("network", ServiceClass::Optional, ServiceState::Pending),
            ServiceEntry::new("audio", ServiceClass::Optional, ServiceState::Pending),
        ]
    }

    fn hardware() -> [HardwareEntry; 2] {
        [
            HardwareEntry::new(HardwareKind::Display, HardwareState::Ready, "framebuffer"),
            HardwareEntry::new(HardwareKind::Audio, HardwareState::Absent, "no codec"),
        ]
    }

    #[test]
    fn new_engine_validates_capacity_duplicates_and_names() {
        let s = services();
        let h = hardware();
        let engine = StartupEngine::new(StartupMode::Normal, &s, &h).unwrap();
        assert_eq!(engine.services().len(), 4);
        assert_eq!(engine.phase(), StartupPhase::Services);

        let duplicate = [s[0], s[0]];
        assert_eq!(
            StartupEngine::new(StartupMode::Normal, &duplicate, &h),
            Err(StartupError::Duplicate)
        );
        let empty_name = [ServiceEntry::new(
            "",
            ServiceClass::Critical,
            ServiceState::Pending,
        )];
        assert_eq!(
            StartupEngine::new(StartupMode::Normal, &empty_name, &h),
            Err(StartupError::InvalidArgument)
        );
        let too_many = [ServiceEntry::new("s", ServiceClass::Optional, ServiceState::Pending);
            MAX_SERVICES + 1];
        assert_eq!(
            StartupEngine::new(StartupMode::Normal, &too_many, &hardware()),
            Err(StartupError::Capacity)
        );
        let duplicate_hw = [h[0], h[0]];
        assert_eq!(
            StartupEngine::new(StartupMode::Normal, &s, &duplicate_hw),
            Err(StartupError::Duplicate)
        );
    }

    #[test]
    fn transitions_are_checked_and_progress_is_real() {
        let mut engine = StartupEngine::new(StartupMode::Normal, &services(), &hardware()).unwrap();
        assert_eq!(engine.progress_percent(), Some(0));
        engine
            .set_service_state("storage", ServiceState::Starting)
            .unwrap();
        assert_eq!(engine.progress_percent(), None);
        let summary = engine.summary();
        assert!(summary.indeterminate);
        assert_eq!(summary.starting, 1);
        assert_eq!(summary.critical_total, 2);
        engine
            .set_service_state("storage", ServiceState::Ready)
            .unwrap();
        engine
            .set_service_state("display", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("display", ServiceState::Ready)
            .unwrap();
        assert_eq!(engine.progress_percent(), Some(50));
        assert_eq!(engine.phase(), StartupPhase::Services);
        assert_eq!(
            engine.set_service_state("network", ServiceState::Ready),
            Err(StartupError::InvalidTransition)
        );
        engine
            .set_service_state("network", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("network", ServiceState::Ready)
            .unwrap();
        engine
            .set_service_state("audio", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("audio", ServiceState::Ready)
            .unwrap();
        assert_eq!(engine.phase(), StartupPhase::Ready);
        assert_eq!(engine.progress_percent(), Some(100));
        assert_eq!(engine.summary().hardware_ready, 1);
        assert_eq!(engine.summary().hardware_absent, 1);
    }

    #[test]
    fn optional_failure_degrades_and_critical_failure_fails() {
        let mut engine = StartupEngine::new(StartupMode::Normal, &services(), &hardware()).unwrap();
        engine
            .set_service_state("storage", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("storage", ServiceState::Ready)
            .unwrap();
        engine
            .set_service_state("display", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("display", ServiceState::Ready)
            .unwrap();
        engine
            .set_service_state("network", ServiceState::Starting)
            .unwrap();
        engine
            .set_service_state("network", ServiceState::Ready)
            .unwrap();
        engine
            .set_service_state("audio", ServiceState::Failed)
            .unwrap();
        assert_eq!(engine.phase(), StartupPhase::Degraded);
        assert!(engine.optional_failure().is_some());
        assert!(engine.critical_failure().is_none());
        assert_eq!(engine.retry_service("audio"), Ok(()));
        assert_eq!(
            engine.service("audio").unwrap().state,
            ServiceState::Starting
        );
        engine
            .set_service_state("audio", ServiceState::Failed)
            .unwrap();
        engine
            .set_service_state("network", ServiceState::Failed)
            .unwrap();
        engine
            .set_service_state("storage", ServiceState::Failed)
            .unwrap();
        assert_eq!(engine.phase(), StartupPhase::Failed);
        assert_eq!(engine.critical_failure().unwrap().name, "storage");
        assert_eq!(engine.summary().critical_failed, 1);
        assert_eq!(engine.summary().optional_failed, 2);
        engine.retry_service("storage").unwrap();
        engine
            .set_service_state("storage", ServiceState::Ready)
            .unwrap();
    }

    #[test]
    fn mode_policies_match_approved_behavior() {
        assert!(!StartupMode::Safe.allows_optional_services());
        assert!(StartupMode::Normal.allows_optional_services());
        assert!(StartupMode::Diagnostic.shows_details_by_default());
        assert!(!StartupMode::Normal.shows_details_by_default());
        assert_eq!(StartupMode::FirstRun.label(), "First run setup");
        assert_eq!(ServiceState::Ready.label(), "Ready");
        assert_eq!(HardwareState::Absent.label(), "Absent");
    }

    #[test]
    fn hardware_updates_work_by_kind() {
        let mut engine =
            StartupEngine::new(StartupMode::Diagnostic, &services(), &hardware()).unwrap();
        assert_eq!(
            engine.hardware_state(HardwareKind::Audio),
            Some(HardwareState::Absent)
        );
        assert_eq!(
            engine.set_hardware_state(HardwareKind::Audio, HardwareState::Failed),
            Ok(())
        );
        assert_eq!(
            engine.set_hardware_state(HardwareKind::Network, HardwareState::Ready),
            Err(StartupError::NotFound)
        );
        assert_eq!(engine.summary().hardware_failed, 1);
    }
}
