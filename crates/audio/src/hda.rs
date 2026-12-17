//! Host-testable Intel High Definition Audio controller, stream and endpoint
//! model.
//!
//! This module models register layouts, stream-descriptor state, a bounded
//! buffer-descriptor list, PCM stream format encoding, codec/endpoint
//! discovery, output selection and audio-unavailable reporting. It uses
//! synthetic codec and endpoint records and never accesses MMIO or hardware.
//! QEMU playback evidence is a separate requirement and is not provided by
//! this model.

/// Size of the modeled HDA MMIO register window.
pub const HDA_MMIO_BYTES: usize = 0x4000;
/// Number of modeled output stream descriptors.
pub const MAX_OUTPUT_STREAMS: u8 = 4;
/// Maximum descriptors in one buffer descriptor list.
pub const MAX_BDL_ENTRIES: usize = 32;
/// Maximum endpoints in the synthetic endpoint table.
pub const MAX_ENDPOINTS: usize = 8;
/// Maximum codec addresses in HDA.
pub const MAX_CODEC_ADDRESSES: usize = 15;

// Global controller register offsets.
pub const REG_GCAP: usize = 0x00;
pub const REG_VMIN: usize = 0x02;
pub const REG_VMAJ: usize = 0x03;
pub const REG_OUTPAY: usize = 0x04;
pub const REG_INPAY: usize = 0x06;
pub const REG_GCTL: usize = 0x08;
pub const REG_WAKEEN: usize = 0x0c;
pub const REG_STATESTS: usize = 0x0e;
pub const REG_GSTS: usize = 0x10;
pub const REG_OUTSTRMPAY: usize = 0x18;
pub const REG_INSTRMPAY: usize = 0x1a;
pub const REG_INTCTL: usize = 0x20;
pub const REG_INTSTS: usize = 0x24;
pub const REG_WALLCLK: usize = 0x30;

// Stream descriptor offsets relative to the stream base.
pub const STREAM_DESCRIPTOR_BASE: usize = 0x80;
pub const STREAM_DESCRIPTOR_STRIDE: usize = 0x20;
pub const SD_CTL: usize = 0x00;
pub const SD_STS: usize = 0x03;
pub const SD_LPIB: usize = 0x04;
pub const SD_CBL: usize = 0x08;
pub const SD_LVI: usize = 0x0c;
pub const SD_FMT: usize = 0x12;
pub const SD_BDLPL: usize = 0x18;
pub const SD_BDLPU: usize = 0x1c;

// Global capability and control bits.
pub const GCAP_64OK: u16 = 1 << 0;
pub const GCAP_BSS_SHIFT: u16 = 3;
pub const GCAP_ISS_SHIFT: u16 = 8;
pub const GCAP_OSS_SHIFT: u16 = 12;
pub const GCTL_RESET: u32 = 1 << 0;
pub const GCTL_FCNTRL: u32 = 1 << 1;
pub const GCTL_UNSOL: u32 = 1 << 8;
pub const INTCTL_GLOBAL_ENABLE: u32 = 1 << 31;
pub const INTCTL_CONTROLLER_ENABLE: u32 = 1 << 30;
pub const INTSTS_GLOBAL: u32 = 1 << 31;

// Stream descriptor bits.
pub const SD_CTL_SRST: u32 = 1 << 0;
pub const SD_CTL_RUN: u32 = 1 << 1;
pub const SD_CTL_STREAM_TAG_SHIFT: u32 = 20;
pub const SD_CTL_STREAM_TAG_MASK: u32 = 0x000f_0000;
pub const SD_STS_COMPLETE: u16 = 1 << 2;
pub const SD_STS_FIFO_ERROR: u16 = 1 << 3;
pub const SD_STS_DESCRIPTOR_ERROR: u16 = 1 << 4;
pub const SD_STS_FIFO_READY: u16 = 1 << 5;

/// PCM stream format for 48 kHz, 16-bit stereo.
pub const PCM_48K_16BIT_STEREO: u16 = 0x0011;

const GCTL_WRITE_MASK: u32 = GCTL_RESET | GCTL_FCNTRL | GCTL_UNSOL;
const INTCTL_WRITE_MASK: u32 = INTCTL_GLOBAL_ENABLE | INTCTL_CONTROLLER_ENABLE | 0x0000_00ff;
const BDL_ENTRY_BYTES: usize = 16;

/// HDA model error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HdaError {
    /// A register offset is outside the modeled BAR window.
    OffsetOutOfRange,
    /// A register access is not naturally aligned.
    UnalignedAccess,
    /// The register is not modeled or does not support this access width.
    UnsupportedRegister,
    /// The register is read-only.
    ReadOnlyRegister,
    /// A write contains reserved or unsupported bits.
    InvalidRegisterValue,
    /// The stream index is outside 1..=4.
    InvalidStream,
    /// The PCM format is not supported by this model.
    UnsupportedFormat,
    /// A buffer descriptor has an invalid address, length or flag.
    InvalidDescriptor,
    /// A buffer descriptor list is empty, full or too large.
    InvalidBdl,
    /// The operation is not allowed in the current stream state.
    InvalidState,
    /// No codec is present at the requested address.
    NoCodec,
    /// No usable output endpoint exists.
    NoOutputEndpoint,
    /// The endpoint identifier does not exist.
    EndpointNotFound,
    /// The endpoint exists but is not a connected output.
    EndpointUnavailable,
    /// The persistent default-output table is full.
    DefaultTableFull,
    /// A numeric value is out of its accepted range.
    ValueOutOfRange,
    /// Checked arithmetic overflow.
    Overflow,
}

impl core::fmt::Display for HdaError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(match self {
            Self::OffsetOutOfRange => "HDA offset is out of range",
            Self::UnalignedAccess => "HDA register access is unaligned",
            Self::UnsupportedRegister => "unsupported HDA register access",
            Self::ReadOnlyRegister => "HDA register is read-only",
            Self::InvalidRegisterValue => "invalid HDA register value",
            Self::InvalidStream => "invalid HDA stream index",
            Self::UnsupportedFormat => "unsupported HDA PCM format",
            Self::InvalidDescriptor => "invalid HDA buffer descriptor",
            Self::InvalidBdl => "invalid HDA buffer descriptor list",
            Self::InvalidState => "HDA stream state does not allow the operation",
            Self::NoCodec => "no HDA codec is present",
            Self::NoOutputEndpoint => "no HDA output endpoint is available",
            Self::EndpointNotFound => "HDA endpoint was not found",
            Self::EndpointUnavailable => "HDA endpoint is not a connected output",
            Self::DefaultTableFull => "HDA default-output table is full",
            Self::ValueOutOfRange => "HDA value is out of range",
            Self::Overflow => "HDA arithmetic overflow",
        })
    }
}

/// One 48 kHz 16-bit PCM stream format.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HdaPcmFormat {
    pub sample_rate: u32,
    pub channels: u8,
    pub bits_per_sample: u8,
}

impl HdaPcmFormat {
    /// Canonical 48 kHz 16-bit stereo format.
    pub const PCM_48K_16BIT_STEREO: Self = Self {
        sample_rate: 48_000,
        channels: 2,
        bits_per_sample: 16,
    };

    /// Encodes this format into the 16-bit `SDnFMT` register layout:
    /// channels-1 in bits 3:0, bits-per-sample code in bits 6:4, sample base
    /// in bit 14, multiplier in bits 13:11, divisor in bits 10:8 and type in
    /// bit 15.
    pub fn encode(self) -> Result<u16, HdaError> {
        if self.sample_rate != 48_000 {
            return Err(HdaError::UnsupportedFormat);
        }
        if !(1..=2).contains(&self.channels) {
            return Err(HdaError::UnsupportedFormat);
        }
        if self.bits_per_sample != 16 {
            return Err(HdaError::UnsupportedFormat);
        }
        let channels_field = u16::from(self.channels - 1);
        Ok(channels_field | (1 << 4))
    }

