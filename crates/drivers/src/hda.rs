//! Portable Intel High Definition Audio controller primitives.
//!
//! The module implements the real HDA general, CORB/RIRB, stream-descriptor
//! and buffer-descriptor-list register layout over a combined [`HdaBus`]
//! trait (MMIO register access plus DMA memory). It performs controller reset,
//! command/response transport, codec widget enumeration, 48 kHz 16-bit stereo
//! output stream setup and bounded error handling.
//!
//! It does not map PCI BARs, allocate IRQ lines, or run in ring 3. Host tests
//! simulate controller registers, CORB/RIRB DMA and a small codec; they are not
//! QEMU playback or physical-hardware evidence.

use crate::dma_access::{DmaMemory, MmioAccess};

/// HDA general register offsets relative to the controller MMIO BAR.
pub const GCAP: usize = 0x00;
pub const VMIN: usize = 0x02;
pub const VMAJ: usize = 0x03;
pub const OUTPAY: usize = 0x04;
pub const INPAY: usize = 0x06;
pub const GCTL: usize = 0x08;
pub const WAKEEN: usize = 0x0C;
pub const STATESTS: usize = 0x0E;
pub const GSTS: usize = 0x10;
pub const OUTSTRMPAY: usize = 0x18;
pub const INSTRMPAY: usize = 0x1A;
pub const INTCTL: usize = 0x20;
pub const INTSTS: usize = 0x24;
pub const WALLCLK: usize = 0x30;

/// CORB/RIRB register offsets.
pub const CORBLBASE: usize = 0x40;
pub const CORBUBASE: usize = 0x44;
pub const CORBWP: usize = 0x48;
pub const CORBRP: usize = 0x4A;
pub const CORBCTL: usize = 0x4C;
pub const CORBSTS: usize = 0x4D;
pub const CORBSIZE: usize = 0x4E;
pub const RIRBLBASE: usize = 0x50;
pub const RIRBUBASE: usize = 0x54;
pub const RIRBWP: usize = 0x58;
pub const RINTCNT: usize = 0x5A;
pub const RIRBCTL: usize = 0x5C;
pub const RIRBSTS: usize = 0x5D;
pub const RIRBSIZE: usize = 0x5E;

/// Stream descriptor base and register offsets.
pub const STREAM_BASE: usize = 0x80;
pub const STREAM_STRIDE: usize = 0x20;
pub const SD_CTL: usize = 0x00;
pub const SD_STS: usize = 0x03;
pub const SD_LPIB: usize = 0x04;
pub const SD_CBL: usize = 0x08;
pub const SD_LVI: usize = 0x0C;
pub const SD_FIFOW: usize = 0x0E;
pub const SD_FIFOSIZE: usize = 0x10;
pub const SD_FORMAT: usize = 0x12;
pub const SD_BDLPL: usize = 0x18;
pub const SD_BDLPU: usize = 0x1C;

// GCAP fields.
pub const GCAP_64OK: u32 = 1 << 0;
pub const GCAP_BSS_SHIFT: u32 = 3;
pub const GCAP_BSS_MASK: u32 = 0x1f;
pub const GCAP_ISS_SHIFT: u32 = 8;
pub const GCAP_ISS_MASK: u32 = 0x0f;
pub const GCAP_OSS_SHIFT: u32 = 12;
pub const GCAP_OSS_MASK: u32 = 0x0f;

// GCTL fields.
pub const GCTL_RESET: u32 = 1 << 0;
pub const GCTL_FLUSH: u32 = 1 << 1;
pub const GCTL_UNSOL: u32 = 1 << 8;

// CORB/RIRB fields.
pub const CORBRP_RST: u32 = 1 << 15;
pub const CORBCTL_RUN: u32 = 1 << 1;
pub const CORB_ENTRIES: usize = 256;
pub const RIRB_ENTRIES: usize = 256;
pub const CORB_BYTES: usize = CORB_ENTRIES * 4;
pub const RIRB_BYTES: usize = RIRB_ENTRIES * 8;
pub const CORB_SIZE_256: u32 = 0x02;
pub const RIRBWP_RST: u32 = 1 << 15;
pub const RBCTL_IRQ_EN: u32 = 1 << 0;
pub const RBCTL_DMA_EN: u32 = 1 << 1;
pub const RBSTS_IRQ: u32 = 1 << 0;
pub const RBSTS_OVERRUN: u32 = 1 << 2;

// Stream descriptor control bits.
pub const SD_CTL_STREAM_RESET: u32 = 1 << 0;
pub const SD_CTL_RUN: u32 = 1 << 1;
pub const SD_CTL_DIR: u32 = 1 << 19;
pub const SD_CTL_STREAM_TAG_SHIFT: u32 = 20;
pub const SD_CTL_STREAM_TAG_MASK: u32 = 0x0f << SD_CTL_STREAM_TAG_SHIFT;
pub const SD_CTL_ERROR_BITS: u32 = 0x10 | 0x08 | 0x04;
pub const SD_STS_FIFO_READY: u32 = 0x20;
pub const SD_STS_DESC_ERR: u32 = 0x10;
pub const SD_STS_FIFO_ERR: u32 = 0x08;
pub const SD_STS_COMPLETE: u32 = 0x04;

// INTCTL / INTSTS bits.
pub const INTCTL_GLOBAL_EN: u32 = 1 << 31;
pub const INTCTL_CTRL_EN: u32 = 1 << 30;
pub const INTSTS_GIS: u32 = 1 << 31;

/// Maximum codecs in one controller.
pub const MAX_CODECS: usize = 15;
/// Maximum widgets enumerated in one function group.
pub const MAX_WIDGETS: usize = 32;
/// Maximum BDL entries written for one output stream.
pub const MAX_BDL_ENTRIES: usize = 8;
/// Maximum bytes in one BDL entry.
pub const BDL_ENTRY_MAX_BYTES: usize = 16 * 1024;
/// Largest contiguous output buffer accepted by the bounded path.
pub const MAX_OUTPUT_BUFFER_BYTES: usize = MAX_BDL_ENTRIES * BDL_ENTRY_MAX_BYTES;
/// Polling budget for HDA register and CORB/RIRB handshakes.
pub const HDA_POLL_LIMIT: usize = 4000;

// Codec verbs (12-bit verb identifiers).
pub const VERB_GET_PARAMETER: u16 = 0xF00;
pub const VERB_GET_CONNECTION_SELECT: u16 = 0xF01;
pub const VERB_GET_CONNECTION_LIST: u16 = 0xF02;
pub const VERB_SET_STREAM_FORMAT: u16 = 0x200;
pub const VERB_SET_CHANNEL_STREAMID: u16 = 0x706;
pub const VERB_SET_CONV_STREAM_CHANNEL: u16 = VERB_SET_CHANNEL_STREAMID;
pub const VERB_SET_POWER_STATE: u16 = 0x705;
pub const VERB_SET_PIN_WIDGET_CONTROL: u16 = 0x707;
pub const VERB_SET_CONNECT_SEL: u16 = 0x701;
pub const VERB_SET_EAPD: u16 = 0x70C;
pub const VERB_SET_AMP_GAIN_MUTE: u16 = 0x300;
pub const VERB_GET_AMP_GAIN_MUTE: u16 = 0xB00;

// Codec parameters.
pub const PARAM_VENDOR_ID: u8 = 0x00;
pub const PARAM_SUBORDINATE_COUNT: u8 = 0x04;
pub const PARAM_FUNCTION_GROUP_TYPE: u8 = 0x05;
pub const PARAM_AUDIO_WIDGET_CAPABILITIES: u8 = 0x09;
pub const PARAM_PCM_SIZE_RATES: u8 = 0x0A;
pub const PARAM_STREAM_FORMATS: u8 = 0x0B;
pub const PARAM_PIN_CAPABILITIES: u8 = 0x0C;
pub const PARAM_CONNECTION_LIST_LENGTH: u8 = 0x0E;

// Widget capability types (bits 20..23).
pub const WIDGET_TYPE_SHIFT: u32 = 20;
pub const WIDGET_TYPE_MASK: u32 = 0x0f;
pub const WIDGET_TYPE_DAC: u8 = 0x0;
pub const WIDGET_TYPE_ADC: u8 = 0x1;
pub const WIDGET_TYPE_MIXER: u8 = 0x2;
pub const WIDGET_TYPE_SELECTOR: u8 = 0x3;
pub const WIDGET_TYPE_PIN: u8 = 0x4;

pub const PCM_RATE_48K: u32 = 1 << 6;
pub const PCM_BITS_16: u32 = 1 << 17;
pub const STREAM_FORMAT_PCM: u32 = 1 << 0;
pub const PIN_CAP_OUTPUT: u32 = 1 << 4;

/// HDA stream format: 48 kHz, 16-bit, stereo PCM (channels-1 = 1, bits = 1).
pub const FORMAT_48K_STEREO_16: u16 = 0x0011;
/// 16-bit sample size in a stereo PCM frame.
pub const BYTES_PER_PCM_FRAME: usize = 4;

