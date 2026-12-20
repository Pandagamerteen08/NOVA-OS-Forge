//! Bounded device-manager runtime controller and audit log.
//!
//! This module adds the operational sequencing a trusted ring-3 device-manager
//! service needs around the existing policy table: device registration with
//! unsupported classification, bind/fault/unbind/re-probe calls with bounded
//! audit records, recovery action selection and device-state accounting. It
//! still performs no hardware access; the service executes driver probes and
//! teardown outside this module.

use crate::catalog::register_validated_drivers;
use crate::driver::{DriverDescriptor, DriverId, RecoveryAction};
use crate::{
    Device, DeviceFailure, DeviceId, DeviceManager, DeviceState, ManagerError, UnsupportedReason,
};

/// Maximum retained runtime audit events.
pub const MAX_AUDIT_EVENTS: usize = 64;

/// Operation recorded in the runtime audit log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditKind {
    /// Device registered in the tree.
    Registered,
    /// Device was classified as unsupported or deferred.
    ClassifiedUnsupported,
    /// Driver selection bound the device.
    Bound,
    /// A bind attempt was rejected.
    BindRejected,
    /// A bound driver reported a probe/runtime fault.
    Faulted,
    /// A bound device was explicitly unbound.
    Unbound,
    /// A failed device was returned to detected state.
    Reprobe,
}

/// One bounded audit record. No secrets or raw device memory are stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuditEvent {
    /// Monotonic sequence number.
    pub sequence: u32,
    /// Device involved.
    pub device: DeviceId,
    /// Operation kind.
    pub kind: AuditKind,
    /// Driver involved, when known.
    pub driver: Option<DriverId>,
    /// Failure reason, when the operation failed or faulted.
    pub failure: Option<DeviceFailure>,
    /// Unsupported classification, when applicable.
    pub unsupported: Option<UnsupportedReason>,
    /// Recovery action selected on a fault.
    pub recovery: Option<RecoveryAction>,
}

impl AuditEvent {
    const EMPTY: Self = Self {
        sequence: 0,
        device: DeviceId(0),
        kind: AuditKind::Registered,
        driver: None,
        failure: None,
        unsupported: None,
        recovery: None,
    };
}

/// Snapshot counts for the runtime device tree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RuntimeCounts {
    /// Detected devices awaiting bind.
    pub detected: u32,
    /// Bound devices.
    pub bound: u32,
    /// Failed devices.
    pub failed: u32,
    /// Deliberately unsupported or deferred devices.
    pub unsupported: u32,
    /// Total registered devices.
    pub total: u32,
}

/// Device-manager runtime facade around [`DeviceManager`].
#[derive(Clone, Debug)]
pub struct RuntimeDeviceManager {
    /// Underlying policy table.
    pub policy: DeviceManager,
    events: [AuditEvent; MAX_AUDIT_EVENTS],
    next_sequence: u32,
    event_count: usize,
    dropped_events: u32,
    bind_attempts: u32,
    bind_successes: u32,
    faults: u32,
    reprobes: u32,
}

impl RuntimeDeviceManager {
    /// Creates a runtime manager with the built-in validated driver catalog.
    pub fn with_builtin_drivers(
        safe_mode: bool,
        allow_experimental: bool,
    ) -> Result<Self, ManagerError> {
        let mut policy = DeviceManager::new(safe_mode, allow_experimental);
        register_validated_drivers(&mut policy)?;
        Ok(Self::from_policy(policy))
    }

    /// Creates a runtime manager without registering built-in drivers.
    pub fn empty(safe_mode: bool, allow_experimental: bool) -> Self {
        Self::from_policy(DeviceManager::new(safe_mode, allow_experimental))
    }

    fn from_policy(policy: DeviceManager) -> Self {
        Self {
            policy,
            events: [AuditEvent::EMPTY; MAX_AUDIT_EVENTS],
            next_sequence: 1,
            event_count: 0,
            dropped_events: 0,
            bind_attempts: 0,
            bind_successes: 0,
            faults: 0,
            reprobes: 0,
        }
    }