    /// Decodes an `SDnFMT` register value. Only 48 kHz 16-bit mono or stereo
    /// PCM is accepted; non-PCM, 44.1 kHz base and all other fields reject.
    pub fn decode(register: u16) -> Result<Self, HdaError> {
        if register & 0x8000 != 0 {
            return Err(HdaError::UnsupportedFormat);
        }
        if register & 0x4000 != 0 {
            return Err(HdaError::UnsupportedFormat);
        }
        if register & 0x7f00 != 0 {
            return Err(HdaError::UnsupportedFormat);
        }
        if register & 0x0080 != 0 {
            return Err(HdaError::UnsupportedFormat);
        }
        let bits_code = (register >> 4) & 0x7;
        if bits_code != 1 {
            return Err(HdaError::UnsupportedFormat);
        }
        let channels = (register & 0x000f)
            .checked_add(1)
            .filter(|channels| *channels <= 2)
            .ok_or(HdaError::UnsupportedFormat)? as u8;
        Ok(Self {
            sample_rate: 48_000,
            channels,
            bits_per_sample: 16,
        })
    }
}

/// One 16-byte HDA buffer descriptor list entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferDescriptor {
    /// Physical buffer address. Must be non-zero and 4-byte aligned.
    pub address: u64,
    /// Buffer length in bytes. Must be non-zero and a multiple of 4.
    pub length: u32,
    /// Interrupt on completion flag.
    pub ioc: bool,
}

impl BufferDescriptor {
    /// Validates this descriptor.
    pub fn validate(&self) -> Result<(), HdaError> {
        if self.address == 0 || self.address & 0x3 != 0 {
            return Err(HdaError::InvalidDescriptor);
        }
        if self.length == 0 || self.length & 0x3 != 0 {
            return Err(HdaError::InvalidDescriptor);
        }
        Ok(())
    }

    /// Encodes the descriptor into 16 little-endian bytes:
    /// address low, address high, length, flags (bit 0 = IOC).
    pub fn encode(&self) -> Result<[u8; BDL_ENTRY_BYTES], HdaError> {
        self.validate()?;
        let mut out = [0u8; BDL_ENTRY_BYTES];
        out[0..8].copy_from_slice(&self.address.to_le_bytes());
        out[8..12].copy_from_slice(&self.length.to_le_bytes());
        let flags = if self.ioc { 1u32 } else { 0u32 };
        out[12..16].copy_from_slice(&flags.to_le_bytes());
        Ok(out)
    }

    /// Decodes and validates one 16-byte descriptor.
    pub fn decode(bytes: &[u8; BDL_ENTRY_BYTES]) -> Result<Self, HdaError> {
        let address = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        let length = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let flags = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        if flags & !1 != 0 {
            return Err(HdaError::InvalidDescriptor);
        }
        let descriptor = Self {
            address,
            length,
            ioc: flags & 1 != 0,
        };
        descriptor.validate()?;
        Ok(descriptor)
    }
}

/// Fixed-capacity buffer descriptor list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferDescriptorList {
    entries: [BufferDescriptor; MAX_BDL_ENTRIES],
    len: usize,
}

impl BufferDescriptorList {
    /// Empty descriptor list.
    pub const fn new() -> Self {
        Self {
            entries: [BufferDescriptor {
                address: 0,
                length: 0,
                ioc: false,
            }; MAX_BDL_ENTRIES],
            len: 0,
        }
    }

    /// Number of valid entries.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no descriptor is stored.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Appends one validated descriptor.
    pub fn push(&mut self, descriptor: BufferDescriptor) -> Result<(), HdaError> {
        descriptor.validate()?;
        if self.len >= MAX_BDL_ENTRIES {
            return Err(HdaError::InvalidBdl);
        }
        self.entries[self.len] = descriptor;
        self.len += 1;
        Ok(())
    }

    /// Returns one descriptor by index.
    pub fn get(&self, index: usize) -> Option<BufferDescriptor> {
        if index < self.len {
            Some(self.entries[index])
        } else {
            None
        }
    }

    /// Valid entries as a slice.
    pub fn as_slice(&self) -> &[BufferDescriptor] {
        &self.entries[..self.len]
    }

    /// Total bytes across all descriptors with checked arithmetic.
    pub fn total_bytes(&self) -> Result<u32, HdaError> {
        let mut total = 0u32;
        for descriptor in self.as_slice() {
            total = total
                .checked_add(descriptor.length)
                .ok_or(HdaError::Overflow)?;
        }
        Ok(total)
    }
}

impl Default for BufferDescriptorList {
    fn default() -> Self {
        Self::new()
    }
}

/// Stream lifecycle state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamState {
    /// Stream reset is asserted and configuration is cleared.
    Reset,
    /// Format and BDL are validated and the stream can start.
    Ready,
    /// Stream is running and can advance.
    Running,
    /// Stream is paused with its position and configuration kept.
    Paused,
    /// A FIFO or descriptor error stopped the stream.
    Error,
}

/// Stream error cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamErrorKind {
    /// FIFO underrun/overrun condition.
    FifoError,
    /// Buffer descriptor list error.
    DescriptorError,
}

/// Result of advancing a running stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamProgress {
    /// Bytes consumed by this call.
    pub bytes_consumed: u32,
    /// Cyclic buffers whose IOC boundary completed in this call.
    pub completed_buffers: u32,
    /// Updated link position inside the cyclic buffer.
    pub link_position: u32,
    /// True when at least one IOC completion raised the status bit.
    pub interrupted: bool,
}

/// Complete modeled state of one output stream descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamDescriptor {
    index: u8,
    state: StreamState,
    format: Option<HdaPcmFormat>,
    bdl: BufferDescriptorList,
    control: u32,
    status: u16,
    link_position: u32,
    cyclic_buffer_length: u32,
    last_valid_index: u16,
    completed_buffers: u64,
    error: Option<StreamErrorKind>,
}

impl StreamDescriptor {
    const RESET: Self = Self {
        index: 0,
        state: StreamState::Reset,
        format: None,
        bdl: BufferDescriptorList::new(),
        control: SD_CTL_SRST,
        status: 0,
        link_position: 0,
        cyclic_buffer_length: 0,
        last_valid_index: 0,
        completed_buffers: 0,
        error: None,
    };

    const fn with_index(index: u8) -> Self {
        let mut stream = Self::RESET;
        stream.index = index;
        stream
    }

    /// Creates a reset stream for index 1..=4.
    pub fn new(index: u8) -> Result<Self, HdaError> {
        validate_stream_index(index)?;
        Ok(Self::with_index(index))
    }

    /// Stream index 1..=4.
    pub const fn index(&self) -> u8 {
        self.index
    }

    /// Current state.
    pub const fn state(&self) -> StreamState {
        self.state
    }

    /// Configured PCM format, if any.
    pub const fn format(&self) -> Option<HdaPcmFormat> {
        self.format
    }

    /// Configured buffer descriptor list.
    pub const fn bdl(&self) -> &BufferDescriptorList {
        &self.bdl
    }

    /// Raw modeled `SDnCTL` value.
    pub const fn control(&self) -> u32 {
        self.control
    }

    /// Raw modeled `SDnSTS` value.
    pub const fn status(&self) -> u16 {
        self.status
    }

    /// Current link position in bytes.
    pub const fn link_position(&self) -> u32 {
        self.link_position
    }

    /// Cyclic buffer length in bytes.
    pub const fn cyclic_buffer_length(&self) -> u32 {
        self.cyclic_buffer_length
    }

