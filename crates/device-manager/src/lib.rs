//! Device-manager policy core for NOVA OS.
//!
//! The trusted ring-3 device manager uses this crate to model discovered
//! devices, inherited PCI resources, driver matching, bounded driver lifecycle,
//! device permissions and read-only power information. The crate performs no
//! port I/O, MMIO, DMA or syscalls. Kernel drivers and the device-manager
//! service supply the actual hardware operations.
//!
//! The crate is `no_std`, allocation-free and contains no `unsafe` code.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod broker;
pub mod catalog;
pub mod driver;
pub mod pci;
pub mod power;
pub mod runtime;

pub use broker::{AppId, DeviceAccess, DeviceClass, DeviceHandle, DevicePermissionBroker};
pub use catalog::{
    DRIVER_AHCI, DRIVER_ATA_PIO, DRIVER_E1000E, DRIVER_FIRMWARE_FRAMEBUFFER, DRIVER_HDA,
    DRIVER_NVME, DRIVER_PS2_KEYBOARD, DRIVER_PS2_MOUSE, DRIVER_USB_HID, DRIVER_USB_HUB,
    DRIVER_VIRTIO_NET, DRIVER_XHCI, VALIDATED_DRIVERS, classify_unsupported_pci,
    classify_unsupported_usb_class, register_validated_drivers,
};
pub use driver::{
    Criticality, DriverCapabilities, DriverClass, DriverDescriptor, DriverId, DriverRegistry,
    HardwareMatch, PackageVersion, PciMatch, RecoveryAction, SelectionError,
    unsupported_reason_text,
};
pub use pci::{
    BarKind, BarResource, PciAddress, PciIdentity, ResourceError, ResourceRegistry,
    UnsupportedReason, validate_inherited_bars, validate_relocation,
};
pub use power::{
    DeferredPowerFeature, PowerAction, PowerCapabilities, PowerPlan, PowerState, power_plan,
};
pub use runtime::{AuditEvent, AuditKind, MAX_AUDIT_EVENTS, RuntimeCounts, RuntimeDeviceManager};

/// Module name kept for the workspace scaffold checks.
pub const MODULE_NAME: &str = "device_manager";

/// Maximum number of registered drivers.
pub const MAX_DRIVERS: usize = 32;
/// Maximum number of devices in one policy instance.
pub const MAX_DEVICES: usize = 32;
/// Maximum number of claimed platform resources.
pub const MAX_RESOURCES: usize = 64;

/// Stable device identifier assigned by the discovery layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DeviceId(pub u32);

/// Lifecycle state of a discovered device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceState {
    /// Device is present and has a candidate driver.
    Detected,
    /// Device is present but deliberately unsupported in this milestone.
    Unsupported,
    /// A driver is bound and owns the device resources.
    Bound,
    /// Probing or runtime operation failed and resources were released.
    Failed,
}

/// Recorded reason for a failed or unsupported device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceFailure {
    /// The probe returned an I/O or protocol error.
    ProbeFailed,
    /// A bound driver faulted and was contained.
    DriverFault,
    /// Required inherited firmware resources conflict with another owner.
    ResourceConflict,
    /// Required firmware BAR or interrupt assignment is missing or invalid.
    InvalidResource,
    /// The device class is deferred or unsupported.
    Unsupported,
    /// The device did not answer within its probe budget.
    Timeout,
    /// The device was removed.
    Removed,
}

/// One discovered device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Device {
    /// Stable device identifier.
    pub id: DeviceId,
    /// Human-readable model or discovery label.
    pub name: &'static str,
    /// PCI identity when this is a PCI function.
    pub pci: Option<PciIdentity>,
    /// PCI bus/device/function address.
    pub pci_address: Option<PciAddress>,
    /// Platform device key for PS/2, firmware framebuffer and USB children.
    pub platform_key: Option<&'static str>,
    /// USB interface/device class code for children behind an xHCI controller.
    pub usb_class: Option<u8>,
    /// Parent device for USB children.
    pub parent: Option<DeviceId>,
    /// Inherited BAR descriptors. `None` slots are unused.
    pub bars: [Option<BarResource>; 6],
    /// Inherited interrupt line.
    pub irq: Option<u32>,
    /// Current lifecycle state.
    pub state: DeviceState,
    /// Bound driver when `state == Bound`.
    pub bound_driver: Option<DriverId>,
    /// Failure detail when `state == Failed`.
    pub failure: Option<DeviceFailure>,
    /// Unsupported classification when `state == Unsupported`.
    pub unsupported_reason: Option<UnsupportedReason>,
}

impl Device {
    /// Creates a platform device without PCI identity.
    pub const fn platform(id: DeviceId, name: &'static str, key: &'static str) -> Self {
        Self {
            id,
            name,
            pci: None,
            pci_address: None,
            platform_key: Some(key),
            usb_class: None,
            parent: None,
            bars: [None; 6],
            irq: None,
            state: DeviceState::Detected,
            bound_driver: None,
            failure: None,
            unsupported_reason: None,
        }
    }