    /// Registers one discovered device and audits its classification.
    pub fn register_device(&mut self, device: Device) -> Result<(), ManagerError> {
        let id = device.id;
        self.policy.register_device(device)?;
        let registered = self.policy.devices.get(id).copied();
        match registered {
            Some(device) if device.state == DeviceState::Unsupported => {
                self.audit(AuditEvent {
                    device: id,
                    kind: AuditKind::ClassifiedUnsupported,
                    failure: Some(DeviceFailure::Unsupported),
                    unsupported: device.unsupported_reason,
                    ..AuditEvent::EMPTY
                });
            }
            _ => {
                self.audit(AuditEvent {
                    device: id,
                    kind: AuditKind::Registered,
                    ..AuditEvent::EMPTY
                });
            }
        }
        Ok(())
    }

    /// Selects a driver and claims inherited resources for one device.
    ///
    /// The caller must invoke the actual probe after this succeeds and call
    /// [`Self::report_fault`] if the probe fails.
    pub fn bind(&mut self, device: DeviceId) -> Result<DriverDescriptor, ManagerError> {
        self.bind_attempts = self.bind_attempts.saturating_add(1);
        match self.policy.bind(device) {
            Ok(driver) => {
                self.bind_successes = self.bind_successes.saturating_add(1);
                self.audit(AuditEvent {
                    device,
                    driver: Some(driver.id),
                    kind: AuditKind::Bound,
                    ..AuditEvent::EMPTY
                });
                Ok(driver)
            }
            Err(error) => {
                let failure = self
                    .policy
                    .devices
                    .get(device)
                    .and_then(|stored| stored.failure);
                let unsupported = match error {
                    ManagerError::Unsupported(reason) => Some(reason),
                    _ => self
                        .policy
                        .devices
                        .get(device)
                        .and_then(|stored| stored.unsupported_reason),
                };
                self.audit(AuditEvent {
                    device,
                    kind: AuditKind::BindRejected,
                    failure,
                    unsupported,
                    ..AuditEvent::EMPTY
                });
                Err(error)
            }
        }
    }

    /// Records a runtime fault, releases resources and audits the recovery
    /// action chosen by driver criticality.
    pub fn report_fault(
        &mut self,
        device: DeviceId,
        failure: DeviceFailure,
    ) -> Result<RecoveryAction, ManagerError> {
        let driver = self
            .policy
            .devices
            .get(device)
            .and_then(|stored| stored.bound_driver);
        let action = self.policy.report_fault(device, failure)?;
        self.faults = self.faults.saturating_add(1);
        self.audit(AuditEvent {
            device,
            driver,
            kind: AuditKind::Faulted,
            failure: Some(failure),
            recovery: Some(action),
            ..AuditEvent::EMPTY
        });
        Ok(action)
    }

    /// Releases claimed resources for one bound device.
    pub fn unbind(&mut self, device: DeviceId) -> Result<(), ManagerError> {
        let driver = self
            .policy
            .devices
            .get(device)
            .and_then(|stored| stored.bound_driver);
        match self.policy.unbind(device) {
            Ok(()) => {
                self.audit(AuditEvent {
                    device,
                    driver,
                    kind: AuditKind::Unbound,
                    ..AuditEvent::EMPTY
                });
                Ok(())
            }
            Err(error) => {
                self.audit(AuditEvent {
                    device,
                    driver,
                    kind: AuditKind::BindRejected,
                    ..AuditEvent::EMPTY
                });
                Err(error)
            }
        }
    }

    /// Returns a failed device to detected state for a later retry.
    pub fn reprobe(&mut self, device: DeviceId) -> Result<(), ManagerError> {
        match self.policy.reprobe(device) {
            Ok(()) => {
                self.reprobes = self.reprobes.saturating_add(1);
                self.audit(AuditEvent {
                    device,
                    kind: AuditKind::Reprobe,
                    ..AuditEvent::EMPTY
                });
                Ok(())
            }
            Err(error) => {
                let failure = self
                    .policy
                    .devices
                    .get(device)
                    .and_then(|stored| stored.failure);
                self.audit(AuditEvent {
                    device,
                    kind: AuditKind::BindRejected,
                    failure,
                    ..AuditEvent::EMPTY
                });
                Err(error)
            }
        }
    }