    /// Last valid descriptor index.
    pub const fn last_valid_index(&self) -> u16 {
        self.last_valid_index
    }

    /// Number of completed cyclic buffers since configuration/reset.
    pub const fn completed_buffers(&self) -> u64 {
        self.completed_buffers
    }

    /// Last fault, if any.
    pub const fn error(&self) -> Option<StreamErrorKind> {
        self.error
    }

    /// Returns the absolute BAR offset of the stream descriptor base.
    pub fn descriptor_offset(index: u8) -> Result<usize, HdaError> {
        validate_stream_index(index)?;
        let offset = usize::from(index)
            .checked_mul(STREAM_DESCRIPTOR_STRIDE)
            .and_then(|value| value.checked_add(STREAM_DESCRIPTOR_BASE))
            .ok_or(HdaError::Overflow)?;
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        Ok(offset)
    }

    /// Returns an absolute BAR offset for a stream descriptor register.
    pub fn register_offset(index: u8, register: usize) -> Result<usize, HdaError> {
        let base = Self::descriptor_offset(index)?;
        let offset = base.checked_add(register).ok_or(HdaError::Overflow)?;
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        Ok(offset)
    }

    /// Resets the stream and clears all configuration and status.
    pub fn reset(&mut self) {
        let index = self.index;
        *self = Self::with_index(index);
    }

    /// Validates and applies a format and buffer descriptor list.
    ///
    /// Allowed in `Reset` or `Ready`. An empty or oversized BDL and an
    /// unsupported format are rejected without changing the stream.
    pub fn configure(
        &mut self,
        format: HdaPcmFormat,
        bdl: &BufferDescriptorList,
    ) -> Result<(), HdaError> {
        if !matches!(self.state, StreamState::Reset | StreamState::Ready) {
            return Err(HdaError::InvalidState);
        }
        let encoded = format.encode()?;
        if encoded != PCM_48K_16BIT_STEREO && encoded != 0x0010 {
            return Err(HdaError::UnsupportedFormat);
        }
        if bdl.is_empty() || bdl.len() > MAX_BDL_ENTRIES {
            return Err(HdaError::InvalidBdl);
        }
        let mut validated = BufferDescriptorList::new();
        for index in 0..bdl.len() {
            let descriptor = bdl.get(index).ok_or(HdaError::InvalidBdl)?;
            validated.push(descriptor)?;
        }
        let total = validated.total_bytes()?;
        if total == 0 {
            return Err(HdaError::InvalidBdl);
        }
        let lvi = u16::try_from(validated.len() - 1).map_err(|_| HdaError::Overflow)?;
        self.format = Some(format);
        self.bdl = validated;
        self.cyclic_buffer_length = total;
        self.last_valid_index = lvi;
        self.link_position = 0;
        self.status = 0;
        self.error = None;
        self.completed_buffers = 0;
        self.control = 0;
        self.state = StreamState::Ready;
        Ok(())
    }

    /// Starts or resumes the stream.
    pub fn start(&mut self) -> Result<(), HdaError> {
        match self.state {
            StreamState::Ready | StreamState::Paused => {
                self.control |= SD_CTL_RUN;
                self.status |= SD_STS_FIFO_READY;
                self.state = StreamState::Running;
                Ok(())
            }
            _ => Err(HdaError::InvalidState),
        }
    }

    /// Pauses a running stream while keeping its format, BDL and position.
    pub fn pause(&mut self) -> Result<(), HdaError> {
        if self.state != StreamState::Running {
            return Err(HdaError::InvalidState);
        }
        self.control &= !SD_CTL_RUN;
        self.state = StreamState::Paused;
        Ok(())
    }

    /// Stops the stream and returns it to `Ready`.
    pub fn stop(&mut self) -> Result<(), HdaError> {
        if !matches!(self.state, StreamState::Running | StreamState::Paused) {
            return Err(HdaError::InvalidState);
        }
        self.control &= !SD_CTL_RUN;
        self.link_position = 0;
        self.state = StreamState::Ready;
        Ok(())
    }

    /// Advances a running stream over the cyclic buffer.
    ///
    /// `bytes` must be non-zero and no larger than one complete cyclic buffer.
    pub fn advance(&mut self, bytes: u32) -> Result<StreamProgress, HdaError> {
        if self.state != StreamState::Running {
            return Err(HdaError::InvalidState);
        }
        if bytes == 0 || bytes > self.cyclic_buffer_length {
            return Err(HdaError::ValueOutOfRange);
        }
        let bdl = self.bdl;
        let total = self.cyclic_buffer_length;
        let mut remaining = bytes;
        let mut cursor = self.link_position;
        let mut completed = 0u32;
        let mut interrupted = false;

        while remaining > 0 {
            let mut base = 0u32;
            let mut found: Option<(u32, BufferDescriptor)> = None;
            for descriptor in bdl.as_slice() {
                let end = base
                    .checked_add(descriptor.length)
                    .ok_or(HdaError::Overflow)?;
                if cursor < end {
                    found = Some((base, *descriptor));
                    break;
                }
                base = end;
            }
            let (base, descriptor) = found.ok_or(HdaError::InvalidState)?;
            let entry_end = base
                .checked_add(descriptor.length)
                .ok_or(HdaError::Overflow)?;
            let available = entry_end
                .checked_sub(cursor)
                .ok_or(HdaError::InvalidState)?;
            let take = remaining.min(available);
            cursor = cursor.checked_add(take).ok_or(HdaError::Overflow)?;
            remaining -= take;
            if cursor == entry_end && descriptor.ioc {
                self.status |= SD_STS_COMPLETE;
                completed = completed.saturating_add(1);
                interrupted = true;
            }
            if cursor == total {
                cursor = 0;
            }
        }

        self.link_position = cursor;
        self.status |= SD_STS_FIFO_READY;
        self.completed_buffers = self.completed_buffers.saturating_add(u64::from(completed));
        Ok(StreamProgress {
            bytes_consumed: bytes,
            completed_buffers: completed,
            link_position: cursor,
            interrupted,
        })
    }

    /// Injects a FIFO or descriptor error and stops the stream.
    pub fn fault(&mut self, kind: StreamErrorKind) -> Result<(), HdaError> {
        if !matches!(
            self.state,
            StreamState::Ready | StreamState::Running | StreamState::Paused
        ) {
            return Err(HdaError::InvalidState);
        }
        self.control &= !SD_CTL_RUN;
        self.error = Some(kind);
        self.status |= match kind {
            StreamErrorKind::FifoError => SD_STS_FIFO_ERROR,
            StreamErrorKind::DescriptorError => SD_STS_DESCRIPTOR_ERROR,
        };
        self.state = StreamState::Error;
        Ok(())
    }

    /// Clears status bits (write-one-to-clear style) except those raised by an
    /// active error state. Recover errors with [`Self::reset`].
    pub fn clear_status(&mut self, mask: u16) {
        if self.state == StreamState::Error {
            let kept = match self.error {
                Some(StreamErrorKind::FifoError) => SD_STS_FIFO_ERROR,
                Some(StreamErrorKind::DescriptorError) => SD_STS_DESCRIPTOR_ERROR,
                None => 0,
            };
            self.status &= !(mask & !kept);
        } else {
            self.status &= !mask;
        }
    }
}

fn validate_stream_index(index: u8) -> Result<(), HdaError> {
    if (1..=MAX_OUTPUT_STREAMS).contains(&index) {
        Ok(())
    } else {
        Err(HdaError::InvalidStream)
    }
}

/// Codec discovery record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodecInfo {
    pub address: u8,
    /// Synthetic vendor identifier used only by the host model.
    pub vendor_id: u16,
    /// Synthetic device identifier used only by the host model.
    pub device_id: u16,
}

