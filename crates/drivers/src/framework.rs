//! Minimal vendor-neutral driver matching.
//!
//! The registry stores static descriptors. It does not allocate and it does
//! not bind a driver by itself. The kernel uses a match to decide which device
//! probe to run.

use crate::pci::PciDevice;

/// Description of one supported device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverDescriptor {
    /// Stable driver name.
    pub name: &'static str,
    /// Required vendor ID, or `None` for any vendor.
    pub vendor_id: Option<u16>,
    /// Required device ID, or `None` for any device.
    pub device_id: Option<u16>,
    /// Required class code, or `None` for any class.
    pub class_code: Option<u8>,
}

impl DriverDescriptor {
    /// Returns true when every present filter matches the device.
    pub fn matches(&self, device: &PciDevice) -> bool {
        self.vendor_id.is_none_or(|value| value == device.vendor_id)
            && self.device_id.is_none_or(|value| value == device.device_id)
            && self
                .class_code
                .is_none_or(|value| value == device.class_code)
    }
}

/// Errors returned by a driver registration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriverError {
    /// The fixed registry is full.
    Full,
    /// The name is empty.
    EmptyName,
    /// A descriptor with no filters would match every device.
    EmptyMatch,
    /// The name is already registered.
    DuplicateName,
}

impl DriverError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Full => "the driver registry is full",
            Self::EmptyName => "a driver name is empty",
            Self::EmptyMatch => "a driver descriptor has no match fields",
            Self::DuplicateName => "the driver name is already registered",
        }
    }
}

/// Fixed-capacity driver registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriverRegistry<const N: usize> {
    entries: [Option<DriverDescriptor>; N],
    len: usize,
}

impl<const N: usize> DriverRegistry<N> {
    /// Creates an empty registry.
    pub const fn empty() -> Self {
        Self {
            entries: [None; N],
            len: 0,
        }
    }

    /// Number of registered drivers.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no driver is registered.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Registers one descriptor.
    pub fn register(&mut self, descriptor: DriverDescriptor) -> Result<(), DriverError> {
        if descriptor.name.is_empty() {
            return Err(DriverError::EmptyName);
        }

        if descriptor.vendor_id.is_none()
            && descriptor.device_id.is_none()
            && descriptor.class_code.is_none()
        {
            return Err(DriverError::EmptyMatch);
        }

        if self
            .entries
            .iter()
            .flatten()
            .any(|entry| entry.name == descriptor.name)
        {
            return Err(DriverError::DuplicateName);
        }

        if self.len == N {
            return Err(DriverError::Full);
        }

        self.entries[self.len] = Some(descriptor);
        self.len += 1;

        Ok(())
    }

    /// Returns the first descriptor that matches the device.
    pub fn find(&self, device: &PciDevice) -> Option<DriverDescriptor> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.matches(device))
            .copied()
    }

    /// Iterates over registered descriptors.
    pub fn iter(&self) -> impl Iterator<Item = DriverDescriptor> + '_ {
        self.entries[..self.len].iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pci::PciAddress;

    const DEVICE: PciDevice = PciDevice {
        address: PciAddress {
            segment: 0,
            bus: 0,
            device: 3,
            function: 0,
        },
        vendor_id: 0x1234,
        device_id: 0x11e8,
        revision_id: 0,
        programming_interface: 0,
        subclass: 0,
        class_code: 0,
        header_type: 0,
    };

    const EDU: DriverDescriptor = DriverDescriptor {
        name: "edu",
        vendor_id: Some(0x1234),
        device_id: Some(0x11e8),
        class_code: None,
    };

    #[test]
    fn matches_exact_vendor_and_device() {
        let registry = {
            let mut registry = DriverRegistry::<4>::empty();
            registry.register(EDU).expect("registration fits");
            registry
        };

        assert_eq!(registry.find(&DEVICE), Some(EDU));
    }

    #[test]
    fn matches_vendor_only() {
        let descriptor = DriverDescriptor {
            name: "vendor",
            vendor_id: Some(0x1234),
            device_id: None,
            class_code: None,
        };
        assert!(descriptor.matches(&DEVICE));
    }

    #[test]
    fn matches_class_only() {
        let descriptor = DriverDescriptor {
            name: "class",
            vendor_id: None,
            device_id: None,
            class_code: Some(0),
        };
        assert!(descriptor.matches(&DEVICE));
    }

    #[test]
    fn rejects_a_different_device() {
        let mut other = DEVICE;
        other.device_id = 0xffff;
        assert!(!EDU.matches(&other));
    }

    #[test]
    fn rejects_an_empty_name() {
        let mut registry = DriverRegistry::<4>::empty();
        let descriptor = DriverDescriptor {
            name: "",
            vendor_id: Some(0x1234),
            device_id: None,
            class_code: None,
        };

        assert_eq!(registry.register(descriptor), Err(DriverError::EmptyName));
    }

    #[test]
    fn rejects_a_descriptor_that_matches_everything() {
        let mut registry = DriverRegistry::<4>::empty();
        let descriptor = DriverDescriptor {
            name: "everything",
            vendor_id: None,
            device_id: None,
            class_code: None,
        };

        assert_eq!(registry.register(descriptor), Err(DriverError::EmptyMatch));
    }

    #[test]
    fn rejects_a_duplicate_name() {
        let mut registry = DriverRegistry::<4>::empty();
        registry.register(EDU).expect("registration fits");

        assert_eq!(registry.register(EDU), Err(DriverError::DuplicateName));
    }

    #[test]
    fn rejects_a_full_registry() {
        let mut registry = DriverRegistry::<1>::empty();
        registry.register(EDU).expect("registration fits");
        let second = DriverDescriptor {
            name: "second",
            vendor_id: Some(0x8086),
            device_id: None,
            class_code: None,
        };

        assert_eq!(registry.register(second), Err(DriverError::Full));
    }
}
