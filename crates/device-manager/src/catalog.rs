//! Validated QEMU driver descriptors and deferred-device classifications.
//!
//! Only drivers with a real implementation in the kernel or driver layer are
//! registered in [`VALIDATED_DRIVERS`]. Storage controllers without a driver
//! (AHCI, NVMe and other mass-storage classes) are reported as unsupported.

use crate::driver::{
    Criticality, DriverCapabilities, DriverClass, DriverDescriptor, DriverId, HardwareMatch,
    PackageVersion, PciMatch,
};
use crate::pci::{PciIdentity, UnsupportedReason};
use crate::{DeviceManager, ManagerError};

/// Built-in ATA PIO storage driver identifier.
pub const DRIVER_ATA_PIO: DriverId = DriverId(1);
/// Reserved identifier for a future AHCI driver. NOVA has no AHCI driver, so
/// this identifier is not registered in [`VALIDATED_DRIVERS`] and AHCI
/// controllers are classified as unsupported.
pub const DRIVER_AHCI: DriverId = DriverId(2);
/// Reserved identifier for a future NVMe driver. NOVA has no NVMe driver, so
/// this identifier is not registered in [`VALIDATED_DRIVERS`] and NVMe
/// controllers are classified as unsupported.
pub const DRIVER_NVME: DriverId = DriverId(3);
/// Built-in PS/2 keyboard driver identifier.
pub const DRIVER_PS2_KEYBOARD: DriverId = DriverId(4);
/// Built-in PS/2 mouse driver identifier.
pub const DRIVER_PS2_MOUSE: DriverId = DriverId(5);
/// Built-in xHCI USB host controller driver identifier.
pub const DRIVER_XHCI: DriverId = DriverId(6);
/// Built-in USB HID device driver identifier.
pub const DRIVER_USB_HID: DriverId = DriverId(7);
/// Built-in USB hub driver identifier.
pub const DRIVER_USB_HUB: DriverId = DriverId(8);
/// Built-in firmware framebuffer driver identifier.
pub const DRIVER_FIRMWARE_FRAMEBUFFER: DriverId = DriverId(9);
/// Built-in Intel HDA audio driver identifier.
pub const DRIVER_HDA: DriverId = DriverId(10);
/// Built-in virtio-net driver identifier.
pub const DRIVER_VIRTIO_NET: DriverId = DriverId(11);
/// Built-in Intel e1000e/82574 network driver identifier.
pub const DRIVER_E1000E: DriverId = DriverId(12);

const ACCESS_DMA_IRQ_MMIO: DriverCapabilities = DriverCapabilities::DEVICE_ACCESS
    .union(DriverCapabilities::DMA)
    .union(DriverCapabilities::IRQ)
    .union(DriverCapabilities::MMIO);
const ACCESS_IO_IRQ: DriverCapabilities = DriverCapabilities::DEVICE_ACCESS
    .union(DriverCapabilities::IO_PORT)
    .union(DriverCapabilities::IRQ);
const ACCESS_MMIO: DriverCapabilities =
    DriverCapabilities::DEVICE_ACCESS.union(DriverCapabilities::MMIO);
const ACCESS_DMA_IRQ: DriverCapabilities = DriverCapabilities::DEVICE_ACCESS
    .union(DriverCapabilities::DMA)
    .union(DriverCapabilities::IRQ);

const ATA_MATCHES: &[HardwareMatch] = &[HardwareMatch::Pci(PciMatch {
    vendor: Some(0x8086),
    device: Some(0x7010),
    class_code: Some(0x01),
    subclass: Some(0x01),
    prog_if: Some(0x80),
})];

const PS2_KEYBOARD_MATCHES: &[HardwareMatch] = &[HardwareMatch::Platform("ps2-keyboard")];
const PS2_MOUSE_MATCHES: &[HardwareMatch] = &[HardwareMatch::Platform("ps2-mouse")];

