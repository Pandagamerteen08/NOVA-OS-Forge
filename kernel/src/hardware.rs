//! Kernel hardware transport syscalls and fail-soft device initialization.
//!
//! Audio, network and USB controllers remain kernel-owned devices. Trusted
//! ring-3 services receive narrow device capabilities and exchange only
//! bounded PCM/frame records through copy-through syscalls. No device MMIO is
//! mapped into ring 3 and no general shared-memory IPC is introduced.

use core::mem::size_of;
use core::ptr;

use nova_boot_protocol::MemoryMapResponse;
use nova_drivers::dma_access::{DmaMemory, MmioAccess};
use nova_drivers::hda::{HdaController, HdaCorBMemory};
use nova_drivers::net::LinkState;
use nova_drivers::net::e1000e::E1000e;
use nova_drivers::net::virtio::{
    SplitQueueLayout, VIRTIO_PCI_CAP_COMMON_CFG, VIRTIO_PCI_CAP_DEVICE_CFG, VIRTIO_PCI_CAP_ISR_CFG,
    VIRTIO_PCI_CAP_NOTIFY_CFG, VirtioModernTransport, VirtioNet, VirtioPciCapability,
};
use nova_drivers::pci::{ConfigAccess, ConfigWrite, PciAddress, PciDevice, ResourceType};
use nova_drivers::xhci::{
    COMPLETION_SHORT_PACKET, COMPLETION_SUCCESS, EP_TYPE_INTERRUPT_IN, HidBootInterface,
    HidBootProtocol, PortTransition, ProducerRing, TRANSFER_RING_TRBS, USB_DESC_CONFIGURATION,
    USB_DESC_DEVICE, Xhci, XhciEvent, XhciMemory, data_stage_trb, doorbell_target,
    interrupt_in_trb, parse_configuration_descriptor, parse_device_descriptor,
    setup_get_descriptor, setup_set_configuration, setup_set_idle, setup_set_protocol,
    setup_stage_trb, status_stage_trb,
};
use nova_input::usb_hid::{MAX_KEYBOARD_REPORT_EVENTS, UsbKeyboardDecoder, UsbMouseDecoder};
use nova_input::{KeyCode, KeyEvent};
use nova_memory::HhdmSummary;
use nova_memory::PAGE_SIZE;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::flags::{PageCacheMode, PagePermissions};
use nova_memory::paging::levels::PagingLevels;
use nova_security::{Handle, ObjectType, Rights};
use nova_syscall::{
    ASSET_ID_STARTUP_CHIME, AssetInfoRequest, AssetInfoResponse, AssetReadRequest,
    AssetReadResponse, AudioInfoRequest, AudioInfoResponse, AudioWriteRequest, AudioWriteResponse,
    DeviceListRequest, DeviceListResponse, DeviceRecord, MAX_ASSET_READ_BYTES,
    MAX_AUDIO_CHUNK_BYTES, MAX_DEVICE_RECORDS, MAX_NET_FRAME_BYTES, MAX_RANDOM_BYTES,
    NetInfoRequest, NetInfoResponse, NetRxRequest, NetRxResponse, NetTxRequest, NetTxResponse,
    RandomRequest, RandomResponse, STATUS_BUSY, STATUS_END_OF_FILE, STATUS_FAULT,
    STATUS_INVALID_ARGUMENT, STATUS_IO, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED,
    STATUS_OK, STATUS_PERMISSION, STATUS_STATE, WaitTryRequest, WaitTryResponse,
};

use crate::arch::x86_64::paging::capabilities::PagingSnapshot;
use crate::arch::x86_64::paging::store::describe_table_error;
use crate::arch::x86_64::paging::tlb;
use crate::capability;

/// Canonical embedded startup WAV (10 s stereo PCM16 48 kHz).
static STARTUP_CHIME: &[u8] = include_bytes!("../../assets/audio/startup/startup-chime.wav");

/// Kernel audio device object identifier.
pub const AUDIO_DEVICE_ID: u32 = 1;
/// Kernel network device object identifier.
pub const NETWORK_DEVICE_ID: u32 = 1;

/// Shared root entry base for kernel-owned hardware MMIO windows. All four
/// windows stay inside one PML4 slot so every process address space can share
/// and validate a single kernel-only root entry.
pub(crate) const HW_WINDOW_BASE: u64 = 0xffff_e000_0000_0000;
const HDA_WINDOW_BASE: u64 = HW_WINDOW_BASE;
const XHCI_WINDOW_BASE: u64 = HW_WINDOW_BASE + 0x0000_0001_0000_0000;
const NET_WINDOW_BASE: u64 = HW_WINDOW_BASE + 0x0000_0002_0000_0000;
const VIRTIO_WINDOW_BASE: u64 = HW_WINDOW_BASE + 0x0000_0003_0000_0000;
/// Driver identifiers used by `SYS_DEVICE_LIST` and `SYS_NET_INFO`. They match
/// the built-in catalog in `crates/device-manager/src/catalog.rs`. Only
/// drivers with a real kernel implementation have an identifier here; AHCI and
/// NVMe have no driver and are reported as unsupported (identifier 0).
const ATA_PIO_DRIVER_ID: u32 = 1;
const XHCI_DRIVER_ID: u32 = 6;
const HDA_DRIVER_ID: u32 = 10;
const VIRTIO_DRIVER_ID: u32 = 11;
const E1000E_DRIVER_ID: u32 = 12;

/// `SYS_DEVICE_LIST` device states.
const DEVICE_STATE_DETECTED: u32 = 0;
const DEVICE_STATE_READY: u32 = 1;
const DEVICE_STATE_FAILED: u32 = 2;
const DEVICE_STATE_UNSUPPORTED: u32 = 3;
const VIRTIO_RX_BUFFERS: usize = 8;
const VIRTIO_RX_BUFFER_BYTES: usize = 2048;
const VIRTIO_QUEUE_SIZE: u16 = 16;

const HDA_STATUS_READY: u32 = 0;
const HDA_STATUS_NONE: u32 = 1;
const HDA_STATUS_INIT_FAILED: u32 = 2;

const HDA_PCM_RING_BYTES: usize = 8 * 4096;

/// Kernel MMIO window with bounded volatile access.
#[derive(Clone, Copy)]
struct KernelMmio {
    base: u64,
    size: usize,
}

impl MmioAccess for KernelMmio {
    fn read32(&mut self, offset: usize) -> u32 {
        if !offset.is_multiple_of(4) || offset.checked_add(4).is_none_or(|end| end > self.size) {
            return 0;
        }
        // Safety: the offset is aligned and inside the validated BAR mapping.
        unsafe { ptr::read_volatile((self.base + offset as u64) as *const u32) }
    }

    fn read8(&mut self, offset: usize) -> u8 {
        if offset >= self.size {
            return 0;
        }
        // Safety: the offset is inside the validated BAR mapping.
        unsafe { ptr::read_volatile((self.base + offset as u64) as *const u8) }
    }

    fn write32(&mut self, offset: usize, value: u32) {
        if !offset.is_multiple_of(4) || offset.checked_add(4).is_none_or(|end| end > self.size) {
            return;
        }
        // Safety: the offset is aligned and inside the validated BAR mapping.
        unsafe { ptr::write_volatile((self.base + offset as u64) as *mut u32, value) }
    }

    fn write8(&mut self, offset: usize, value: u8) {
        if offset >= self.size {
            return;
        }
        // Safety: the offset is inside the validated BAR mapping.
        unsafe { ptr::write_volatile((self.base + offset as u64) as *mut u8, value) }
    }

    fn read16(&mut self, offset: usize) -> u16 {
        if !offset.is_multiple_of(2) || offset.checked_add(2).is_none_or(|end| end > self.size) {
            return 0;
        }
        // Safety: the offset is aligned and inside the validated BAR mapping.
        unsafe { ptr::read_volatile((self.base + offset as u64) as *const u16) }
    }

    fn write16(&mut self, offset: usize, value: u16) {
        if !offset.is_multiple_of(2) || offset.checked_add(2).is_none_or(|end| end > self.size) {
            return;
        }
        // Safety: the offset is aligned and inside the validated BAR mapping.
        unsafe { ptr::write_volatile((self.base + offset as u64) as *mut u16, value) }
    }
}

/// HDA MMIO + HHDM DMA bus adapter.
#[derive(Clone, Copy)]
struct HdaBusAdapter {
    mmio: KernelMmio,
    hhdm: u64,
}

impl MmioAccess for HdaBusAdapter {
    fn read32(&mut self, offset: usize) -> u32 {
        self.mmio.read32(offset)
    }

    fn read8(&mut self, offset: usize) -> u8 {
        self.mmio.read8(offset)
    }

    fn write32(&mut self, offset: usize, value: u32) {
        self.mmio.write32(offset, value);
    }

    fn write8(&mut self, offset: usize, value: u8) {
        self.mmio.write8(offset, value);
    }

    fn read16(&mut self, offset: usize) -> u16 {
        self.mmio.read16(offset)
    }

    fn write16(&mut self, offset: usize, value: u16) {
        self.mmio.write16(offset, value);
    }

    fn read64(&mut self, offset: usize) -> u64 {
        let low = u64::from(self.read32(offset));
        let high = u64::from(self.read32(offset.wrapping_add(4)));
        low | (high << 32)
    }

    fn write64(&mut self, offset: usize, value: u64) {
        self.write32(offset, value as u32);
        self.write32(offset.wrapping_add(4), (value >> 32) as u32);
    }
}

impl DmaMemory for HdaBusAdapter {
    fn read_u8(&self, address: u64) -> Option<u8> {
        if address == 0 || self.hhdm == 0 {
            return None;
        }
        let virtual_address = self.hhdm.checked_add(address)?;
        // Safety: DMA physical addresses passed to the driver come from the
        // kernel frame allocator, which is covered by the HHDM.
        Some(unsafe { ptr::read_volatile(virtual_address as *const u8) })
    }