/// Endpoint direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndpointKind {
    Output,
    Input,
}

/// One modeled HDA audio endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioEndpoint {
    pub id: u8,
    pub codec_address: u8,
    pub node_id: u8,
    pub kind: EndpointKind,
    pub connected: bool,
    pub name: &'static str,
}

/// Overall audio availability reported by the model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioStatus {
    /// A usable output endpoint is selected.
    Ready { output_endpoint: u8 },
    /// Audio cannot play.
    Unavailable { reason: AudioUnavailableReason },
}

/// Why audio playback is unavailable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioUnavailableReason {
    NoCodec,
    NoOutputEndpoint,
}

/// Persistent per-user default output choices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DefaultOutputStore<const N: usize = 4> {
    entries: [Option<DefaultOutputEntry>; N],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DefaultOutputEntry {
    user_id: u32,
    endpoint_id: u8,
}

impl<const N: usize> DefaultOutputStore<N> {
    /// Empty store.
    pub const fn new() -> Self {
        Self { entries: [None; N] }
    }

    /// Returns the saved endpoint identifier for one user.
    pub fn get(&self, user_id: u32) -> Option<u8> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.user_id == user_id)
            .map(|entry| entry.endpoint_id)
    }

    fn set(&mut self, user_id: u32, endpoint_id: u8) -> Result<(), HdaError> {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|entry| entry.user_id == user_id)
        {
            entry.endpoint_id = endpoint_id;
            return Ok(());
        }
        let free = self
            .entries
            .iter_mut()
            .find(|entry| entry.is_none())
            .ok_or(HdaError::DefaultTableFull)?;
        *free = Some(DefaultOutputEntry {
            user_id,
            endpoint_id,
        });
        Ok(())
    }
}

impl<const N: usize> Default for DefaultOutputStore<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Synthetic HDA controller model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HdaController {
    gcap: u16,
    vmin: u8,
    vmaj: u8,
    outpay: u16,
    inpay: u16,
    gctl: u32,
    wakeen: u16,
    statests: u16,
    gsts: u16,
    outstrmpay: u16,
    instrmpay: u16,
    intctl: u32,
    intsts: u32,
    streams: [StreamDescriptor; MAX_OUTPUT_STREAMS as usize],
    codecs: [Option<CodecInfo>; MAX_CODEC_ADDRESSES],
    endpoints: [Option<AudioEndpoint>; MAX_ENDPOINTS],
}

impl HdaController {
    /// Creates the synthetic QEMU-style host model.
    ///
    /// Global capabilities report four output streams, four input streams and
    /// 64-bit addressing (`GCAP = 0x4401`). One synthetic codec is present at
    /// address zero. The endpoint records are test data, not hardware probes.
    pub fn new_qemu_model() -> Self {
        let mut streams = [StreamDescriptor::RESET; MAX_OUTPUT_STREAMS as usize];
        for (position, stream) in streams.iter_mut().enumerate() {
            *stream = StreamDescriptor::with_index(position as u8 + 1);
        }
        let mut codecs = [None; MAX_CODEC_ADDRESSES];
        codecs[0] = Some(CodecInfo {
            address: 0,
            vendor_id: 0x4e4f,
            device_id: 0x0001,
        });
        let mut endpoints = [None; MAX_ENDPOINTS];
        endpoints[0] = Some(AudioEndpoint {
            id: 1,
            codec_address: 0,
            node_id: 2,
            kind: EndpointKind::Output,
            connected: true,
            name: "Synthetic Speaker",
        });
        endpoints[1] = Some(AudioEndpoint {
            id: 2,
            codec_address: 0,
            node_id: 4,
            kind: EndpointKind::Output,
            connected: true,
            name: "Synthetic Headphones",
        });
        endpoints[2] = Some(AudioEndpoint {
            id: 3,
            codec_address: 0,
            node_id: 6,
            kind: EndpointKind::Input,
            connected: true,
            name: "Synthetic Microphone",
        });
        Self {
            gcap: GCAP_64OK | (4 << GCAP_ISS_SHIFT) | (4 << GCAP_OSS_SHIFT),
            vmin: 0,
            vmaj: 1,
            outpay: 0x3c,
            inpay: 0x1d,
            gctl: 0,
            wakeen: 0,
            statests: 0x0001,
            gsts: 0,
            outstrmpay: 0x3c,
            instrmpay: 0x1d,
            intctl: 0,
            intsts: 0,
            streams,
            codecs,
            endpoints,
        }
    }

    /// Reads one 8-bit global register.
    pub fn read8(&self, offset: usize) -> Result<u8, HdaError> {
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        match offset {
            REG_VMIN => Ok(self.vmin),
            REG_VMAJ => Ok(self.vmaj),
            _ => Err(HdaError::UnsupportedRegister),
        }
    }

    /// Reads one natural-aligned 16-bit global register.
    pub fn read16(&self, offset: usize) -> Result<u16, HdaError> {
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        if offset & 1 != 0 {
            return Err(HdaError::UnalignedAccess);
        }
        match offset {
            REG_GCAP => Ok(self.gcap),
            REG_OUTPAY => Ok(self.outpay),
            REG_INPAY => Ok(self.inpay),
            REG_WAKEEN => Ok(self.wakeen),
            REG_STATESTS => Ok(self.statests),
            REG_GSTS => Ok(self.gsts),
            REG_OUTSTRMPAY => Ok(self.outstrmpay),
            REG_INSTRMPAY => Ok(self.instrmpay),
            _ => Err(HdaError::UnsupportedRegister),
        }
    }

    /// Reads one natural-aligned 32-bit global register.
    pub fn read32(&self, offset: usize) -> Result<u32, HdaError> {
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        if offset & 3 != 0 {
            return Err(HdaError::UnalignedAccess);
        }
        match offset {
            REG_GCTL => Ok(self.gctl),
            REG_INTCTL => Ok(self.intctl),
            REG_INTSTS => Ok(self.intsts),
            _ => Err(HdaError::UnsupportedRegister),
        }
    }

    /// Writes one 16-bit register. WAKESTS/STATESTS is write-one-to-clear.
    pub fn write16(&mut self, offset: usize, value: u16) -> Result<(), HdaError> {
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        if offset & 1 != 0 {
            return Err(HdaError::UnalignedAccess);
        }
        match offset {
            REG_WAKEEN => {
                if value & 0x8000 != 0 {
                    return Err(HdaError::InvalidRegisterValue);
                }
                self.wakeen = value;
                Ok(())
            }
            REG_STATESTS => {
                self.statests &= !value;
                Ok(())
            }
            REG_GCAP | REG_OUTPAY | REG_INPAY | REG_GSTS | REG_OUTSTRMPAY | REG_INSTRMPAY => {
                Err(HdaError::ReadOnlyRegister)
            }
            _ => Err(HdaError::UnsupportedRegister),
        }
    }

    /// Writes one 32-bit global register with reserved-bit checks.
    pub fn write32(&mut self, offset: usize, value: u32) -> Result<(), HdaError> {
        if offset >= HDA_MMIO_BYTES {
            return Err(HdaError::OffsetOutOfRange);
        }
        if offset & 3 != 0 {
            return Err(HdaError::UnalignedAccess);
        }
        match offset {
            REG_GCTL => {
                if value & !GCTL_WRITE_MASK != 0 {
                    return Err(HdaError::InvalidRegisterValue);
                }
                self.gctl = value;
                Ok(())
            }
            REG_INTCTL => {
                if value & !INTCTL_WRITE_MASK != 0 {
                    return Err(HdaError::InvalidRegisterValue);
                }
                self.intctl = value;
                Ok(())
            }
            REG_INTSTS => {
                self.intsts &= !value;
                Ok(())
            }
            _ => Err(HdaError::UnsupportedRegister),
        }
    }

