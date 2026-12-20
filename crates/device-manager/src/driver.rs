//! Driver descriptors, deterministic matching and bounded lifecycle policy.

use crate::pci::{PciIdentity, UnsupportedReason};
use crate::{Device, DeviceState, MAX_DRIVERS};

/// Stable driver identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DriverId(pub u16);

/// Driver package version stored in signed metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct PackageVersion {
    /// Major version.
    pub major: u16,
    /// Minor version.
    pub minor: u16,
    /// Patch version.
    pub patch: u16,
}

/// Capability bits required by a driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverCapabilities(u32);

impl DriverCapabilities {
    /// Basic access to the bound device.
    pub const DEVICE_ACCESS: Self = Self(1 << 0);
    /// Bus-master DMA.
    pub const DMA: Self = Self(1 << 1);
    /// Interrupt handling.
    pub const IRQ: Self = Self(1 << 2);
    /// MMIO register access.
    pub const MMIO: Self = Self(1 << 3);
    /// Port I/O access.
    pub const IO_PORT: Self = Self(1 << 4);

    /// Builds a capability set, rejecting unknown bits.
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !((1 << 5) - 1) != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    /// Raw capability bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Union of two capability sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns true when every required capability is present.
    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// Returns true when no capability is required.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Broad functional class of a driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverClass {
    /// Storage controller.
    Storage,
    /// Keyboard or pointer input.
    Input,
    /// Display or framebuffer.
    Display,
    /// Audio controller.
    Audio,
    /// Wired network controller.
    Network,
    /// USB host controller.
    UsbHost,
    /// Other or unclassified.
    Other,
}

/// Whether a failure requires recovery or can be contained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Criticality {
    /// Boot-critical device: failure requires Safe mode/recovery.
    BootCritical,
    /// Optional device: failure is contained and the fallback continues.
    Optional,
}

/// PCI match pattern. Every present field must match. At least one field must
/// be present; an empty pattern never matches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciMatch {
    /// Required vendor identifier.
    pub vendor: Option<u16>,
    /// Required device identifier.
    pub device: Option<u16>,
    /// Required base class code.
    pub class_code: Option<u8>,
    /// Required subclass code.
    pub subclass: Option<u8>,
    /// Required programming interface.
    pub prog_if: Option<u8>,
}

impl PciMatch {
    /// Returns true when `identity` satisfies every present field.
    pub fn matches(&self, identity: &PciIdentity) -> bool {
        if self.vendor.is_none()
            && self.device.is_none()
            && self.class_code.is_none()
            && self.subclass.is_none()
            && self.prog_if.is_none()
        {
            return false;
        }
        self.vendor.is_none_or(|value| value == identity.vendor)
            && self.device.is_none_or(|value| value == identity.device)
            && self
                .class_code
                .is_none_or(|value| value == identity.class_code)
            && self.subclass.is_none_or(|value| value == identity.subclass)
            && self.prog_if.is_none_or(|value| value == identity.prog_if)
    }
}

/// One hardware match rule.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HardwareMatch {
    /// Match a PCI identity.
    Pci(PciMatch),
    /// Match a named platform device such as `ps2-keyboard`.
    Platform(&'static str),
    /// Match a USB class code behind a validated xHCI controller.
    UsbClass(u8),
}

impl HardwareMatch {
    /// Returns true when the rule matches `device`.
    pub fn matches(&self, device: &Device) -> bool {
        match self {
            Self::Pci(pattern) => device
                .pci
                .as_ref()
                .is_some_and(|identity| pattern.matches(identity)),
            Self::Platform(key) => device.platform_key == Some(*key),
            Self::UsbClass(class_code) => device.usb_class == Some(*class_code),
        }
    }
}

/// Policy descriptor for one signed driver package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverDescriptor {
    /// Stable driver identifier.
    pub id: DriverId,
    /// Reverse-domain signed package identifier.
    pub package_id: &'static str,
    /// Human-readable driver name.
    pub name: &'static str,
    /// Package version.
    pub version: PackageVersion,
    /// Hardware match rules. Empty rules are invalid.
    pub matches: &'static [HardwareMatch],
    /// Capabilities requested from the device manager.
    pub capabilities: DriverCapabilities,
    /// Functional class.
    pub class: DriverClass,
    /// Boot-critical or optional containment policy.
    pub criticality: Criticality,
    /// Experimental drivers are disabled unless explicitly enabled.
    pub experimental: bool,
    /// Built-in trusted driver. Boot-critical drivers must be built in.
    pub builtin: bool,
    /// Higher priority wins deterministic selection.
    pub priority: u8,
    /// Signed package trust domain label (`dev`, `stable`, `builtin`).
    pub trust_domain: &'static str,
}

impl DriverDescriptor {
    /// Validates descriptor invariants.
    pub fn validate(&self) -> Result<(), RegistryError> {
        if self.package_id.is_empty()
            || self.name.is_empty()
            || self.trust_domain.is_empty()
            || self.matches.is_empty()
        {
            return Err(RegistryError::InvalidDescriptor);
        }
        if self.capabilities.is_empty()
            || !self
                .capabilities
                .contains(DriverCapabilities::DEVICE_ACCESS)
        {
            return Err(RegistryError::InvalidDescriptor);
        }
        if self.criticality == Criticality::BootCritical && !self.builtin {
            return Err(RegistryError::InvalidDescriptor);
        }
        Ok(())
    }