    /// Returns state counts across the device tree.
    pub fn counts(&self) -> RuntimeCounts {
        let mut counts = RuntimeCounts::default();
        for device in self.policy.devices.iter() {
            counts.total = counts.total.saturating_add(1);
            match device.state {
                DeviceState::Detected => counts.detected = counts.detected.saturating_add(1),
                DeviceState::Bound => counts.bound = counts.bound.saturating_add(1),
                DeviceState::Failed => counts.failed = counts.failed.saturating_add(1),
                DeviceState::Unsupported => {
                    counts.unsupported = counts.unsupported.saturating_add(1);
                }
            }
        }
        counts
    }

    /// Number of bind attempts, successful or rejected.
    pub const fn bind_attempts(&self) -> u32 {
        self.bind_attempts
    }

    /// Number of successful binds.
    pub const fn bind_successes(&self) -> u32 {
        self.bind_successes
    }

    /// Number of reported faults.
    pub const fn faults(&self) -> u32 {
        self.faults
    }

    /// Number of successful reprobe transitions.
    pub const fn reprobes(&self) -> u32 {
        self.reprobes
    }

    /// Number of retained audit records.
    pub const fn event_count(&self) -> usize {
        self.event_count
    }

    /// Number of audit records dropped after the bounded log filled.
    pub const fn dropped_events(&self) -> u32 {
        self.dropped_events
    }

    /// Returns one retained audit record in chronological order.
    pub fn event(&self, index: usize) -> Option<AuditEvent> {
        if index >= self.event_count {
            return None;
        }
        self.events.get(index).copied()
    }