    /// Enables or disables the global and controller interrupt-enable bits.
    pub fn set_interrupts_enabled(&mut self, enabled: bool) -> Result<(), HdaError> {
        let value = if enabled {
            INTCTL_GLOBAL_ENABLE | INTCTL_CONTROLLER_ENABLE
        } else {
            0
        };
        self.write32(REG_INTCTL, value)
    }

    /// Records one pending global interrupt status bit.
    pub fn mark_interrupt_pending(&mut self, pending: bool) {
        if pending {
            self.intsts |= INTSTS_GLOBAL;
        } else {
            self.intsts &= !INTSTS_GLOBAL;
        }
    }

    /// Returns true when the codec address exists and its STATUS bit is set.
    pub fn codec_present(&self, address: u8) -> bool {
        usize::from(address) < MAX_CODEC_ADDRESSES
            && self.statests & (1u16 << address) != 0
            && self.codecs[usize::from(address)].is_some()
    }

    /// Returns the modeled codec at one address.
    pub fn codec(&self, address: u8) -> Option<CodecInfo> {
        if self.codec_present(address) {
            self.codecs[usize::from(address)]
        } else {
            None
        }
    }

    /// Updates synthetic codec presence for testing enumeration and removal.
    pub fn set_codec_present(&mut self, address: u8, present: bool) -> Result<(), HdaError> {
        if usize::from(address) >= MAX_CODEC_ADDRESSES {
            return Err(HdaError::NoCodec);
        }
        if self.codecs[usize::from(address)].is_none() {
            return Err(HdaError::NoCodec);
        }
        if present {
            self.statests |= 1u16 << address;
        } else {
            self.statests &= !(1u16 << address);
        }
        Ok(())
    }

    /// Returns one modeled stream descriptor.
    pub fn stream(&self, index: u8) -> Result<&StreamDescriptor, HdaError> {
        validate_stream_index(index)?;
        Ok(&self.streams[usize::from(index - 1)])
    }

    /// Returns a mutable modeled stream descriptor only for internal helpers
    /// and tests through explicit stream operations below.
    fn stream_mut(&mut self, index: u8) -> Result<&mut StreamDescriptor, HdaError> {
        validate_stream_index(index)?;
        Ok(&mut self.streams[usize::from(index - 1)])
    }

    /// Configures one output stream with PCM format and descriptor list.
    pub fn configure_output_stream(
        &mut self,
        index: u8,
        format: HdaPcmFormat,
        bdl: &BufferDescriptorList,
    ) -> Result<(), HdaError> {
        self.stream_mut(index)?.configure(format, bdl)
    }

    /// Starts or resumes one output stream.
    pub fn start_output_stream(&mut self, index: u8) -> Result<(), HdaError> {
        self.stream_mut(index)?.start()
    }

    /// Pauses one output stream.
    pub fn pause_output_stream(&mut self, index: u8) -> Result<(), HdaError> {
        self.stream_mut(index)?.pause()
    }

    /// Stops one output stream.
    pub fn stop_output_stream(&mut self, index: u8) -> Result<(), HdaError> {
        self.stream_mut(index)?.stop()
    }

    /// Advances one running output stream.
    pub fn advance_output_stream(
        &mut self,
        index: u8,
        bytes: u32,
    ) -> Result<StreamProgress, HdaError> {
        self.stream_mut(index)?.advance(bytes)
    }

    /// Resets one output stream.
    pub fn reset_output_stream(&mut self, index: u8) -> Result<(), HdaError> {
        self.stream_mut(index)?.reset();
        Ok(())
    }

    /// Injects a stream fault.
    pub fn fault_output_stream(
        &mut self,
        index: u8,
        kind: StreamErrorKind,
    ) -> Result<(), HdaError> {
        self.stream_mut(index)?.fault(kind)
    }

    /// Clears stream status bits.
    pub fn clear_output_stream_status(&mut self, index: u8, mask: u16) -> Result<(), HdaError> {
        self.stream_mut(index)?.clear_status(mask);
        Ok(())
    }

    /// Returns the active endpoint by identifier.
    pub fn endpoint(&self, id: u8) -> Option<AudioEndpoint> {
        self.endpoints
            .iter()
            .flatten()
            .find(|item| item.id == id)
            .copied()
    }

    fn endpoint_usable(&self, endpoint: &AudioEndpoint, kind: EndpointKind) -> bool {
        endpoint.kind == kind && endpoint.connected && self.codec_present(endpoint.codec_address)
    }

    /// Lists usable endpoints of one direction in ascending identifier order.
    /// Returns the number of identifiers written to `output`.
    pub fn list_endpoints(&self, kind: EndpointKind, output: &mut [u8]) -> usize {
        let mut written = 0usize;
        let mut next_id = 0u16;
        loop {
            let mut best: Option<&AudioEndpoint> = None;
            for endpoint in self.endpoints.iter().flatten() {
                if u16::from(endpoint.id) <= next_id || !self.endpoint_usable(endpoint, kind) {
                    continue;
                }
                match best {
                    Some(current) if current.id <= endpoint.id => {}
                    _ => best = Some(endpoint),
                }
            }
            let Some(endpoint) = best else {
                break;
            };
            next_id = u16::from(endpoint.id);
            if written < output.len() {
                output[written] = endpoint.id;
            }
            written += 1;
        }
        written.min(output.len())
    }

    /// Selects the first usable output endpoint by identifier.
    pub fn auto_select_output(&self) -> Option<&AudioEndpoint> {
        let mut best: Option<&AudioEndpoint> = None;
        for endpoint in self.endpoints.iter().flatten() {
            if !self.endpoint_usable(endpoint, EndpointKind::Output) {
                continue;
            }
            match best {
                Some(current) if current.id <= endpoint.id => {}
                _ => best = Some(endpoint),
            }
        }
        best
    }

    fn is_usable_output(&self, endpoint_id: u8) -> Result<AudioEndpoint, HdaError> {
        let endpoint = self
            .endpoint(endpoint_id)
            .ok_or(HdaError::EndpointNotFound)?;
        if self.endpoint_usable(&endpoint, EndpointKind::Output) {
            Ok(endpoint)
        } else {
            Err(HdaError::EndpointUnavailable)
        }
    }

    /// Saves a per-user default output after checking that the endpoint is a
    /// connected output and its codec is present.
    pub fn set_default_output<const N: usize>(
        &self,
        store: &mut DefaultOutputStore<N>,
        user_id: u32,
        endpoint_id: u8,
    ) -> Result<(), HdaError> {
        self.is_usable_output(endpoint_id)?;
        store.set(user_id, endpoint_id)
    }