/// Combined MMIO + DMA bus used by the HDA controller.
///
/// Kernel code can implement both traits on one adapter that owns the mapped
/// BAR and a DMA pool; host tests implement them on one simulated object so
/// CORB writes can synthesise RIRB responses.
pub trait HdaBus: MmioAccess + DmaMemory {}

impl<T: MmioAccess + DmaMemory> HdaBus for T {}

/// HDA controller error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HdaError {
    /// Version or capability register is invalid.
    InvalidCapability,
    /// The controller is not in the required state.
    BadState,
    /// A controller reset or stream reset timed out.
    Timeout,
    /// A CORB/RIRB DMA address or BDL layout is invalid.
    InvalidMemory,
    /// A streaming request has invalid parameters.
    InvalidStream,
    /// A DMA access failed.
    DmaFault,
    /// The codec did not answer with a response.
    NoResponse,
    /// The response codec address did not match the request.
    WrongCodec,
    /// No usable output DAC exists on the codec.
    NoOutputDac,
    /// No usable output pin exists on the codec.
    NoOutputPin,
    /// The selected DAC does not support 48 kHz 16-bit stereo PCM.
    UnsupportedFormat,
    /// The stream completed with a descriptor or FIFO error.
    StreamError,
    /// The topology exceeds the bounded widget table.
    TooManyWidgets,
    /// The requested verb payload is invalid.
    InvalidVerb,
}

impl HdaError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidCapability => "the HDA capability registers are invalid",
            Self::BadState => "the HDA controller is not in the required state",
            Self::Timeout => "the HDA controller operation timed out",
            Self::InvalidMemory => "the HDA DMA memory layout is invalid",
            Self::InvalidStream => "the HDA stream parameters are invalid",
            Self::DmaFault => "an HDA DMA access failed",
            Self::NoResponse => "the HDA codec did not respond",
            Self::WrongCodec => "the HDA response came from a different codec",
            Self::NoOutputDac => "the HDA codec has no usable output DAC",
            Self::NoOutputPin => "the HDA codec has no usable output pin",
            Self::UnsupportedFormat => "the HDA DAC does not support 48 kHz PCM16 stereo",
            Self::StreamError => "the HDA stream reported a descriptor or FIFO error",
            Self::TooManyWidgets => "the HDA codec has too many widgets",
            Self::InvalidVerb => "the HDA verb or payload is invalid",
        }
    }
}

/// Parsed controller capabilities.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HdaCapabilities {
    /// Raw global capabilities register.
    pub gcap: u32,
    /// Minor version.
    pub version_minor: u8,
    /// Major version (must be 1).
    pub version_major: u8,
    /// Output payload capability.
    pub output_payload: u16,
    /// Input payload capability.
    pub input_payload: u16,
    /// Number of input streams.
    pub input_streams: u8,
    /// Number of output streams.
    pub output_streams: u8,
    /// Number of bidirectional streams.
    pub bidirectional_streams: u8,
    /// Whether 64-bit DMA addresses are supported.
    pub supports_64bit_dma: bool,
}

impl HdaCapabilities {
    /// Returns whether at least one output stream is present.
    pub const fn has_output_streams(&self) -> bool {
        self.output_streams != 0
    }
}

/// Physical DMA memory regions for CORB and RIRB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HdaCorBMemory {
    /// CORB base physical address (1024 bytes, 128-byte aligned).
    pub corb: u64,
    /// RIRB base physical address (2048 bytes, 128-byte aligned).
    pub rirb: u64,
}

impl HdaCorBMemory {
    fn validate(&self, supports_64bit: bool) -> Result<(), HdaError> {
        if self.corb == 0
            || self.rirb == 0
            || !self.corb.is_multiple_of(128)
            || !self.rirb.is_multiple_of(128)
        {
            return Err(HdaError::InvalidMemory);
        }
        let corb_end = self
            .corb
            .checked_add(CORB_BYTES as u64)
            .ok_or(HdaError::InvalidMemory)?;
        let rirb_end = self
            .rirb
            .checked_add(RIRB_BYTES as u64)
            .ok_or(HdaError::InvalidMemory)?;
        if self.corb < rirb_end && self.rirb < corb_end {
            return Err(HdaError::InvalidMemory);
        }
        if !supports_64bit && (corb_end > 0x1_0000_0000 || rirb_end > 0x1_0000_0000) {
            return Err(HdaError::InvalidMemory);
        }
        Ok(())
    }
}

/// One enumerated codec widget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WidgetInfo {
    /// Node identifier within the codec.
    pub nid: u8,
    /// Widget type nibble (DAC 0, ADC 1, mixer 2, selector 3, pin 4).
    pub widget_type: u8,
    /// Audio widget capabilities register.
    pub capabilities: u32,
    /// PCM size/rates register.
    pub pcm_size_rates: u32,
    /// Stream formats register.
    pub stream_formats: u32,
    /// Pin capabilities register (zero for non-pin widgets).
    pub pin_capabilities: u32,
    /// Connection list length (number of connection entries).
    pub connections: u8,
}

impl WidgetInfo {
    /// Returns whether this widget supports 48 kHz, 16-bit PCM.
    pub const fn supports_48k_pcm16(&self) -> bool {
        self.stream_formats & STREAM_FORMAT_PCM != 0
            && self.pcm_size_rates & PCM_RATE_48K != 0
            && self.pcm_size_rates & PCM_BITS_16 != 0
    }

    /// Returns whether this widget is an output-capable pin complex.
    pub const fn is_output_pin(&self) -> bool {
        self.widget_type == WIDGET_TYPE_PIN && self.pin_capabilities & PIN_CAP_OUTPUT != 0
    }
}

/// Bounded codec topology and selected output path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodecTopology {
    /// Codec address (0-14).
    pub codec_address: u8,
    /// Number of enumerated widgets.
    pub widget_count: u8,
    /// Widget records.
    pub widgets: [Option<WidgetInfo>; MAX_WIDGETS],
    /// Selected output DAC NID, when found.
    pub output_dac: Option<u8>,
    /// Selected output pin NID, when found.
    pub output_pin: Option<u8>,
}

impl CodecTopology {
    const EMPTY: Self = Self {
        codec_address: 0,
        widget_count: 0,
        widgets: [None; MAX_WIDGETS],
        output_dac: None,
        output_pin: None,
    };

    /// Finds one widget by NID.
    pub fn widget(&self, nid: u8) -> Option<&WidgetInfo> {
        self.widgets
            .iter()
            .flatten()
            .find(|widget| widget.nid == nid)
    }
}

/// One Buffer Descriptor List entry (16 bytes).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BdlEntry {
    /// Buffer physical address.
    pub address: u64,
    /// Buffer length in bytes.
    pub length: u32,
    /// Interrupt-on-completion flag (bit 0).
    pub flags: u32,
}

impl BdlEntry {
    /// Serializes the 16-byte descriptor.
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&self.address.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.length.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.flags.to_le_bytes());
        bytes
    }

    /// Parses one descriptor.
    pub fn from_bytes(bytes: &[u8; 16]) -> Self {
        Self {
            address: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            length: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            flags: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        }
    }
}

/// Programmed output stream description.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutputStreamInfo {
    /// Zero-based output stream index.
    pub output_index: u8,
    /// Stream tag 1-15.
    pub stream_tag: u8,
    /// Stream descriptor MMIO offset.
    pub descriptor_offset: usize,
    /// BDL base physical address.
    pub bdl_address: u64,
    /// Number of BDL entries programmed.
    pub bdl_entries: u8,
    /// Total cyclic buffer length in bytes.
    pub buffer_length: u32,
    /// PCM stream format word.
    pub format: u16,
}

/// Decoded stream status byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamStatus {
    /// Raw status byte.
    pub raw: u8,
    /// Descriptor error.
    pub descriptor_error: bool,
    /// FIFO error.
    pub fifo_error: bool,
    /// Completion interrupt status.
    pub complete: bool,
    /// FIFO ready.
    pub fifo_ready: bool,
}

/// Controller lifecycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HdaState {
    /// Probed but not reset.
    Probed,
    /// Controller reset and ready for CORB/RIRB setup.
    Reset,
    /// CORB/RIRB rings configured and controller running.
    Running,
    /// A fatal error contained operation.
    Faulted,
}

/// Stateful HDA controller facade.
#[derive(Clone, Copy, Debug)]
pub struct HdaController {
    capabilities: HdaCapabilities,
    state: HdaState,
    corb_memory: Option<HdaCorBMemory>,
    corb_write_pointer: u16,
    rirb_last_pointer: u16,
    rirb_read_pointer: u16,
    responses: u32,
    timeouts: u32,
    stream: Option<OutputStreamInfo>,
}