const XHCI_MATCHES: &[HardwareMatch] = &[HardwareMatch::Pci(PciMatch {
    vendor: None,
    device: None,
    class_code: Some(0x0c),
    subclass: Some(0x03),
    prog_if: Some(0x30),
})];

const USB_HID_MATCHES: &[HardwareMatch] = &[HardwareMatch::UsbClass(0x03)];
const USB_HUB_MATCHES: &[HardwareMatch] = &[HardwareMatch::UsbClass(0x09)];
const FRAMEBUFFER_MATCHES: &[HardwareMatch] = &[HardwareMatch::Platform("firmware-framebuffer")];

const HDA_MATCHES: &[HardwareMatch] = &[HardwareMatch::Pci(PciMatch {
    vendor: Some(0x8086),
    device: Some(0x293e),
    class_code: Some(0x04),
    subclass: Some(0x03),
    prog_if: Some(0x00),
})];

const VIRTIO_NET_MATCHES: &[HardwareMatch] = &[
    HardwareMatch::Pci(PciMatch {
        vendor: Some(0x1af4),
        device: Some(0x1000),
        class_code: None,
        subclass: None,
        prog_if: None,
    }),
    HardwareMatch::Pci(PciMatch {
        vendor: Some(0x1af4),
        device: Some(0x1041),
        class_code: None,
        subclass: None,
        prog_if: None,
    }),
];

const E1000E_MATCHES: &[HardwareMatch] = &[HardwareMatch::Pci(PciMatch {
    vendor: Some(0x8086),
    device: Some(0x10d3),
    class_code: Some(0x02),
    subclass: Some(0x00),
    prog_if: Some(0x00),
})];

/// Validated QEMU-profile driver descriptors shipped as built-ins for this
/// milestone. Every descriptor corresponds to an implemented driver; planned
/// drivers without code (AHCI, NVMe) are deliberately absent. Package signing
/// metadata is present on every descriptor; the format parser/verifier lives
/// in the native format and trust layer.
pub const VALIDATED_DRIVERS: &[DriverDescriptor] = &[
    DriverDescriptor {
        id: DRIVER_ATA_PIO,
        package_id: "org.nova.driver.ata-pio",
        name: "ATA PIO storage",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: ATA_MATCHES,
        capabilities: ACCESS_IO_IRQ,
        class: DriverClass::Storage,
        criticality: Criticality::BootCritical,
        experimental: false,
        builtin: true,
        priority: 100,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_PS2_KEYBOARD,
        package_id: "org.nova.driver.ps2-keyboard",
        name: "PS/2 keyboard",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: PS2_KEYBOARD_MATCHES,
        capabilities: ACCESS_IO_IRQ,
        class: DriverClass::Input,
        criticality: Criticality::BootCritical,
        experimental: false,
        builtin: true,
        priority: 100,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_PS2_MOUSE,
        package_id: "org.nova.driver.ps2-mouse",
        name: "PS/2 mouse",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: PS2_MOUSE_MATCHES,
        capabilities: ACCESS_IO_IRQ,
        class: DriverClass::Input,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 100,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_XHCI,
        package_id: "org.nova.driver.xhci",
        name: "xHCI USB host controller",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: XHCI_MATCHES,
        capabilities: ACCESS_DMA_IRQ_MMIO,
        class: DriverClass::UsbHost,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 80,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_USB_HID,
        package_id: "org.nova.driver.usb-hid",
        name: "USB HID keyboard and mouse",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: USB_HID_MATCHES,
        capabilities: ACCESS_DMA_IRQ,
        class: DriverClass::Input,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 150,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_USB_HUB,
        package_id: "org.nova.driver.usb-hub",
        name: "USB hub",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: USB_HUB_MATCHES,
        capabilities: ACCESS_DMA_IRQ,
        class: DriverClass::UsbHost,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 150,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_FIRMWARE_FRAMEBUFFER,
        package_id: "org.nova.driver.firmware-framebuffer",
        name: "Firmware framebuffer",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: FRAMEBUFFER_MATCHES,
        capabilities: ACCESS_MMIO,
        class: DriverClass::Display,
        criticality: Criticality::BootCritical,
        experimental: false,
        builtin: true,
        priority: 100,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_HDA,
        package_id: "org.nova.driver.hda",
        name: "Intel HDA audio",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: HDA_MATCHES,
        capabilities: ACCESS_DMA_IRQ_MMIO,
        class: DriverClass::Audio,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 100,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_VIRTIO_NET,
        package_id: "org.nova.driver.virtio-net",
        name: "VirtIO network adapter",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: VIRTIO_NET_MATCHES,
        capabilities: ACCESS_DMA_IRQ_MMIO,
        class: DriverClass::Network,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 90,
        trust_domain: "builtin",
    },
    DriverDescriptor {
        id: DRIVER_E1000E,
        package_id: "org.nova.driver.e1000e",
        name: "Intel e1000e/82574 network adapter",
        version: PackageVersion {
            major: 1,
            minor: 0,
            patch: 0,
        },
        matches: E1000E_MATCHES,
        capabilities: ACCESS_DMA_IRQ_MMIO,
        class: DriverClass::Network,
        criticality: Criticality::Optional,
        experimental: false,
        builtin: true,
        priority: 90,
        trust_domain: "builtin",
    },
];