    fn write_u8(&mut self, address: u64, value: u8) -> bool {
        if address == 0 || self.hhdm == 0 {
            return false;
        }
        let Some(virtual_address) = self.hhdm.checked_add(address) else {
            return false;
        };
        // Safety: see read_u8; the address belongs to an owned DMA frame.
        unsafe { ptr::write_volatile(virtual_address as *mut u8, value) };
        true
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct HdaState {
    ready: bool,
    status_code: u32,
    mmio_base: u64,
    mmio_size: usize,
    hhdm: u64,
    controller: Option<HdaController>,
    buffer_physical: u64,
    buffer_virtual: u64,
    bdl_physical: u64,
    ring_bytes: u32,
    write_offset: u32,
    written_total: u64,
    consumed_total: u64,
    last_lpib: u32,
    frames: [u64; 8 + 2],
    frame_count: usize,
}

impl HdaState {
    const EMPTY: Self = Self {
        ready: false,
        status_code: HDA_STATUS_NONE,
        mmio_base: 0,
        mmio_size: 0,
        hhdm: 0,
        controller: None,
        buffer_physical: 0,
        buffer_virtual: 0,
        bdl_physical: 0,
        ring_bytes: 0,
        write_offset: 0,
        written_total: 0,
        consumed_total: 0,
        last_lpib: 0,
        frames: [0; 10],
        frame_count: 0,
    };
}

static mut HDA: HdaState = HdaState::EMPTY;

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct NetState {
    ready: bool,
    status_code: u32,
    driver: u32,
    link_up: bool,
    mtu: u32,
    mac: [u8; 6],
    rx_frames: u64,
    tx_frames: u64,
    dropped_rx: u64,
    dropped_tx: u64,
    mmio_base: u64,
    mmio_size: usize,
    hhdm: u64,
    controller: Option<E1000e>,
    virtio: Option<VirtioNet>,
    virtio_caps: Option<VirtioMappedCaps>,
    tx_physical: u64,
    tx_header_physical: u64,
    tx_virtual: u64,
    frames: [u64; 24],
    frame_count: usize,
}

/// Mapped VirtIO PCI modern capability windows.
#[derive(Clone, Copy, Debug, Default)]
struct VirtioMappedCaps {
    common_base: u64,
    common_size: usize,
    notify_base: u64,
    notify_size: usize,
    notify_multiplier: u32,
    isr_base: u64,
    isr_size: usize,
    device_base: u64,
    device_size: usize,
}

impl NetState {
    const EMPTY: Self = Self {
        ready: false,
        status_code: 1,
        driver: 0,
        link_up: false,
        mtu: 1500,
        mac: [0; 6],
        rx_frames: 0,
        tx_frames: 0,
        dropped_rx: 0,
        dropped_tx: 0,
        mmio_base: 0,
        mmio_size: 0,
        hhdm: 0,
        controller: None,
        virtio: None,
        virtio_caps: None,
        tx_physical: 0,
        tx_header_physical: 0,
        tx_virtual: 0,
        frames: [0; 24],
        frame_count: 0,
    };
}

static mut NET: NetState = NetState::EMPTY;

const NET_RX_QUEUE_SLOTS: usize = 4;
static mut NET_RX_QUEUE: [[u8; MAX_NET_FRAME_BYTES]; NET_RX_QUEUE_SLOTS] =
    [[0; MAX_NET_FRAME_BYTES]; NET_RX_QUEUE_SLOTS];
static mut NET_RX_LENGTHS: [u16; NET_RX_QUEUE_SLOTS] = [0; NET_RX_QUEUE_SLOTS];
static mut NET_RX_HEAD: usize = 0;
static mut NET_RX_COUNT: usize = 0;

fn hda_state() -> *mut HdaState {
    ptr::addr_of_mut!(HDA)
}

fn net_state() -> *mut NetState {
    ptr::addr_of_mut!(NET)
}

// ============================================================
// xHCI USB HID KEYBOARD AND MOUSE
// ============================================================

const XHCI_MAX_HID_DEVICES: usize = 4;
const XHCI_FRAME_SLOTS: usize = 32;
const XHCI_PORTSC_SPEED_MASK: u32 = 0x0f << 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UsbHidKind {
    Keyboard,
    Mouse,
}

#[derive(Clone, Copy)]
struct UsbHidDevice {
    slot_id: u8,
    port: u8,
    attached: bool,
    kind: UsbHidKind,
    keyboard: UsbKeyboardDecoder,
    mouse: UsbMouseDecoder,
    intr_ring: ProducerRing,
    report_phys: u64,
    report_len: usize,
    endpoint_dci: u8,
    pending: bool,
}

impl UsbHidDevice {
    const EMPTY: Self = Self {
        slot_id: 0,
        port: 0,
        attached: false,
        kind: UsbHidKind::Keyboard,
        keyboard: UsbKeyboardDecoder::new(),
        mouse: UsbMouseDecoder::new(),
        intr_ring: ProducerRing {
            base: 0,
            total_trbs: 2,
            enqueue: 0,
            cycle: true,
            queued: 0,
        },
        report_phys: 0,
        report_len: 8,
        endpoint_dci: 0,
        pending: false,
    };
}

#[derive(Clone, Copy)]
struct XhciState {
    bound: bool,
    ready: bool,
    status_code: u32,
    mmio_base: u64,
    mmio_size: usize,
    hhdm: u64,
    controller: Option<Xhci>,
    memory: Option<XhciMemory>,
    input_context: u64,
    scratch_phys: u64,
    frames: [u64; XHCI_FRAME_SLOTS],
    frame_count: usize,
    devices: [UsbHidDevice; XHCI_MAX_HID_DEVICES],
    device_count: usize,
}

impl XhciState {
    const EMPTY: Self = Self {
        bound: false,
        ready: false,
        status_code: 1,
        mmio_base: 0,
        mmio_size: 0,
        hhdm: 0,
        controller: None,
        memory: None,
        input_context: 0,
        scratch_phys: 0,
        frames: [0; XHCI_FRAME_SLOTS],
        frame_count: 0,
        devices: [UsbHidDevice::EMPTY; XHCI_MAX_HID_DEVICES],
        device_count: 0,
    };
}

static mut XHCI: XhciState = XhciState::EMPTY;

fn xhci_state() -> *mut XhciState {
    ptr::addr_of_mut!(XHCI)
}

fn xhci_bus(state: &XhciState) -> HdaBusAdapter {
    HdaBusAdapter {
        mmio: KernelMmio {
            base: state.mmio_base,
            size: state.mmio_size,
        },
        hhdm: state.hhdm,
    }
}

fn xhci_allocate_frame(state: &mut XhciState) -> Result<u64, ()> {
    if state.frame_count >= state.frames.len() || state.hhdm == 0 {
        return Err(());
    }
    let frame = allocate_frame()?;
    // Safety: the frame is owned exclusively by the xHCI driver and covered
    // by the higher-half direct map.
    unsafe {
        ptr::write_bytes((state.hhdm + frame) as *mut u8, 0, PAGE_SIZE as usize);
    }
    state.frames[state.frame_count] = frame;
    state.frame_count += 1;
    Ok(frame)
}

fn xhci_release_frames(state: &mut XhciState) {
    for index in 0..state.frame_count {
        release_frame(state.frames[index]);
        state.frames[index] = 0;
    }
    state.frame_count = 0;
}

fn xhci_enable_pci(device: &PciDevice) {
    use crate::arch::x86_64::pci::LegacyPciConfig;
    let config = LegacyPciConfig;
    let command = config.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x04,
    ) as u16;
    let wanted = command | 0x0006;
    if wanted != command {
        // Safety: enabling memory decode and bus mastering for a PCI device
        // owned by the kernel during single-core boot.
        unsafe {
            config.write_u16(
                device.address.bus,
                device.address.device,
                device.address.function,
                0x04,
                wanted,
            );
        }
    }
}

fn xhci_wait_command(
    controller: &mut Xhci,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    command_trb: u64,
    expected_slot: u8,
) -> Result<u8, ()> {
    for _ in 0..6000 {
        let mut events = [XhciEvent::Unknown { trb_type: 0 }; 16];
        let count = controller
            .poll_events(mmio, dma, &mut events)
            .map_err(|_| ())?;
        for event in &events[..count] {
            if let XhciEvent::CommandCompletion {
                command_trb: completed,
                completion_code,
                slot_id,
            } = *event
                && completed == command_trb
            {
                if completion_code != COMPLETION_SUCCESS
                    || (expected_slot != 0 && slot_id != expected_slot)
                {
                    return Err(());
                }
                return Ok(slot_id);
            }
        }
        for _ in 0..64 {
            core::hint::spin_loop();
        }
    }
    Err(())
}

fn xhci_wait_transfer(
    controller: &mut Xhci,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    slot_id: u8,
    endpoint_id: u8,
) -> Result<(u8, u32), ()> {
    for _ in 0..8000 {
        let mut events = [XhciEvent::Unknown { trb_type: 0 }; 16];
        let count = controller
            .poll_events(mmio, dma, &mut events)
            .map_err(|_| ())?;
        for event in &events[..count] {
            if let XhciEvent::Transfer {
                residual_length,
                completion_code,
                endpoint_id: completed_endpoint,
                slot_id: completed_slot,
                ..
            } = *event
                && completed_slot == slot_id
                && completed_endpoint == endpoint_id
            {
                if completion_code == COMPLETION_SUCCESS
                    || completion_code == COMPLETION_SHORT_PACKET
                {
                    return Ok((completion_code, residual_length));
                }
                return Err(());
            }
        }
        for _ in 0..64 {
            core::hint::spin_loop();
        }
    }
    Err(())
}

#[allow(clippy::too_many_arguments)]
fn xhci_control_transfer(
    controller: &mut Xhci,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    ep0_ring: &mut ProducerRing,
    slot_id: u8,
    setup: [u8; 8],
    data_phys: u64,
    data_len: usize,
    data_in: bool,
) -> Result<(), ()> {
    let has_data = data_len > 0;
    ep0_ring
        .push(dma, setup_stage_trb(&setup, has_data, data_in))
        .map_err(|_| ())?;
    if has_data {
        let data_trb = data_stage_trb(data_phys, data_len, data_in).map_err(|_| ())?;
        ep0_ring.push(dma, data_trb).map_err(|_| ())?;
    }
    ep0_ring
        .push(dma, status_stage_trb(has_data, data_in))
        .map_err(|_| ())?;
    mmio.write32(
        controller.doorbell_offset() as usize + usize::from(slot_id) * 4,
        1,
    );
    xhci_wait_transfer(controller, mmio, dma, slot_id, 1)?;
    Ok(())
}

fn xhci_enumerate_port(
    state: &mut XhciState,
    controller: &mut Xhci,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    port: u8,
    speed: u8,
) -> Result<UsbHidDevice, ()> {
    let enable_trb = controller.submit_enable_slot(mmio, dma).map_err(|_| ())?;
    let slot_id = xhci_wait_command(controller, mmio, dma, enable_trb, 0)?;
    if slot_id == 0 || slot_id > controller.max_slots() {
        return Err(());
    }
    let Some(memory) = state.memory else {
        return Err(());
    };
    let device_ctx = xhci_allocate_frame(state)?;
    let ep0_phys = xhci_allocate_frame(state)?;
    let intr_phys = xhci_allocate_frame(state)?;
    let report_phys = xhci_allocate_frame(state)?;
    if !dma.write_u64(memory.dcbaa + u64::from(slot_id) * 8, device_ctx) {
        return Err(());
    }
    let mut ep0_ring =
        ProducerRing::initialize(ep0_phys, TRANSFER_RING_TRBS as u16, dma, true).map_err(|_| ())?;
    let max_packet0: u16 = if speed >= 3 { 64 } else { 8 };
    controller
        .write_address_context(
            dma,
            state.input_context,
            0,
            speed,
            port,
            max_packet0,
            ep0_phys,
        )
        .map_err(|_| ())?;
    let address_trb = controller
        .submit_address_device(mmio, dma, slot_id, state.input_context)
        .map_err(|_| ())?;
    xhci_wait_command(controller, mmio, dma, address_trb, slot_id)?;

    let scratch = state.scratch_phys;
    xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_get_descriptor(USB_DESC_DEVICE, 0, 18),
        scratch,
        18,
        true,
    )?;
    let mut device_bytes = [0u8; 18];
    if !dma.read_bytes(scratch, &mut device_bytes) {
        return Err(());
    }
    let _descriptor = parse_device_descriptor(&device_bytes).map_err(|_| ())?;
    let _ = _descriptor;

    xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_get_descriptor(USB_DESC_CONFIGURATION, 0, 9),
        scratch,
        9,
        true,
    )?;
    let mut prefix = [0u8; 9];
    if !dma.read_bytes(scratch, &mut prefix) {
        return Err(());
    }
    let total_length = usize::from(u16::from_le_bytes([prefix[2], prefix[3]]));
    if !(9..=512).contains(&total_length) {
        return Err(());
    }
    xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_get_descriptor(USB_DESC_CONFIGURATION, 0, total_length as u16),
        scratch,
        total_length,
        true,
    )?;
    let mut config_bytes = [0u8; 512];
    if !dma.read_bytes(scratch, &mut config_bytes[..total_length]) {
        return Err(());
    }
    let config = parse_configuration_descriptor(&config_bytes[..total_length]).map_err(|_| ())?;
    let Some(hid) = config.hid_boot.iter().flatten().next().copied() else {
        return Err(());
    };
    let HidBootInterface {
        configuration_value,
        interface_number,
        protocol,
        interrupt_in_endpoint,
        max_packet_size,
        interval,
    } = hid;

    xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_set_configuration(configuration_value),
        scratch,
        0,
        false,
    )?;
    xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_set_protocol(interface_number, true),
        scratch,
        0,
        false,
    )?;
    let _ = xhci_control_transfer(
        controller,
        mmio,
        dma,
        &mut ep0_ring,
        slot_id,
        setup_set_idle(interface_number, 0),
        scratch,
        0,
        false,
    );

    let endpoint_number = interrupt_in_endpoint & 0x0f;
    if endpoint_number == 0 {
        return Err(());
    }
    let dci = doorbell_target(endpoint_number, true);
    let context_size = usize::from(controller.context_size());
    let input_len = (usize::from(dci) + 2) * context_size;
    if input_len > PAGE_SIZE as usize || !dma.fill(state.input_context, input_len, 0) {
        return Err(());
    }
    if !dma.write_u32(state.input_context + 4, 1u32 | (1u32 << dci)) {
        return Err(());
    }
    let slot_offset = state.input_context + context_size as u64;
    let slot_dw0 = (u32::from(speed) << 20) | (u32::from(dci) << 27);
    if !dma.write_u32(slot_offset, slot_dw0)
        || !dma.write_u32(slot_offset + 4, u32::from(port) << 16)
    {
        return Err(());
    }
    let endpoint_offset = state.input_context + (u64::from(dci) + 1) * context_size as u64;
    let xhci_interval = if speed == 3 || speed == 4 {
        interval.clamp(1, 6)
    } else {
        interval.max(1)
    };
    controller
        .write_ep_context(
            dma,
            endpoint_offset,
            EP_TYPE_INTERRUPT_IN,
            max_packet_size,
            xhci_interval,
            intr_phys,
        )
        .map_err(|_| ())?;
    let configure_trb = controller
        .submit_configure_endpoint(mmio, dma, slot_id, state.input_context)
        .map_err(|_| ())?;
    xhci_wait_command(controller, mmio, dma, configure_trb, slot_id)?;

    let intr_ring = ProducerRing::initialize(intr_phys, TRANSFER_RING_TRBS as u16, dma, true)
        .map_err(|_| ())?;
    let (kind, keyboard, mouse, report_len) = match protocol {
        HidBootProtocol::Keyboard => {
            let mut decoder = UsbKeyboardDecoder::new();
            decoder.connect();
            (
                UsbHidKind::Keyboard,
                decoder,
                UsbMouseDecoder::new(),
                8usize,
            )
        }
        HidBootProtocol::Mouse => {
            // QEMU and many boot mice advertise a four-byte report with a
            // wheel byte, while three-byte boot mice advertise three. Request
            // the advertised bounded length; completion handling also accepts
            // a short three-byte report.
            let report_len = if max_packet_size >= 4 { 4usize } else { 3usize };
            let mut decoder = UsbMouseDecoder::with_wheel(report_len == 4);
            decoder.connect();
            (
                UsbHidKind::Mouse,
                UsbKeyboardDecoder::new(),
                decoder,
                report_len,
            )
        }
    };
    Ok(UsbHidDevice {
        slot_id,
        port,
        attached: true,
        kind,
        keyboard,
        mouse,
        intr_ring,
        report_phys,
        report_len,
        endpoint_dci: dci,
        pending: false,
    })
}

fn xhci_arm_interrupt(state: &mut XhciState, index: usize) {
    let Some(controller) = state.controller else {
        return;
    };
    let mut dma = xhci_bus(state);
    let mut mmio = xhci_bus(state);
    let mut device = state.devices[index];
    let Ok(trb) = interrupt_in_trb(device.report_phys, device.report_len) else {
        return;
    };
    if device.intr_ring.push(&mut dma, trb).is_ok() {
        mmio.write32(
            controller.doorbell_offset() as usize + usize::from(device.slot_id) * 4,
            u32::from(device.endpoint_dci),
        );
        device.pending = true;
        state.devices[index] = device;
    }
}

fn refresh_usb_readiness(state: &XhciState) {
    let mut keyboard = false;
    let mut mouse = false;
    for device in &state.devices[..state.device_count] {
        if !device.attached {
            continue;
        }
        match device.kind {
            UsbHidKind::Keyboard => keyboard = true,
            UsbHidKind::Mouse => mouse = true,
        }
    }
    crate::drivers::keyboard::mark_usb_keyboard_ready(keyboard);
    crate::drivers::mouse::mark_usb_mouse_ready(mouse);
}

fn xhci_arm_runtime(
    state: &mut XhciState,
    index: usize,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    db_base: usize,
) -> bool {
    let mut device = state.devices[index];
    if !device.attached {
        return false;
    }
    let Ok(trb) = interrupt_in_trb(device.report_phys, device.report_len) else {
        return false;
    };
    if device.intr_ring.push(dma, trb).is_err() {
        return false;
    }
    mmio.write32(
        db_base + usize::from(device.slot_id) * 4,
        u32::from(device.endpoint_dci),
    );
    device.pending = true;
    state.devices[index] = device;
    true
}

/// Releases held input and removes one disconnected USB HID device.
fn xhci_detach_port(state: &mut XhciState, port_id: u8) {
    let mut index = 0usize;
    let mut detached = false;
    while index < state.device_count {
        let mut device = state.devices[index];
        if device.port != port_id || !device.attached {
            index += 1;
            continue;
        }
        device.attached = false;
        device.pending = false;
        match device.kind {
            UsbHidKind::Keyboard => {
                let mut decoded = [KeyEvent {
                    code: KeyCode::Other(0),
                    pressed: false,
                }; MAX_KEYBOARD_REPORT_EVENTS];
                let count = device.keyboard.disconnect(&mut decoded);
                for event in &decoded[..count.min(MAX_KEYBOARD_REPORT_EVENTS)] {
                    let _ = crate::drivers::keyboard::queue_usb_key_event(*event, 0);
                }
                unsafe {
                    crate::serial::write_string("[INPUT] USB keyboard disconnected port=");
                    crate::write_number(u64::from(port_id));
                    crate::serial::write_line("");
                }
            }
            UsbHidKind::Mouse => {
                if let Some(pointer) = device.mouse.disconnect() {
                    crate::drivers::mouse::queue_usb_pointer_event(pointer);
                }
                unsafe {
                    crate::serial::write_string("[INPUT] USB mouse disconnected port=");
                    crate::write_number(u64::from(port_id));
                    crate::serial::write_line("");
                }
            }
        }
        let mut next = index + 1;
        while next < state.device_count {
            state.devices[next - 1] = state.devices[next];
            next += 1;
        }
        state.device_count -= 1;
        state.devices[state.device_count] = UsbHidDevice::EMPTY;
        detached = true;
    }
    if detached {
        refresh_usb_readiness(state);
    }
}

/// Re-enumerates one newly connected USB port within the bounded frame budget.
fn xhci_attach_port(
    state: &mut XhciState,
    controller: &mut Xhci,
    mmio: &mut HdaBusAdapter,
    dma: &mut HdaBusAdapter,
    db_base: usize,
    port_id: u8,
) -> bool {
    if state.devices[..state.device_count]
        .iter()
        .any(|device| device.attached && device.port == port_id)
    {
        return true;
    }
    let Ok((initial, _)) = controller.observe_port(mmio, port_id) else {
        return false;
    };
    if !initial.connected {
        return false;
    }
    if state.device_count >= XHCI_MAX_HID_DEVICES || state.frame_count + 4 > state.frames.len() {
        unsafe {
            crate::serial::write_line("[HW] USB port re-enumeration capacity reached.");
        }
        return false;
    }
    if !initial.enabled
        && (controller.begin_port_reset(mmio, port_id).is_err()
            || controller.finish_port_reset(mmio, port_id).is_err())
    {
        let _ = controller.clear_port_changes(mmio, port_id);
        return false;
    }
    let _ = controller.clear_port_changes(mmio, port_id);
    let Ok(status) = controller.port_status(mmio, port_id) else {
        return false;
    };
    let speed = ((status.raw & XHCI_PORTSC_SPEED_MASK) >> 10) as u8;
    if speed == 0 || speed > 4 {
        return false;
    }
    match xhci_enumerate_port(state, controller, mmio, dma, port_id, speed) {
        Ok(device) => {
            let kind = device.kind;
            let index = state.device_count;
            state.devices[index] = device;
            state.device_count += 1;
            let _ = xhci_arm_runtime(state, index, mmio, dma, db_base);
            refresh_usb_readiness(state);
            unsafe {
                crate::serial::write_string("[INPUT] USB HID attached port=");
                crate::write_number(u64::from(port_id));
                crate::serial::write_string(match kind {
                    UsbHidKind::Keyboard => " kind=keyboard",
                    UsbHidKind::Mouse => " kind=mouse",
                });
                crate::serial::write_line("");
            }
            true
        }
        Err(()) => {
            unsafe {
                crate::serial::write_string("[HW] USB port ");
                crate::write_number(u64::from(port_id));
                crate::serial::write_line(" re-enumeration failed.");
            }
            false
        }
    }
}

fn xhci_poll_runtime(state: &mut XhciState) {
    if !state.ready {
        return;
    }
    let Some(mut controller) = state.controller else {
        return;
    };
    let mut mmio = xhci_bus(state);
    let mut dma = xhci_bus(state);
    let mut events = [XhciEvent::Unknown { trb_type: 0 }; 16];
    let count = match controller.poll_events(&mut mmio, &mut dma, &mut events) {
        Ok(count) => count,
        Err(_) => {
            state.controller = Some(controller);
            return;
        }
    };
    let db_base = controller.doorbell_offset() as usize;
    for event in &events[..count] {
        match *event {
            XhciEvent::Transfer {
                residual_length,
                completion_code,
                endpoint_id,
                slot_id,
                ..
            } => {
                let Some(index) = state.devices[..state.device_count]
                    .iter()
                    .position(|device| {
                        device.attached
                            && device.slot_id == slot_id
                            && device.endpoint_dci == endpoint_id
                    })
                else {
                    continue;
                };
                let mut device = state.devices[index];
                if !device.pending {
                    // Ignore duplicate/stale transfer events instead of arming
                    // a second request on the same endpoint.
                    continue;
                }
                device.pending = false;
                if completion_code != COMPLETION_SUCCESS
                    && completion_code != COMPLETION_SHORT_PACKET
                {
                    // A stalled or disconnected HID endpoint is not re-armed
                    // in a tight loop; log it once and wait for port status.
                    unsafe {
                        crate::serial::write_string("[HW] USB HID transfer error port=");
                        crate::write_number(u64::from(device.port));
                        crate::serial::write_string(" code=");
                        crate::write_number(u64::from(completion_code));
                        crate::serial::write_line("");
                    }
                    state.devices[index] = device;
                    continue;
                }
                let requested = device.report_len;
                let residual = (residual_length as usize).min(requested);
                let actual = requested.saturating_sub(residual);
                if actual > 0 && actual <= 16 {
                    let mut report = [0u8; 16];
                    if dma.read_bytes(device.report_phys, &mut report[..actual]) {
                        match device.kind {
                            UsbHidKind::Keyboard => {
                                let mut decoded = [KeyEvent {
                                    code: KeyCode::Other(0),
                                    pressed: false,
                                };
                                    MAX_KEYBOARD_REPORT_EVENTS];
                                if let Ok(emitted) =
                                    device.keyboard.decode(&report[..actual], &mut decoded)
                                {
                                    let modifiers = device.keyboard.modifiers();
                                    for event in &decoded[..emitted.min(MAX_KEYBOARD_REPORT_EVENTS)]
                                    {
                                        let _ = crate::drivers::keyboard::queue_usb_key_event(
                                            *event, modifiers,
                                        );
                                    }
                                }
                            }
                            UsbHidKind::Mouse => {
                                // Accept both three-byte boot reports and the
                                // four-byte wheel variant advertised by QEMU.
                                let mut mouse = device.mouse;
                                let pointer = if actual == 3 {
                                    mouse.set_wheel(false);
                                    mouse.decode(&report[..3]).ok()
                                } else if actual == 4 {
                                    mouse.set_wheel(true);
                                    mouse.decode(&report[..4]).ok()
                                } else {
                                    None
                                };
                                device.mouse = mouse;
                                if let Some(pointer) = pointer {
                                    crate::drivers::mouse::queue_usb_pointer_event(pointer);
                                }
                            }
                        }
                    }
                }
                state.devices[index] = device;
                let _ = xhci_arm_runtime(state, index, &mut mmio, &mut dma, db_base);
            }
            XhciEvent::PortStatusChange { port_id } => {
                let transition = match controller.observe_port(&mut mmio, port_id) {
                    Ok((_, transition)) => transition,
                    Err(_) => {
                        let _ = controller.clear_port_changes(&mut mmio, port_id);
                        continue;
                    }
                };
                let _ = controller.clear_port_changes(&mut mmio, port_id);
                match transition {
                    PortTransition::Disconnected => xhci_detach_port(state, port_id),
                    PortTransition::Connected => {
                        let _ = xhci_attach_port(
                            state,
                            &mut controller,
                            &mut mmio,
                            &mut dma,
                            db_base,
                            port_id,
                        );
                    }
                    PortTransition::Unchanged => {}
                }
            }
            _ => {}
        }
    }
    state.controller = Some(controller);
}

