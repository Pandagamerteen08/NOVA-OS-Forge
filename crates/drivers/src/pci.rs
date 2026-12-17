//! Vendor-neutral PCI discovery, BAR decoding and resource ownership.
//!
//! The code in this module does not touch hardware directly. Configuration
//! access is supplied by the kernel through [`ConfigAccess`] and
//! [`ConfigWrite`]. All address calculations are checked or bounded by the
//! caller's validated PCI address.

/// Maximum number of PCI devices retained in the hardware inventory.
pub const MAX_PCI_DEVICES: usize = 256;

/// Number of 32-bit BAR registers in a type-0 header.
pub const PCI_BAR_COUNT: usize = 6;

/// Offset of BAR 0 in PCI configuration space.
pub const PCI_BAR_OFFSET: u8 = 0x10;

/// Number of bytes in one PCI configuration space.
pub const PCI_CONFIG_SPACE_BYTES: usize = 4096;

/// PCI command register offset.
pub const PCI_COMMAND_OFFSET: u8 = 0x04;

/// PCI header-type register offset.
pub const PCI_HEADER_TYPE_OFFSET: u8 = 0x0c;

/// Maximum number of resources retained by one fixed table.
pub const MAX_PCI_RESOURCES: usize = 128;

/// PCI configuration-space read interface.
pub trait ConfigAccess {
    /// Reads an aligned 32-bit configuration-space register.
    fn read_u32(&self, bus: u8, device: u8, function: u8, offset: u8) -> u32;
}

/// PCI configuration-space write interface.
///
/// Writes can change a live device. The caller must save the original values,
/// disable decoding where required, restore every value and verify the
/// restoration. [`probe_bars`] implements that sequence.
pub trait ConfigWrite: ConfigAccess {
    /// Writes an aligned 32-bit configuration-space register.
    ///
    /// # Safety
    ///
    /// The caller must guarantee that the device and register are valid for a
    /// controlled write and that the original value will be restored.
    unsafe fn write_u32(&self, bus: u8, device: u8, function: u8, offset: u8, value: u32);

    /// Writes an aligned 16-bit configuration-space register.
    ///
    /// # Safety
    ///
    /// The caller must guarantee that the device and register are valid for a
    /// controlled write and that the original value will be restored.
    unsafe fn write_u16(&self, bus: u8, device: u8, function: u8, offset: u8, value: u16);
}

/// One MSI capability.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsiCapability {
    /// Configuration offset of the capability header.
    pub offset: u8,
    /// True when the capability holds a 64-bit message address.
    pub is_64bit: bool,
    /// Original message control value.
    pub control: u16,
}

impl MsiCapability {
    /// Validates the capability bounds before any configuration-space access.
    fn validate(self) -> Result<(), &'static str> {
        if self.offset < 0x40 || !self.offset.is_multiple_of(4) {
            return Err("the MSI capability offset is invalid");
        }

        // The helpers read the 16-bit message data field through a 32-bit
        // configuration read, so the complete aligned span must stay inside
        // the 256-byte legacy configuration space.
        let span = if self.is_64bit { 16usize } else { 12usize };
        if usize::from(self.offset) + span > 256 {
            return Err("the MSI capability exceeds configuration space");
        }

        Ok(())
    }
}

/// Saved MSI state used to restore a device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MsiState {
    pub capability: MsiCapability,
    pub address: u64,
    pub data: u16,
}

/// Finds the first MSI capability in the PCI capability list.
///
/// The status-register capability bit must be set. The walk is bounded to 48
/// entries and rejects unaligned offsets and loops.
pub fn find_msi_capability<C: ConfigAccess>(
    config: &C,
    address: PciAddress,
) -> Option<MsiCapability> {
    let status = config.read_u32(address.bus, address.device, address.function, 0x04);

    // The capability-list bit is status bit 4. The status register is the
    // upper half of the 32-bit word at offset 0x04.
    if status & (1 << 20) == 0 {
        return None;
    }

    let mut offset =
        (config.read_u32(address.bus, address.device, address.function, 0x34) & 0xff) as u8;

    for _ in 0..48 {
        if offset < 0x40 || offset & 0x3 != 0 {
            return None;
        }

        let header = config.read_u32(address.bus, address.device, address.function, offset);
        let id = (header & 0xff) as u8;

        if id == 0x05 {
            let control = (header >> 16) as u16;
            let is_64bit = control & (1 << 7) != 0;
            // Reject a capability whose aligned reads could leave the 256-byte
            // configuration space.
            let span = if is_64bit { 16usize } else { 12usize };
            if usize::from(offset) + span > 256 {
                return None;
            }

            return Some(MsiCapability {
                offset,
                is_64bit,
                control,
            });
        }

        let next = ((header >> 8) & 0xfc) as u8;

        if next == 0 || next == offset {
            return None;
        }

        offset = next;
    }

    None
}

/// Reads the 32-bit MSI address low half.
fn msi_address_low<C: ConfigAccess>(
    config: &C,
    address: PciAddress,
    capability: MsiCapability,
) -> u32 {
    config.read_u32(
        address.bus,
        address.device,
        address.function,
        capability.offset + 4,
    )
}

/// Reads the 32-bit MSI address high half, or zero for a 32-bit capability.
fn msi_address_high<C: ConfigAccess>(
    config: &C,
    address: PciAddress,
    capability: MsiCapability,
) -> u32 {
    if capability.is_64bit {
        config.read_u32(
            address.bus,
            address.device,
            address.function,
            capability.offset + 8,
        )
    } else {
        0
    }
}

/// Reads the 16-bit MSI data field.
fn msi_data<C: ConfigAccess>(config: &C, address: PciAddress, capability: MsiCapability) -> u16 {
    let offset = if capability.is_64bit {
        capability.offset + 12
    } else {
        capability.offset + 8
    };
    let raw = config.read_u32(address.bus, address.device, address.function, offset);

    raw as u16
}

