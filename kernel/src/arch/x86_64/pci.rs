//! x86-64 PCI configuration-space access.
//!
//! Uses PCI Configuration Mechanism #1 through I/O ports 0xCF8 and 0xCFC.

use core::arch::asm;

use crate::drivers::pci::{ConfigAccess, ConfigWrite};

/// PCI configuration address port.
const PCI_CONFIG_ADDRESS: u16 = 0x0CF8;

/// PCI configuration data port.
const PCI_CONFIG_DATA: u16 = 0x0CFC;

/// Reads a 32-bit PCI configuration-space register.
///
/// This implementation uses PCI Configuration Mechanism #1.
///
/// The caller must provide a valid bus, device, function, and register offset.
/// Register offsets are aligned down to a 32-bit boundary.
pub struct LegacyPciConfig;

impl ConfigWrite for LegacyPciConfig {
    unsafe fn write_u32(&self, bus: u8, device: u8, function: u8, offset: u8, value: u32) {
        let address = 0x8000_0000
            | ((bus as u32) << 16)
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | ((offset as u32) & 0xFC);

        // SAFETY:
        // - PCI configuration mechanism #1 uses ports 0xCF8 and 0xCFC.
        // - This code executes in the privileged kernel context.
        // - The caller saved the original register and must restore it.
        unsafe {
            asm!(
                "out dx, eax",
                in("dx") PCI_CONFIG_ADDRESS,
                in("eax") address,
                options(nostack)
            );
            asm!(
                "out dx, eax",
                in("dx") PCI_CONFIG_DATA,
                in("eax") value,
                options(nostack)
            );
        }
    }

    unsafe fn write_u16(&self, bus: u8, device: u8, function: u8, offset: u8, value: u16) {
        let address = 0x8000_0000
            | ((bus as u32) << 16)
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | ((offset as u32) & 0xFC);
        let data_port = PCI_CONFIG_DATA + u16::from(offset & 2);

        // SAFETY: as for the 32-bit write. A 16-bit access uses the same
        // selected register and the matching half of the data port.
        unsafe {
            asm!(
                "out dx, eax",
                in("dx") PCI_CONFIG_ADDRESS,
                in("eax") address,
                options(nostack)
            );
            asm!(
                "out dx, ax",
                in("dx") data_port,
                in("ax") value,
                options(nostack)
            );
        }
    }
}

impl ConfigAccess for LegacyPciConfig {
    fn read_u32(&self, bus: u8, device: u8, function: u8, offset: u8) -> u32 {
        let address = 0x8000_0000
            | ((bus as u32) << 16)
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | ((offset as u32) & 0xFC);

        let value: u32;

        // SAFETY:
        // - PCI configuration mechanism #1 uses ports 0xCF8 and 0xCFC.
        // - This code executes in the privileged kernel context.
        // - The combined assembly block prevents the address/data operations
        //   from being separated or reordered by the compiler.
        unsafe {
            asm!(
                "out dx, eax",
                "add dx, 4",
                "in eax, dx",
                inout("dx") PCI_CONFIG_ADDRESS => _,
                in("eax") address,
                lateout("eax") value,
                options(nostack)
            );
        }

        value
    }
}
