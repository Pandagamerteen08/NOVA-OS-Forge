//! Vendor-neutral PCI discovery and resource support.
//!
//! The implementation lives in `nova-drivers` so it can be host-tested. This
//! module keeps the existing kernel paths stable.

pub use nova_drivers::pci::{
    BarKind, BarProbeError, ConfigAccess, ConfigWrite, MAX_PCI_DEVICES, PciDevice, PciResource,
    PciScanSummary, ProbedBars, ResourceTable, ResourceType, disable_msi, enable_msi, enumerate,
    find_msi_capability, probe_bars, read_bars, restore_msi, scan_bus,
};