/// Programs one MSI vector and returns the original state.
///
/// The caller must restore the state with [`restore_msi`]. Only one vector is
/// enabled. The message is addressed to the given local APIC destination ID
/// (the validated bootstrap processor APIC ID on this uniprocessor profile).
///
/// # Safety
///
/// The caller must own the device, must have stopped its normal interrupt
/// source and must restore the original MSI state.
pub unsafe fn enable_msi<C: ConfigWrite>(
    config: &C,
    address: PciAddress,
    capability: MsiCapability,
    vector: u8,
    destination_apic_id: u8,
) -> Result<MsiState, &'static str> {
    capability.validate()?;

    let state = MsiState {
        capability,
        address: (u64::from(msi_address_high(config, address, capability)) << 32)
            | u64::from(msi_address_low(config, address, capability)),
        data: msi_data(config, address, capability),
    };

    let message_address = 0xfee0_0000u64 | (u64::from(destination_apic_id) << 12);
    let control = (capability.control & !0x7) | 0x1;

    // Safety: the caller owns the device and the restore obligation.
    unsafe {
        config.write_u32(
            address.bus,
            address.device,
            address.function,
            capability.offset + 4,
            message_address as u32,
        );

        if capability.is_64bit {
            config.write_u32(
                address.bus,
                address.device,
                address.function,
                capability.offset + 8,
                0,
            );
        }

        let data_offset = if capability.is_64bit {
            capability.offset + 12
        } else {
            capability.offset + 8
        };
        config.write_u16(
            address.bus,
            address.device,
            address.function,
            data_offset,
            u16::from(vector),
        );
        config.write_u16(
            address.bus,
            address.device,
            address.function,
            capability.offset + 2,
            control,
        );
    }

    let header = config.read_u32(
        address.bus,
        address.device,
        address.function,
        capability.offset,
    );

    if header & 0x1_0000 == 0 {
        // Restore the saved fields, then leave MSI disabled. The caller has no
        // state value to clean up and will release the vector and mapping.
        unsafe {
            let _ = restore_msi(config, address, state);
            let _ = disable_msi(config, address, capability);
        }

        return Err("the MSI enable bit did not set");
    }

    if msi_address_low(config, address, capability) != message_address as u32
        || msi_address_high(config, address, capability) != 0
        || msi_data(config, address, capability) != u16::from(vector)
    {
        unsafe {
            let _ = restore_msi(config, address, state);
            let _ = disable_msi(config, address, capability);
        }

        return Err("the MSI address or data did not read back");
    }

    Ok(state)
}

/// Masks MSI by clearing the enable and multiple-message bits.
///
/// This is a best-effort safety path after a restore failure. It verifies that
/// the enable bit is clear before it returns success.
///
/// # Safety
///
/// The caller must own the device and must not use the previous vector after
/// this call when it fails.
pub unsafe fn disable_msi<C: ConfigWrite>(
    config: &C,
    address: PciAddress,
    capability: MsiCapability,
) -> Result<(), &'static str> {
    capability.validate()?;

    let header = config.read_u32(
        address.bus,
        address.device,
        address.function,
        capability.offset,
    );
    let control = ((header >> 16) as u16) & !0x7;

    // Safety: the caller owns the device and this only clears control bits.
    unsafe {
        config.write_u16(
            address.bus,
            address.device,
            address.function,
            capability.offset + 2,
            control,
        );
    }

    let header = config.read_u32(
        address.bus,
        address.device,
        address.function,
        capability.offset,
    );

    if (header >> 16) as u16 & 0x1 != 0 {
        return Err("the MSI enable bit did not clear");
    }

    Ok(())
}

/// Restores the saved MSI address, data and control register.
///
/// # Safety
///
/// `state` must come from [`enable_msi`] on the same device.
pub unsafe fn restore_msi<C: ConfigWrite>(
    config: &C,
    address: PciAddress,
    state: MsiState,
) -> Result<(), &'static str> {
    let capability = state.capability;
    capability.validate()?;

    // Safety: the caller supplied the state from this device.
    unsafe {
        config.write_u32(
            address.bus,
            address.device,
            address.function,
            capability.offset + 4,
            state.address as u32,
        );

        if capability.is_64bit {
            config.write_u32(
                address.bus,
                address.device,
                address.function,
                capability.offset + 8,
                (state.address >> 32) as u32,
            );
        }

        let data_offset = if capability.is_64bit {
            capability.offset + 12
        } else {
            capability.offset + 8
        };
        config.write_u16(
            address.bus,
            address.device,
            address.function,
            data_offset,
            state.data,
        );
        config.write_u16(
            address.bus,
            address.device,
            address.function,
            capability.offset + 2,
            state.capability.control,
        );
    }

    if msi_address_low(config, address, capability) != state.address as u32
        || msi_address_high(config, address, capability) != (state.address >> 32) as u32
        || msi_data(config, address, capability) != state.data
    {
        return Err("the MSI address or data did not restore");
    }

    let header = config.read_u32(
        address.bus,
        address.device,
        address.function,
        capability.offset,
    );

    if (header >> 16) as u16 != state.capability.control {
        return Err("the MSI control register did not restore");
    }

    Ok(())
}

/// PCI segment/bus/device/function address.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PciAddress {
    pub segment: u16,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