    /// Creates a PCI function with inherited bars and interrupt line.
    pub const fn pci(
        id: DeviceId,
        name: &'static str,
        address: PciAddress,
        identity: PciIdentity,
        bars: [Option<BarResource>; 6],
        irq: Option<u32>,
    ) -> Self {
        Self {
            id,
            name,
            pci: Some(identity),
            pci_address: Some(address),
            platform_key: None,
            usb_class: None,
            parent: None,
            bars,
            irq,
            state: DeviceState::Detected,
            bound_driver: None,
            failure: None,
            unsupported_reason: None,
        }
    }

    /// Creates a USB child device such as a HID keyboard or hub.
    pub const fn usb(id: DeviceId, name: &'static str, parent: DeviceId, class_code: u8) -> Self {
        Self {
            id,
            name,
            pci: None,
            pci_address: None,
            platform_key: None,
            usb_class: Some(class_code),
            parent: Some(parent),
            bars: [None; 6],
            irq: None,
            state: DeviceState::Detected,
            bound_driver: None,
            failure: None,
            unsupported_reason: None,
        }
    }
}

/// Fixed-capacity device table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceTree {
    entries: [Option<Device>; MAX_DEVICES],
}

impl DeviceTree {
    /// Creates an empty device tree.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_DEVICES],
        }
    }

    /// Inserts a device, rejecting duplicate identifiers and a full table.
    pub fn insert(&mut self, mut device: Device) -> Result<(), TreeError> {
        if self.get(device.id).is_some() {
            return Err(TreeError::Duplicate);
        }

        if device.state == DeviceState::Detected {
            if let Some(identity) = device.pci
                && let Some(reason) = classify_unsupported_pci(&identity)
            {
                device.state = DeviceState::Unsupported;
                device.unsupported_reason = Some(reason);
                device.failure = Some(DeviceFailure::Unsupported);
            }
            if let Some(class_code) = device.usb_class
                && let Some(reason) = classify_unsupported_usb_class(class_code)
            {
                device.state = DeviceState::Unsupported;
                device.unsupported_reason = Some(reason);
                device.failure = Some(DeviceFailure::Unsupported);
            }
        }

        for slot in &mut self.entries {
            if slot.is_none() {
                *slot = Some(device);
                return Ok(());
            }
        }
        Err(TreeError::Full)
    }

    /// Looks up a device by stable identifier.
    pub fn get(&self, id: DeviceId) -> Option<&Device> {
        self.entries.iter().flatten().find(|device| device.id == id)
    }

    /// Looks up a mutable device by stable identifier.
    pub fn get_mut(&mut self, id: DeviceId) -> Option<&mut Device> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|device| device.id == id)
    }

    /// Iterates over every present device in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &Device> {
        self.entries.iter().flatten()
    }

    /// Returns the number of stored devices.
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Returns true when no device is stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for DeviceTree {
    fn default() -> Self {
        Self::new()
    }
}

/// Errors from the device table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TreeError {
    /// A device with this identifier already exists.
    Duplicate,
    /// The fixed-capacity table is full.
    Full,
    /// The requested device is absent.
    NotFound,
}

/// Errors from device lifecycle operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagerError {
    /// The device identifier is unknown.
    DeviceNotFound,
    /// A device with this identifier is already registered.
    DuplicateDevice,
    /// The device is deliberately unsupported.
    Unsupported(UnsupportedReason),
    /// Driver selection failed.
    Selection(SelectionError),
    /// Inherited firmware resources are invalid.
    InvalidResource(ResourceError),
    /// The operation is invalid for the current device state.
    BadState,
    /// The fixed-capacity device table is full.
    Tree(TreeError),
    /// The driver registry is full or invalid.
    DriverRegistry,
}

/// Policy device manager for driver matching and bounded lifecycle.
#[derive(Clone, Debug)]
pub struct DeviceManager {
    /// Registered drivers.
    pub drivers: DriverRegistry,
    /// Discovered devices.
    pub devices: DeviceTree,
    /// Claimed platform resources.
    pub resources: ResourceRegistry,
    /// Safe mode excludes optional and unsigned optional drivers.
    pub safe_mode: bool,
    /// Experimental drivers are disabled unless explicitly enabled.
    pub allow_experimental: bool,
}

impl DeviceManager {
    /// Creates a manager with explicit safe-mode and experimental policy.
    pub fn new(safe_mode: bool, allow_experimental: bool) -> Self {
        Self {
            drivers: DriverRegistry::new(),
            devices: DeviceTree::new(),
            resources: ResourceRegistry::new(),
            safe_mode,
            allow_experimental,
        }
    }

    /// Registers one driver descriptor.
    pub fn register_driver(&mut self, driver: DriverDescriptor) -> Result<(), ManagerError> {
        self.drivers
            .register(driver)
            .map_err(|_| ManagerError::DriverRegistry)
    }

    /// Registers one discovered device.
    pub fn register_device(&mut self, device: Device) -> Result<(), ManagerError> {
        self.devices.insert(device).map_err(ManagerError::Tree)
    }