/// Polls completed USB HID interrupt transfers into the shared input queues.
///
/// Called from the input pop paths and therefore bounded to at most one event
/// ring drain. It is a no-op when no xHCI controller was initialized.
pub fn poll_usb_input() {
    // Safety: single-core kernel path; the xHCI state has one owner.
    unsafe {
        let state = &mut *xhci_state();
        if !state.ready {
            return;
        }
        xhci_poll_runtime(state);
    }
}

fn xhci_setup(
    state: &mut XhciState,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), ()> {
    let mut mmio = xhci_bus(state);
    let mut dma = xhci_bus(state);
    let mut controller = Xhci::probe(&mut mmio).map_err(|_| ())?;
    let _ = controller.take_legacy_handoff(&mut mmio);
    controller.reset(&mut mmio).map_err(|_| ())?;
    let dcbaa = xhci_allocate_frame(state)?;
    let command_ring = xhci_allocate_frame(state)?;
    let erst = xhci_allocate_frame(state)?;
    let event_ring = xhci_allocate_frame(state)?;
    let input_context = xhci_allocate_frame(state)?;
    let scratch = xhci_allocate_frame(state)?;
    let memory = XhciMemory {
        dcbaa,
        command_ring,
        event_ring_segment_table: erst,
        event_ring,
    };
    controller
        .configure(&mut mmio, &mut dma, memory)
        .map_err(|_| ())?;
    state.controller = Some(controller);
    state.memory = Some(memory);
    state.input_context = input_context;
    state.scratch_phys = scratch;
    let _ = memory_map;
    let _ = paging;

    let max_ports = controller.max_ports();
    for port in 1..=max_ports {
        let Ok((initial, _)) = controller.observe_port(&mut mmio, port) else {
            continue;
        };
        if !initial.connected {
            continue;
        }
        if !initial.enabled
            && (controller.begin_port_reset(&mut mmio, port).is_err()
                || controller.finish_port_reset(&mut mmio, port).is_err())
        {
            let _ = controller.clear_port_changes(&mut mmio, port);
            continue;
        }
        let _ = controller.clear_port_changes(&mut mmio, port);
        let Ok(status) = controller.port_status(&mut mmio, port) else {
            continue;
        };
        let speed = ((status.raw & XHCI_PORTSC_SPEED_MASK) >> 10) as u8;
        if speed == 0 || speed > 4 || state.device_count >= XHCI_MAX_HID_DEVICES {
            continue;
        }
        match xhci_enumerate_port(state, &mut controller, &mut mmio, &mut dma, port, speed) {
            Ok(device) => {
                state.devices[state.device_count] = device;
                state.device_count += 1;
            }
            Err(()) => unsafe {
                crate::serial::write_string("[HW] USB port ");
                crate::write_number(u64::from(port));
                crate::serial::write_line(" enumeration failed.");
            },
        }
    }
    state.controller = Some(controller);
    for index in 0..state.device_count {
        xhci_arm_interrupt(state, index);
    }
    state.ready = true;
    state.status_code = 0;
    Ok(())
}