/// Information identifying a discovered PCI device.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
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
            segment: 0,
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
    segment: u16,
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
    let header_register = access.read_u32(bus, device, function, PCI_HEADER_TYPE_OFFSET);

    Some(PciDevice {
        address: PciAddress {
            segment,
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

/// Scans one PCI bus for devices and stores them in the inventory.
///
/// Devices 0 through 31 and functions 0 through 7 are examined. Additional
/// functions are examined only when function zero indicates a multifunction
/// device. This routine reads identity and classification registers only.
pub fn scan_bus<A: ConfigAccess>(
    access: &A,
    segment: u16,
    bus: u8,
    inventory: &mut [PciDevice],
    summary: &mut PciScanSummary,
) {
    for device in 0u8..32 {
        let Some(function_zero) = read_device(access, segment, bus, device, 0) else {
            continue;
        };

        let multifunction = function_zero.header_type & 0x80 != 0;

        store_device(function_zero, inventory, summary);

        if multifunction {
            for function in 1u8..8 {
                if let Some(found) = read_device(access, segment, bus, device, function) {
                    store_device(found, inventory, summary);
                }
            }
        }
    }
}

/// Enumerates PCI devices across all conventional PCI buses in segment zero.
///
/// Scans buses 0 through 255 through the legacy configuration mechanism.
/// Additional functions are examined only when function zero indicates a
/// multifunction device.
///
/// This routine performs discovery only. It does not initialize devices,
/// modify BARs, enable bus mastering, or allocate memory.
pub fn enumerate<A: ConfigAccess>(access: &A, inventory: &mut [PciDevice]) -> PciScanSummary {
    let mut summary = PciScanSummary::default();

    for bus in 0u8..=255 {
        scan_bus(access, 0, bus, inventory, &mut summary);
    }

    summary
}

/// One decoded base-address register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bar {
    /// BAR index, 0 through 5.
    pub index: u8,
    /// I/O, 32-bit memory or the low half of a 64-bit memory BAR.
    pub kind: BarKind,
    /// Assigned base address.
    pub base: u64,
    /// Memory BAR prefetchable bit.
    pub prefetchable: bool,
}

/// Decoded BAR type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarKind {
    /// I/O port space.
    Io,
    /// 32-bit memory address space.
    Memory32,
    /// Low half of a 64-bit memory BAR pair.
    Memory64,
}

impl BarKind {
    /// Returns the resource space used by this BAR.
    pub const fn resource_type(self) -> ResourceType {
        match self {
            Self::Io => ResourceType::Io,
            Self::Memory32 | Self::Memory64 => ResourceType::Memory,
        }
    }
}

/// Errors returned while decoding a BAR.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarError {
    /// The BAR index is outside a type-0 header.
    IndexOutOfRange,
    /// A 64-bit BAR is the last BAR and has no upper half.
    MissingUpperHalf,
    /// The BAR uses a reserved type encoding.
    UnsupportedType,
}

impl BarError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::IndexOutOfRange => "the BAR index is outside the type-0 header",
            Self::MissingUpperHalf => "a 64-bit BAR has no upper half",
            Self::UnsupportedType => "the BAR uses a reserved type encoding",
        }
    }
}

/// Decodes one BAR register.
///
/// A zero register is treated as an unimplemented BAR. For a 64-bit memory
/// BAR, `upper` is the next BAR register. The upper half is never returned as
/// an independent BAR.
pub fn decode_bar(index: u8, raw: u32, upper: u32) -> Result<Option<Bar>, BarError> {
    if index as usize >= PCI_BAR_COUNT {
        return Err(BarError::IndexOutOfRange);
    }

    if raw == 0 {
        return Ok(None);
    }

    if raw & 1 != 0 {
        if raw & 0x3 != 0x1 {
            return Err(BarError::UnsupportedType);
        }

        return Ok(Some(Bar {
            index,
            kind: BarKind::Io,
            base: (raw & 0xffff_fffc) as u64,
            prefetchable: false,
        }));
    }

    let memory_type = (raw >> 1) & 0x3;

    match memory_type {
        0 => Ok(Some(Bar {
            index,
            kind: BarKind::Memory32,
            base: (raw & 0xffff_fff0) as u64,
            prefetchable: raw & 0x8 != 0,
        })),
        2 => {
            if index as usize + 1 >= PCI_BAR_COUNT {
                return Err(BarError::MissingUpperHalf);
            }

            let base = ((raw & 0xffff_fff0) as u64) | ((upper as u64) << 32);

            Ok(Some(Bar {
                index,
                kind: BarKind::Memory64,
                base,
                prefetchable: raw & 0x8 != 0,
            }))
        }
        _ => Err(BarError::UnsupportedType),
    }
}

/// A decoded BAR and its established size, when known.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbedBar {
    pub bar: Bar,
    pub size: Option<u64>,
}

/// Result of a controlled BAR-size probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProbedBars {
    pub bars: [Option<ProbedBar>; PCI_BAR_COUNT],
}

/// Errors returned by a controlled BAR-size probe.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarProbeError {
    /// Only type-0 headers have a defined six-BAR layout here.
    UnsupportedHeader(u8),
    /// The command register could not be put into a safe state.
    CommandWriteFailed,
    /// A BAR value did not read back after the probe.
    BarRestoreFailed(u8),
    /// The command register did not read back after the probe.
    CommandRestoreFailed,
    /// A BAR pair is malformed.
    InvalidBar(u8, BarError),
}

impl BarProbeError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnsupportedHeader(_) => "the device does not use a type-0 header",
            Self::CommandWriteFailed => "the PCI command register did not enter a safe state",
            Self::BarRestoreFailed(_) => "a BAR value could not be restored",
            Self::CommandRestoreFailed => "the PCI command register could not be restored",
            Self::InvalidBar(_, _) => "a BAR is malformed",
        }
    }
}

/// Reads all six type-0 BAR registers.
pub fn read_bars<C: ConfigAccess>(config: &C, address: PciAddress) -> [u32; PCI_BAR_COUNT] {
    let mut values = [0u32; PCI_BAR_COUNT];

    for (index, value) in values.iter_mut().enumerate() {
        *value = read_bar(config, address, index);
    }

    values
}

/// Reads one BAR register value.
fn read_bar<C: ConfigAccess>(config: &C, address: PciAddress, index: usize) -> u32 {
    config.read_u32(
        address.bus,
        address.device,
        address.function,
        PCI_BAR_OFFSET + (index as u8) * 4,
    )
}