    /// Selects and binds a driver, claiming inherited resources atomically.
    ///
    /// The caller (the trusted device manager service) performs the actual
    /// probe after this policy step. A probe failure is reported with
    /// [`Self::report_fault`], which releases the claims.
    pub fn bind(&mut self, device_id: DeviceId) -> Result<DriverDescriptor, ManagerError> {
        let device = *self
            .devices
            .get(device_id)
            .ok_or(ManagerError::DeviceNotFound)?;
        if device.state == DeviceState::Unsupported {
            return Err(ManagerError::Unsupported(
                device
                    .unsupported_reason
                    .unwrap_or(UnsupportedReason::UnknownDevice),
            ));
        }
        if device.state != DeviceState::Detected {
            return Err(ManagerError::BadState);
        }

        let driver = self
            .drivers
            .select(&device, self.safe_mode, self.allow_experimental)
            .map_err(ManagerError::Selection)?;

        let resources = match validate_inherited_bars(&device) {
            Ok(bars) => bars,
            Err(error) => {
                self.mark_failed(device_id, DeviceFailure::InvalidResource);
                return Err(ManagerError::InvalidResource(error));
            }
        };

        for resource in resources.iter().flatten() {
            if let Err(error) = self.resources.claim(device_id, *resource) {
                self.resources.release_owner(device_id);
                self.mark_failed(device_id, DeviceFailure::ResourceConflict);
                return Err(ManagerError::InvalidResource(error));
            }
        }
        if let Some(irq) = device.irq {
            let Some(irq_resource) =
                Resource::new(crate::pci::ResourceKind::Irq, u64::from(irq), 1)
            else {
                self.resources.release_owner(device_id);
                self.mark_failed(device_id, DeviceFailure::InvalidResource);
                return Err(ManagerError::InvalidResource(ResourceError::InvalidBar));
            };
            if let Err(error) = self.resources.claim(device_id, irq_resource) {
                self.resources.release_owner(device_id);
                self.mark_failed(device_id, DeviceFailure::ResourceConflict);
                return Err(ManagerError::InvalidResource(error));
            }
        }

        if let Some(entry) = self.devices.get_mut(device_id) {
            entry.state = DeviceState::Bound;
            entry.bound_driver = Some(driver.id);
            entry.failure = None;
        }
        Ok(driver)
    }

    /// Releases resources for a bound device without probing another driver.
    pub fn unbind(&mut self, device_id: DeviceId) -> Result<(), ManagerError> {
        let Some(device) = self.devices.get(device_id) else {
            return Err(ManagerError::DeviceNotFound);
        };
        if device.state != DeviceState::Bound {
            return Err(ManagerError::BadState);
        }
        self.resources.release_owner(device_id);
        if let Some(entry) = self.devices.get_mut(device_id) {
            entry.state = DeviceState::Detected;
            entry.bound_driver = None;
            entry.failure = None;
        }
        Ok(())
    }

    /// Records a probe or runtime fault, releases resources and chooses the
    /// recovery action from the bound driver criticality.
    pub fn report_fault(
        &mut self,
        device_id: DeviceId,
        failure: DeviceFailure,
    ) -> Result<RecoveryAction, ManagerError> {
        let Some(device) = self.devices.get(device_id) else {
            return Err(ManagerError::DeviceNotFound);
        };
        let driver = device.bound_driver.and_then(|id| self.drivers.get(id));
        let action = match driver {
            Some(descriptor) if descriptor.criticality == Criticality::BootCritical => {
                RecoveryAction::BootRecovery
            }
            Some(descriptor) => RecoveryAction::Fallback(descriptor.class),
            None => RecoveryAction::Fallback(DriverClass::Other),
        };

        self.resources.release_owner(device_id);
        self.mark_failed(device_id, failure);
        Ok(action)
    }

    /// Returns a failed device to `Detected` so a later bind can retry.
    ///
    /// Unsupported devices cannot be re-probed into support.
    pub fn reprobe(&mut self, device_id: DeviceId) -> Result<(), ManagerError> {
        let Some(device) = self.devices.get_mut(device_id) else {
            return Err(ManagerError::DeviceNotFound);
        };
        if device.state == DeviceState::Unsupported {
            return Err(ManagerError::Unsupported(
                device
                    .unsupported_reason
                    .unwrap_or(UnsupportedReason::UnknownDevice),
            ));
        }
        if device.state != DeviceState::Failed {
            return Err(ManagerError::BadState);
        }
        self.resources.release_owner(device_id);
        device.state = DeviceState::Detected;
        device.bound_driver = None;
        device.failure = None;
        Ok(())
    }

    fn mark_failed(&mut self, device_id: DeviceId, failure: DeviceFailure) {
        if let Some(entry) = self.devices.get_mut(device_id) {
            entry.state = DeviceState::Failed;
            entry.bound_driver = None;
            entry.failure = Some(failure);
        }
    }
}

use crate::pci::Resource;

#[cfg(test)]
mod tests;