    /// Resolves the effective output for one user.
    ///
    /// A saved default is used only while that endpoint is still usable. If it
    /// was disconnected or its codec disappeared, selection falls back to the
    /// automatic usable output without mutating the saved preference.
    pub fn select_output_for_user<'a, const N: usize>(
        &'a self,
        store: &DefaultOutputStore<N>,
        user_id: u32,
    ) -> Option<&'a AudioEndpoint> {
        if let Some(saved) = store.get(user_id)
            && let Ok(endpoint) = self.is_usable_output(saved)
            && let Some(found) = self
                .endpoints
                .iter()
                .flatten()
                .find(|item| item.id == endpoint.id)
        {
            return Some(found);
        }
        self.auto_select_output()
    }

    /// Connects or disconnects a modeled endpoint for hotplug tests.
    pub fn set_endpoint_connected(
        &mut self,
        endpoint_id: u8,
        connected: bool,
    ) -> Result<(), HdaError> {
        let Some(slot) = self
            .endpoints
            .iter_mut()
            .flatten()
            .find(|endpoint| endpoint.id == endpoint_id)
        else {
            return Err(HdaError::EndpointNotFound);
        };
        slot.connected = connected;
        Ok(())
    }

    /// Reports whether audio can play for one user and the selected endpoint.
    pub fn audio_status<const N: usize>(
        &self,
        store: &DefaultOutputStore<N>,
        user_id: u32,
    ) -> AudioStatus {
        if let Some(endpoint) = self.select_output_for_user(store, user_id) {
            return AudioStatus::Ready {
                output_endpoint: endpoint.id,
            };
        }
        let reason = if self.statests & 0x7fff == 0 {
            AudioUnavailableReason::NoCodec
        } else {
            AudioUnavailableReason::NoOutputEndpoint
        };
        AudioStatus::Unavailable { reason }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(address: u64, length: u32, ioc: bool) -> BufferDescriptor {
        BufferDescriptor {
            address,
            length,
            ioc,
        }
    }

    fn bdl(entries: &[BufferDescriptor]) -> BufferDescriptorList {
        let mut list = BufferDescriptorList::new();
        for entry in entries {
            list.push(*entry).expect("push");
        }
        list
    }

    fn stereo_ready_stream(controller: &mut HdaController) {
        let list = bdl(&[descriptor(0x1000, 16, true), descriptor(0x2000, 16, false)]);
        controller
            .configure_output_stream(1, HdaPcmFormat::PCM_48K_16BIT_STEREO, &list)
            .expect("configure");
    }

    #[test]
    fn qemu_model_reports_capabilities_codec_status_and_versions() {
        let controller = HdaController::new_qemu_model();
        let gcap = controller.read16(REG_GCAP).expect("gcap");
        assert_eq!(gcap, 0x4401);
        assert_eq!(gcap & GCAP_64OK, GCAP_64OK);
        assert_eq!((gcap >> GCAP_OSS_SHIFT) & 0xf, 4);
        assert_eq!((gcap >> GCAP_ISS_SHIFT) & 0xf, 4);
        assert_eq!(controller.read8(REG_VMIN), Ok(0));
        assert_eq!(controller.read8(REG_VMAJ), Ok(1));
        assert_eq!(controller.read16(REG_STATESTS), Ok(0x0001));
        assert_eq!(controller.read16(REG_OUTPAY), Ok(0x3c));
        assert_eq!(controller.read16(REG_INPAY), Ok(0x1d));
        assert_eq!(controller.read32(REG_INTCTL), Ok(0));
        assert!(controller.codec_present(0));
        assert!(!controller.codec_present(1));
        assert_eq!(controller.codec(0).map(|codec| codec.address), Some(0));
        assert_eq!(controller.codec(1), None);
    }

    #[test]
    fn register_access_checks_bounds_alignment_and_permissions() {
        let controller = HdaController::new_qemu_model();
        assert_eq!(
            controller.read8(HDA_MMIO_BYTES),
            Err(HdaError::OffsetOutOfRange)
        );
        assert_eq!(
            controller.read16(REG_GCAP + 1),
            Err(HdaError::UnalignedAccess)
        );
        assert_eq!(
            controller.read32(REG_INTCTL + 2),
            Err(HdaError::UnalignedAccess)
        );
        assert_eq!(
            controller.read32(REG_GCTL + 1),
            Err(HdaError::UnalignedAccess)
        );
        assert_eq!(
            controller.read16(REG_VMIN),
            Err(HdaError::UnsupportedRegister)
        );
        assert_eq!(
            controller.read8(REG_GCAP),
            Err(HdaError::UnsupportedRegister)
        );
        assert_eq!(controller.read16(REG_GCAP), Ok(0x4401));
        assert_eq!(
            controller.read16(REG_GCAP + 2),
            Err(HdaError::UnsupportedRegister)
        );
        assert_eq!(
            controller.read16(REG_GCTL),
            Err(HdaError::UnsupportedRegister)
        );
    }

    #[test]
    fn controller_register_writes_validate_masks_and_w1c() {
        let mut controller = HdaController::new_qemu_model();
        assert_eq!(
            controller.write16(REG_GCAP, 0),
            Err(HdaError::ReadOnlyRegister)
        );
        assert_eq!(
            controller.write16(REG_WAKEEN, 0x8000),
            Err(HdaError::InvalidRegisterValue)
        );
        controller.write16(REG_WAKEEN, 0x0001).expect("wakeen");
        assert_eq!(controller.read16(REG_WAKEEN), Ok(0x0001));
        controller.write16(REG_STATESTS, 1).expect("clear statests");
        assert_eq!(controller.read16(REG_STATESTS), Ok(0));
        assert!(!controller.codec_present(0));

        assert_eq!(
            controller.write32(REG_GCTL, 0xffff_ffff),
            Err(HdaError::InvalidRegisterValue)
        );
        controller.write32(REG_GCTL, GCTL_UNSOL).expect("gctl");
        assert_eq!(controller.read32(REG_GCTL), Ok(GCTL_UNSOL));

        controller.set_interrupts_enabled(true).expect("enable irq");
        assert_eq!(
            controller.read32(REG_INTCTL),
            Ok(INTCTL_GLOBAL_ENABLE | INTCTL_CONTROLLER_ENABLE)
        );
        assert_eq!(
            controller.write32(REG_INTCTL, 1 << 16),
            Err(HdaError::InvalidRegisterValue)
        );
        controller.mark_interrupt_pending(true);
        assert_eq!(controller.read32(REG_INTSTS), Ok(INTSTS_GLOBAL));
        controller
            .write32(REG_INTSTS, INTSTS_GLOBAL)
            .expect("clear intsts");
        assert_eq!(controller.read32(REG_INTSTS), Ok(0));
        controller.set_interrupts_enabled(false).expect("disable");
        assert_eq!(controller.read32(REG_INTCTL), Ok(0));
    }

    #[test]
    fn stream_indices_and_register_offsets_cover_four_streams() {
        assert!(StreamDescriptor::new(0).is_err());
        assert!(StreamDescriptor::new(5).is_err());
        assert!(HdaController::new_qemu_model().stream(0).is_err());
        assert_eq!(StreamDescriptor::descriptor_offset(1), Ok(0xa0));
        assert_eq!(StreamDescriptor::register_offset(1, SD_FMT), Ok(0xb2));
        assert_eq!(StreamDescriptor::register_offset(4, SD_FMT), Ok(0x112));
        assert_eq!(StreamDescriptor::register_offset(4, SD_BDLPU), Ok(0x11c));
        assert!(StreamDescriptor::register_offset(5, SD_FMT).is_err());
        assert_eq!(HDA_MMIO_BYTES, 0x4000);
    }

    #[test]
    fn stream_format_encoding_matches_hda_bits() {
        assert_eq!(PCM_48K_16BIT_STEREO, 0x0011);
        assert_eq!(
            HdaPcmFormat::PCM_48K_16BIT_STEREO.encode(),
            Ok(PCM_48K_16BIT_STEREO)
        );
        assert_eq!(
            HdaPcmFormat::decode(PCM_48K_16BIT_STEREO),
            Ok(HdaPcmFormat::PCM_48K_16BIT_STEREO)
        );
        let mono = HdaPcmFormat {
            sample_rate: 48_000,
            channels: 1,
            bits_per_sample: 16,
        };
        assert_eq!(mono.encode(), Ok(0x0010));
        assert_eq!(HdaPcmFormat::decode(0x0010), Ok(mono));
        let unsupported_rate = HdaPcmFormat {
            sample_rate: 44_100,
            channels: 2,
            bits_per_sample: 16,
        };
        assert_eq!(unsupported_rate.encode(), Err(HdaError::UnsupportedFormat));
        let unsupported_bits = HdaPcmFormat {
            sample_rate: 48_000,
            channels: 2,
            bits_per_sample: 24,
        };
        assert_eq!(unsupported_bits.encode(), Err(HdaError::UnsupportedFormat));
        let unsupported_channels = HdaPcmFormat {
            sample_rate: 48_000,
            channels: 3,
            bits_per_sample: 16,
        };
        assert_eq!(
            unsupported_channels.encode(),
            Err(HdaError::UnsupportedFormat)
        );
        for invalid in [
            0x0021u16,
            0x0031,
            0x0012,
            0x0081,
            0x4001,
            0x8001,
            0x0010 | 0x0100,
        ] {
            assert_eq!(
                HdaPcmFormat::decode(invalid),
                Err(HdaError::UnsupportedFormat),
                "0x{invalid:04x}"
            );
        }
    }

    #[test]
    fn buffer_descriptor_round_trip_and_validation() {
        let entry = descriptor(0x0000_0000_1000_0000, 0x400, true);
        let encoded = entry.encode().expect("encode");
        assert_eq!(BufferDescriptor::decode(&encoded), Ok(entry));
        assert_eq!(
            u32::from_le_bytes([encoded[12], encoded[13], encoded[14], encoded[15]]),
            1
        );
        assert_eq!(
            descriptor(0, 16, false).validate(),
            Err(HdaError::InvalidDescriptor)
        );
        assert_eq!(
            descriptor(2, 16, false).validate(),
            Err(HdaError::InvalidDescriptor)
        );
        assert_eq!(
            descriptor(0x1000, 0, false).validate(),
            Err(HdaError::InvalidDescriptor)
        );
        assert_eq!(
            descriptor(0x1000, 6, false).validate(),
            Err(HdaError::InvalidDescriptor)
        );
        let mut bad_flags = encoded;
        bad_flags[12] = 2;
        assert_eq!(
            BufferDescriptor::decode(&bad_flags),
            Err(HdaError::InvalidDescriptor)
        );
    }

    #[test]
    fn buffer_descriptor_list_is_bounded_and_checks_total() {
        let mut list = BufferDescriptorList::new();
        assert!(list.is_empty());
        assert_eq!(list.total_bytes(), Ok(0));
        list.push(descriptor(0x1000, 4, false)).expect("push");
        assert_eq!(list.len(), 1);
        assert_eq!(list.total_bytes(), Ok(4));
        assert_eq!(list.get(0), Some(descriptor(0x1000, 4, false)));
        assert_eq!(list.get(1), None);
        for address in 1..MAX_BDL_ENTRIES as u64 {
            list.push(descriptor(0x1000 + address * 0x100, 4, false))
                .expect("capacity");
        }
        assert_eq!(list.len(), MAX_BDL_ENTRIES);
        assert_eq!(
            list.push(descriptor(0x9000, 4, false)),
            Err(HdaError::InvalidBdl)
        );
        assert_eq!(list.total_bytes(), Ok(4 * MAX_BDL_ENTRIES as u32));
    }

    #[test]
    fn stream_configuration_and_lifecycle() {
        let mut stream = StreamDescriptor::new(1).expect("stream");
        assert_eq!(stream.index(), 1);
        assert_eq!(stream.state(), StreamState::Reset);
        assert!(stream.format().is_none());
        assert_eq!(stream.start(), Err(HdaError::InvalidState));
        assert_eq!(stream.advance(4), Err(HdaError::InvalidState));

        let empty = BufferDescriptorList::new();
        assert_eq!(
            stream.configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &empty),
            Err(HdaError::InvalidBdl)
        );
        let list = bdl(&[descriptor(0x1000, 16, true), descriptor(0x2000, 16, false)]);
        stream
            .configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &list)
            .expect("configure");
        assert_eq!(stream.state(), StreamState::Ready);
        assert_eq!(stream.format(), Some(HdaPcmFormat::PCM_48K_16BIT_STEREO));
        assert_eq!(stream.cyclic_buffer_length(), 32);
        assert_eq!(stream.last_valid_index(), 1);
        assert_eq!(stream.control(), 0);
        assert_eq!(
            stream.configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &list),
            Ok(())
        );

        stream.start().expect("start");
        assert_eq!(stream.state(), StreamState::Running);
        assert_eq!(stream.control() & SD_CTL_RUN, SD_CTL_RUN);
        assert_eq!(stream.status() & SD_STS_FIFO_READY, SD_STS_FIFO_READY);
        assert_eq!(stream.start(), Err(HdaError::InvalidState));

        let progress = stream.advance(16).expect("advance");
        assert_eq!(progress.bytes_consumed, 16);
        assert_eq!(progress.completed_buffers, 1);
        assert_eq!(progress.link_position, 16);
        assert!(progress.interrupted);
        assert_eq!(stream.link_position(), 16);
        assert_eq!(stream.status() & SD_STS_COMPLETE, SD_STS_COMPLETE);
        assert_eq!(stream.completed_buffers(), 1);

        stream.clear_status(SD_STS_COMPLETE);
        assert_eq!(stream.status() & SD_STS_COMPLETE, 0);

        let progress = stream.advance(20).expect("partial wrap");
        assert_eq!(progress.bytes_consumed, 20);
        assert_eq!(progress.completed_buffers, 0);
        assert_eq!(progress.link_position, 4);
        assert!(!progress.interrupted);
        assert_eq!(stream.completed_buffers(), 1);

        let progress = stream.advance(28).expect("wrap to IOC");
        assert_eq!(progress.bytes_consumed, 28);
        assert_eq!(progress.completed_buffers, 1);
        assert_eq!(progress.link_position, 0);
        assert!(progress.interrupted);
        assert_eq!(stream.link_position(), 0);
        assert_eq!(stream.status() & SD_STS_COMPLETE, SD_STS_COMPLETE);
        assert_eq!(stream.completed_buffers(), 2);

        stream.clear_status(SD_STS_COMPLETE);
        assert_eq!(stream.status() & SD_STS_COMPLETE, 0);

        stream.pause().expect("pause");
        assert_eq!(stream.state(), StreamState::Paused);
        assert_eq!(stream.control() & SD_CTL_RUN, 0);
        assert_eq!(stream.advance(4), Err(HdaError::InvalidState));
        assert_eq!(stream.pause(), Err(HdaError::InvalidState));
        stream.start().expect("resume");
        assert_eq!(stream.state(), StreamState::Running);
        stream.stop().expect("stop");
        assert_eq!(stream.state(), StreamState::Ready);
        assert_eq!(stream.link_position(), 0);
        assert_eq!(stream.stop(), Err(HdaError::InvalidState));
    }

    #[test]
    fn stream_advance_rejects_bad_lengths_and_stays_bounded() {
        let mut stream = StreamDescriptor::new(2).expect("stream");
        let list = bdl(&[descriptor(0x1000, 8, false), descriptor(0x2000, 8, true)]);
        stream
            .configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &list)
            .expect("configure");
        stream.start().expect("start");
        assert_eq!(stream.advance(0), Err(HdaError::ValueOutOfRange));
        assert_eq!(stream.advance(17), Err(HdaError::ValueOutOfRange));
        let progress = stream.advance(16).expect("full cycle");
        assert_eq!(progress.link_position, 0);
        assert_eq!(progress.completed_buffers, 1);
        // Full-cycle advance across the non-IOC entry does not interrupt twice.
        let progress = stream.advance(8).expect("half cycle");
        assert_eq!(progress.completed_buffers, 0);
        assert!(!progress.interrupted);
        assert_eq!(progress.link_position, 8);
    }

    #[test]
    fn stream_errors_require_reset_to_recover() {
        let mut stream = StreamDescriptor::new(3).expect("stream");
        let list = bdl(&[descriptor(0x1000, 16, true)]);
        stream
            .configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &list)
            .expect("configure");
        stream.start().expect("start");
        stream.fault(StreamErrorKind::FifoError).expect("fault");
        assert_eq!(stream.state(), StreamState::Error);
        assert_eq!(stream.error(), Some(StreamErrorKind::FifoError));
        assert_eq!(stream.status() & SD_STS_FIFO_ERROR, SD_STS_FIFO_ERROR);
        assert_eq!(stream.control() & SD_CTL_RUN, 0);
        assert_eq!(stream.start(), Err(HdaError::InvalidState));
        stream.clear_status(SD_STS_FIFO_ERROR);
        assert_eq!(stream.status() & SD_STS_FIFO_ERROR, SD_STS_FIFO_ERROR);
        stream.reset();
        assert_eq!(stream.state(), StreamState::Reset);
        assert_eq!(stream.error(), None);
        assert_eq!(stream.status(), 0);
        assert_eq!(stream.link_position(), 0);
        assert!(stream.format().is_none());
        let list = bdl(&[descriptor(0x1000, 16, true)]);
        stream
            .configure(HdaPcmFormat::PCM_48K_16BIT_STEREO, &list)
            .expect("configure after reset");
        stream.start().expect("restart");
        stream
            .fault(StreamErrorKind::DescriptorError)
            .expect("descriptor fault");
        assert_eq!(stream.error(), Some(StreamErrorKind::DescriptorError));
    }

    #[test]
    fn controller_stream_helpers_enforce_bounds_and_state() {
        let mut controller = HdaController::new_qemu_model();
        assert_eq!(
            controller.start_output_stream(0),
            Err(HdaError::InvalidStream)
        );
        assert_eq!(
            controller.configure_output_stream(
                1,
                HdaPcmFormat::PCM_48K_16BIT_STEREO,
                &BufferDescriptorList::new()
            ),
            Err(HdaError::InvalidBdl)
        );
        stereo_ready_stream(&mut controller);
        assert_eq!(
            controller.stream(1).expect("stream").state(),
            StreamState::Ready
        );
        controller.start_output_stream(1).expect("start");
        let progress = controller.advance_output_stream(1, 16).expect("advance");
        assert_eq!(progress.completed_buffers, 1);
        controller.pause_output_stream(1).expect("pause");
        controller.stop_output_stream(1).expect("stop");
        controller.reset_output_stream(1).expect("reset");
        assert_eq!(
            controller.stream(1).expect("stream").state(),
            StreamState::Reset
        );
    }

    #[test]
    fn endpoint_discovery_auto_selects_first_connected_output() {
        let controller = HdaController::new_qemu_model();
        let mut outputs = [0u8; 4];
        let count = controller.list_endpoints(EndpointKind::Output, &mut outputs);
        assert_eq!(count, 2);
        assert_eq!(&outputs[..count], &[1, 2]);
        let mut inputs = [0u8; 4];
        let count = controller.list_endpoints(EndpointKind::Input, &mut inputs);
        assert_eq!(count, 1);
        assert_eq!(&inputs[..count], &[3]);
        let selected = controller.auto_select_output().expect("output");
        assert_eq!(selected.id, 1);
        assert_eq!(selected.name, "Synthetic Speaker");
        assert_eq!(controller.endpoint(99), None);

        let mut small = [0u8; 1];
        assert_eq!(
            controller.list_endpoints(EndpointKind::Output, &mut small),
            1
        );
        assert_eq!(small, [1]);
    }

    #[test]
    fn persistent_default_output_and_fallback() {
        let mut controller = HdaController::new_qemu_model();
        let mut store = DefaultOutputStore::<4>::new();
        assert_eq!(store.get(100), None);
        assert_eq!(controller.auto_select_output().map(|item| item.id), Some(1));

        controller
            .set_default_output(&mut store, 100, 2)
            .expect("default");
        assert_eq!(store.get(100), Some(2));
        assert_eq!(
            controller
                .select_output_for_user(&store, 100)
                .map(|item| item.id),
            Some(2)
        );
        assert_eq!(
            controller
                .select_output_for_user(&store, 200)
                .map(|item| item.id),
            Some(1)
        );

        // Disconnecting the saved output falls back without erasing preference.
        controller
            .set_endpoint_connected(2, false)
            .expect("disconnect");
        assert_eq!(
            controller
                .select_output_for_user(&store, 100)
                .map(|item| item.id),
            Some(1)
        );
        assert_eq!(store.get(100), Some(2));
        controller
            .set_default_output(&mut store, 100, 2)
            .expect_err("disconnected output cannot be saved");

        controller
            .set_endpoint_connected(2, true)
            .expect("reconnect");
        assert_eq!(
            controller
                .select_output_for_user(&store, 100)
                .map(|item| item.id),
            Some(2)
        );
    }

    #[test]
    fn default_output_store_validation_capacity_and_users() {
        let controller = HdaController::new_qemu_model();
        let mut store = DefaultOutputStore::<2>::new();
        assert_eq!(
            controller.set_default_output(&mut store, 1, 3),
            Err(HdaError::EndpointUnavailable)
        );
        assert_eq!(
            controller.set_default_output(&mut store, 1, 99),
            Err(HdaError::EndpointNotFound)
        );
        controller
            .set_default_output(&mut store, 1, 1)
            .expect("user 1");
        controller
            .set_default_output(&mut store, 1, 2)
            .expect("replace");
        assert_eq!(store.get(1), Some(2));
        controller
            .set_default_output(&mut store, 2, 1)
            .expect("user 2");
        assert_eq!(
            controller.set_default_output(&mut store, 3, 1),
            Err(HdaError::DefaultTableFull)
        );
        assert_eq!(store.get(3), None);
    }

    #[test]
    fn audio_status_reports_ready_and_unavailable_honestly() {
        let mut controller = HdaController::new_qemu_model();
        let store = DefaultOutputStore::<4>::new();
        assert_eq!(
            controller.audio_status(&store, 1),
            AudioStatus::Ready { output_endpoint: 1 }
        );
        controller
            .set_endpoint_connected(1, false)
            .expect("unplug speaker");
        assert_eq!(
            controller.audio_status(&store, 1),
            AudioStatus::Ready { output_endpoint: 2 }
        );
        controller
            .set_endpoint_connected(2, false)
            .expect("unplug headphones");
        assert_eq!(
            controller.audio_status(&store, 1),
            AudioStatus::Unavailable {
                reason: AudioUnavailableReason::NoOutputEndpoint
            }
        );
        controller.set_codec_present(0, false).expect("codec off");
        assert_eq!(
            controller.audio_status(&store, 1),
            AudioStatus::Unavailable {
                reason: AudioUnavailableReason::NoCodec
            }
        );
        assert_eq!(
            controller.set_codec_present(15, true),
            Err(HdaError::NoCodec)
        );
        assert_eq!(
            controller.set_endpoint_connected(99, true),
            Err(HdaError::EndpointNotFound)
        );
    }

    #[test]
    fn audio_status_treats_codec_removal_as_endpoint_unavailable() {
        let mut controller = HdaController::new_qemu_model();
        let store = DefaultOutputStore::<4>::new();
        controller
            .set_codec_present(0, false)
            .expect("remove codec");
        assert_eq!(
            controller.audio_status(&store, 5),
            AudioStatus::Unavailable {
                reason: AudioUnavailableReason::NoCodec
            }
        );
        assert_eq!(controller.auto_select_output(), None);
    }
}