/// Writes one BAR register value.
///
/// # Safety
///
/// The caller must restore the original value.
unsafe fn write_bar<C: ConfigWrite>(config: &C, address: PciAddress, index: usize, value: u32) {
    // Safety: the caller owns the restore obligation.
    unsafe {
        config.write_u32(
            address.bus,
            address.device,
            address.function,
            PCI_BAR_OFFSET + (index as u8) * 4,
            value,
        );
    }
}

/// Restores six BARs and the command register, then reads them back.
///
/// # Safety
///
/// The saved values must be the values that were present before the probe.
unsafe fn restore_bars<C: ConfigWrite>(
    config: &C,
    address: PciAddress,
    bars: &[u32; PCI_BAR_COUNT],
    command: u32,
) -> bool {
    for (index, value) in bars.iter().enumerate() {
        // Safety: the caller supplied the saved values.
        unsafe {
            write_bar(config, address, index, *value);
        }
    }

    // Safety: the caller supplied the saved command value.
    unsafe {
        config.write_u32(
            address.bus,
            address.device,
            address.function,
            PCI_COMMAND_OFFSET,
            command,
        );
    }

    for (index, value) in bars.iter().enumerate() {
        if read_bar(config, address, index) != *value {
            return false;
        }
    }

    config.read_u32(
        address.bus,
        address.device,
        address.function,
        PCI_COMMAND_OFFSET,
    ) == command
}

/// Converts a BAR all-ones read-back mask into a byte size.
fn mask_size(mask: u64, kind: BarKind) -> Option<u64> {
    let (mask, bits) = match kind {
        BarKind::Io => (mask & !0x3, 32u32),
        BarKind::Memory32 => (mask & !0xf, 32u32),
        BarKind::Memory64 => (mask & !0xf, 64u32),
    };

    if mask == 0 {
        return None;
    }

    let address_mask = if bits == 32 {
        u64::from(u32::MAX)
    } else {
        u64::MAX
    };
    let mask = mask & address_mask;
    let size = ((!mask).wrapping_add(1)) & address_mask;

    if !size.is_power_of_two() || !(4..=(1u64 << 40)).contains(&size) {
        return None;
    }

    Some(size)
}

/// Probes BAR sizes with a controlled all-ones write.
///
/// The procedure:
///
/// 1. Rejects non-type-0 headers.
/// 2. Saves the command register and all six BARs.
/// 3. Clears I/O decode, memory decode and bus-master enable.
/// 4. Writes all ones to one BAR (or a 64-bit pair), reads the mask and
///    immediately restores the original value.
/// 5. Restores every BAR and the command register.
/// 6. Reads the values back and fails if any restoration differs.
///
/// A read-back mask that is not a valid power-of-two size leaves that BAR's
/// size unknown. The function never relocates a resource.
///
/// # Safety
///
/// The caller must ensure that the device is not in use by a driver and that
/// configuration writes are permitted for this device. The function is
/// intended for early boot on one processor with interrupts disabled.
pub unsafe fn probe_bars<C: ConfigWrite>(
    config: &C,
    device: &PciDevice,
) -> Result<ProbedBars, BarProbeError> {
    if device.header_type & 0x7f != 0 {
        return Err(BarProbeError::UnsupportedHeader(device.header_type));
    }

    let address = device.address;

    let mut original = [0u32; PCI_BAR_COUNT];
    for (index, value) in original.iter_mut().enumerate() {
        *value = read_bar(config, address, index);
    }

    let original_command = config.read_u32(
        address.bus,
        address.device,
        address.function,
        PCI_COMMAND_OFFSET,
    );

    let mut bars = [None; PCI_BAR_COUNT];

    // Decode before any write. A malformed or reserved BAR aborts the probe.
    let mut decode_index = 0usize;

    while decode_index < PCI_BAR_COUNT {
        if original[decode_index] == 0 {
            decode_index += 1;
            continue;
        }

        let upper = if decode_index + 1 < PCI_BAR_COUNT {
            original[decode_index + 1]
        } else {
            0
        };

        let decoded = decode_bar(decode_index as u8, original[decode_index], upper)
            .map_err(|error| BarProbeError::InvalidBar(decode_index as u8, error))?;

        if let Some(bar) = decoded {
            let is_pair = bar.kind == BarKind::Memory64;
            bars[decode_index] = Some(ProbedBar { bar, size: None });

            // The upper half belongs to the lower BAR and is never a resource.
            decode_index += if is_pair { 2 } else { 1 };
        } else {
            decode_index += 1;
        }
    }

    // Safety: all writes below are restored before return.
    unsafe {
        config.write_u32(
            address.bus,
            address.device,
            address.function,
            PCI_COMMAND_OFFSET,
            original_command & !0x7,
        );
    }

    let command_state = config.read_u32(
        address.bus,
        address.device,
        address.function,
        PCI_COMMAND_OFFSET,
    );

    if command_state & 0x7 != 0 {
        // Safety: restore the saved command value.
        unsafe {
            config.write_u32(
                address.bus,
                address.device,
                address.function,
                PCI_COMMAND_OFFSET,
                original_command,
            );
        }

        if config.read_u32(
            address.bus,
            address.device,
            address.function,
            PCI_COMMAND_OFFSET,
        ) != original_command
        {
            return Err(BarProbeError::CommandRestoreFailed);
        }

        return Err(BarProbeError::CommandWriteFailed);
    }

    let mut index = 0usize;

    while index < PCI_BAR_COUNT {
        let Some(mut probed) = bars[index] else {
            index += 1;
            continue;
        };

        let result = match probed.bar.kind {
            BarKind::Io | BarKind::Memory32 => {
                // Safety: the command decode is off and the value is restored.
                unsafe {
                    write_bar(config, address, index, 0xffff_ffff);
                }

                let mask = read_bar(config, address, index);

                // Safety: restore the original value before the next BAR.
                unsafe {
                    write_bar(config, address, index, original[index]);
                }

                if read_bar(config, address, index) != original[index] {
                    let _ = unsafe { restore_bars(config, address, &original, original_command) };
                    return Err(BarProbeError::BarRestoreFailed(index as u8));
                }

                mask_size(mask as u64, probed.bar.kind)
            }
            BarKind::Memory64 => {
                // Safety: both halves are restored below.
                unsafe {
                    write_bar(config, address, index, 0xffff_ffff);
                    write_bar(config, address, index + 1, 0xffff_ffff);
                }

                let mask_low = read_bar(config, address, index);
                let mask_high = read_bar(config, address, index + 1);

                // Safety: restore both halves.
                unsafe {
                    write_bar(config, address, index, original[index]);
                    write_bar(config, address, index + 1, original[index + 1]);
                }

                if read_bar(config, address, index) != original[index]
                    || read_bar(config, address, index + 1) != original[index + 1]
                {
                    let _ = unsafe { restore_bars(config, address, &original, original_command) };
                    return Err(BarProbeError::BarRestoreFailed(index as u8));
                }

                mask_size(
                    (mask_low as u64) | ((mask_high as u64) << 32),
                    probed.bar.kind,
                )
            }
        };

        probed.size = result;
        bars[index] = Some(probed);

        index += if probed.bar.kind == BarKind::Memory64 {
            2
        } else {
            1
        };
    }

    let restored = unsafe { restore_bars(config, address, &original, original_command) };
    if !restored {
        return Err(BarProbeError::CommandRestoreFailed);
    }

    // A base must be aligned to its established size.
    for entry in bars.iter_mut().flatten() {
        if let Some(size) = entry.size
            && !entry.bar.base.is_multiple_of(size)
        {
            entry.size = None;
        }
    }

    Ok(ProbedBars { bars })
}