impl HdaController {
    /// Probes HDA capabilities without changing registers.
    pub fn probe<B: HdaBus>(bus: &mut B) -> Result<Self, HdaError> {
        let gcap = u32::from(bus.read16(GCAP));
        // Capability, version and payload fields are spec-width registers.
        let version_minor = bus.read8(VMIN);
        let version_major = bus.read8(VMAJ);
        if version_major != 1 {
            return Err(HdaError::InvalidCapability);
        }
        let out_payload = bus.read16(OUTPAY);
        let in_payload = bus.read16(INPAY);
        let input_streams = ((gcap >> GCAP_ISS_SHIFT) & GCAP_ISS_MASK) as u8;
        let output_streams = ((gcap >> GCAP_OSS_SHIFT) & GCAP_OSS_MASK) as u8;
        let bidirectional_streams = ((gcap >> GCAP_BSS_SHIFT) & GCAP_BSS_MASK) as u8;
        if output_streams == 0 || out_payload == 0 {
            return Err(HdaError::InvalidCapability);
        }
        let capabilities = HdaCapabilities {
            gcap,
            version_minor,
            version_major,
            output_payload: out_payload,
            input_payload: in_payload,
            input_streams,
            output_streams,
            bidirectional_streams,
            supports_64bit_dma: gcap & GCAP_64OK != 0,
        };
        Ok(Self {
            capabilities,
            state: HdaState::Probed,
            corb_memory: None,
            corb_write_pointer: 0,
            rirb_last_pointer: 0,
            rirb_read_pointer: 0,
            responses: 0,
            timeouts: 0,
            stream: None,
        })
    }

    /// Returns parsed capabilities.
    pub const fn capabilities(&self) -> HdaCapabilities {
        self.capabilities
    }

    /// Returns the current controller state.
    pub const fn state(&self) -> HdaState {
        self.state
    }

    /// Number of successfully completed codec verbs.
    pub const fn responses(&self) -> u32 {
        self.responses
    }

    /// Number of codec response timeouts.
    pub const fn timeouts(&self) -> u32 {
        self.timeouts
    }

    /// Returns the currently programmed output stream, if any.
    pub const fn output_stream(&self) -> Option<OutputStreamInfo> {
        self.stream
    }