fn init_xhci(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> bool {
    let inventory = crate::pci_inventory_snapshot();
    let mut resources = [None; 64];
    let resource_count = crate::pci_resources_snapshot(&mut resources);
    let Some(device) = inventory
        .iter()
        .find(|device| device.class_code == 0x0c && device.subclass == 0x03)
    else {
        return false;
    };
    let Some(resource) = resources[..resource_count]
        .iter()
        .flatten()
        .find(|resource| {
            resource.address == device.address
                && resource.resource_type == ResourceType::Memory
                && resource.base != 0
                && resource
                    .size
                    .is_some_and(|size| (4096..=1024 * 1024).contains(&size))
        })
    else {
        return false;
    };
    xhci_enable_pci(device);
    let size = resource.size.unwrap_or(0) as usize;
    let allocator = unsafe { (&mut *ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    if map_mmio_into_kernel(
        allocator,
        resource.base,
        XHCI_WINDOW_BASE,
        size,
        memory_map,
        hhdm,
        paging,
    )
    .is_err()
    {
        return false;
    }
    let mut state = XhciState::EMPTY;
    state.bound = true;
    state.mmio_base = XHCI_WINDOW_BASE;
    state.mmio_size = size;
    state.hhdm = hhdm.offset;
    let result = xhci_setup(&mut state, memory_map, paging);
    if result.is_err() {
        if let Some(mut controller) = state.controller {
            let mut mmio = xhci_bus(&state);
            let _ = controller.stop(&mut mmio);
        }
        xhci_release_frames(&mut state);
        state.ready = false;
        state.status_code = 2;
        state.controller = None;
        state.device_count = 0;
    } else {
        refresh_usb_readiness(&state);
    }
    let success = result.is_ok();
    let devices = state.device_count;
    // Safety: single-core boot path and one owner of the static xHCI state.
    unsafe {
        *xhci_state() = state;
    }
    if success {
        let mut keyboard = false;
        let mut mouse = false;
        for index in 0..devices {
            let port = unsafe { (*xhci_state()).devices[index].port };
            match unsafe { (*xhci_state()).devices[index].kind } {
                UsbHidKind::Keyboard => {
                    keyboard = true;
                    unsafe {
                        crate::serial::write_string("[INPUT] USB HID attached port=");
                        crate::write_number(u64::from(port));
                        crate::serial::write_line(" kind=keyboard");
                    }
                }
                UsbHidKind::Mouse => {
                    mouse = true;
                    unsafe {
                        crate::serial::write_string("[INPUT] USB HID attached port=");
                        crate::write_number(u64::from(port));
                        crate::serial::write_line(" kind=mouse");
                    }
                }
            }
        }
        unsafe {
            crate::serial::write_string("[HW] USB xHCI bound: keyboard=");
            crate::serial::write_line(if keyboard { "yes" } else { "no" });
            crate::serial::write_string("[HW] USB xHCI mouse=");
            crate::serial::write_line(if mouse { "yes" } else { "no" });
        }
    } else {
        unsafe {
            crate::serial::write_line("[HW] USB xHCI initialization failed.");
        }
    }
    success
}

fn write_response<T: Copy>(pid: u64, address: u64, value: &T) -> u64 {
    let Some(space) = crate::process::space(pid) else {
        return nova_syscall::ERROR_STATE;
    };
    // Safety: every response record is `repr(C)` plain data with no references.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    match space.copy_to_user(address, bytes) {
        Ok(()) => 0,
        Err(_) => nova_syscall::ERROR_FAULT,
    }
}

fn check_header(header: &nova_syscall::RecordHeader) -> Result<(), i32> {
    if header.version != nova_syscall::ABI_RECORD_VERSION {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

fn map_mmio_into_kernel(
    allocator: &mut nova_memory::frame::FrameAllocator<'static>,
    physical_base: u64,
    virtual_base: u64,
    bytes: usize,
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let pages = bytes.div_ceil(PAGE_SIZE as usize);
    if pages == 0 || pages > 64 {
        return Err("MMIO window size is outside the supported range");
    }
    if physical_base == 0 || !physical_base.is_multiple_of(PAGE_SIZE) {
        return Err("MMIO base is not page aligned");
    }
    let width = match paging.state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };
    let mut table = crate::arch::x86_64::paging::switch::open_active(allocator, hhdm, paging)
        .map_err(|_| "active page table unavailable")?;
    for page in 0..pages {
        let address = virtual_base
            .checked_add((page as u64) * PAGE_SIZE)
            .ok_or("MMIO virtual address overflow")?;
        let physical = physical_base
            .checked_add((page as u64) * PAGE_SIZE)
            .ok_or("MMIO physical address overflow")?;
        let virtual_address =
            VirtualAddress::new(address, width).map_err(|_| "MMIO virtual address invalid")?;
        let physical_address =
            PhysicalAddress::new(physical, paging.capabilities.physical_address_bits)
                .map_err(|_| "MMIO physical address invalid")?;
        if memory_map.is_null()
            || crate::arch::x86_64::acpi::page_overlaps_protected_memory(memory_map, physical)
                != Ok(false)
        {
            let _ = table.unmap(virtual_address);
            return Err("MMIO overlaps protected memory");
        }
        table
            .map_with_cache_mode(
                virtual_address,
                physical_address,
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
                PageCacheMode::Uncacheable,
            )
            .map_err(|error| {
                let _ = table.unmap(virtual_address);
                describe_table_error(&error)
            })?;
        tlb::invalidate_page(virtual_address);
    }
    Ok(())
}

fn allocate_frame() -> Result<u64, ()> {
    crate::arch::x86_64::process::allocate_frame().map_err(|_| ())
}

fn release_frame(frame: u64) {
    let _ = crate::arch::x86_64::process::release_frame(frame);
}

// ============================================================
// VIRTIO-NET MODERN PCI NETWORK DRIVER
// ============================================================

fn virtio_mmio_read8(mmio: &KernelMmio, offset: usize) -> u8 {
    if offset.checked_add(1).is_none_or(|end| end > mmio.size) {
        return 0;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::read_volatile((mmio.base + offset as u64) as *const u8) }
}

fn virtio_mmio_read16(mmio: &KernelMmio, offset: usize) -> u16 {
    if offset.checked_add(2).is_none_or(|end| end > mmio.size) {
        return 0;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::read_volatile((mmio.base + offset as u64) as *const u16) }
}

fn virtio_mmio_read32(mmio: &KernelMmio, offset: usize) -> u32 {
    if offset.checked_add(4).is_none_or(|end| end > mmio.size) {
        return 0;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::read_volatile((mmio.base + offset as u64) as *const u32) }
}

fn virtio_mmio_write8(mmio: &KernelMmio, offset: usize, value: u8) {
    if offset.checked_add(1).is_none_or(|end| end > mmio.size) {
        return;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::write_volatile((mmio.base + offset as u64) as *mut u8, value) }
}

fn virtio_mmio_write16(mmio: &KernelMmio, offset: usize, value: u16) {
    if offset.checked_add(2).is_none_or(|end| end > mmio.size) {
        return;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::write_volatile((mmio.base + offset as u64) as *mut u16, value) }
}

fn virtio_mmio_write32(mmio: &KernelMmio, offset: usize, value: u32) {
    if offset.checked_add(4).is_none_or(|end| end > mmio.size) {
        return;
    }
    // Safety: the offset is inside the mapped VirtIO capability window.
    unsafe { ptr::write_volatile((mmio.base + offset as u64) as *mut u32, value) }
}

#[derive(Clone, Copy)]
struct KernelVirtioTransport {
    common: KernelMmio,
    notify: KernelMmio,
    isr: KernelMmio,
    device: KernelMmio,
    notify_multiplier: u32,
}

impl KernelVirtioTransport {
    fn from_caps(caps: VirtioMappedCaps) -> Self {
        Self {
            common: KernelMmio {
                base: caps.common_base,
                size: caps.common_size,
            },
            notify: KernelMmio {
                base: caps.notify_base,
                size: caps.notify_size,
            },
            isr: KernelMmio {
                base: caps.isr_base,
                size: caps.isr_size,
            },
            device: KernelMmio {
                base: caps.device_base,
                size: caps.device_size,
            },
            notify_multiplier: caps.notify_multiplier,
        }
    }
}

impl VirtioModernTransport for KernelVirtioTransport {
    fn read_common8(&mut self, offset: usize) -> u8 {
        virtio_mmio_read8(&self.common, offset)
    }

    fn read_common16(&mut self, offset: usize) -> u16 {
        virtio_mmio_read16(&self.common, offset)
    }

    fn read_common32(&mut self, offset: usize) -> u32 {
        virtio_mmio_read32(&self.common, offset)
    }

    fn write_common8(&mut self, offset: usize, value: u8) {
        virtio_mmio_write8(&self.common, offset, value);
    }

    fn write_common16(&mut self, offset: usize, value: u16) {
        virtio_mmio_write16(&self.common, offset, value);
    }

    fn write_common32(&mut self, offset: usize, value: u32) {
        virtio_mmio_write32(&self.common, offset, value);
    }

    fn write_common64(&mut self, offset: usize, value: u64) {
        virtio_mmio_write32(&self.common, offset, value as u32);
        virtio_mmio_write32(&self.common, offset + 4, (value >> 32) as u32);
    }

    fn notify_queue(&mut self, queue_notify_off: u16, queue_index: u16) {
        let offset = usize::from(queue_notify_off).saturating_mul(self.notify_multiplier as usize);
        virtio_mmio_write16(&self.notify, offset, queue_index);
    }

    fn read_and_ack_isr(&mut self) -> u8 {
        virtio_mmio_read8(&self.isr, 0)
    }

    fn read_device_config(&mut self, offset: usize, output: &mut [u8]) -> bool {
        if offset
            .checked_add(output.len())
            .is_none_or(|end| end > self.device.size)
        {
            return false;
        }
        for (index, slot) in output.iter_mut().enumerate() {
            *slot = virtio_mmio_read8(&self.device, offset + index);
        }
        true
    }
}

fn pci_config_byte(address: PciAddress, offset: u8) -> u8 {
    use crate::arch::x86_64::pci::LegacyPciConfig;
    let word = LegacyPciConfig.read_u32(address.bus, address.device, address.function, offset & !3);
    ((word >> (u32::from(offset & 3) * 8)) & 0xff) as u8
}

fn parse_virtio_capabilities(device: &PciDevice) -> Option<[VirtioPciCapability; 4]> {
    use crate::arch::x86_64::pci::LegacyPciConfig;
    let status = (LegacyPciConfig.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x04,
    ) >> 16) as u16;
    if status & 0x10 == 0 {
        return None;
    }
    let mut pointer = (LegacyPciConfig.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x34,
    ) & 0xff) as u8;
    if pointer < 0x40 {
        return None;
    }
    let mut found: [Option<VirtioPciCapability>; 4] = [None; 4];
    for _ in 0..48 {
        if !(0x40..=0xfc).contains(&pointer) {
            break;
        }
        let id = pci_config_byte(device.address, pointer);
        let next = pci_config_byte(device.address, pointer + 1);
        let length = pci_config_byte(device.address, pointer + 2) as usize;
        if id == 0x09 && (16..=20).contains(&length) && pointer as usize + length <= 256 {
            let mut bytes = [0u8; 20];
            for (index, slot) in bytes.iter_mut().take(length).enumerate() {
                *slot = pci_config_byte(device.address, pointer + index as u8);
            }
            if let Ok(capability) = VirtioPciCapability::parse(&bytes[..length])
                && (VIRTIO_PCI_CAP_COMMON_CFG..=VIRTIO_PCI_CAP_DEVICE_CFG)
                    .contains(&capability.cfg_type)
            {
                found[usize::from(capability.cfg_type - 1)] = Some(capability);
            }
        }
        if next == 0 || next == pointer {
            break;
        }
        pointer = next;
    }
    Some([found[0]?, found[1]?, found[2]?, found[3]?])
}

fn map_virtio_caps(
    device: &PciDevice,
    caps: &[VirtioPciCapability; 4],
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Option<VirtioMappedCaps> {
    let mut resources = [None; 64];
    let count = crate::pci_resources_snapshot(&mut resources);
    let resources = &resources[..count];
    let mut bar_virtual = [0u64; 6];
    let mut bar_size = [0usize; 6];
    let allocator = unsafe { (&mut *ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    for cap in caps {
        if cap.length == 0 {
            continue;
        }
        let bar = usize::from(cap.bar);
        if bar >= 6 {
            return None;
        }
        if bar_virtual[bar] == 0 {
            let resource = resources.iter().flatten().find(|resource| {
                resource.address == device.address
                    && usize::from(resource.bar) == bar
                    && resource.resource_type == ResourceType::Memory
                    && resource.base != 0
                    && resource
                        .size
                        .is_some_and(|size| (4096..=256 * 1024).contains(&size))
            })?;
            let size = resource.size? as usize;
            let virtual_base = VIRTIO_WINDOW_BASE + (bar as u64) * 0x0010_0000;
            let ok = map_mmio_into_kernel(
                allocator,
                resource.base,
                virtual_base,
                size,
                memory_map,
                hhdm,
                paging,
            );
            if ok.is_err() {
                return None;
            }
            bar_virtual[bar] = virtual_base;
            bar_size[bar] = size;
        }
        let offset = cap.offset as usize;
        let length = cap.length as usize;
        if offset
            .checked_add(length)
            .is_none_or(|end| end > bar_size[bar])
        {
            return None;
        }
    }
    let base_of = |cfg_type: u8| -> Option<(u64, usize)> {
        let cap = caps.iter().find(|cap| cap.cfg_type == cfg_type)?;
        if cap.length == 0 {
            return None;
        }
        let bar = usize::from(cap.bar);
        Some((
            bar_virtual[bar] + u64::from(cap.offset),
            cap.length as usize,
        ))
    };
    let (common_base, common_size) = base_of(VIRTIO_PCI_CAP_COMMON_CFG)?;
    let (notify_base, notify_size) = base_of(VIRTIO_PCI_CAP_NOTIFY_CFG)?;
    let (isr_base, isr_size) = base_of(VIRTIO_PCI_CAP_ISR_CFG)?;
    let notify_cap = caps
        .iter()
        .find(|cap| cap.cfg_type == VIRTIO_PCI_CAP_NOTIFY_CFG)?;
    let (device_base, device_size) = base_of(VIRTIO_PCI_CAP_DEVICE_CFG).unwrap_or((common_base, 0));
    Some(VirtioMappedCaps {
        common_base,
        common_size,
        notify_base,
        notify_size,
        notify_multiplier: notify_cap.notify_multiplier,
        isr_base,
        isr_size,
        device_base,
        device_size,
    })
}

fn init_virtio_network(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> bool {
    let inventory = crate::pci_inventory_snapshot();
    let Some(device) = inventory
        .iter()
        .find(|device| device.vendor_id == 0x1af4 && matches!(device.device_id, 0x1000 | 0x1041))
    else {
        return false;
    };
    if device.class_code != 0x02 {
        return false;
    }
    let Some(caps_array) = parse_virtio_capabilities(device) else {
        unsafe {
            let state = &mut *net_state();
            state.ready = false;
            state.status_code = 2;
            state.driver = VIRTIO_DRIVER_ID;
        }
        return false;
    };
    let Some(caps) = map_virtio_caps(device, &caps_array, memory_map, hhdm, paging) else {
        unsafe {
            let state = &mut *net_state();
            state.ready = false;
            state.status_code = 2;
            state.driver = VIRTIO_DRIVER_ID;
        }
        return false;
    };
    xhci_enable_pci(device);
    const VIRTIO_FRAME_COUNT: usize = 16;
    let mut frames = [0u64; VIRTIO_FRAME_COUNT];
    for index in 0..VIRTIO_FRAME_COUNT {
        let Ok(frame) = allocate_frame() else {
            for owned in frames.iter().take(index) {
                release_frame(*owned);
            }
            return false;
        };
        frames[index] = frame;
        // Safety: each frame is owned by the VirtIO driver and covered by HHDM.
        unsafe {
            ptr::write_bytes((hhdm.offset + frame) as *mut u8, 0, PAGE_SIZE as usize);
        }
    }
    let rx_layout = SplitQueueLayout {
        descriptors: frames[0],
        available: frames[1],
        used: frames[2],
        size: VIRTIO_QUEUE_SIZE,
    };
    let tx_layout = SplitQueueLayout {
        descriptors: frames[3],
        available: frames[4],
        used: frames[5],
        size: VIRTIO_QUEUE_SIZE,
    };
    let result = (|| -> Result<(VirtioNet, LinkState), ()> {
        let mut transport = KernelVirtioTransport::from_caps(caps);
        let mut dma = HdaBusAdapter {
            mmio: KernelMmio { base: 0, size: 0 },
            hhdm: hhdm.offset,
        };
        let mut virtio = VirtioNet::new_modern();
        virtio
            .initialize_modern(&mut transport, &mut dma, rx_layout, tx_layout)
            .map_err(|_| ())?;
        for index in 0..VIRTIO_RX_BUFFERS {
            virtio
                .post_receive(
                    &mut transport,
                    &mut dma,
                    frames[6 + index],
                    VIRTIO_RX_BUFFER_BYTES,
                )
                .map_err(|_| ())?;
        }
        let link = virtio.link();
        Ok((virtio, link))
    })();
    match result {
        Ok((virtio, link)) => {
            // Safety: single-core boot path with interrupts disabled.
            unsafe {
                let state = &mut *net_state();
                state.ready = true;
                state.status_code = 0;
                state.driver = VIRTIO_DRIVER_ID;
                state.link_up = link == LinkState::Up;
                state.mtu = 1500;
                state.mac = virtio.mac().0;
                state.mmio_base = 0;
                state.mmio_size = 0;
                state.hhdm = hhdm.offset;
                state.controller = None;
                state.virtio = Some(virtio);
                state.virtio_caps = Some(caps);
                state.tx_physical = frames[14];
                state.tx_header_physical = frames[15];
                state.tx_virtual = hhdm.offset + frames[14];
                state.frames = [0; 24];
                for (slot, frame) in frames.iter().enumerate() {
                    state.frames[slot] = *frame;
                }
                state.frame_count = VIRTIO_FRAME_COUNT;
                *ptr::addr_of_mut!(NET_RX_HEAD) = 0;
                *ptr::addr_of_mut!(NET_RX_COUNT) = 0;
            }
            true
        }
        Err(()) => {
            for frame in frames {
                release_frame(frame);
            }
            // Safety: single-core boot path.
            unsafe {
                let state = &mut *net_state();
                state.ready = false;
                state.status_code = 2;
                state.driver = VIRTIO_DRIVER_ID;
            }
            false
        }
    }
}

fn init_hda(memory_map: *mut MemoryMapResponse, hhdm: HhdmSummary, paging: PagingSnapshot) -> bool {
    let inventory = crate::pci_inventory_snapshot();
    let mut resources = [None; 64];
    let resource_count = crate::pci_resources_snapshot(&mut resources);
    let Some(device) = inventory.iter().find(|device| {
        (device.vendor_id == 0x8086 && device.device_id == 0x293e)
            || (device.vendor_id == 0x8086 && device.class_code == 0x04 && device.subclass == 0x03)
    }) else {
        return false;
    };
    let Some(resource) = resources[..resource_count]
        .iter()
        .flatten()
        .find(|resource| {
            resource.address == device.address
                && resource.resource_type == ResourceType::Memory
                && resource.base != 0
                && resource
                    .size
                    .is_some_and(|size| (4096..=1024 * 1024).contains(&size))
        })
    else {
        return false;
    };
    xhci_enable_pci(device);
    let size = resource.size.unwrap_or(0) as usize;
    let allocator = unsafe { (&mut *ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    if map_mmio_into_kernel(
        allocator,
        resource.base,
        HDA_WINDOW_BASE,
        size,
        memory_map,
        hhdm,
        paging,
    )
    .is_err()
    {
        return false;
    }

    let mut bus = HdaBusAdapter {
        mmio: KernelMmio {
            base: HDA_WINDOW_BASE,
            size,
        },
        hhdm: hhdm.offset,
    };
    let controller = (|| -> Result<(HdaController, u64, u64, [u64; 10], usize), &'static str> {
        fn release_all(frames: &[u64; 10], count: usize, extra: Option<u64>) {
            for slot in frames.iter().take(count) {
                if *slot != 0 {
                    release_frame(*slot);
                }
            }
            if let Some(frame) = extra {
                release_frame(frame);
            }
        }
        let mut controller = HdaController::probe(&mut bus).map_err(|_| "probe")?;
        controller.reset(&mut bus).map_err(|_| "reset")?;
        let first = allocate_frame().map_err(|_| "frame allocation")?;
        let bdl = match allocate_frame() {
            Ok(frame) => frame,
            Err(()) => {
                release_frame(first);
                return Err("frame allocation");
            }
        };
        let mut frames = [0u64; 10];
        frames[0] = first;
        frames[1] = bdl;
        // Clear CORB/RIRB and BDL pages.
        unsafe {
            ptr::write_bytes((hhdm.offset + first) as *mut u8, 0, 4096);
            ptr::write_bytes((hhdm.offset + bdl) as *mut u8, 0, 4096);
        }
        let mut previous = 0u64;
        for index in 0..8usize {
            let frame = match allocate_frame() {
                Ok(frame) => frame,
                Err(()) => {
                    release_all(&frames, 2 + index, None);
                    return Err("frame allocation");
                }
            };
            if index > 0 && frame != previous.wrapping_add(4096) {
                release_all(&frames, 2 + index, Some(frame));
                return Err("non-contiguous PCM buffer");
            }
            frames[2 + index] = frame;
            unsafe {
                ptr::write_bytes((hhdm.offset + frame) as *mut u8, 0, 4096);
            }
            previous = frame;
        }
        let buffer_physical = frames[2];
        let setup = (|| -> Result<(), &'static str> {
            controller
                .setup_command_rings(
                    &mut bus,
                    HdaCorBMemory {
                        corb: first,
                        rirb: first + 1024,
                    },
                )
                .map_err(|_| "command rings")?;
            let topology = controller
                .enumerate_codec(&mut bus, 0)
                .map_err(|_| "codec enumeration")?;
            controller
                .configure_output_path(&mut bus, &topology, 1, 0)
                .map_err(|_| "output path")?;
            controller
                .program_output_stream(&mut bus, 0, 1, buffer_physical, HDA_PCM_RING_BYTES, bdl)
                .map_err(|_| "output stream")?;
            controller
                .start_stream(&mut bus)
                .map_err(|_| "stream start")?;
            Ok(())
        })();
        if let Err(stage) = setup {
            release_all(&frames, 10, None);
            return Err(stage);
        }
        Ok((controller, buffer_physical, bdl, frames, 8 + 2))
    })();

    match controller {
        Ok((controller, buffer_physical, bdl, frames, frame_count)) => {
            // Safety: single-core boot path with interrupts disabled.
            unsafe {
                *hda_state() = HdaState {
                    ready: true,
                    status_code: HDA_STATUS_READY,
                    mmio_base: HDA_WINDOW_BASE,
                    mmio_size: size,
                    hhdm: hhdm.offset,
                    controller: Some(controller),
                    buffer_physical,
                    buffer_virtual: hhdm.offset + buffer_physical,
                    bdl_physical: bdl,
                    ring_bytes: HDA_PCM_RING_BYTES as u32,
                    write_offset: 0,
                    written_total: 0,
                    consumed_total: 0,
                    last_lpib: 0,
                    frames,
                    frame_count,
                };
            }
            true
        }
        Err(stage) => {
            unsafe {
                crate::serial::write_string("[HW] Audio init failed: ");
                crate::serial::write_line(stage);
            }
            // Safety: single-core boot path.
            unsafe {
                let state = &mut *hda_state();
                state.ready = false;
                state.status_code = HDA_STATUS_INIT_FAILED;
                let _ = state;
            }
            false
        }
    }
}

fn init_network(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> bool {
    if init_virtio_network(memory_map, hhdm, paging) {
        return true;
    }
    init_e1000e_network(memory_map, hhdm, paging)
}

fn init_e1000e_network(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> bool {
    let inventory = crate::pci_inventory_snapshot();
    let mut resources = [None; 64];
    let resource_count = crate::pci_resources_snapshot(&mut resources);
    let Some(device) = inventory.iter().find(|device| {
        device.vendor_id == 0x8086 && device.device_id == 0x10d3 && device.class_code == 0x02
    }) else {
        return false;
    };
    let Some(resource) = resources[..resource_count]
        .iter()
        .flatten()
        .find(|resource| {
            resource.address == device.address
                && resource.resource_type == ResourceType::Memory
                && resource.bar == 0
                && resource.base != 0
                && resource
                    .size
                    .is_some_and(|size| (4096..=1024 * 1024).contains(&size))
        })
    else {
        return false;
    };
    xhci_enable_pci(device);
    let size = resource.size.unwrap_or(0) as usize;
    let allocator = unsafe { (&mut *ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    if map_mmio_into_kernel(
        allocator,
        resource.base,
        NET_WINDOW_BASE,
        size,
        memory_map,
        hhdm,
        paging,
    )
    .is_err()
    {
        return false;
    }
    let mut bus = HdaBusAdapter {
        mmio: KernelMmio {
            base: NET_WINDOW_BASE,
            size,
        },
        hhdm: hhdm.offset,
    };
    let mut frames = [0u64; 11];
    for (allocated, slot) in frames.iter_mut().enumerate() {
        let Ok(frame) = allocate_frame() else {
            for owned in frames.iter().take(allocated) {
                release_frame(*owned);
            }
            return false;
        };
        *slot = frame;
        unsafe {
            ptr::write_bytes((hhdm.offset + frame) as *mut u8, 0, 4096);
        }
    }
    let rx_ring = frames[0];
    let tx_ring = frames[1];
    let mut rx_buffers = [0u64; 8];
    for (index, slot) in rx_buffers.iter_mut().enumerate() {
        *slot = frames[2 + index];
    }
    let tx_buffer = frames[10];
    let result = (|| -> Result<E1000e, ()> {
        let mut controller = E1000e::probe(&mut bus).map_err(|_| ())?;
        controller
            .initialize(&mut bus, rx_ring, 8, &rx_buffers, tx_ring, 8)
            .map_err(|_| ())?;
        Ok(controller)
    })();
    match result {
        Ok(controller) => {
            // Safety: single-core boot path with interrupts disabled.
            unsafe {
                let state = &mut *net_state();
                state.ready = true;
                state.status_code = 0;
                state.driver = E1000E_DRIVER_ID;
                state.link_up = controller.link() == LinkState::Up;
                state.mtu = 1500;
                state.mac = controller.mac().0;
                state.mmio_base = NET_WINDOW_BASE;
                state.mmio_size = size;
                state.hhdm = hhdm.offset;
                state.controller = Some(controller);
                state.virtio = None;
                state.virtio_caps = None;
                state.tx_physical = tx_buffer;
                state.tx_header_physical = 0;
                state.tx_virtual = hhdm.offset + tx_buffer;
                state.frames = [0; 24];
                for (slot, frame) in frames.iter().enumerate() {
                    state.frames[slot] = *frame;
                }
                state.frame_count = frames.len();
                *ptr::addr_of_mut!(NET_RX_HEAD) = 0;
                *ptr::addr_of_mut!(NET_RX_COUNT) = 0;
            }
            true
        }
        Err(()) => {
            for frame in frames {
                release_frame(frame);
            }
            // Safety: single-core boot path.
            unsafe {
                let state = &mut *net_state();
                state.ready = false;
                state.status_code = 2;
                state.driver = E1000E_DRIVER_ID;
            }
            false
        }
    }
}

/// Initializes supported non-boot-critical devices fail-soft.
///
/// Any missing, invalid or failing device leaves the normal boot path intact.
pub fn initialize(memory_map: *mut MemoryMapResponse, hhdm: HhdmSummary, paging: PagingSnapshot) {
    let hda = init_hda(memory_map, hhdm, paging);
    let net = init_network(memory_map, hhdm, paging);
    let usb = init_xhci(memory_map, hhdm, paging);
    unsafe {
        if hda {
            crate::serial::write_line("[HW] Audio device bound (Intel HDA).");
        }
        if net {
            crate::serial::write_line("[HW] Network device bound.");
        }
        let _ = usb;
    }
}

/// Grants the kernel audio device capability to the trusted audio service.
#[allow(dead_code)]
pub fn grant_audio_device(pid: u64) -> Result<(), ()> {
    capability::install(
        pid,
        ObjectType::AudioDevice,
        AUDIO_DEVICE_ID,
        Rights::AUDIO_CONTROL,
    )
    .map(|_| ())
    .map_err(|_| ())
}

/// Grants the kernel network device capability to the trusted network service.
#[allow(dead_code)]
pub fn grant_network_device(pid: u64) -> Result<(), ()> {
    capability::install(
        pid,
        ObjectType::NetworkDevice,
        NETWORK_DEVICE_ID,
        Rights::NETWORK_CONTROL,
    )
    .map(|_| ())
    .map_err(|_| ())
}

fn require_device(
    pid: u64,
    handle: u64,
    object_type: ObjectType,
    rights: Rights,
    id: u32,
) -> Result<(), i32> {
    let capability = capability::require(pid, Handle::from_raw(handle), object_type, rights)
        .map_err(capability::error_status)?;
    if capability.object_id != id {
        return Err(STATUS_STATE);
    }
    Ok(())
}

/// Handles `SYS_AUDIO_INFO`.
pub fn syscall_audio_info(pid: u64, req: &AudioInfoRequest, resp_ptr: u64) -> u64 {
    let mut response = AudioInfoResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        ready: 0,
        status_code: HDA_STATUS_NONE,
        sample_rate: 48_000,
        channels: 2,
        max_chunk_bytes: MAX_AUDIO_CHUNK_BYTES as u32,
        queued_bytes: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        require_device(
            pid,
            req.device_handle,
            ObjectType::AudioDevice,
            Rights::AUDIO_CONTROL,
            AUDIO_DEVICE_ID,
        )?;
        // Safety: single-core syscall path with interrupts disabled.
        let state = unsafe { &*hda_state() };
        response.ready = u32::from(state.ready);
        response.status_code = state.status_code;
        response.queued_bytes = state
            .written_total
            .saturating_sub(state.consumed_total)
            .min(u64::from(state.ring_bytes)) as u32;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_AUDIO_WRITE`.
pub fn syscall_audio_write(pid: u64, req: &AudioWriteRequest, resp_ptr: u64) -> u64 {
    let mut response = AudioWriteResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        bytes_accepted: 0,
        reserved: 0,
    };
    static mut AUDIO_SCRATCH: [u8; MAX_AUDIO_CHUNK_BYTES] = [0; MAX_AUDIO_CHUNK_BYTES];
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        require_device(
            pid,
            req.device_handle,
            ObjectType::AudioDevice,
            Rights::AUDIO_CONTROL,
            AUDIO_DEVICE_ID,
        )?;
        if req.data_len == 0 || req.data_len as usize > MAX_AUDIO_CHUNK_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        if space
            .validate_user_range(req.data_ptr, u64::from(req.data_len), false)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }
        // Safety: single-core syscall path and a bounded static scratch buffer.
        let scratch = unsafe { &mut *ptr::addr_of_mut!(AUDIO_SCRATCH) };
        let data = &mut scratch[..req.data_len as usize];
        space
            .copy_from_user(req.data_ptr, data)
            .map_err(|_| STATUS_FAULT)?;

        // Safety: single-core syscall path with interrupts disabled.
        let state = unsafe { &mut *hda_state() };
        if !state.ready {
            return Err(STATUS_NO_DEVICE);
        }
        let controller = state.controller.as_mut().ok_or(STATUS_STATE)?;
        let mut bus = HdaBusAdapter {
            mmio: KernelMmio {
                base: state.mmio_base,
                size: state.mmio_size,
            },
            hhdm: state.hhdm,
        };
        let ring_bytes = state.ring_bytes;
        if ring_bytes == 0 {
            return Err(STATUS_STATE);
        }
        let lpib = controller.position_bytes(&mut bus).map_err(|_| STATUS_IO)? % ring_bytes;
        let last = state.last_lpib % ring_bytes;
        let delta = if lpib >= last {
            lpib - last
        } else {
            ring_bytes - last + lpib
        };
        state.consumed_total = state.consumed_total.saturating_add(u64::from(delta));
        if state.consumed_total > state.written_total {
            state.consumed_total = state.written_total;
        }
        state.last_lpib = lpib;
        let in_flight = state.written_total.saturating_sub(state.consumed_total);
        let free = u64::from(ring_bytes).saturating_sub(in_flight) as usize;
        if free == 0 {
            return Ok(());
        }
        let to_end = (ring_bytes - state.write_offset) as usize;
        let accepted = data.len().min(free).min(to_end).min(MAX_AUDIO_CHUNK_BYTES);
        if accepted == 0 {
            return Ok(());
        }
        let destination = state.buffer_virtual + u64::from(state.write_offset);
        // Safety: destination is inside the owned contiguous PCM DMA ring.
        unsafe {
            ptr::copy_nonoverlapping(data.as_ptr(), destination as *mut u8, accepted);
            core::arch::asm!("mfence", options(nostack, preserves_flags));
        }
        state.write_offset = (state.write_offset + accepted as u32) % ring_bytes;
        state.written_total = state.written_total.saturating_add(accepted as u64);
        response.bytes_accepted = accepted as u32;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_NET_INFO`.
pub fn syscall_net_info(pid: u64, req: &NetInfoRequest, resp_ptr: u64) -> u64 {
    let mut response = NetInfoResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        ready: 0,
        link_up: 0,
        driver: 0,
        mtu: 1500,
        mac: [0; 6],
        reserved: 0,
        rx_frames: 0,
        tx_frames: 0,
        dropped_rx: 0,
        dropped_tx: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        require_device(
            pid,
            req.device_handle,
            ObjectType::NetworkDevice,
            Rights::NETWORK_CONTROL,
            NETWORK_DEVICE_ID,
        )?;
        // Safety: single-core syscall path.
        let state = unsafe { &mut *net_state() };
        let caps = state.virtio_caps;
        if let Some(virtio) = state.virtio.as_mut() {
            if let Some(caps) = caps {
                let mut transport = KernelVirtioTransport::from_caps(caps);
                state.link_up = virtio.refresh_link(&mut transport) == LinkState::Up;
            }
        } else if let Some(controller) = state.controller.as_mut() {
            let mut bus = HdaBusAdapter {
                mmio: KernelMmio {
                    base: state.mmio_base,
                    size: state.mmio_size,
                },
                hhdm: state.hhdm,
            };
            state.link_up = controller.refresh_link(&mut bus) == LinkState::Up;
        }
        response.ready = u32::from(state.ready);
        response.link_up = u32::from(state.link_up);
        response.driver = state.driver;
        response.mtu = state.mtu;
        response.mac = state.mac;
        response.rx_frames = state.rx_frames;
        response.tx_frames = state.tx_frames;
        response.dropped_rx = state.dropped_rx;
        response.dropped_tx = state.dropped_tx;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

fn poll_virtio_rx(state: &mut NetState) {
    let Some(caps) = state.virtio_caps else {
        return;
    };
    let Some(mut virtio) = state.virtio.take() else {
        return;
    };
    let mut transport = KernelVirtioTransport::from_caps(caps);
    let mut dma = HdaBusAdapter {
        mmio: KernelMmio { base: 0, size: 0 },
        hhdm: state.hhdm,
    };
    let _ = virtio.reap_transmit(&mut dma);
    for _ in 0..8 {
        let frame = match virtio.poll_receive(&mut dma) {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(_) => {
                state.dropped_rx = state.dropped_rx.saturating_add(1);
                continue;
            }
        };
        let length = frame.frame_length;
        let mut delivered = false;
        if (14..=MAX_NET_FRAME_BYTES).contains(&length) {
            // Safety: single-core syscall path with interrupts disabled.
            let (head, count) =
                unsafe { (*ptr::addr_of!(NET_RX_HEAD), *ptr::addr_of!(NET_RX_COUNT)) };
            if count < NET_RX_QUEUE_SLOTS
                && let Some(source) = state
                    .hhdm
                    .checked_add(frame.buffer_address)
                    .and_then(|base| base.checked_add(frame.frame_offset as u64))
            {
                let slot = (head + count) % NET_RX_QUEUE_SLOTS;
                // Safety: the HHDM covers the received DMA frame and the
                // static queue slot has NET_RX_QUEUE_SLOTS exclusive owners.
                unsafe {
                    let destination = &mut (*ptr::addr_of_mut!(NET_RX_QUEUE))[slot];
                    ptr::copy_nonoverlapping(source as *const u8, destination.as_mut_ptr(), length);
                    (*ptr::addr_of_mut!(NET_RX_LENGTHS))[slot] = length as u16;
                    *ptr::addr_of_mut!(NET_RX_COUNT) = count + 1;
                }
                state.rx_frames = state.rx_frames.saturating_add(1);
                delivered = true;
            }
        }
        if !delivered {
            state.dropped_rx = state.dropped_rx.saturating_add(1);
        }
        let _ = virtio.post_receive(
            &mut transport,
            &mut dma,
            frame.buffer_address,
            VIRTIO_RX_BUFFER_BYTES,
        );
    }
    state.virtio = Some(virtio);
}

fn poll_network_rx(state: &mut NetState) {
    if state.virtio.is_some() {
        poll_virtio_rx(state);
        return;
    }
    let Some(controller) = state.controller.as_mut() else {
        return;
    };
    let mut bus = HdaBusAdapter {
        mmio: KernelMmio {
            base: state.mmio_base,
            size: state.mmio_size,
        },
        hhdm: state.hhdm,
    };
    let _ = controller.reap_transmit(&mut bus);
    for _ in 0..8 {
        let frame = match controller.receive(&mut bus) {
            Ok(Some(frame)) => frame,
            Ok(None) => break,
            Err(_) => {
                state.dropped_rx = state.dropped_rx.saturating_add(1);
                continue;
            }
        };
        let length = usize::from(frame.length);
        if !(14..=MAX_NET_FRAME_BYTES).contains(&length) {
            state.dropped_rx = state.dropped_rx.saturating_add(1);
            continue;
        }
        // Safety: single-core syscall path with interrupts disabled.
        let (head, count) = unsafe { (*ptr::addr_of!(NET_RX_HEAD), *ptr::addr_of!(NET_RX_COUNT)) };
        if count >= NET_RX_QUEUE_SLOTS {
            state.dropped_rx = state.dropped_rx.saturating_add(1);
            continue;
        }
        let slot = (head + count) % NET_RX_QUEUE_SLOTS;
        let Some(source) = state.hhdm.checked_add(frame.buffer_address) else {
            state.dropped_rx = state.dropped_rx.saturating_add(1);
            continue;
        };
        // Safety: the HHDM covers the allocated receive frame and the static
        // queue slot has NET_RX_QUEUE_SLOTS exclusive owners.
        unsafe {
            let destination = &mut (*ptr::addr_of_mut!(NET_RX_QUEUE))[slot];
            ptr::copy_nonoverlapping(source as *const u8, destination.as_mut_ptr(), length);
            (*ptr::addr_of_mut!(NET_RX_LENGTHS))[slot] = frame.length;
            *ptr::addr_of_mut!(NET_RX_COUNT) = count + 1;
        }
        state.rx_frames = state.rx_frames.saturating_add(1);
    }
}

/// Handles `SYS_NET_TX`.
pub fn syscall_net_tx(pid: u64, req: &NetTxRequest, resp_ptr: u64) -> u64 {
    let mut response = NetTxResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        queued: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        require_device(
            pid,
            req.device_handle,
            ObjectType::NetworkDevice,
            Rights::NETWORK_CONTROL,
            NETWORK_DEVICE_ID,
        )?;
        if req.reserved != 0 || req.frame_len < 14 || req.frame_len as usize > MAX_NET_FRAME_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        if space
            .validate_user_range(req.frame_ptr, u64::from(req.frame_len), false)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }
        // Safety: single-core syscall path.
        let state = unsafe { &mut *net_state() };
        if !state.ready || state.tx_physical == 0 {
            return Err(STATUS_NO_DEVICE);
        }
        let length = req.frame_len as usize;
        if length > 1518 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        // Safety: tx_virtual points at the owned 4 KiB DMA transmit frame.
        let destination =
            unsafe { core::slice::from_raw_parts_mut(state.tx_virtual as *mut u8, length) };
        space
            .copy_from_user(req.frame_ptr, destination)
            .map_err(|_| STATUS_FAULT)?;
        if state.virtio.is_some() {
            if length > 1514 {
                return Err(STATUS_INVALID_ARGUMENT);
            }
            let Some(caps) = state.virtio_caps else {
                return Err(STATUS_STATE);
            };
            let Some(mut virtio) = state.virtio.take() else {
                return Err(STATUS_STATE);
            };
            let mut transport = KernelVirtioTransport::from_caps(caps);
            let mut dma = HdaBusAdapter {
                mmio: KernelMmio { base: 0, size: 0 },
                hhdm: state.hhdm,
            };
            let _ = virtio.reap_transmit(&mut dma);
            let outcome = virtio.transmit_chain(
                &mut transport,
                &mut dma,
                state.tx_header_physical,
                12,
                state.tx_physical,
                length,
            );
            state.virtio = Some(virtio);
            match outcome {
                Ok(_) => {
                    response.queued = 1;
                    state.tx_frames = state.tx_frames.saturating_add(1);
                    return Ok(());
                }
                Err(nova_drivers::net::NetError::RingFull) => {
                    state.dropped_tx = state.dropped_tx.saturating_add(1);
                    return Err(STATUS_BUSY);
                }
                Err(_) => {
                    state.dropped_tx = state.dropped_tx.saturating_add(1);
                    return Err(STATUS_STATE);
                }
            }
        }
        let Some(controller) = state.controller.as_mut() else {
            return Err(STATUS_STATE);
        };
        let mut bus = HdaBusAdapter {
            mmio: KernelMmio {
                base: state.mmio_base,
                size: state.mmio_size,
            },
            hhdm: state.hhdm,
        };
        let _ = controller.reap_transmit(&mut bus);
        match controller.transmit(&mut bus, state.tx_physical, length) {
            Ok(()) => {
                response.queued = 1;
                state.tx_frames = state.tx_frames.saturating_add(1);
                Ok(())
            }
            Err(nova_drivers::net::NetError::RingFull) => {
                state.dropped_tx = state.dropped_tx.saturating_add(1);
                Err(STATUS_BUSY)
            }
            Err(_) => {
                state.dropped_tx = state.dropped_tx.saturating_add(1);
                Err(STATUS_STATE)
            }
        }
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_NET_RX`.
pub fn syscall_net_rx(pid: u64, req: &NetRxRequest, resp_ptr: u64) -> u64 {
    let mut response = NetRxResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_END_OF_FILE),
        frame_len: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        require_device(
            pid,
            req.device_handle,
            ObjectType::NetworkDevice,
            Rights::NETWORK_CONTROL,
            NETWORK_DEVICE_ID,
        )?;
        if req.capacity < 14 || req.capacity as usize > MAX_NET_FRAME_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        // Safety: single-core syscall path.
        let state = unsafe { &mut *net_state() };
        if !state.ready {
            return Err(STATUS_NO_DEVICE);
        }
        poll_network_rx(state);
        // Safety: single-core syscall path.
        let count = unsafe { *ptr::addr_of!(NET_RX_COUNT) };
        if count == 0 {
            return Err(STATUS_END_OF_FILE);
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        // Safety: single-core syscall path.
        let (head, slot, length) = unsafe {
            let head = *ptr::addr_of!(NET_RX_HEAD);
            (
                head,
                head % NET_RX_QUEUE_SLOTS,
                (*ptr::addr_of!(NET_RX_LENGTHS))[head % NET_RX_QUEUE_SLOTS],
            )
        };
        if usize::from(length) > req.capacity as usize {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        if space
            .validate_user_range(req.buffer_ptr, u64::from(length), true)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }
        // Safety: the static queue slot is live and only this syscall pops it.
        unsafe {
            let frame = &(*ptr::addr_of!(NET_RX_QUEUE))[slot];
            space
                .copy_to_user(req.buffer_ptr, &frame[..usize::from(length)])
                .map_err(|_| STATUS_FAULT)?;
            *ptr::addr_of_mut!(NET_RX_HEAD) = (head + 1) % NET_RX_QUEUE_SLOTS;
            *ptr::addr_of_mut!(NET_RX_COUNT) = count - 1;
        }
        response.frame_len = u32::from(length);
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Maps a PCI function to its `SYS_DEVICE_LIST` `(state, driver_id)` pair.
///
/// Driver identifiers match the built-in catalog in
/// `crates/device-manager/src/catalog.rs`; a device never reports a driver
/// that has no implementation. AHCI, NVMe and other mass-storage controllers
/// are reported as unsupported instead of being attributed to the ATA PIO
/// driver, which only serves legacy-compatible IDE controllers.
fn driver_state_for(device: &PciDevice) -> (u32, u32) {
    if device.class_code == 0x01 {
        // Only a legacy-compatible IDE controller (subclass 0x01, primary
        // channel not in native mode) is served by the built-in ATA PIO
        // driver through the legacy primary-channel port range.
        if device.subclass == 0x01 && device.programming_interface & 0x01 == 0 {
            return (DEVICE_STATE_READY, ATA_PIO_DRIVER_ID);
        }
        return (DEVICE_STATE_UNSUPPORTED, 0);
    }
    if device.vendor_id == 0x8086 && device.device_id == 0x293e {
        // Safety: single-core syscall path.
        let ready = unsafe { (*hda_state()).ready };
        return (
            if ready {
                DEVICE_STATE_READY
            } else {
                DEVICE_STATE_FAILED
            },
            HDA_DRIVER_ID,
        );
    }
    if device.vendor_id == 0x8086 && device.device_id == 0x10d3 {
        // Safety: single-core syscall path.
        let ready = unsafe { (*net_state()).ready };
        return (
            if ready {
                DEVICE_STATE_READY
            } else {
                DEVICE_STATE_FAILED
            },
            E1000E_DRIVER_ID,
        );
    }
    if device.vendor_id == 0x1af4 && matches!(device.device_id, 0x1000 | 0x1041) {
        // Safety: single-core syscall path.
        let state = unsafe { &*net_state() };
        if state.driver == VIRTIO_DRIVER_ID {
            return (
                if state.ready {
                    DEVICE_STATE_READY
                } else {
                    DEVICE_STATE_FAILED
                },
                VIRTIO_DRIVER_ID,
            );
        }
        return (DEVICE_STATE_FAILED, VIRTIO_DRIVER_ID);
    }
    if device.class_code == 0x0c && device.subclass == 0x03 {
        if device.programming_interface == 0x30 {
            // Safety: single-core syscall path.
            let state = unsafe { &*xhci_state() };
            if state.bound {
                return (
                    if state.ready {
                        DEVICE_STATE_READY
                    } else {
                        DEVICE_STATE_FAILED
                    },
                    XHCI_DRIVER_ID,
                );
            }
            return (DEVICE_STATE_FAILED, XHCI_DRIVER_ID);
        }
        // EHCI/UHCI/OHCI controllers have no validated driver.
        return (DEVICE_STATE_UNSUPPORTED, 0);
    }
    if matches!(device.class_code, 0x02 | 0x03 | 0x0d | 0x0e) {
        return (DEVICE_STATE_UNSUPPORTED, 0);
    }
    (DEVICE_STATE_DETECTED, 0)
}

/// Handles `SYS_DEVICE_LIST`.
pub fn syscall_device_list(pid: u64, req: &DeviceListRequest, resp_ptr: u64) -> u64 {
    let mut response = DeviceListResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        count: 0,
        reserved: 0,
        devices: [DeviceRecord {
            kind: 0,
            bus: 0,
            vendor: 0,
            device: 0,
            class_code: 0,
            state: 0,
            driver_id: 0,
            reserved: 0,
        }; MAX_DEVICE_RECORDS],
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        let inventory = crate::pci_inventory_snapshot();
        let mut count = 0usize;
        for device in inventory.iter().take(MAX_DEVICE_RECORDS) {
            let (state, driver_id) = driver_state_for(device);
            response.devices[count] = DeviceRecord {
                kind: 0,
                bus: u32::from(device.address.bus),
                vendor: u32::from(device.vendor_id),
                device: u32::from(device.device_id),
                class_code: (u32::from(device.class_code) << 16)
                    | (u32::from(device.subclass) << 8)
                    | u32::from(device.programming_interface),
                state,
                driver_id,
                reserved: 0,
            };
            count += 1;
        }
        response.count = count as u32;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_WAIT_TRY`.
pub fn syscall_wait_try(pid: u64, req: &WaitTryRequest, resp_ptr: u64) -> u64 {
    let mut response = WaitTryResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        state: 2,
        reserved: 0,
        exit_code: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        if req.pid == 0 || req.pid == pid {
            return Ok(());
        }
        match crate::process::wait_status(pid, req.pid) {
            Ok(Some(exit_code)) => {
                if crate::user_sched::reap_finished_child(req.pid) {
                    response.state = 1;
                    response.exit_code = exit_code;
                } else {
                    return Err(STATUS_IO);
                }
            }
            Ok(None) => response.state = 0,
            Err(_) => response.state = 2,
        }
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

fn asset_bytes(asset_id: u32) -> Option<&'static [u8]> {
    match asset_id {
        ASSET_ID_STARTUP_CHIME => Some(STARTUP_CHIME),
        _ => None,
    }
}

/// Handles `SYS_ASSET_INFO`.
pub fn syscall_asset_info(pid: u64, req: &AssetInfoRequest, resp_ptr: u64) -> u64 {
    let mut response = AssetInfoResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        size: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        if req.reserved != 0 {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let bytes = asset_bytes(req.asset_id).ok_or(STATUS_NOT_FOUND)?;
        response.size = bytes.len() as u32;
        Ok(())
    })();
    let _ = STATUS_PERMISSION;
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

/// Handles `SYS_ASSET_READ`.
pub fn syscall_asset_read(pid: u64, req: &AssetReadRequest, resp_ptr: u64) -> u64 {
    let mut response = AssetReadResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        bytes_read: 0,
        reserved: 0,
    };
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        if req.reserved != 0 || req.length == 0 || req.length as usize > MAX_ASSET_READ_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let bytes = asset_bytes(req.asset_id).ok_or(STATUS_NOT_FOUND)?;
        let start = req.offset as usize;
        let end = start
            .checked_add(req.length as usize)
            .ok_or(STATUS_INVALID_ARGUMENT)?;
        if end > bytes.len() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        space
            .copy_to_user(req.buffer_ptr, &bytes[start..end])
            .map_err(|_| STATUS_FAULT)?;
        response.bytes_read = req.length;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}

#[inline]
fn rdseed_step() -> Option<u64> {
    let value: u64;
    let success: u8;
    // Safety: RDSEED availability is checked via CPUID before this is called.
    unsafe {
        core::arch::asm!(
            "rdseed {value}",
            "setc {success}",
            value = out(reg) value,
            success = out(reg_byte) success,
            options(nomem, nostack),
        );
    }
    (success != 0).then_some(value)
}

#[inline]
fn rdrand_step() -> Option<u64> {
    let value: u64;
    let success: u8;
    // Safety: RDRAND availability is checked via CPUID before this is called.
    unsafe {
        core::arch::asm!(
            "rdrand {value}",
            "setc {success}",
            value = out(reg) value,
            success = out(reg_byte) success,
            options(nomem, nostack),
        );
    }
    (success != 0).then_some(value)
}

/// Handles `SYS_RANDOM`. Fails closed when no hardware random source exists.
pub fn syscall_random(pid: u64, req: &RandomRequest, resp_ptr: u64) -> u64 {
    let mut response = RandomResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        bytes_written: 0,
        reserved: 0,
        source: 0,
        reserved2: 0,
    };
    static mut RANDOM_SCRATCH: [u8; MAX_RANDOM_BYTES] = [0; MAX_RANDOM_BYTES];
    let status = (|| -> Result<(), i32> {
        check_header(&req.header)?;
        if req.reserved != 0 || req.length == 0 || req.length as usize > MAX_RANDOM_BYTES {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let leaf1 = core::arch::x86_64::__cpuid_count(1, 0);
        let leaf7 = core::arch::x86_64::__cpuid_count(7, 0);
        let has_rdrand = leaf1.ecx & (1 << 30) != 0;
        let has_rdseed = leaf7.ebx & (1 << 18) != 0;
        if !has_rdrand && !has_rdseed {
            return Err(STATUS_NOT_SUPPORTED);
        }
        // Safety: static buffer with one syscall-path owner.
        let scratch = unsafe { &mut *ptr::addr_of_mut!(RANDOM_SCRATCH) };
        let mut generated = 0usize;
        while generated < req.length as usize {
            let mut value = None;
            for _ in 0..32 {
                value = if has_rdseed {
                    rdseed_step()
                } else {
                    rdrand_step()
                };
                if value.is_some() {
                    break;
                }
            }
            let Some(mut value) = value else {
                return Err(STATUS_NOT_SUPPORTED);
            };
            let remaining = req.length as usize - generated;
            let take = remaining.min(8);
            let bytes = value.to_le_bytes();
            scratch[generated..generated + take].copy_from_slice(&bytes[..take]);
            generated += take;
            value = 0;
            let _ = value;
        }
        let Some(space) = crate::process::space(pid) else {
            return Err(STATUS_STATE);
        };
        if space
            .validate_user_range(req.buffer_ptr, u64::from(req.length), true)
            .is_err()
        {
            return Err(STATUS_FAULT);
        }
        space
            .copy_to_user(req.buffer_ptr, &scratch[..req.length as usize])
            .map_err(|_| STATUS_FAULT)?;
        response.bytes_written = req.length;
        response.source = 1;
        Ok(())
    })();
    response.header = nova_syscall::ResponseHeader::new(match status {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    });
    write_response(pid, resp_ptr, &response)
}