/// Resource address space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceType {
    /// I/O port space.
    Io,
    /// Memory-mapped address space.
    Memory,
}

/// State of a claimed PCI resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceState {
    /// Diagnostic only. The size is unknown, so the resource is never claimed
    /// or mapped.
    UnknownSize,
    /// Base and size are validated.
    Validated,
}

/// Mapping state of a PCI resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MappingState {
    /// No virtual mapping exists.
    Unmapped,
    /// A validated mapping exists.
    Mapped,
}

/// One PCI resource owned by one device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciResource {
    pub address: PciAddress,
    pub bar: u8,
    pub resource_type: ResourceType,
    pub base: u64,
    pub size: Option<u64>,
    pub prefetchable: bool,
    pub state: ResourceState,
    pub mapping: MappingState,
}

impl PciResource {
    /// Builds a resource from a decoded BAR and an optional size.
    pub fn from_bar(address: PciAddress, bar: Bar, size: Option<u64>) -> Self {
        Self {
            address,
            bar: bar.index,
            resource_type: bar.kind.resource_type(),
            base: bar.base,
            size,
            prefetchable: bar.prefetchable,
            state: if size.is_some() {
                ResourceState::Validated
            } else {
                ResourceState::UnknownSize
            },
            mapping: MappingState::Unmapped,
        }
    }

    /// Returns the exclusive end address when the size is known.
    pub fn end(&self) -> Option<u64> {
        self.size.and_then(|size| self.base.checked_add(size))
    }

    /// Returns the size only when this resource may be mapped.
    ///
    /// A resource with an unknown or invalid size cannot establish a safe
    /// virtual mapping. Mapping code must use this gate, not `size` directly.
    pub fn mappable_size(&self) -> Result<u64, ResourceError> {
        if self.state != ResourceState::Validated {
            return Err(ResourceError::UnknownSize);
        }

        let Some(size) = self.size else {
            return Err(ResourceError::UnknownSize);
        };

        if size == 0
            || !size.is_power_of_two()
            || !self.base.is_multiple_of(size)
            || size > (1u64 << 40)
        {
            return Err(ResourceError::InvalidSize);
        }

        Ok(size)
    }
}

/// Errors returned by a resource claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceError {
    /// The fixed table is full.
    Full,
    /// The size is unknown, so no safe range can be established.
    UnknownSize,
    /// The size is zero, not a power of two or not aligned.
    InvalidSize,
    /// The address range overflows or leaves the 32-bit I/O space.
    AddressOverflow,
    /// The range overlaps a resource in the same address space.
    Conflict,
}

impl ResourceError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Full => "the PCI resource table is full",
            Self::UnknownSize => "the PCI resource size is unknown",
            Self::InvalidSize => "the PCI resource size is invalid or unaligned",
            Self::AddressOverflow => "the PCI resource range overflows",
            Self::Conflict => "the PCI resource conflicts with another resource",
        }
    }
}

/// Fixed-capacity set of PCI resources.
///
/// Overlap is rejected inside one address space. I/O and memory ranges are
/// compared separately because they are different address spaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceTable<const N: usize> {
    entries: [Option<PciResource>; N],
    len: usize,
}

impl<const N: usize> ResourceTable<N> {
    /// Creates an empty table.
    pub const fn empty() -> Self {
        Self {
            entries: [None; N],
            len: 0,
        }
    }