    /// Resets the controller and brings GCTL out of reset.
    pub fn reset<B: HdaBus>(&mut self, bus: &mut B) -> Result<(), HdaError> {
        let gctl = bus.read32(GCTL);
        bus.write32(GCTL, gctl & !(GCTL_RESET | GCTL_FLUSH));
        let mut cleared = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read32(GCTL) & GCTL_RESET == 0 {
                cleared = true;
                break;
            }
        }
        if !cleared {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }
        bus.write32(GCTL, GCTL_RESET);
        let mut raised = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read32(GCTL) & GCTL_RESET != 0 {
                raised = true;
                break;
            }
        }
        if !raised {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }
        // Clear codec state-change status (write-one-to-clear) and pending
        // interrupt status bits.
        let _ = bus.read16(WAKEEN);
        let codec_bits = bus.read16(STATESTS) & 0x7fff;
        if codec_bits != 0 {
            bus.write16(STATESTS, codec_bits);
        }
        let intsts = bus.read32(INTSTS);
        if intsts != 0 {
            bus.write32(INTSTS, intsts);
        }
        self.corb_memory = None;
        self.state = HdaState::Reset;
        Ok(())
    }

    /// Programs CORB/RIRB DMA rings and starts the command transport.
    pub fn setup_command_rings<B: HdaBus>(
        &mut self,
        bus: &mut B,
        memory: HdaCorBMemory,
    ) -> Result<(), HdaError> {
        if self.state != HdaState::Reset {
            return Err(HdaError::BadState);
        }
        memory.validate(self.capabilities.supports_64bit_dma)?;
        if !bus.fill(memory.corb, CORB_BYTES, 0) || !bus.fill(memory.rirb, RIRB_BYTES, 0) {
            return Err(HdaError::DmaFault);
        }

        // CORB: select 256 entries, program base, reset read pointer, start DMA.
        // CORBSIZE, CORBCTL, CORBSTS and CORBSIZE are 8-bit registers; the
        // write pointer and read pointer are 16-bit registers at 0x48/0x4A.
        let corb_size = bus.read8(CORBSIZE);
        bus.write8(CORBSIZE, (corb_size & 0xf0) | CORB_SIZE_256 as u8);
        bus.write64(CORBLBASE, memory.corb);
        bus.write16(CORBWP, 0);
        bus.write16(CORBRP, CORBRP_RST as u16);
        let mut reset_ok = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read16(CORBRP) & CORBRP_RST as u16 != 0 {
                reset_ok = true;
                break;
            }
        }
        if !reset_ok {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }
        bus.write16(CORBRP, 0);
        let mut reset_cleared = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read16(CORBRP) & CORBRP_RST as u16 == 0 {
                reset_cleared = true;
                break;
            }
        }
        if !reset_cleared {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }
        let corb_ctl = bus.read8(CORBCTL);
        bus.write8(CORBCTL, (corb_ctl & !0x03) | CORBCTL_RUN as u8);

        // RIRB: select 256 entries, program base and count, reset write pointer.
        let rirb_size = bus.read8(RIRBSIZE);
        bus.write8(RIRBSIZE, (rirb_size & 0xf0) | CORB_SIZE_256 as u8);
        bus.write64(RIRBLBASE, memory.rirb);
        let rirb_ctl = bus.read8(RIRBCTL);
        bus.write8(RIRBCTL, (rirb_ctl & !0x07) | RBCTL_DMA_EN as u8);
        bus.write16(RIRBWP, RIRBWP_RST as u16);
        bus.write16(RIRBWP, 0);
        bus.write16(RINTCNT, 1);
        let rirb_int = bus.read8(RIRBCTL);
        bus.write8(
            RIRBCTL,
            (rirb_int & !0x07) | (RBCTL_IRQ_EN | RBCTL_DMA_EN) as u8,
        );
        // Acknowledge any stale RIRB status bits (write-one-to-clear).
        let rirb_sts = bus.read8(RIRBSTS);
        let stale = rirb_sts & (RBSTS_IRQ | RBSTS_OVERRUN) as u8;
        if stale != 0 {
            bus.write8(RIRBSTS, stale);
        }
        // Enable controller interrupts and all eight stream interrupt bits.
        bus.write32(INTCTL, INTCTL_GLOBAL_EN | INTCTL_CTRL_EN | 0xff);

        self.corb_memory = Some(memory);
        self.corb_write_pointer = 0;
        self.rirb_last_pointer = 0;
        self.rirb_read_pointer = 0;
        self.state = HdaState::Running;
        Ok(())
    }

    /// Encodes one immediate codec verb with an 8-bit payload.
    pub const fn encode_verb(codec_address: u8, nid: u8, verb: u16, payload: u8) -> u32 {
        ((codec_address as u32 & 0x0f) << 28)
            | ((nid as u32) << 20)
            | ((verb as u32 & 0x0fff) << 8)
            | (payload as u32)
    }

    /// Encodes one codec verb with a 4-bit verb identifier and 16-bit payload.
    ///
    /// Used for SET_STREAM_FORMAT (verb 0x2) and SET_AMP_GAIN_MUTE (0x3).
    pub const fn encode_verb16(codec_address: u8, nid: u8, verb4: u8, payload: u16) -> u32 {
        ((codec_address as u32 & 0x0f) << 28)
            | ((nid as u32) << 20)
            | ((verb4 as u32 & 0x0f) << 16)
            | (payload as u32)
    }

    /// Sends one 8-bit-payload verb through CORB/RIRB and waits for its reply.
    pub fn send_verb<B: HdaBus>(
        &mut self,
        bus: &mut B,
        codec_address: u8,
        nid: u8,
        verb: u16,
        payload: u8,
    ) -> Result<u32, HdaError> {
        if codec_address > 14 || verb > 0x0fff {
            return Err(HdaError::InvalidVerb);
        }
        if self.state != HdaState::Running {
            return Err(HdaError::BadState);
        }
        let memory = self.corb_memory.ok_or(HdaError::BadState)?;
        let command = Self::encode_verb(codec_address, nid, verb, payload);
        // CORBWP points to the last written entry; hardware reads the slot
        // after its read pointer, so start at slot 1 and wrap through slot 0.
        let next_wp = ((usize::from(self.corb_write_pointer) + 1) % CORB_ENTRIES) as u16;
        let corb_address = memory
            .corb
            .checked_add((usize::from(next_wp) * 4) as u64)
            .ok_or(HdaError::DmaFault)?;
        if !bus.write_u32(corb_address, command) {
            return Err(HdaError::DmaFault);
        }
        bus.write16(CORBWP, next_wp);

        let mut received = false;
        let mut pointer = 0u16;
        for _ in 0..HDA_POLL_LIMIT {
            pointer = bus.read16(RIRBWP) & 0x00ff;
            if pointer != self.rirb_last_pointer {
                received = true;
                break;
            }
        }
        if !received {
            self.timeouts = self.timeouts.saturating_add(1);
            return Err(HdaError::NoResponse);
        }
        // RIRBWP points to the slot that holds the newest response (slot 0 is
        // valid only after the pointer wraps from 255 to 0).
        let read_index = usize::from(pointer % RIRB_ENTRIES as u16);
        let rirb_address = memory
            .rirb
            .checked_add((read_index * 8) as u64)
            .ok_or(HdaError::DmaFault)?;
        let entry = bus.read_u64(rirb_address).ok_or(HdaError::DmaFault)?;
        let response = entry as u32;
        let response_codec = ((entry >> 32) & 0x0f) as u8;
        self.corb_write_pointer = next_wp;
        self.rirb_last_pointer = pointer;
        self.rirb_read_pointer = ((read_index + 1) % RIRB_ENTRIES) as u16;
        self.responses = self.responses.saturating_add(1);
        // Acknowledge the response interrupt so controllers that gate the next
        // CORB fetch on RINTCNT (including QEMU intel-hda) accept more verbs.
        if bus.read8(RIRBSTS) & RBSTS_IRQ as u8 != 0 {
            bus.write8(RIRBSTS, RBSTS_IRQ as u8);
        }
        if response_codec != 0 && response_codec != codec_address {
            return Err(HdaError::WrongCodec);
        }
        Ok(response)
    }

    /// Reads one codec parameter.
    pub fn get_parameter<B: HdaBus>(
        &mut self,
        bus: &mut B,
        codec_address: u8,
        nid: u8,
        parameter: u8,
    ) -> Result<u32, HdaError> {
        self.send_verb(bus, codec_address, nid, VERB_GET_PARAMETER, parameter)
    }

    /// Enumerates the first codec whose state-change bit is set and selects an
    /// output DAC and output-capable pin.
    pub fn enumerate_codec<B: HdaBus>(
        &mut self,
        bus: &mut B,
        codec_address: u8,
    ) -> Result<CodecTopology, HdaError> {
        if codec_address > 14 {
            return Err(HdaError::InvalidVerb);
        }
        let mut topology = CodecTopology::EMPTY;
        topology.codec_address = codec_address;

        let root = self.get_parameter(bus, codec_address, 0, PARAM_SUBORDINATE_COUNT)?;
        let group_count = (root & 0x00ff) as u8;
        let group_start = ((root >> 16) & 0x00ff) as u8;
        if group_count == 0 || group_start == 0 {
            return Err(HdaError::InvalidCapability);
        }
        let groups = group_count.min(4);
        for group_index in 0..groups {
            let group_nid = group_start.saturating_add(group_index);
            if group_nid == 0 {
                return Err(HdaError::InvalidCapability);
            }
            let subtree =
                self.get_parameter(bus, codec_address, group_nid, PARAM_SUBORDINATE_COUNT)?;
            let widget_count = (subtree & 0x00ff) as u8;
            let widget_start = ((subtree >> 16) & 0x00ff) as u8;
            if widget_count == 0 || widget_start == 0 {
                continue;
            }
            for offset in 0..widget_count {
                let nid = widget_start.saturating_add(offset);
                if nid == 0 || usize::from(topology.widget_count) >= MAX_WIDGETS {
                    return Err(HdaError::TooManyWidgets);
                }
                let caps =
                    self.get_parameter(bus, codec_address, nid, PARAM_AUDIO_WIDGET_CAPABILITIES)?;
                let widget_type = ((caps >> WIDGET_TYPE_SHIFT) & WIDGET_TYPE_MASK) as u8;
                let pcm_size_rates =
                    if widget_type == WIDGET_TYPE_DAC || widget_type == WIDGET_TYPE_ADC {
                        self.get_parameter(bus, codec_address, nid, PARAM_PCM_SIZE_RATES)?
                    } else {
                        0
                    };
                let stream_formats =
                    if widget_type == WIDGET_TYPE_DAC || widget_type == WIDGET_TYPE_ADC {
                        self.get_parameter(bus, codec_address, nid, PARAM_STREAM_FORMATS)?
                    } else {
                        0
                    };
                let pin_capabilities = if widget_type == WIDGET_TYPE_PIN {
                    self.get_parameter(bus, codec_address, nid, PARAM_PIN_CAPABILITIES)?
                } else {
                    0
                };
                let connections = if widget_type == WIDGET_TYPE_PIN
                    || widget_type == WIDGET_TYPE_SELECTOR
                    || widget_type == WIDGET_TYPE_MIXER
                {
                    let value =
                        self.get_parameter(bus, codec_address, nid, PARAM_CONNECTION_LIST_LENGTH)?;
                    (value & 0x7f) as u8
                } else {
                    0
                };
                let info = WidgetInfo {
                    nid,
                    widget_type,
                    capabilities: caps,
                    pcm_size_rates,
                    stream_formats,
                    pin_capabilities,
                    connections,
                };
                let slot = usize::from(topology.widget_count);
                topology.widgets[slot] = Some(info);
                topology.widget_count += 1;
            }
        }

        if topology.widget_count == 0 {
            return Err(HdaError::NoOutputDac);
        }
        let mut dac = None;
        let mut pin = None;
        for widget in topology.widgets.iter().flatten() {
            if widget.widget_type == WIDGET_TYPE_DAC && widget.supports_48k_pcm16() && dac.is_none()
            {
                dac = Some(widget.nid);
            }
            if widget.is_output_pin() && pin.is_none() {
                pin = Some(widget.nid);
            }
        }
        let output_dac = dac.ok_or(HdaError::NoOutputDac)?;
        let output_pin = pin.ok_or(HdaError::NoOutputPin)?;
        topology.output_dac = Some(output_dac);
        topology.output_pin = Some(output_pin);
        Ok(topology)
    }

    /// Builds the standard 48 kHz stereo PCM16 stream format word.
    pub const fn pcm_format_48k_stereo16() -> u16 {
        FORMAT_48K_STEREO_16
    }

    /// Programs the selected converter and pin widgets for output.
    pub fn configure_output_path<B: HdaBus>(
        &mut self,
        bus: &mut B,
        topology: &CodecTopology,
        stream_tag: u8,
        channel: u8,
    ) -> Result<(), HdaError> {
        if stream_tag == 0 || stream_tag > 15 || channel > 15 {
            return Err(HdaError::InvalidStream);
        }
        let dac_nid = topology.output_dac.ok_or(HdaError::NoOutputDac)?;
        let pin_nid = topology.output_pin.ok_or(HdaError::NoOutputPin)?;
        // Channel/stream ID: stream tag bits 4..7, channel bits 0..3.
        let stream_channel = ((stream_tag & 0x0f) << 4) | (channel & 0x0f);
        self.send_verb(
            bus,
            topology.codec_address,
            dac_nid,
            VERB_SET_CHANNEL_STREAMID,
            stream_channel,
        )?;
        // SET_STREAM_FORMAT is the 4-bit verb 0x2 with a 16-bit payload.
        let format_cmd = HdaController::encode_verb16(
            topology.codec_address,
            dac_nid,
            (VERB_SET_STREAM_FORMAT & 0x000f) as u8,
            FORMAT_48K_STEREO_16,
        );
        self.send_raw_verb(bus, format_cmd)?;
        // Power DAC down-state to D0 and unmute output path where possible.
        self.send_verb(
            bus,
            topology.codec_address,
            dac_nid,
            VERB_SET_POWER_STATE,
            0,
        )?;
        // Enable the output pin (OUT bit 6) and HP amp (bit 7).
        self.send_verb(
            bus,
            topology.codec_address,
            pin_nid,
            VERB_SET_PIN_WIDGET_CONTROL,
            0xC0,
        )?;
        if let Some(pin) = topology.widget(pin_nid)
            && pin.pin_capabilities & (1 << 16) != 0
        {
            let _ = self.send_verb(bus, topology.codec_address, pin_nid, VERB_SET_EAPD, 0x02);
        }
        Ok(())
    }

    /// Sends one pre-encoded 32-bit verb code through CORB/RIRB.
    pub fn send_raw_verb<B: HdaBus>(&mut self, bus: &mut B, command: u32) -> Result<u32, HdaError> {
        if self.state != HdaState::Running {
            return Err(HdaError::BadState);
        }
        let memory = self.corb_memory.ok_or(HdaError::BadState)?;
        let next_wp = ((usize::from(self.corb_write_pointer) + 1) % CORB_ENTRIES) as u16;
        let corb_address = memory
            .corb
            .checked_add((usize::from(next_wp) * 4) as u64)
            .ok_or(HdaError::DmaFault)?;
        if !bus.write_u32(corb_address, command) {
            return Err(HdaError::DmaFault);
        }
        bus.write16(CORBWP, next_wp);
        let mut received = false;
        let mut pointer = 0u16;
        for _ in 0..HDA_POLL_LIMIT {
            pointer = bus.read16(RIRBWP) & 0x00ff;
            if pointer != self.rirb_last_pointer {
                received = true;
                break;
            }
        }
        if !received {
            self.timeouts = self.timeouts.saturating_add(1);
            return Err(HdaError::NoResponse);
        }
        let read_index = usize::from(pointer % RIRB_ENTRIES as u16);
        let rirb_address = memory
            .rirb
            .checked_add((read_index * 8) as u64)
            .ok_or(HdaError::DmaFault)?;
        let entry = bus.read_u64(rirb_address).ok_or(HdaError::DmaFault)?;
        self.corb_write_pointer = next_wp;
        self.rirb_last_pointer = pointer;
        self.rirb_read_pointer = ((read_index + 1) % RIRB_ENTRIES) as u16;
        self.responses = self.responses.saturating_add(1);
        if bus.read8(RIRBSTS) & RBSTS_IRQ as u8 != 0 {
            bus.write8(RIRBSTS, RBSTS_IRQ as u8);
        }
        Ok(entry as u32)
    }

    fn stream_descriptor_offset(&self, output_index: u8) -> Result<usize, HdaError> {
        if output_index >= self.capabilities.output_streams {
            return Err(HdaError::InvalidStream);
        }
        let stream_number = usize::from(self.capabilities.input_streams)
            .checked_add(usize::from(output_index))
            .ok_or(HdaError::InvalidStream)?;
        Ok(STREAM_BASE + stream_number * STREAM_STRIDE)
    }

    /// Programs one output stream, its BDL and PCM format.
    ///
    /// `bdl_address` must be 128-byte aligned and `buffer_address` 16-byte
    /// aligned. The stream is left stopped until [`Self::start_stream`].
    pub fn program_output_stream<B: HdaBus>(
        &mut self,
        bus: &mut B,
        output_index: u8,
        stream_tag: u8,
        buffer_address: u64,
        buffer_length: usize,
        bdl_address: u64,
    ) -> Result<OutputStreamInfo, HdaError> {
        if self.state != HdaState::Running {
            return Err(HdaError::BadState);
        }
        if stream_tag == 0 || stream_tag > 15 {
            return Err(HdaError::InvalidStream);
        }
        if buffer_address == 0
            || bdl_address == 0
            || !bdl_address.is_multiple_of(128)
            || !buffer_address.is_multiple_of(16)
            || buffer_length == 0
            || buffer_length > MAX_OUTPUT_BUFFER_BYTES
            || !buffer_length.is_multiple_of(BYTES_PER_PCM_FRAME)
        {
            return Err(HdaError::InvalidStream);
        }
        let entries = buffer_length.div_ceil(BDL_ENTRY_MAX_BYTES);
        if entries == 0 || entries > MAX_BDL_ENTRIES {
            return Err(HdaError::InvalidStream);
        }
        let descriptor_offset = self.stream_descriptor_offset(output_index)?;
        let base = descriptor_offset;

        // Quiesce and reset the stream.
        let ctl = bus.read32(base + SD_CTL);
        bus.write32(base + SD_CTL, ctl & !SD_CTL_RUN);
        bus.write32(base + SD_CTL, SD_CTL_STREAM_RESET);
        let mut in_reset = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read32(base + SD_CTL) & SD_CTL_STREAM_RESET != 0 {
                in_reset = true;
                break;
            }
        }
        if !in_reset {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }
        bus.write32(base + SD_CTL, 0);
        let mut out_of_reset = false;
        for _ in 0..HDA_POLL_LIMIT {
            if bus.read32(base + SD_CTL) & SD_CTL_STREAM_RESET == 0 {
                out_of_reset = true;
                break;
            }
        }
        if !out_of_reset {
            self.state = HdaState::Faulted;
            return Err(HdaError::Timeout);
        }

        // Program the BDL entries.
        let mut remaining = buffer_length;
        let mut offset = 0usize;
        for index in 0..entries {
            let chunk = remaining.min(BDL_ENTRY_MAX_BYTES);
            let address = buffer_address
                .checked_add(offset as u64)
                .ok_or(HdaError::InvalidStream)?;
            let entry = BdlEntry {
                address,
                length: chunk as u32,
                flags: if index + 1 == entries { 1 } else { 0 },
            };
            let entry_address = bdl_address
                .checked_add((index * 16) as u64)
                .ok_or(HdaError::InvalidStream)?;
            if !bus.write_bytes(entry_address, &entry.to_bytes()) {
                return Err(HdaError::DmaFault);
            }
            remaining -= chunk;
            offset += chunk;
        }

        // Spec register widths: SD_CBL is 32 bits at 0x08, SD_LVI is 16 bits
        // at 0x0C, SD_FIFOS (0x10) is read-only, and SD_FMT is 16 bits at 0x12.
        bus.write32(base + SD_CBL, buffer_length as u32);
        bus.write16(base + SD_LVI, (entries - 1) as u16);
        bus.write16(base + SD_FORMAT, FORMAT_48K_STEREO_16);
        bus.write64(base + SD_BDLPL, bdl_address);

        // Program stream tag and format, leave RUN clear.
        let control = bus.read32(base + SD_CTL);
        let value = (control & !(SD_CTL_STREAM_TAG_MASK | SD_CTL_DIR | SD_CTL_RUN))
            | (u32::from(stream_tag) << SD_CTL_STREAM_TAG_SHIFT);
        bus.write32(base + SD_CTL, value);

        let info = OutputStreamInfo {
            output_index,
            stream_tag,
            descriptor_offset,
            bdl_address,
            bdl_entries: entries as u8,
            buffer_length: buffer_length as u32,
            format: FORMAT_48K_STEREO_16,
        };
        self.stream = Some(info);
        Ok(info)
    }

    /// Starts the programmed output stream.
    pub fn start_stream<B: HdaBus>(&mut self, bus: &mut B) -> Result<(), HdaError> {
        let info = self.stream.ok_or(HdaError::InvalidStream)?;
        let base = info.descriptor_offset;
        let control = bus.read32(base + SD_CTL);
        if control & SD_CTL_STREAM_RESET != 0 {
            return Err(HdaError::BadState);
        }
        bus.write32(base + SD_CTL, control | SD_CTL_RUN);
        let status = self.read_stream_status(bus, info.output_index)?;
        if status.descriptor_error || status.fifo_error {
            self.state = HdaState::Faulted;
            return Err(HdaError::StreamError);
        }
        // Clear any stale stream status bits (SD_STS is a byte register at
        // offset 0x03 and is write-one-to-clear).
        let stale = status.raw & (SD_CTL_ERROR_BITS as u8);
        if stale != 0 {
            bus.write8(base + SD_STS, stale);
        }
        Ok(())
    }

    /// Stops the programmed output stream if it is running.
    pub fn stop_stream<B: HdaBus>(&mut self, bus: &mut B) -> Result<(), HdaError> {
        let info = self.stream.ok_or(HdaError::InvalidStream)?;
        let base = info.descriptor_offset;
        let control = bus.read32(base + SD_CTL);
        bus.write32(base + SD_CTL, control & !SD_CTL_RUN);
        Ok(())
    }

    /// Returns the stream link position in buffer entry bytes.
    pub fn position_bytes<B: HdaBus>(&mut self, bus: &mut B) -> Result<u32, HdaError> {
        let info = self.stream.ok_or(HdaError::InvalidStream)?;
        let base = info.descriptor_offset;
        Ok(bus.read32(base + SD_LPIB))
    }

    /// Reads the stream status byte from the aligned control/status dword.
    pub fn read_stream_status<B: HdaBus>(
        &self,
        bus: &mut B,
        output_index: u8,
    ) -> Result<StreamStatus, HdaError> {
        let base = self.stream_descriptor_offset(output_index)?;
        let raw = bus.read8(base + SD_STS);
        Ok(StreamStatus {
            raw,
            descriptor_error: raw & SD_STS_DESC_ERR as u8 != 0,
            fifo_error: raw & SD_STS_FIFO_ERR as u8 != 0,
            complete: raw & SD_STS_COMPLETE as u8 != 0,
            fifo_ready: raw & SD_STS_FIFO_READY as u8 != 0,
        })
    }

    /// Acknowledges pending stream status bits.
    pub fn ack_stream_status<B: HdaBus>(
        &self,
        bus: &mut B,
        output_index: u8,
    ) -> Result<StreamStatus, HdaError> {
        let base = self.stream_descriptor_offset(output_index)?;
        let status = bus.read8(base + SD_STS);
        let clear = status & (SD_CTL_ERROR_BITS as u8);
        if clear != 0 {
            bus.write8(base + SD_STS, clear);
        }
        self.read_stream_status(bus, output_index)
    }

    /// Acknowledges controller interrupt status bits and returns the old value.
    pub fn ack_interrupts<B: HdaBus>(&self, bus: &mut B) -> u32 {
        let intsts = bus.read32(INTSTS);
        if intsts != 0 {
            bus.write32(INTSTS, intsts);
        }
        let rirb = bus.read8(RIRBSTS);
        let clear = rirb & (RBSTS_IRQ | RBSTS_OVERRUN) as u8;
        if clear != 0 {
            bus.write8(RIRBSTS, clear);
        }
        intsts
    }

    /// Reads codec state-change status bits and clears them (write-one-clear).
    pub fn take_codec_state_changes<B: HdaBus>(&self, bus: &mut B) -> u32 {
        let states = u32::from(bus.read16(STATESTS) & 0x7fff);
        if states != 0 {
            bus.write16(STATESTS, states as u16);
        }
        states
    }

    /// Returns the wall-clock counter.
    pub fn wall_clock<B: HdaBus>(&self, bus: &mut B) -> u32 {
        bus.read32(WALLCLK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dma_access::MmioAccess;
    use crate::dma_access::test_support::TestMmio;
    use std::vec;
    use std::vec::Vec;

    const MMIO_SIZE: usize = 0x4000;
    const DMA_BASE: u64 = 0x2000_0000;
    const DMA_SIZE: usize = 0x20_000;
    const CORB_BASE: u64 = DMA_BASE + 0x1000;
    const RIRB_BASE: u64 = DMA_BASE + 0x2000;
    const BDL_BASE: u64 = DMA_BASE + 0x3000;
    const BUFFER_BASE: u64 = DMA_BASE + 0x5000;

    /// Simulated HDA controller + codec behind one combined bus.
    struct MockHda {
        mmio: TestMmio<MMIO_SIZE>,
        dma: Vec<u8>,
        codec_present: bool,
        fail_responses: bool,
        corrupt_codec_address: bool,
        descriptor_error: bool,
    }

    impl MockHda {
        fn new() -> Self {
            let mut mmio = TestMmio::<MMIO_SIZE>::new();
            // Spec-width registers: GCAP=0x4401 (4 in, 4 out, 64OK),
            // VMIN=0, VMAJ=1, OUTPAY=0x3c, INPAY=0x1d.
            mmio.write16(GCAP, 0x4401);
            mmio.write8(VMIN, 0);
            mmio.write8(VMAJ, 1);
            mmio.write16(OUTPAY, 0x003c);
            mmio.write16(INPAY, 0x001d);
            mmio.write32(GCTL, GCTL_RESET);
            // Reset value 0x42: 256-entry capable with the size selector at 2.
            mmio.write8(CORBSIZE, 0x42);
            mmio.write8(RIRBSIZE, 0x42);
            Self {
                mmio,
                dma: vec![0; DMA_SIZE],
                codec_present: true,
                fail_responses: false,
                corrupt_codec_address: false,
                descriptor_error: false,
            }
        }

        fn dma_offset(&self, address: u64) -> Option<usize> {
            if address < DMA_BASE {
                return None;
            }
            usize::try_from(address - DMA_BASE)
                .ok()
                .filter(|offset| *offset < self.dma.len())
        }

        fn codec_response(&self, command: u32) -> (u32, u32) {
            if !self.codec_present {
                return (0, 0);
            }
            let cad = ((command >> 28) & 0xf) as u8;
            let nid = ((command >> 20) & 0xff) as u8;
            let verb = ((command >> 8) & 0xfff) as u16;
            let payload = (command & 0xff) as u8;
            let response = match (nid, verb, payload) {
                // Root node: one function group starting at NID 1.
                (0, VERB_GET_PARAMETER, PARAM_SUBORDINATE_COUNT) => 0x0001_0001,
                // Function group: two widgets starting at NID 2.
                (1, VERB_GET_PARAMETER, PARAM_SUBORDINATE_COUNT) => 0x0002_0002,
                // NID 2: DAC supporting 48 kHz PCM16 stereo.
                (2, VERB_GET_PARAMETER, PARAM_AUDIO_WIDGET_CAPABILITIES) => 0x0000_0000,
                (2, VERB_GET_PARAMETER, PARAM_PCM_SIZE_RATES) => PCM_BITS_16 | PCM_RATE_48K,
                (2, VERB_GET_PARAMETER, PARAM_STREAM_FORMATS) => STREAM_FORMAT_PCM,
                // NID 3: output-capable pin complex.
                (3, VERB_GET_PARAMETER, PARAM_AUDIO_WIDGET_CAPABILITIES) => {
                    (WIDGET_TYPE_PIN as u32) << WIDGET_TYPE_SHIFT
                }
                (3, VERB_GET_PARAMETER, PARAM_PIN_CAPABILITIES) => PIN_CAP_OUTPUT,
                (3, VERB_GET_PARAMETER, PARAM_CONNECTION_LIST_LENGTH) => 1,
                (_, VERB_SET_STREAM_FORMAT, _)
                | (_, VERB_SET_CHANNEL_STREAMID, _)
                | (_, VERB_SET_POWER_STATE, _)
                | (_, VERB_SET_PIN_WIDGET_CONTROL, _)
                | (_, VERB_SET_EAPD, _) => 0,
                _ => 0,
            };
            let codec = if self.corrupt_codec_address {
                cad ^ 1
            } else {
                cad
            };
            (response, u32::from(codec))
        }

        fn synth_response(&mut self) {
            if self.fail_responses || !self.codec_present {
                return;
            }
            let wp = (MmioAccess::read16(&mut self.mmio, CORBWP) & 0xff) as usize;
            let Some(corb_offset) = self.dma_offset(CORB_BASE + (wp * 4) as u64) else {
                return;
            };
            let command = u32::from_le_bytes([
                self.dma[corb_offset],
                self.dma[corb_offset + 1],
                self.dma[corb_offset + 2],
                self.dma[corb_offset + 3],
            ]);
            let (response, codec) = self.codec_response(command);
            let old_rirb_wp = (MmioAccess::read16(&mut self.mmio, RIRBWP) & 0xff) as usize;
            let index = (old_rirb_wp + 1) % RIRB_ENTRIES;
            if let Some(offset) = self.dma_offset(RIRB_BASE + (index * 8) as u64) {
                self.dma[offset..offset + 4].copy_from_slice(&response.to_le_bytes());
                self.dma[offset + 4..offset + 8].copy_from_slice(&codec.to_le_bytes());
            }
            MmioAccess::write16(&mut self.mmio, RIRBWP, index as u16);
        }
    }

    impl MmioAccess for MockHda {
        fn read32(&mut self, offset: usize) -> u32 {
            if offset == SD_CTL
                || (offset >= STREAM_BASE && (offset - STREAM_BASE) % STREAM_STRIDE == SD_CTL)
            {
                let value = self.mmio.read32(offset);
                if self.descriptor_error && value & SD_CTL_RUN != 0 {
                    return value | (u32::from(SD_STS_DESC_ERR as u8) << 24);
                }
                return value;
            }
            self.mmio.read32(offset)
        }

        fn write8(&mut self, offset: usize, value: u8) {
            let aligned = offset & !3;
            let shift = (offset & 3) * 8;
            let old = self.read32(aligned);
            let mut new_byte = value;
            if offset == RIRBSTS {
                // RIRB status bits are write-one-to-clear.
                let current = ((old >> shift) & 0xff) as u8;
                let clear = value & (RBSTS_IRQ | RBSTS_OVERRUN) as u8;
                new_byte = current & !clear;
            }
            let merged = (old & !(0xffu32 << shift)) | (u32::from(new_byte) << shift);
            self.write32(aligned, merged);
        }

        fn write16(&mut self, offset: usize, value: u16) {
            let aligned = offset & !3;
            let shift = (offset & 3) * 8;
            let old = self.read32(aligned);
            let mut new_value = value;
            if offset == STATESTS {
                // Codec state-change bits are write-one-to-clear.
                let current = ((old >> shift) & 0xffff) as u16;
                new_value = current & !(value & 0x7fff);
            }
            let merged = (old & !(0xffffu32 << shift)) | (u32::from(new_value) << shift);
            self.write32(aligned, merged);
        }

        fn write32(&mut self, offset: usize, value: u32) {
            if offset == INTSTS {
                // Interrupt status is write-one-to-clear.
                self.mmio.write32(offset, 0);
                return;
            }
            if offset == SD_CTL
                || (offset >= STREAM_BASE && (offset - STREAM_BASE) % STREAM_STRIDE == SD_CTL)
            {
                let old = self.mmio.read32(offset);
                let clear_status = ((value >> 24) & 0xff) & (SD_CTL_ERROR_BITS & 0xff);
                let old_status = (old >> 24) & 0xff;
                let new_status = old_status & !clear_status;
                self.mmio
                    .write32(offset, (value & 0x00ff_ffff) | (new_status << 24));
                return;
            }
            self.mmio.write32(offset, value);
            if offset == CORBWP {
                let low = value & 0xffff;
                if low != 0 && low < CORB_ENTRIES as u32 {
                    self.synth_response();
                }
            }
        }
    }

    impl DmaMemory for MockHda {
        fn read_u8(&self, address: u64) -> Option<u8> {
            let offset = self.dma_offset(address)?;
            self.dma.get(offset).copied()
        }

        fn write_u8(&mut self, address: u64, value: u8) -> bool {
            let Some(offset) = self.dma_offset(address) else {
                return false;
            };
            let Some(slot) = self.dma.get_mut(offset) else {
                return false;
            };
            *slot = value;
            true
        }
    }

    fn running_controller() -> (HdaController, MockHda) {
        let mut bus = MockHda::new();
        let mut controller = HdaController::probe(&mut bus).expect("probe");
        controller.reset(&mut bus).expect("reset");
        controller
            .setup_command_rings(
                &mut bus,
                HdaCorBMemory {
                    corb: CORB_BASE,
                    rirb: RIRB_BASE,
                },
            )
            .expect("rings");
        (controller, bus)
    }

    fn memory() -> HdaCorBMemory {
        HdaCorBMemory {
            corb: CORB_BASE,
            rirb: RIRB_BASE,
        }
    }

    #[test]
    fn probe_parses_capabilities() {
        let mut bus = MockHda::new();
        let controller = HdaController::probe(&mut bus).expect("probe");
        let caps = controller.capabilities();
        assert_eq!(caps.version_major, 1);
        assert_eq!(caps.version_minor, 0);
        assert_eq!(caps.input_streams, 4);
        assert_eq!(caps.output_streams, 4);
        assert!(caps.has_output_streams());
        assert!(caps.supports_64bit_dma);
        assert_eq!(controller.state(), HdaState::Probed);
        let mut bad = MockHda::new();
        bad.mmio.write8(VMAJ, 2);
        assert_eq!(
            HdaController::probe(&mut bad).err(),
            Some(HdaError::InvalidCapability)
        );
        let mut no_out = MockHda::new();
        no_out.mmio.write16(GCAP, 0x0401);
        assert_eq!(
            HdaController::probe(&mut no_out).err(),
            Some(HdaError::InvalidCapability)
        );
    }

    #[test]
    fn reset_and_ring_setup_program_registers() {
        let (controller, mut bus) = running_controller();
        assert_eq!(controller.state(), HdaState::Running);
        let gctl = bus.mmio.read32(GCTL);
        assert_eq!(gctl & GCTL_RESET, GCTL_RESET);
        assert_eq!(bus.mmio.read64(CORBLBASE), CORB_BASE);
        assert_eq!(bus.mmio.read64(RIRBLBASE), RIRB_BASE);
        assert_eq!(bus.mmio.read8(CORBSIZE) & 0x0f, CORB_SIZE_256 as u8);
        assert_eq!(bus.mmio.read8(RIRBSIZE) & 0x0f, CORB_SIZE_256 as u8);
        assert_eq!(bus.mmio.read8(CORBCTL), CORBCTL_RUN as u8);
        assert_eq!(bus.mmio.read8(RIRBCTL), (RBCTL_IRQ_EN | RBCTL_DMA_EN) as u8);
        assert_eq!(
            bus.mmio.read32(INTCTL) & (INTCTL_GLOBAL_EN | INTCTL_CTRL_EN),
            INTCTL_GLOBAL_EN | INTCTL_CTRL_EN
        );
        assert_eq!(bus.mmio.read16(CORBWP), 0);
        assert_eq!(bus.mmio.read16(CORBRP), 0);
        assert_eq!(bus.mmio.read16(RIRBWP), 0);
        assert_eq!(bus.mmio.read16(RINTCNT), 1);
    }

    #[test]
    fn setup_rejects_unaligned_hash_and_overlap_memory() {
        let mut bus = MockHda::new();
        let mut controller = HdaController::probe(&mut bus).unwrap();
        controller.reset(&mut bus).unwrap();
        assert_eq!(
            controller.setup_command_rings(
                &mut bus,
                HdaCorBMemory {
                    corb: CORB_BASE + 4,
                    rirb: RIRB_BASE
                }
            ),
            Err(HdaError::InvalidMemory)
        );
        // RIRB is 2048 bytes; placing RIRB 512 bytes after CORB overlaps.
        assert_eq!(
            controller.setup_command_rings(
                &mut bus,
                HdaCorBMemory {
                    corb: CORB_BASE,
                    rirb: CORB_BASE + 512
                }
            ),
            Err(HdaError::InvalidMemory)
        );
    }

    #[test]
    fn reset_times_out_when_reset_bit_never_clears() {
        struct StuckBus(MockHda);
        impl MmioAccess for StuckBus {
            fn read32(&mut self, offset: usize) -> u32 {
                if offset == GCTL {
                    GCTL_RESET
                } else {
                    self.0.read32(offset)
                }
            }
            fn write32(&mut self, offset: usize, value: u32) {
                self.0.write32(offset, value);
            }
        }
        impl DmaMemory for StuckBus {
            fn read_u8(&self, address: u64) -> Option<u8> {
                self.0.read_u8(address)
            }
            fn write_u8(&mut self, address: u64, value: u8) -> bool {
                self.0.write_u8(address, value)
            }
        }
        let mut bus = StuckBus(MockHda::new());
        let mut controller = HdaController::probe(&mut bus).unwrap();
        assert_eq!(controller.reset(&mut bus), Err(HdaError::Timeout));
        assert_eq!(controller.state(), HdaState::Faulted);
    }

    #[test]
    fn verb_encoding_and_corb_rirb_roundtrip() {
        assert_eq!(
            HdaController::encode_verb(0, 2, VERB_GET_PARAMETER, PARAM_SUBORDINATE_COUNT),
            0x002F_0004
        );
        assert_eq!(
            HdaController::encode_verb16(0, 2, 2, FORMAT_48K_STEREO_16),
            0x0022_0011
        );
        let (mut controller, mut bus) = running_controller();
        let response = controller
            .get_parameter(&mut bus, 0, 0, PARAM_SUBORDINATE_COUNT)
            .expect("response");
        assert_eq!(response, 0x0001_0001);
        assert_eq!(controller.responses(), 1);
        assert_eq!(controller.corb_write_pointer, 1);
        // First RIRB response is written to slot 1, so the next read is slot 2.
        assert_eq!(controller.rirb_read_pointer, 2);
        // Next command uses CORB slot 1 and RIRB slot 2.
        let second = controller
            .get_parameter(&mut bus, 0, 1, PARAM_SUBORDINATE_COUNT)
            .expect("response");
        assert_eq!(second, 0x0002_0002);
        assert_eq!(controller.corb_write_pointer, 2);
        assert_eq!(controller.rirb_read_pointer, 3);
    }

    #[test]
    fn verb_timeout_and_wrong_codec_are_bounded() {
        let (mut controller, mut bus) = running_controller();
        bus.fail_responses = true;
        assert_eq!(
            controller.get_parameter(&mut bus, 0, 0, PARAM_SUBORDINATE_COUNT),
            Err(HdaError::NoResponse)
        );
        assert_eq!(controller.timeouts(), 1);
        assert_eq!(controller.state(), HdaState::Running);

        let (mut controller, mut bus) = running_controller();
        bus.corrupt_codec_address = true;
        assert_eq!(
            controller.get_parameter(&mut bus, 0, 0, PARAM_SUBORDINATE_COUNT),
            Err(HdaError::WrongCodec)
        );
        assert_eq!(controller.responses(), 1);
    }

    #[test]
    fn verb_rejects_invalid_codec_and_bad_state() {
        let (mut controller, mut bus) = running_controller();
        assert_eq!(
            controller.get_parameter(&mut bus, 15, 0, PARAM_VENDOR_ID),
            Err(HdaError::InvalidVerb)
        );
        let mut fresh_bus = MockHda::new();
        let mut fresh = HdaController::probe(&mut fresh_bus).unwrap();
        assert_eq!(
            fresh.get_parameter(&mut fresh_bus, 0, 0, PARAM_VENDOR_ID),
            Err(HdaError::BadState)
        );
        assert_eq!(
            fresh.setup_command_rings(&mut fresh_bus, memory()),
            Err(HdaError::BadState)
        );
    }

    #[test]
    fn enumerate_codec_finds_dac_and_output_pin() {
        let (mut controller, mut bus) = running_controller();
        let topology = controller.enumerate_codec(&mut bus, 0).expect("topology");
        assert_eq!(topology.codec_address, 0);
        assert_eq!(topology.widget_count, 2);
        assert_eq!(topology.output_dac, Some(2));
        assert_eq!(topology.output_pin, Some(3));
        let dac = topology.widget(2).unwrap();
        assert!(dac.supports_48k_pcm16());
        let pin = topology.widget(3).unwrap();
        assert!(pin.is_output_pin());
    }

    #[test]
    fn enumerate_codec_reports_missing_output_capabilities() {
        let (mut controller, mut bus) = running_controller();
        bus.codec_present = false;
        assert_eq!(
            controller.enumerate_codec(&mut bus, 0),
            Err(HdaError::NoResponse)
        );
    }

    #[test]
    fn configure_output_path_programs_converter_and_pin() {
        let (mut controller, mut bus) = running_controller();
        let topology = controller.enumerate_codec(&mut bus, 0).unwrap();
        let before = controller.responses();
        // Three verbs for stream/channel, format, power, pin + EAPD (pin cap
        // in mock has no EAPD bit, so four).
        controller
            .configure_output_path(&mut bus, &topology, 1, 0)
            .expect("configure path");
        assert_eq!(controller.responses(), before + 4);
        assert_eq!(
            controller.configure_output_path(&mut bus, &topology, 0, 0),
            Err(HdaError::InvalidStream)
        );
    }

    #[test]
    fn program_output_stream_writes_bdl_and_registers() {
        let (mut controller, mut bus) = running_controller();
        let buffer_length = 4096usize;
        let info = controller
            .program_output_stream(&mut bus, 0, 3, BUFFER_BASE, buffer_length, BDL_BASE)
            .expect("program stream");
        assert_eq!(info.output_index, 0);
        assert_eq!(info.stream_tag, 3);
        assert_eq!(info.format, FORMAT_48K_STEREO_16);
        assert_eq!(info.bdl_entries, 1);
        assert_eq!(info.descriptor_offset, STREAM_BASE + 4 * STREAM_STRIDE);
        let base = info.descriptor_offset;
        assert_eq!(bus.mmio.read32(base + SD_CBL), buffer_length as u32);
        assert_eq!(bus.mmio.read16(base + SD_LVI), 0);
        assert_eq!(bus.mmio.read16(base + SD_FORMAT), FORMAT_48K_STEREO_16);
        assert_eq!(bus.mmio.read64(base + SD_BDLPL), BDL_BASE);
        assert_eq!(bus.mmio.read32(base + SD_CTL) & SD_CTL_RUN, 0);
        assert_eq!(
            bus.mmio.read32(base + SD_CTL) & SD_CTL_STREAM_TAG_MASK,
            3 << 20
        );
        let offset = (BDL_BASE - DMA_BASE) as usize;
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bus.dma[offset..offset + 16]);
        let entry = BdlEntry::from_bytes(&raw);
        assert_eq!(entry.address, BUFFER_BASE);
        assert_eq!(entry.length, 4096);
        assert_eq!(entry.flags, 1);
    }

    #[test]
    fn program_output_stream_splits_large_buffer_and_validates() {
        let (mut controller, mut bus) = running_controller();
        let info = controller
            .program_output_stream(&mut bus, 1, 1, BUFFER_BASE, 20 * 1024, BDL_BASE)
            .expect("two entries");
        assert_eq!(info.bdl_entries, 2);
        assert_eq!(bus.mmio.read16(info.descriptor_offset + SD_LVI), 1);
        assert_eq!(
            bus.mmio.read16(info.descriptor_offset + SD_FORMAT),
            FORMAT_48K_STEREO_16
        );
        let offset = (BDL_BASE - DMA_BASE) as usize;
        let first_offset = offset;
        let second_offset = offset + 16;
        let mut first = [0u8; 16];
        let mut second = [0u8; 16];
        first.copy_from_slice(&bus.dma[first_offset..first_offset + 16]);
        second.copy_from_slice(&bus.dma[second_offset..second_offset + 16]);
        let first = BdlEntry::from_bytes(&first);
        let second = BdlEntry::from_bytes(&second);
        assert_eq!(first.length as usize, BDL_ENTRY_MAX_BYTES);
        assert_eq!(first.flags, 0);
        assert_eq!(second.address, BUFFER_BASE + BDL_ENTRY_MAX_BYTES as u64);
        assert_eq!(second.length, 4096);
        assert_eq!(second.flags, 1);

        assert_eq!(
            controller.program_output_stream(&mut bus, 4, 1, BUFFER_BASE, 4096, BDL_BASE),
            Err(HdaError::InvalidStream)
        );
        assert_eq!(
            controller.program_output_stream(&mut bus, 0, 0, BUFFER_BASE, 4096, BDL_BASE),
            Err(HdaError::InvalidStream)
        );
        assert_eq!(
            controller.program_output_stream(&mut bus, 0, 1, BUFFER_BASE + 4, 4096, BDL_BASE),
            Err(HdaError::InvalidStream)
        );
        assert_eq!(
            controller.program_output_stream(&mut bus, 0, 1, BUFFER_BASE, 4097, BDL_BASE),
            Err(HdaError::InvalidStream)
        );
        assert_eq!(
            controller.program_output_stream(
                &mut bus,
                0,
                1,
                BUFFER_BASE,
                MAX_OUTPUT_BUFFER_BYTES + 4,
                BDL_BASE
            ),
            Err(HdaError::InvalidStream)
        );
    }

    #[test]
    fn stream_start_stop_position_and_error_handling() {
        let (mut controller, mut bus) = running_controller();
        controller
            .program_output_stream(&mut bus, 0, 2, BUFFER_BASE, 4096, BDL_BASE)
            .unwrap();
        assert_eq!(controller.start_stream(&mut bus), Ok(()));
        let base = STREAM_BASE + 4 * STREAM_STRIDE;
        assert_eq!(bus.mmio.read32(base + SD_CTL) & SD_CTL_RUN, SD_CTL_RUN);
        bus.mmio.write32(base + SD_LPIB, 512);
        assert_eq!(controller.position_bytes(&mut bus), Ok(512));
        bus.mmio.write8(base + SD_STS, SD_STS_COMPLETE as u8);
        let status = controller.read_stream_status(&mut bus, 0).unwrap();
        assert!(status.complete);
        let acked = controller.ack_stream_status(&mut bus, 0).unwrap();
        assert!(!acked.complete);
        assert_eq!(controller.stop_stream(&mut bus), Ok(()));
        assert_eq!(bus.mmio.read32(base + SD_CTL) & SD_CTL_RUN, 0);

        let (mut controller, mut bus) = running_controller();
        bus.descriptor_error = true;
        controller
            .program_output_stream(&mut bus, 0, 2, BUFFER_BASE, 4096, BDL_BASE)
            .unwrap();
        assert_eq!(
            controller.start_stream(&mut bus),
            Err(HdaError::StreamError)
        );
        assert_eq!(controller.state(), HdaState::Faulted);
    }

    #[test]
    fn interrupts_and_codec_changes_are_acknowledged() {
        let (controller, mut bus) = running_controller();
        bus.mmio.write32(INTSTS, INTSTS_GIS | 0x3);
        bus.mmio.write8(RIRBSTS, (RBSTS_IRQ | RBSTS_OVERRUN) as u8);
        let old = controller.ack_interrupts(&mut bus);
        assert!(old & INTSTS_GIS != 0);
        assert_eq!(bus.mmio.read32(INTSTS), 0);
        assert_eq!(bus.mmio.read8(RIRBSTS), 0);
        bus.mmio.write16(STATESTS, 1 << 1);
        assert_eq!(controller.take_codec_state_changes(&mut bus), 1 << 1);
        assert_eq!(controller.take_codec_state_changes(&mut bus), 0);
        assert_eq!(bus.mmio.read16(STATESTS), 0);
    }

    #[test]
    fn controller_uses_spec_register_widths_and_offsets() {
        struct StrictBus(MockHda);
        impl MmioAccess for StrictBus {
            fn read32(&mut self, offset: usize) -> u32 {
                assert_eq!(offset % 4, 0, "32-bit read at unaligned offset {offset:#x}");
                self.0.read32(offset)
            }
            fn write32(&mut self, offset: usize, value: u32) {
                assert_eq!(
                    offset % 4,
                    0,
                    "32-bit write at unaligned offset {offset:#x}"
                );
                self.0.write32(offset, value);
            }
            fn read8(&mut self, offset: usize) -> u8 {
                self.0.read8(offset)
            }
            fn write8(&mut self, offset: usize, value: u8) {
                self.0.write8(offset, value);
            }
            fn read16(&mut self, offset: usize) -> u16 {
                assert_eq!(offset % 2, 0, "16-bit read at unaligned offset {offset:#x}");
                self.0.read16(offset)
            }
            fn write16(&mut self, offset: usize, value: u16) {
                assert_eq!(
                    offset % 2,
                    0,
                    "16-bit write at unaligned offset {offset:#x}"
                );
                self.0.write16(offset, value);
            }
        }
        impl DmaMemory for StrictBus {
            fn read_u8(&self, address: u64) -> Option<u8> {
                self.0.read_u8(address)
            }
            fn write_u8(&mut self, address: u64, value: u8) -> bool {
                self.0.write_u8(address, value)
            }
        }

        let mut bus = StrictBus(MockHda::new());
        let mut controller = HdaController::probe(&mut bus).expect("probe");
        controller.reset(&mut bus).expect("reset");
        controller
            .setup_command_rings(&mut bus, memory())
            .expect("rings");
        let topology = controller.enumerate_codec(&mut bus, 0).expect("codec");
        controller
            .configure_output_path(&mut bus, &topology, 1, 0)
            .expect("path");
        controller
            .program_output_stream(&mut bus, 0, 1, BUFFER_BASE, 4096, BDL_BASE)
            .expect("stream");
        controller.start_stream(&mut bus).expect("start");
        let _ = controller.ack_interrupts(&mut bus);
        let _ = controller.take_codec_state_changes(&mut bus);
    }

    #[test]
    fn bdl_entry_roundtrip_and_error_text() {
        let entry = BdlEntry {
            address: 0x1234_5000,
            length: 4096,
            flags: 1,
        };
        assert_eq!(BdlEntry::from_bytes(&entry.to_bytes()), entry);
        assert_eq!(HdaController::pcm_format_48k_stereo16(), 0x0011);
        for error in [
            HdaError::InvalidCapability,
            HdaError::BadState,
            HdaError::Timeout,
            HdaError::InvalidMemory,
            HdaError::InvalidStream,
            HdaError::DmaFault,
            HdaError::NoResponse,
            HdaError::WrongCodec,
            HdaError::NoOutputDac,
            HdaError::NoOutputPin,
            HdaError::UnsupportedFormat,
            HdaError::StreamError,
            HdaError::TooManyWidgets,
            HdaError::InvalidVerb,
        ] {
            assert!(!error.description().is_empty());
        }
    }
}
