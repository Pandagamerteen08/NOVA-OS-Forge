//! Vendor-neutral PCI device discovery and enumeration.
//!
//! This module identifies PCI devices without initializing them or modifying
//! their configuration.

/// Maximum number of PCI devices retained in the hardware inventory.
pub const MAX_PCI_DEVICES: usize = 256;

/// PCI configuration-space access interface.
///
/// Architecture-specific code implements this interface.
pub trait ConfigAccess {
    /// Reads an aligned 32-bit configuration-space register.
    fn read_u32(&self, bus: u8, device: u8, function: u8, offset: u8) -> u32;
}

/// PCI bus/device/function address.
#[derive(Clone, Copy, Debug, Default)]
pub struct PciAddress {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

/// Information identifying a discovered PCI device.
#[derive(Clone, Copy, Debug, Default)]
pub struct PciDevice {
    pub address: PciAddress,
    pub vendor_id: u16,
    pub device_id: u16,
    pub revision_id: u8,
    pub programming_interface: u8,
    pub subclass: u8,
    pub class_code: u8,
    pub header_type: u8,
}

impl PciDevice {
    /// Empty inventory entry.
    pub const EMPTY: Self = Self {
        address: PciAddress {
            bus: 0,
            device: 0,
            function: 0,
        },
        vendor_id: 0,
        device_id: 0,
        revision_id: 0,
        programming_interface: 0,
        subclass: 0,
        class_code: 0,
        header_type: 0,
    };
}

/// Results from a PCI enumeration pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct PciScanSummary {
    /// Number of devices stored in the supplied inventory.
    pub stored_count: usize,

    /// Total number of devices discovered.
    pub total_found: usize,

    /// True when the inventory was too small to store every device.
    pub truncated: bool,
}

/// Reads the identity and classification information for one PCI function.
fn read_device<A: ConfigAccess>(
    access: &A,
    bus: u8,
    device: u8,
    function: u8,
) -> Option<PciDevice> {
    let identity = access.read_u32(bus, device, function, 0x00);

    let vendor_id = identity as u16;

    // A vendor ID of 0xFFFF indicates that no device is present.
    if vendor_id == 0xFFFF {
        return None;
    }

    let device_id = (identity >> 16) as u16;

    let class_register = access.read_u32(bus, device, function, 0x08);
    let header_register = access.read_u32(bus, device, function, 0x0C);

    Some(PciDevice {
        address: PciAddress {
            bus,
            device,
            function,
        },
        vendor_id,
        device_id,
        revision_id: class_register as u8,
        programming_interface: (class_register >> 8) as u8,
        subclass: (class_register >> 16) as u8,
        class_code: (class_register >> 24) as u8,
        header_type: (header_register >> 16) as u8,
    })
}

/// Stores a discovered device if inventory capacity is available.
fn store_device(device: PciDevice, inventory: &mut [PciDevice], summary: &mut PciScanSummary) {
    summary.total_found = summary.total_found.saturating_add(1);

    if summary.stored_count < inventory.len() {
        inventory[summary.stored_count] = device;
        summary.stored_count += 1;
    } else {
        summary.truncated = true;
    }
}

/// Enumerates PCI devices across all conventional PCI buses.
///
/// Scans segment zero, buses 0 through 255, devices 0 through 31, and
/// functions 0 through 7. Additional functions are examined only when
/// function zero indicates a multifunction device.
///
/// This routine performs discovery only. It does not initialize devices,
/// modify BARs, enable bus mastering, or allocate memory.
pub fn enumerate<A: ConfigAccess>(access: &A, inventory: &mut [PciDevice]) -> PciScanSummary {
    let mut summary = PciScanSummary::default();

    for bus in 0u16..=255 {
        for device in 0u8..32 {
            let bus = bus as u8;

            let Some(function_zero) = read_device(access, bus, device, 0) else {
                continue;
            };

            let multifunction = function_zero.header_type & 0x80 != 0;

            store_device(function_zero, inventory, &mut summary);

            if multifunction {
                for function in 1u8..8 {
                    if let Some(found) = read_device(access, bus, device, function) {
                        store_device(found, inventory, &mut summary);
                    }
                }
            }
        }
    }

    summary
}