    /// Number of claimed resources.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no resource is claimed.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over claimed resources.
    pub fn iter(&self) -> impl Iterator<Item = PciResource> + '_ {
        self.entries[..self.len].iter().flatten().copied()
    }

    /// Validates and claims one resource.
    pub fn claim(&mut self, resource: PciResource) -> Result<(), ResourceError> {
        if self.len == N {
            return Err(ResourceError::Full);
        }

        // An unknown or invalid size cannot prove a safe, conflict-free range.
        let size = resource.mappable_size()?;
        let end = resource
            .base
            .checked_add(size)
            .ok_or(ResourceError::AddressOverflow)?;

        if resource.resource_type == ResourceType::Io && end > (1u64 << 32) {
            return Err(ResourceError::AddressOverflow);
        }

        for existing in self.entries[..self.len].iter().flatten() {
            if existing.resource_type != resource.resource_type {
                continue;
            }

            let existing_size = existing.mappable_size()?;
            let existing_end = existing
                .base
                .checked_add(existing_size)
                .ok_or(ResourceError::AddressOverflow)?;

            if resource.base < existing_end && existing.base < end {
                return Err(ResourceError::Conflict);
            }
        }

        self.entries[self.len] = Some(resource);
        self.len += 1;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;

    use super::*;

    const ADDRESS: PciAddress = PciAddress {
        segment: 0,
        bus: 0,
        device: 31,
        function: 2,
    };

    struct MockConfig {
        command: Cell<u32>,
        bars: [Cell<u32>; PCI_BAR_COUNT],
        masks: [u32; PCI_BAR_COUNT],
        fail_restore_bar: Option<usize>,
    }

    impl MockConfig {
        fn new(bars: [u32; PCI_BAR_COUNT], masks: [u32; PCI_BAR_COUNT]) -> Self {
            Self {
                command: Cell::new(0x7),
                bars: bars.map(Cell::new),
                masks,
                fail_restore_bar: None,
            }
        }

        fn bar(&self, index: usize) -> u32 {
            self.bars[index].get()
        }
    }

    impl ConfigAccess for MockConfig {
        fn read_u32(&self, _bus: u8, _device: u8, _function: u8, offset: u8) -> u32 {
            match offset {
                PCI_COMMAND_OFFSET => self.command.get(),
                value if (PCI_BAR_OFFSET..PCI_BAR_OFFSET + 24).contains(&value) => {
                    self.bar(((value - PCI_BAR_OFFSET) / 4) as usize)
                }
                _ => 0,
            }
        }
    }

    impl ConfigWrite for MockConfig {
        unsafe fn write_u16(&self, _bus: u8, _device: u8, _function: u8, _offset: u8, _value: u16) {
            // BAR sizing uses 32-bit registers only.
        }

        unsafe fn write_u32(&self, _bus: u8, _device: u8, _function: u8, offset: u8, value: u32) {
            match offset {
                PCI_COMMAND_OFFSET => self.command.set(value),
                value_offset if (PCI_BAR_OFFSET..PCI_BAR_OFFSET + 24).contains(&value_offset) => {
                    let index = ((value_offset - PCI_BAR_OFFSET) / 4) as usize;

                    if value == 0xffff_ffff {
                        self.bars[index].set(self.masks[index]);
                    } else if self.fail_restore_bar != Some(index) {
                        self.bars[index].set(value);
                    }
                }
                _ => {}
            }
        }
    }

    fn device(header_type: u8) -> PciDevice {
        PciDevice {
            address: ADDRESS,
            vendor_id: 0x8086,
            device_id: 0x2922,
            header_type,
            ..PciDevice::EMPTY
        }
    }

    #[test]
    fn decodes_a_32bit_memory_bar() {
        let bar = decode_bar(0, 0xfd00_0008, 0)
            .expect("the BAR is valid")
            .expect("the BAR is present");

        assert_eq!(bar.kind, BarKind::Memory32);
        assert_eq!(bar.base, 0xfd00_0000);
        assert!(bar.prefetchable);
    }

    #[test]
    fn decodes_an_io_bar() {
        let bar = decode_bar(4, 0xc041, 0)
            .expect("the BAR is valid")
            .expect("the BAR is present");

        assert_eq!(bar.kind, BarKind::Io);
        assert_eq!(bar.base, 0xc040);
    }

    #[test]
    fn decodes_a_64bit_bar_pair_once() {
        let bar = decode_bar(0, 0x0000_000c, 2)
            .expect("the BAR is valid")
            .expect("the BAR is present");

        assert_eq!(bar.kind, BarKind::Memory64);
        assert_eq!(bar.base, 0x2_0000_0000);
    }

    #[test]
    fn rejects_reserved_bar_types() {
        assert_eq!(decode_bar(0, 0x6, 0), Err(BarError::UnsupportedType));
        assert_eq!(decode_bar(0, 0x3, 0), Err(BarError::UnsupportedType));
    }

    #[test]
    fn rejects_a_64bit_bar_without_an_upper_half() {
        assert_eq!(decode_bar(5, 0x4, 0), Err(BarError::MissingUpperHalf));
    }

    #[test]
    fn treats_a_zero_bar_as_absent() {
        assert_eq!(decode_bar(1, 0, 0), Ok(None));
    }

    #[test]
    fn probes_a_32bit_memory_bar_and_restores_it() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[0] = 0xfd00_0008;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[0] = 0xff00_0000;
        let config = MockConfig::new(bars, masks);

        let probed = unsafe { probe_bars(&config, &device(0)) }.expect("the probe must succeed");
        let entry = probed.bars[0].expect("BAR 0 must be present");

        assert_eq!(entry.size, Some(16 * 1024 * 1024));
        assert_eq!(config.bar(0), 0xfd00_0008);
        assert_eq!(config.command.get(), 0x7);
    }

    #[test]
    fn probes_an_io_bar() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[4] = 0xc041;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[4] = 0xffff_ffe0;
        let config = MockConfig::new(bars, masks);

        let probed = unsafe { probe_bars(&config, &device(0)) }.expect("the probe must succeed");

        assert_eq!(
            probed.bars[4].expect("BAR 4 must be present").size,
            Some(32)
        );
        assert_eq!(config.bar(4), 0xc041);
    }

    #[test]
    fn probes_a_64bit_bar_pair_without_treating_the_upper_half_as_a_bar() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[0] = 0x0000_000c;
        bars[1] = 1;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[0] = 0;
        masks[1] = 0xffff_ffff;
        let config = MockConfig::new(bars, masks);

        let probed = unsafe { probe_bars(&config, &device(0)) }.expect("the probe must succeed");

        assert_eq!(
            probed.bars[0].expect("BAR 0 must be present").size,
            Some(1 << 32)
        );
        assert!(probed.bars[1].is_none());
        assert_eq!(config.bar(0), 0x0000_000c);
        assert_eq!(config.bar(1), 1);
    }

    #[test]
    fn leaves_an_invalid_mask_unknown() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[0] = 0x1000_0000;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[0] = 0xffff_f200;
        let config = MockConfig::new(bars, masks);

        let probed = unsafe { probe_bars(&config, &device(0)) }.expect("the probe must succeed");

        assert_eq!(probed.bars[0].expect("BAR 0 must be present").size, None);
    }

    #[test]
    fn reports_a_failed_bar_restore() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[0] = 0x1000_0000;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[0] = 0xff00_0000;
        let mut config = MockConfig::new(bars, masks);
        config.fail_restore_bar = Some(0);

        assert_eq!(
            unsafe { probe_bars(&config, &device(0)) },
            Err(BarProbeError::BarRestoreFailed(0))
        );
    }

    #[test]
    fn rejects_a_non_type_zero_header() {
        assert_eq!(
            unsafe { probe_bars(&MockConfig::new([0; 6], [0; 6]), &device(1)) },
            Err(BarProbeError::UnsupportedHeader(1))
        );
    }

    #[test]
    fn clears_a_size_that_does_not_match_the_base_alignment() {
        let mut bars = [0u32; PCI_BAR_COUNT];
        bars[0] = 0x0000_1000;
        let mut masks = [0u32; PCI_BAR_COUNT];
        masks[0] = 0xff00_0000;
        let config = MockConfig::new(bars, masks);

        let probed = unsafe { probe_bars(&config, &device(0)) }.expect("the probe must succeed");

        assert_eq!(probed.bars[0].expect("BAR 0 must be present").size, None);
    }

    #[test]
    fn claims_distinct_resources() {
        let mut table = ResourceTable::<4>::empty();
        let first = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0x1000),
        );
        let second = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 1,
                kind: BarKind::Memory32,
                base: 0x2000_0000,
                prefetchable: false,
            },
            Some(0x1000),
        );

        table.claim(first).expect("the first range is free");
        table.claim(second).expect("the second range is free");
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn rejects_an_overlapping_resource() {
        let mut table = ResourceTable::<4>::empty();
        let first = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0x2000),
        );
        let second = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 1,
                kind: BarKind::Memory32,
                base: 0x1000_1000,
                prefetchable: false,
            },
            Some(0x1000),
        );

        table.claim(first).expect("the first range is free");
        assert_eq!(table.claim(second), Err(ResourceError::Conflict));
    }

    #[test]
    fn rejects_a_misaligned_resource() {
        let mut table = ResourceTable::<4>::empty();
        let resource = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_1000,
                prefetchable: false,
            },
            Some(0x20_0000),
        );

        assert_eq!(table.claim(resource), Err(ResourceError::InvalidSize));
    }

    #[test]
    fn separates_io_and_memory_space() {
        let mut table = ResourceTable::<4>::empty();
        let io = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Io,
                base: 0x1000,
                prefetchable: false,
            },
            Some(0x100),
        );
        let memory = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 1,
                kind: BarKind::Memory32,
                base: 0x1000,
                prefetchable: false,
            },
            Some(0x100),
        );

        table.claim(io).expect("I/O range is free");
        table
            .claim(memory)
            .expect("memory and I/O do not share an address space");
    }

    #[test]
    fn rejects_an_unknown_size_without_modifying_the_table() {
        let mut table = ResourceTable::<4>::empty();
        let resource = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory64,
                base: 0x1_0000_0000,
                prefetchable: true,
            },
            None,
        );

        assert_eq!(resource.state, ResourceState::UnknownSize);
        assert_eq!(table.claim(resource), Err(ResourceError::UnknownSize));
        assert_eq!(resource.mappable_size(), Err(ResourceError::UnknownSize));
        assert!(table.is_empty());
        assert!(table.iter().next().is_none());
    }

    #[test]
    fn rejects_a_resource_range_that_overflows() {
        let mut table = ResourceTable::<4>::empty();
        let resource = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory64,
                base: u64::MAX - 0x1fff,
                prefetchable: false,
            },
            Some(0x2000),
        );

        assert_eq!(table.claim(resource), Err(ResourceError::AddressOverflow));
    }

    #[test]
    fn rejects_an_unknown_resource_inside_a_known_range() {
        let mut table = ResourceTable::<4>::empty();
        let known = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0x2000),
        );
        let unknown = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 1,
                kind: BarKind::Memory32,
                base: 0x1000_1000,
                prefetchable: false,
            },
            None,
        );

        table.claim(known).expect("the known range is free");
        assert_eq!(table.claim(unknown), Err(ResourceError::UnknownSize));
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn rejects_zero_and_non_power_of_two_sizes() {
        let mut table = ResourceTable::<4>::empty();
        let zero = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0),
        );
        let non_power = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 1,
                kind: BarKind::Memory32,
                base: 0x2000_0000,
                prefetchable: false,
            },
            Some(0x3000),
        );

        assert_eq!(table.claim(zero), Err(ResourceError::InvalidSize));
        assert_eq!(table.claim(non_power), Err(ResourceError::InvalidSize));
        assert!(table.is_empty());
    }

    #[test]
    fn resources_start_unmapped() {
        let resource = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0x1000),
        );

        assert_eq!(resource.mapping, MappingState::Unmapped);
        assert_eq!(resource.mappable_size(), Ok(0x1000));
    }

    struct MsiMock {
        registers: [Cell<u32>; 64],
    }

    impl MsiMock {
        fn new(control: u16) -> Self {
            let registers = [const { Cell::new(0) }; 64];
            registers[1].set(1 << 20);
            registers[0x34 / 4].set(0x50);
            registers[0x50 / 4].set(0x05 | (u32::from(control) << 16));
            Self { registers }
        }

        fn word(&self, offset: u8) -> u32 {
            self.registers[usize::from(offset / 4)].get()
        }
    }

    impl ConfigAccess for MsiMock {
        fn read_u32(&self, _bus: u8, _device: u8, _function: u8, offset: u8) -> u32 {
            self.word(offset)
        }
    }

    impl ConfigWrite for MsiMock {
        unsafe fn write_u32(&self, _bus: u8, _device: u8, _function: u8, offset: u8, value: u32) {
            self.registers[usize::from(offset / 4)].set(value);
        }

        unsafe fn write_u16(&self, _bus: u8, _device: u8, _function: u8, offset: u8, value: u16) {
            let index = usize::from(offset / 4);
            let shift = u32::from(offset % 4) * 8;
            let mask = 0xffffu32 << shift;
            let current = self.registers[index].get();
            self.registers[index].set((current & !mask) | (u32::from(value) << shift));
        }
    }

    #[test]
    fn finds_a_32bit_msi_capability() {
        let config = MsiMock::new(0);
        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        assert_eq!(capability.offset, 0x50);
        assert!(!capability.is_64bit);
        assert_eq!(capability.control, 0);
    }

    #[test]
    fn finds_a_msi_capability_behind_another_capability() {
        let config = MsiMock::new(0);
        config.registers[0x50 / 4].set(0x0d | (0x60 << 8));
        config.registers[0x60 / 4].set(0x05);

        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        assert_eq!(capability.offset, 0x60);
    }

    #[test]
    fn rejects_an_absent_msi_capability() {
        let config = MsiMock::new(0);
        config.registers[1].set(0);

        assert!(find_msi_capability(&config, ADDRESS).is_none());
    }

    #[test]
    fn rejects_a_capability_loop() {
        let config = MsiMock::new(0);
        config.registers[0x50 / 4].set(0x0d | (0x50 << 8));

        assert!(find_msi_capability(&config, ADDRESS).is_none());
    }

    #[test]
    fn programs_and_restores_a_32bit_msi_vector() {
        let config = MsiMock::new(0);
        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        let state = unsafe { enable_msi(&config, ADDRESS, capability, 0x60, 0) }
            .expect("MSI programming succeeds");

        assert_eq!(config.word(0x54), 0xfee0_0000);
        assert_eq!(config.word(0x58) & 0xffff, 0x60);
        assert_eq!(config.word(0x50) >> 16 & 0x1, 1);

        unsafe { restore_msi(&config, ADDRESS, state) }.expect("MSI restore succeeds");

        assert_eq!(config.word(0x50) >> 16, 0);
        assert_eq!(config.word(0x54), 0);
        assert_eq!(config.word(0x58), 0);
    }

    #[test]
    fn addresses_msi_to_the_given_apic_id() {
        let config = MsiMock::new(0);
        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        let state = unsafe { enable_msi(&config, ADDRESS, capability, 0x62, 0x2f) }
            .expect("MSI programming succeeds");

        assert_eq!(config.word(0x54), 0xfee0_0000 | (0x2f << 12));

        unsafe { restore_msi(&config, ADDRESS, state) }.expect("MSI restore succeeds");
        assert_eq!(config.word(0x54), 0);
    }

    #[test]
    fn programs_and_restores_a_64bit_msi_vector() {
        let config = MsiMock::new(1 << 7);
        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        assert!(capability.is_64bit);

        let state = unsafe { enable_msi(&config, ADDRESS, capability, 0x61, 0) }
            .expect("MSI programming succeeds");

        assert_eq!(config.word(0x54), 0xfee0_0000);
        assert_eq!(config.word(0x58), 0);
        assert_eq!(config.word(0x5c) & 0xffff, 0x61);

        unsafe { restore_msi(&config, ADDRESS, state) }.expect("MSI restore succeeds");

        assert_eq!(config.word(0x50) >> 16, 1 << 7);
    }

    #[test]
    fn masks_msi_after_enable() {
        let config = MsiMock::new(0);
        let capability = find_msi_capability(&config, ADDRESS).expect("MSI capability found");

        unsafe { enable_msi(&config, ADDRESS, capability, 0x60, 0) }
            .expect("MSI programming succeeds");
        unsafe { disable_msi(&config, ADDRESS, capability) }.expect("MSI masks");

        assert_eq!(config.word(0x50) >> 16 & 0x1, 0);
    }

    #[test]
    fn rejects_an_out_of_range_msi_capability() {
        let config = MsiMock::new(0);
        let too_high = MsiCapability {
            offset: 0xf4,
            is_64bit: true,
            control: 1 << 7,
        };
        let unaligned = MsiCapability {
            offset: 0x51,
            is_64bit: false,
            control: 0,
        };

        assert_eq!(
            unsafe { enable_msi(&config, ADDRESS, too_high, 0x60, 0) },
            Err("the MSI capability exceeds configuration space")
        );
        assert_eq!(
            unsafe { disable_msi(&config, ADDRESS, unaligned) },
            Err("the MSI capability offset is invalid")
        );
        assert_eq!(
            unsafe {
                restore_msi(
                    &config,
                    ADDRESS,
                    MsiState {
                        capability: too_high,
                        address: 0,
                        data: 0,
                    },
                )
            },
            Err("the MSI capability exceeds configuration space")
        );
        assert!(find_msi_capability(&config, ADDRESS).is_some());
    }

    #[test]
    fn fills_the_fixed_resource_table() {
        let mut table = ResourceTable::<1>::empty();
        let resource = PciResource::from_bar(
            ADDRESS,
            Bar {
                index: 0,
                kind: BarKind::Memory32,
                base: 0x1000_0000,
                prefetchable: false,
            },
            Some(0x1000),
        );

        table.claim(resource).expect("the first claim fits");
        assert_eq!(table.claim(resource), Err(ResourceError::Full));
    }
}