    /// Returns true when at least one rule matches `device`.
    pub fn matches_device(&self, device: &Device) -> bool {
        self.matches.iter().any(|rule| rule.matches(device))
    }
}

/// Errors from registering drivers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistryError {
    /// The registry is full.
    Full,
    /// Driver identifier already exists.
    DuplicateId,
    /// Package identifier already exists.
    DuplicatePackage,
    /// Descriptor metadata is invalid.
    InvalidDescriptor,
}

/// Errors from driver selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SelectionError {
    /// No registered driver matches the device.
    NoMatch,
    /// Two drivers with equal top priority match; selection is ambiguous.
    Conflict,
    /// Matching drivers exist but policy filters excluded them.
    FilteredByPolicy,
}

/// Recovery action after a contained fault.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryAction {
    /// Boot-critical failure: enter Safe mode or recovery.
    BootRecovery,
    /// Optional failure: continue with the domain fallback.
    Fallback(DriverClass),
}

/// Fixed-capacity driver registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverRegistry {
    entries: [Option<DriverDescriptor>; MAX_DRIVERS],
}

impl DriverRegistry {
    /// Creates an empty registry.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_DRIVERS],
        }
    }

    /// Registers a validated descriptor.
    pub fn register(&mut self, descriptor: DriverDescriptor) -> Result<(), RegistryError> {
        descriptor.validate()?;
        for existing in self.entries.iter().flatten() {
            if existing.id == descriptor.id {
                return Err(RegistryError::DuplicateId);
            }
            if existing.package_id == descriptor.package_id {
                return Err(RegistryError::DuplicatePackage);
            }
        }
        let Some(slot) = self.entries.iter_mut().find(|slot| slot.is_none()) else {
            return Err(RegistryError::Full);
        };
        *slot = Some(descriptor);
        Ok(())
    }

    /// Looks up a driver descriptor by identifier.
    pub fn get(&self, id: DriverId) -> Option<&DriverDescriptor> {
        self.entries
            .iter()
            .flatten()
            .find(|descriptor| descriptor.id == id)
    }

    /// Iterates over registered descriptors.
    pub fn iter(&self) -> impl Iterator<Item = &DriverDescriptor> {
        self.entries.iter().flatten()
    }

    /// Returns the number of registered drivers.
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Returns true when no driver is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Selects the highest-priority permitted driver deterministically.
    ///
    /// Safe mode admits only built-in boot-critical drivers. Experimental
    /// drivers are excluded unless `allow_experimental` is true. Equal top
    /// priority is rejected as a conflict instead of depending on order.
    pub fn select(
        &self,
        device: &Device,
        safe_mode: bool,
        allow_experimental: bool,
    ) -> Result<DriverDescriptor, SelectionError> {
        if device.state == DeviceState::Unsupported {
            return Err(SelectionError::FilteredByPolicy);
        }

        let mut best: Option<DriverDescriptor> = None;
        let mut best_priority = 0u8;
        let mut conflict = false;
        let mut saw_match = false;
        for descriptor in self.iter() {
            if !descriptor.matches_device(device) {
                continue;
            }
            saw_match = true;
            if descriptor.experimental && !allow_experimental {
                continue;
            }
            if safe_mode
                && !(descriptor.criticality == Criticality::BootCritical && descriptor.builtin)
            {
                continue;
            }
            match best {
                None => {
                    best = Some(*descriptor);
                    best_priority = descriptor.priority;
                    conflict = false;
                }
                Some(_) if descriptor.priority > best_priority => {
                    best = Some(*descriptor);
                    best_priority = descriptor.priority;
                    conflict = false;
                }
                Some(_) if descriptor.priority == best_priority => {
                    conflict = true;
                }
                Some(_) => {}
            }
        }

        match best {
            Some(_) if conflict => Err(SelectionError::Conflict),
            Some(descriptor) => Ok(descriptor),
            None if saw_match => Err(SelectionError::FilteredByPolicy),
            None => Err(SelectionError::NoMatch),
        }
    }
}

impl Default for DriverRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Maps an unsupported device reason to a user-visible explanation.
pub fn unsupported_reason_text(reason: UnsupportedReason) -> &'static str {
    match reason {
        UnsupportedReason::VendorGpuAccelerationDeferred => {
            "Vendor GPU acceleration is deferred; using the firmware framebuffer."
        }
        UnsupportedReason::WifiDeferred => "Wi-Fi support is deferred.",
        UnsupportedReason::BluetoothDeferred => "Bluetooth support is deferred.",
        UnsupportedReason::UsbMassStorageDeferred => "USB mass storage is deferred.",
        UnsupportedReason::UsbAudioDeferred => "USB audio is deferred.",
        UnsupportedReason::UsbNetworkDeferred => "USB networking is deferred.",
        UnsupportedReason::LegacyUsbControllerDeferred => {
            "Legacy USB controllers below xHCI are deferred."
        }
        UnsupportedReason::AhciUnsupported => {
            "AHCI controller detected; NOVA has no AHCI driver yet."
        }
        UnsupportedReason::NvmeUnsupported => {
            "NVMe controller detected; NOVA has no NVMe driver yet."
        }
        UnsupportedReason::MassStorageUnsupported => {
            "No validated driver is available for this mass-storage controller."
        }
        UnsupportedReason::UnknownDevice => "No validated driver is available for this device.",
    }
}