    fn audit(&mut self, mut event: AuditEvent) {
        event.sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        if self.event_count < MAX_AUDIT_EVENTS {
            self.events[self.event_count] = event;
            self.event_count += 1;
        } else {
            self.events.copy_within(1..MAX_AUDIT_EVENTS, 0);
            self.events[MAX_AUDIT_EVENTS - 1] = event;
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::{BarKind, BarResource, PciAddress, PciIdentity};

    fn ata_identity() -> PciIdentity {
        PciIdentity {
            vendor: 0x8086,
            device: 0x7010,
            class_code: 0x01,
            subclass: 0x01,
            prog_if: 0x80,
            revision: 0x00,
        }
    }

    fn ata_device(id: u32, base: u64, irq: u32) -> Device {
        let mut bars = [None; 6];
        bars[0] = Some(BarResource {
            index: 0,
            kind: BarKind::Memory32,
            base,
            size: 0x1000,
            firmware_assigned: base != 0,
            prefetchable: false,
        });
        Device::pci(
            DeviceId(id),
            "ATA PIO IDE controller",
            PciAddress::new(0, 1, 0).unwrap(),
            ata_identity(),
            bars,
            Some(irq),
        )
    }

    fn unsupported_pci_device(id: u32) -> Device {
        Device::pci(
            DeviceId(id),
            "Wireless controller",
            PciAddress::new(0, 2, 0).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x2723,
                class_code: 0x0d,
                subclass: 0x80,
                prog_if: 0x00,
                revision: 0,
            },
            [None; 6],
            None,
        )
    }

    #[test]
    fn runtime_registers_classifies_and_binds() {
        let mut runtime = RuntimeDeviceManager::with_builtin_drivers(false, false).unwrap();
        runtime
            .register_device(ata_device(1, 0xfe00_0000, 5))
            .unwrap();
        assert_eq!(runtime.event_count(), 1);
        let driver = runtime.bind(DeviceId(1)).unwrap();
        assert_eq!(driver.id, crate::DRIVER_ATA_PIO);
        let counts = runtime.counts();
        assert_eq!(counts.total, 1);
        assert_eq!(counts.bound, 1);
        assert_eq!(runtime.bind_attempts(), 1);
        assert_eq!(runtime.bind_successes(), 1);
        assert_eq!(runtime.event(0).unwrap().kind, AuditKind::Registered);
        assert_eq!(runtime.event(1).unwrap().kind, AuditKind::Bound);
        assert_eq!(
            runtime.event(1).unwrap().driver,
            Some(crate::DRIVER_ATA_PIO)
        );
        assert!(runtime.event(2).is_none());
    }

    #[test]
    fn runtime_classifies_deferred_devices_without_binding() {
        let mut runtime = RuntimeDeviceManager::with_builtin_drivers(false, false).unwrap();
        runtime.register_device(unsupported_pci_device(2)).unwrap();
        let counts = runtime.counts();
        assert_eq!(counts.unsupported, 1);
        assert_eq!(counts.detected, 0);
        let event = runtime.event(0).unwrap();
        assert_eq!(event.kind, AuditKind::ClassifiedUnsupported);
        assert!(event.unsupported.is_some());
        assert!(runtime.bind(DeviceId(2)).is_err());
        assert_eq!(runtime.event(1).unwrap().kind, AuditKind::BindRejected);
        assert_eq!(runtime.bind_successes(), 0);
    }

    #[test]
    fn runtime_fault_unbind_and_reprobe_are_audited() {
        let mut runtime = RuntimeDeviceManager::with_builtin_drivers(false, false).unwrap();
        runtime
            .register_device(ata_device(1, 0xfe00_0000, 5))
            .unwrap();
        runtime.bind(DeviceId(1)).unwrap();
        let action = runtime
            .report_fault(DeviceId(1), DeviceFailure::ProbeFailed)
            .unwrap();
        assert_eq!(action, RecoveryAction::BootRecovery);
        assert_eq!(runtime.faults(), 1);
        assert_eq!(runtime.policy.resources.len(), 0);
        assert_eq!(runtime.counts().failed, 1);
        let fault = runtime.event(2).unwrap();
        assert_eq!(fault.kind, AuditKind::Faulted);
        assert_eq!(fault.recovery, Some(RecoveryAction::BootRecovery));
        runtime.reprobe(DeviceId(1)).unwrap();
        assert_eq!(runtime.reprobes(), 1);
        assert_eq!(runtime.counts().detected, 1);
        runtime.bind(DeviceId(1)).unwrap();
        runtime.unbind(DeviceId(1)).unwrap();
        assert_eq!(runtime.event(5).unwrap().kind, AuditKind::Unbound);
        assert_eq!(runtime.counts().detected, 1);
        assert!(runtime.unbind(DeviceId(1)).is_err());
        assert_eq!(runtime.event(6).unwrap().kind, AuditKind::BindRejected);
    }

    #[test]
    fn runtime_optional_driver_fault_selects_fallback() {
        let mut runtime = RuntimeDeviceManager::with_builtin_drivers(false, false).unwrap();
        let mut bars = [None; 6];
        bars[0] = Some(BarResource {
            index: 0,
            kind: BarKind::Memory32,
            base: 0xfebf_0000,
            size: 0x4000,
            firmware_assigned: true,
            prefetchable: false,
        });
        let hda = Device::pci(
            DeviceId(3),
            "Intel HDA",
            PciAddress::new(0, 27, 0).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x293e,
                class_code: 0x04,
                subclass: 0x03,
                prog_if: 0,
                revision: 1,
            },
            bars,
            Some(22),
        );
        runtime.register_device(hda).unwrap();
        runtime.bind(DeviceId(3)).unwrap();
        let action = runtime
            .report_fault(DeviceId(3), DeviceFailure::DriverFault)
            .unwrap();
        assert!(matches!(action, RecoveryAction::Fallback(_)));
    }

    #[test]
    fn runtime_audit_log_is_bounded_and_keeps_newest_entries() {
        let mut runtime = RuntimeDeviceManager::empty(false, false);
        for id in 0..80u32 {
            let _ = runtime.reprobe(DeviceId(100 + id));
        }
        assert_eq!(runtime.event_count(), MAX_AUDIT_EVENTS);
        assert_eq!(runtime.dropped_events(), 80 - MAX_AUDIT_EVENTS as u32);
        let first = runtime.event(0).expect("oldest retained");
        let last = runtime.event(MAX_AUDIT_EVENTS - 1).expect("newest");
        assert_eq!(last.sequence - first.sequence + 1, MAX_AUDIT_EVENTS as u32);
        assert!(runtime.event(MAX_AUDIT_EVENTS).is_none());
    }
}