/// Registers every validated built-in driver into `manager`.
pub fn register_validated_drivers(manager: &mut DeviceManager) -> Result<(), ManagerError> {
    for driver in VALIDATED_DRIVERS {
        manager.register_driver(*driver)?;
    }
    Ok(())
}

/// Classifies PCI functions that are deliberately unsupported or deferred.
pub fn classify_unsupported_pci(identity: &PciIdentity) -> Option<UnsupportedReason> {
    crate::pci::classify_unsupported_pci(identity)
}

/// Classifies USB device/interface classes that are deferred.
///
/// HID (0x03) and hubs (0x09) return `None` because they have validated
/// descriptors. Mass storage (0x08), audio (0x01) and network (0x02) are
/// deferred and reported honestly.
pub fn classify_unsupported_usb_class(class_code: u8) -> Option<UnsupportedReason> {
    match class_code {
        0x01 => Some(UnsupportedReason::UsbAudioDeferred),
        0x02 => Some(UnsupportedReason::UsbNetworkDeferred),
        0x08 => Some(UnsupportedReason::UsbMassStorageDeferred),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{DriverRegistry, SelectionError};

    #[test]
    fn catalog_descriptors_are_valid_unique_and_complete() {
        let mut registry = DriverRegistry::new();
        for descriptor in VALIDATED_DRIVERS {
            assert_eq!(descriptor.validate(), Ok(()));
            assert!(descriptor.package_id.starts_with("org.nova.driver."));
            assert!(registry.register(*descriptor).is_ok());
        }
        assert_eq!(registry.len(), VALIDATED_DRIVERS.len());
        // Only ATA PIO exists as a storage driver. AHCI and NVMe identifiers
        // are reserved and must stay out of the validated catalog until a
        // real driver implementation lands.
        let mut storage_count = 0usize;
        for descriptor in VALIDATED_DRIVERS {
            if descriptor.class == DriverClass::Storage {
                assert_eq!(descriptor.id, DRIVER_ATA_PIO);
                storage_count += 1;
            }
        }
        assert_eq!(storage_count, 1);
        assert!(
            VALIDATED_DRIVERS
                .iter()
                .all(|descriptor| descriptor.id != DRIVER_AHCI && descriptor.id != DRIVER_NVME)
        );
        let ids = [
            DRIVER_ATA_PIO,
            DRIVER_AHCI,
            DRIVER_NVME,
            DRIVER_PS2_KEYBOARD,
            DRIVER_PS2_MOUSE,
            DRIVER_XHCI,
            DRIVER_USB_HID,
            DRIVER_USB_HUB,
            DRIVER_FIRMWARE_FRAMEBUFFER,
            DRIVER_HDA,
            DRIVER_VIRTIO_NET,
            DRIVER_E1000E,
        ];
        for (index, first) in ids.iter().enumerate() {
            for second in &ids[index + 1..] {
                assert_ne!(first, second);
            }
        }
    }

    #[test]
    fn validator_requires_identity_metadata_and_device_access() {
        let mut descriptor = VALIDATED_DRIVERS[0];
        descriptor.matches = &[];
        assert_eq!(
            descriptor.validate(),
            Err(crate::driver::RegistryError::InvalidDescriptor)
        );
        let mut descriptor = VALIDATED_DRIVERS[0];
        descriptor.capabilities = DriverCapabilities::DMA;
        assert_eq!(
            descriptor.validate(),
            Err(crate::driver::RegistryError::InvalidDescriptor)
        );
        let mut descriptor = VALIDATED_DRIVERS[0];
        descriptor.builtin = false;
        assert_eq!(
            descriptor.validate(),
            Err(crate::driver::RegistryError::InvalidDescriptor)
        );
    }

    #[test]
    fn unsupported_usb_classes_are_reported() {
        assert_eq!(
            classify_unsupported_usb_class(0x01),
            Some(UnsupportedReason::UsbAudioDeferred)
        );
        assert_eq!(
            classify_unsupported_usb_class(0x02),
            Some(UnsupportedReason::UsbNetworkDeferred)
        );
        assert_eq!(
            classify_unsupported_usb_class(0x08),
            Some(UnsupportedReason::UsbMassStorageDeferred)
        );
        assert_eq!(classify_unsupported_usb_class(0x03), None);
        assert_eq!(classify_unsupported_usb_class(0x09), None);
    }

    #[test]
    fn catalog_matches_qemu_expected_drivers() {
        use crate::pci::PciAddress;
        use crate::{Device, DeviceId};

        let registry = {
            let mut registry = DriverRegistry::new();
            for driver in VALIDATED_DRIVERS {
                registry.register(*driver).unwrap();
            }
            registry
        };
        let ata = Device::pci(
            DeviceId(1),
            "ATA PIO IDE",
            PciAddress::new(0, 1, 1).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x7010,
                class_code: 0x01,
                subclass: 0x01,
                prog_if: 0x80,
                revision: 0,
            },
            [None; 6],
            Some(14),
        );
        assert_eq!(
            registry.select(&ata, false, false).unwrap().id,
            DRIVER_ATA_PIO
        );
        assert_eq!(
            registry.select(&ata, true, false).unwrap().id,
            DRIVER_ATA_PIO
        );
        let nvme = Device::pci(
            DeviceId(7),
            "NVMe",
            PciAddress::new(0, 4, 0).unwrap(),
            PciIdentity {
                vendor: 0x1b36,
                device: 0x0010,
                class_code: 0x01,
                subclass: 0x08,
                prog_if: 0x02,
                revision: 0,
            },
            [None; 6],
            Some(5),
        );
        // No NVMe driver exists: no registered descriptor may match it.
        assert_eq!(
            registry.select(&nvme, false, false),
            Err(SelectionError::NoMatch)
        );
        assert_eq!(
            classify_unsupported_pci(nvme.pci.as_ref().unwrap()),
            Some(UnsupportedReason::NvmeUnsupported)
        );
        let ahci = Device::pci(
            DeviceId(8),
            "AHCI",
            PciAddress::new(0, 31, 2).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x2922,
                class_code: 0x01,
                subclass: 0x06,
                prog_if: 0x01,
                revision: 0x02,
            },
            [None; 6],
            Some(19),
        );
        assert_eq!(
            registry.select(&ahci, false, false),
            Err(SelectionError::NoMatch)
        );
        assert_eq!(
            classify_unsupported_pci(ahci.pci.as_ref().unwrap()),
            Some(UnsupportedReason::AhciUnsupported)
        );
        let hda = Device::pci(
            DeviceId(2),
            "HDA",
            PciAddress::new(0, 27, 0).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x293e,
                class_code: 0x04,
                subclass: 0x03,
                prog_if: 0x00,
                revision: 0,
            },
            [None; 6],
            Some(22),
        );
        assert_eq!(registry.select(&hda, false, false).unwrap().id, DRIVER_HDA);
        assert_eq!(
            registry.select(&hda, true, false),
            Err(SelectionError::FilteredByPolicy)
        );
        let keyboard = Device::platform(DeviceId(3), "PS/2 keyboard", "ps2-keyboard");
        assert_eq!(
            registry.select(&keyboard, true, false).unwrap().id,
            DRIVER_PS2_KEYBOARD
        );
        let usb_kbd = Device::usb(DeviceId(4), "USB keyboard", DeviceId(9), 0x03);
        assert_eq!(
            registry.select(&usb_kbd, false, false).unwrap().id,
            DRIVER_USB_HID
        );
        assert_eq!(
            registry.select(&usb_kbd, true, false),
            Err(SelectionError::FilteredByPolicy)
        );
        let network = Device::pci(
            DeviceId(5),
            "e1000e",
            PciAddress::new(0, 3, 0).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x10d3,
                class_code: 0x02,
                subclass: 0x00,
                prog_if: 0x00,
                revision: 0,
            },
            [None; 6],
            Some(11),
        );
        assert_eq!(
            registry.select(&network, false, false).unwrap().id,
            DRIVER_E1000E
        );
        let virtio = Device::pci(
            DeviceId(6),
            "virtio-net",
            PciAddress::new(0, 2, 0).unwrap(),
            PciIdentity {
                vendor: 0x1af4,
                device: 0x1041,
                class_code: 0x02,
                subclass: 0x00,
                prog_if: 0x00,
                revision: 0,
            },
            [None; 6],
            Some(10),
        );
        assert_eq!(
            registry.select(&virtio, false, false).unwrap().id,
            DRIVER_VIRTIO_NET
        );
    }

    #[test]
    fn storage_controllers_without_a_driver_are_unregistered_and_unsupported() {
        use crate::pci::PciAddress;
        use crate::{Device, DeviceId, DeviceState, ManagerError};

        let mut manager = DeviceManager::new(false, false);
        register_validated_drivers(&mut manager).unwrap();
        let ahci = Device::pci(
            DeviceId(1),
            "AHCI controller",
            PciAddress::new(0, 31, 2).unwrap(),
            PciIdentity {
                vendor: 0x8086,
                device: 0x2922,
                class_code: 0x01,
                subclass: 0x06,
                prog_if: 0x01,
                revision: 0x02,
            },
            [None; 6],
            Some(19),
        );
        let nvme = Device::pci(
            DeviceId(2),
            "NVMe controller",
            PciAddress::new(0, 4, 0).unwrap(),
            PciIdentity {
                vendor: 0x1b36,
                device: 0x0010,
                class_code: 0x01,
                subclass: 0x08,
                prog_if: 0x02,
                revision: 0,
            },
            [None; 6],
            Some(5),
        );
        manager.register_device(ahci).unwrap();
        manager.register_device(nvme).unwrap();
        assert_eq!(
            manager.devices.get(DeviceId(1)).unwrap().state,
            DeviceState::Unsupported
        );
        assert_eq!(
            manager.devices.get(DeviceId(1)).unwrap().unsupported_reason,
            Some(UnsupportedReason::AhciUnsupported)
        );
        assert_eq!(
            manager.devices.get(DeviceId(2)).unwrap().state,
            DeviceState::Unsupported
        );
        assert_eq!(
            manager.devices.get(DeviceId(2)).unwrap().unsupported_reason,
            Some(UnsupportedReason::NvmeUnsupported)
        );
        assert_eq!(
            manager.bind(DeviceId(1)),
            Err(ManagerError::Unsupported(
                UnsupportedReason::AhciUnsupported
            ))
        );
        assert_eq!(
            manager.bind(DeviceId(2)),
            Err(ManagerError::Unsupported(
                UnsupportedReason::NvmeUnsupported
            ))
        );
        assert!(manager.resources.is_empty());
    }
}
