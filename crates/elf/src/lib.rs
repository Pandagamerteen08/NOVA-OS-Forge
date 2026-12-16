//! Validated ELF64 parsing for the NOVA user-program loader.
//!
//! This crate is host-testable and does no allocation. It checks the ELF
//! header, the program-header table and every `PT_LOAD` segment against one
//! explicit user address range. The kernel maps the resulting plan.
//!
//! Supported: 64-bit, little-endian, x86-64 `ET_EXEC` files with static
//! `PT_LOAD` segments. Dynamic linking, interpreters and relocatable objects
//! are rejected. Other program-header types are ignored.

#![no_std]

/// Size of one ELF64 header.
pub const ELF_HEADER_BYTES: u64 = 64;

/// Size of one ELF64 program header.
pub const PROGRAM_HEADER_BYTES: u64 = 56;

/// Maximum number of `PT_LOAD` segments in one plan.
pub const MAX_SEGMENTS: usize = 8;

/// ELF magic bytes.
const MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

/// ELF class for 64-bit objects.
const ELFCLASS64: u8 = 2;

/// Little-endian data encoding.
const ELFDATA2LSB: u8 = 1;

/// Current ELF version.
const EV_CURRENT: u8 = 1;

/// Executable file type.
const ET_EXEC: u16 = 2;

/// x86-64 machine type.
const EM_X86_64: u16 = 62;

/// Loadable segment type.
const PT_LOAD: u32 = 1;

/// Dynamic linking information.
const PT_DYNAMIC: u32 = 2;

/// Program interpreter path.
const PT_INTERP: u32 = 3;

/// Segment flag: execute.
pub const PF_X: u32 = 1;

/// Segment flag: write.
pub const PF_W: u32 = 2;

/// Segment flag: read.
pub const PF_R: u32 = 4;

/// One validated loadable segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadSegment {
    /// Offset of the file bytes in the executable image.
    pub file_offset: u64,
    /// Number of bytes copied from the image.
    pub file_size: u64,
    /// Number of bytes in the memory image. The tail is zero-filled.
    pub memory_size: u64,
    /// First virtual address of the segment.
    pub virtual_address: u64,
    /// Segment is readable.
    pub readable: bool,
    /// Segment is writable.
    pub writable: bool,
    /// Segment is executable.
    pub executable: bool,
}

impl LoadSegment {
    /// Empty segment for fixed-capacity storage.
    pub const EMPTY: Self = Self {
        file_offset: 0,
        file_size: 0,
        memory_size: 0,
        virtual_address: 0,
        readable: false,
        writable: false,
        executable: false,
    };

    /// Returns the first byte after the memory image.
    ///
    /// Parsed segments always satisfy this addition. Callers that construct a
    /// segment directly should use [`Self::checked_memory_end`] so an
    /// overflowing range cannot wrap into a valid-looking address.
    pub const fn memory_end(&self) -> u64 {
        self.virtual_address + self.memory_size
    }

    /// Returns the first byte after the memory image, or `None` on overflow.
    pub const fn checked_memory_end(&self) -> Option<u64> {
        self.virtual_address.checked_add(self.memory_size)
    }

    /// Returns true when the segment requests a write-xor-execute violation.
    pub const fn is_writable_and_executable(&self) -> bool {
        self.writable && self.executable
    }
}

/// A checked executable image description.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadPlan {
    /// Entry point.
    pub entry: u64,
    /// Loadable segments.
    segments: [LoadSegment; MAX_SEGMENTS],
    /// Number of used segment slots.
    count: usize,
}

impl LoadPlan {
    /// Returns the loadable segments.
    pub fn segments(&self) -> &[LoadSegment] {
        &self.segments[..self.count]
    }

    /// Returns the number of loadable segments.
    pub const fn segment_count(&self) -> usize {
        self.count
    }

    /// Returns true when one page-aligned range overlaps a loaded segment.
    ///
    /// An empty range never overlaps. A range whose end overflows is treated
    /// as overlapping so callers cannot use overflow to bypass the check.
    pub fn overlaps(&self, start: u64, bytes: u64) -> bool {
        if bytes == 0 {
            return false;
        }

        let page_start = start & !0xfff;
        let Some(end) = start.checked_add(bytes) else {
            return true;
        };
        let page_end = match end.checked_add(0xfff) {
            Some(value) => value & !0xfff,
            None => return true,
        };

        self.segments().iter().any(|segment| {
            let segment_start = segment.virtual_address & !0xfff;
            let Some(segment_memory_end) = segment.checked_memory_end() else {
                // A malformed segment must fail closed: treat it as overlapping
                // so a caller cannot bypass the stack/reserved-range check.
                return true;
            };
            let Some(segment_end) = segment_memory_end.checked_add(0xfff) else {
                return true;
            };
            let segment_end = segment_end & !0xfff;

            page_start < segment_end && segment_start < page_end
        })
    }
}

/// Why an executable image was rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElfError {
    /// The first four bytes are not the ELF magic.
    BadMagic,
    /// The object is not 64-bit.
    Not64Bit,
    /// The object is not little-endian.
    NotLittleEndian,
    /// The ELF identification version is not 1.
    BadIdentVersion,
    /// The image is shorter than one ELF header.
    TruncatedHeader,
    /// The ELF header version is not 1.
    BadVersion,
    /// The file is not an `ET_EXEC` executable.
    UnsupportedType,
    /// The machine is not x86-64.
    WrongMachine,
    /// The ELF header size is not 64 bytes.
    BadHeaderSize,
    /// The program-header entry size is not 56 bytes.
    BadProgramHeaderSize,
    /// The file has no program headers.
    NoProgramHeaders,
    /// The file has too many program headers for the fixed plan.
    TooManyProgramHeaders,
    /// The program-header table is outside the file or overflows.
    ProgramHeaderTableOutOfBounds,
    /// A loadable segment references bytes outside the file.
    SegmentOutOfBounds,
    /// A segment has no memory image.
    EmptySegment,
    /// A segment reports fewer file bytes than memory bytes.
    MemorySmallerThanFile,
    /// A segment alignment is not a power of two.
    InvalidAlignment,
    /// The virtual address and file offset do not match the alignment.
    MisalignedSegment,
    /// A segment address is not canonical.
    NonCanonicalAddress,
    /// A segment lies outside the approved user range.
    AddressOutsideUserRange,
    /// A segment is both writable and executable.
    WritableExecutable,
    /// Two loadable segments share a page.
    OverlappingSegments,
    /// The image has no executable loadable segment.
    NoExecutableSegment,
    /// The entry point is not inside an executable loadable segment.
    InvalidEntryPoint,
    /// A dynamic-linking program header is present.
    DynamicLinkingUnsupported,
    /// A program interpreter header is present.
    InterpreterUnsupported,
}

impl ElfError {
    /// Returns a short diagnostic suitable for serial output or a test.
    pub const fn description(self) -> &'static str {
        match self {
            Self::BadMagic => "the ELF magic is wrong",
            Self::Not64Bit => "the ELF object is not 64-bit",
            Self::NotLittleEndian => "the ELF object is not little-endian",
            Self::BadIdentVersion => "the ELF identification version is wrong",
            Self::TruncatedHeader => "the ELF header is truncated",
            Self::BadVersion => "the ELF header version is wrong",
            Self::UnsupportedType => "the ELF file type is not executable",
            Self::WrongMachine => "the ELF machine is not x86-64",
            Self::BadHeaderSize => "the ELF header size is wrong",
            Self::BadProgramHeaderSize => "the ELF program-header size is wrong",
            Self::NoProgramHeaders => "the ELF file has no program headers",
            Self::TooManyProgramHeaders => "the ELF file has too many loadable segments",
            Self::ProgramHeaderTableOutOfBounds => "the program-header table is out of bounds",
            Self::SegmentOutOfBounds => "a loadable segment is outside the file",
            Self::EmptySegment => "a loadable segment is empty",
            Self::MemorySmallerThanFile => "a segment memory size is smaller than its file size",
            Self::InvalidAlignment => "a segment alignment is not a power of two",
            Self::MisalignedSegment => "a segment address does not match its alignment",
            Self::NonCanonicalAddress => "a segment address is not canonical",
            Self::AddressOutsideUserRange => "a segment is outside the user address range",
            Self::WritableExecutable => "a segment is both writable and executable",
            Self::OverlappingSegments => "two loadable segments share a page",
            Self::NoExecutableSegment => "the file has no executable segment",
            Self::InvalidEntryPoint => "the entry point is not in an executable segment",
            Self::DynamicLinkingUnsupported => "dynamic linking is not supported",
            Self::InterpreterUnsupported => "a program interpreter is not supported",
        }
    }
}

/// Approved user virtual-address range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserRange {
    /// First byte of the range.
    pub base: u64,
    /// Number of bytes in the range.
    pub bytes: u64,
}

impl UserRange {
    /// Returns true when the whole range is non-empty, canonical and inside
    /// the policy.
    pub fn contains(&self, address: u64, bytes: u64) -> bool {
        if bytes == 0 {
            return false;
        }

        let Some(end) = address.checked_add(bytes) else {
            return false;
        };
        let Some(limit) = self.base.checked_add(self.bytes) else {
            return false;
        };

        is_canonical(address) && is_canonical(end - 1) && address >= self.base && end <= limit
    }
}

/// Returns true when one 4-level address is canonical.
pub const fn is_canonical(address: u64) -> bool {
    let top = (address >> 47) & 0x1ffff;
    top == 0 || top == 0x1ffff
}

/// Returns true when the value is zero or a power of two.
const fn is_power_of_two(value: u64) -> bool {
    value == 0 || (value & (value - 1)) == 0
}

/// Reads one little-endian `u16`.
fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// Reads one little-endian `u32`.
fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Reads one little-endian `u64`.
fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

/// Validates one executable image and returns its load plan.
pub fn parse(bytes: &[u8], range: UserRange) -> Result<LoadPlan, ElfError> {
    if bytes.len() < ELF_HEADER_BYTES as usize {
        return Err(ElfError::TruncatedHeader);
    }

    if bytes[0..4] != MAGIC {
        return Err(ElfError::BadMagic);
    }

    if bytes[4] != ELFCLASS64 {
        return Err(ElfError::Not64Bit);
    }

    if bytes[5] != ELFDATA2LSB {
        return Err(ElfError::NotLittleEndian);
    }

    if bytes[6] != EV_CURRENT {
        return Err(ElfError::BadIdentVersion);
    }

    if u16_at(bytes, 16) != ET_EXEC {
        return Err(ElfError::UnsupportedType);
    }

    if u16_at(bytes, 18) != EM_X86_64 {
        return Err(ElfError::WrongMachine);
    }

    if u32_at(bytes, 20) != u32::from(EV_CURRENT) {
        return Err(ElfError::BadVersion);
    }

    if u16_at(bytes, 52) != ELF_HEADER_BYTES as u16 {
        return Err(ElfError::BadHeaderSize);
    }

    let program_offset = u64_at(bytes, 32);
    let entry = u64_at(bytes, 24);
    let program_entry_size = u16_at(bytes, 54);
    let program_count = u16_at(bytes, 56);

    if program_entry_size != PROGRAM_HEADER_BYTES as u16 {
        return Err(ElfError::BadProgramHeaderSize);
    }

    if program_count == 0 {
        return Err(ElfError::NoProgramHeaders);
    }

    if program_count as usize > MAX_SEGMENTS {
        return Err(ElfError::TooManyProgramHeaders);
    }

    if !program_offset.is_multiple_of(8) {
        return Err(ElfError::ProgramHeaderTableOutOfBounds);
    }

    let table_bytes = u64::from(program_count)
        .checked_mul(PROGRAM_HEADER_BYTES)
        .ok_or(ElfError::ProgramHeaderTableOutOfBounds)?;
    let table_end = program_offset
        .checked_add(table_bytes)
        .ok_or(ElfError::ProgramHeaderTableOutOfBounds)?;

    if table_end > bytes.len() as u64 {
        return Err(ElfError::ProgramHeaderTableOutOfBounds);
    }

    if !range.contains(range.base, range.bytes) {
        return Err(ElfError::AddressOutsideUserRange);
    }

    let Some(range_end) = range.base.checked_add(range.bytes) else {
        return Err(ElfError::AddressOutsideUserRange);
    };

    if !is_canonical(entry) || !range.contains(entry, 1) {
        return Err(ElfError::InvalidEntryPoint);
    }

    let mut plan = LoadPlan {
        entry,
        segments: [LoadSegment::EMPTY; MAX_SEGMENTS],
        count: 0,
    };

    let mut seen_load = false;
    let mut executable_entry = false;

    for index in 0..program_count as usize {
        let offset = program_offset as usize + index * PROGRAM_HEADER_BYTES as usize;

        let program_type = u32_at(bytes, offset);
        let flags = u32_at(bytes, offset + 4);
        let file_offset = u64_at(bytes, offset + 8);
        let virtual_address = u64_at(bytes, offset + 16);
        let file_size = u64_at(bytes, offset + 32);
        let memory_size = u64_at(bytes, offset + 40);
        let align = u64_at(bytes, offset + 48);

        match program_type {
            PT_DYNAMIC => return Err(ElfError::DynamicLinkingUnsupported),
            PT_INTERP => return Err(ElfError::InterpreterUnsupported),
            PT_LOAD => {}
            _ => continue,
        }

        seen_load = true;

        if memory_size == 0 {
            return Err(ElfError::EmptySegment);
        }

        if file_size > memory_size {
            return Err(ElfError::MemorySmallerThanFile);
        }

        let file_end = file_offset
            .checked_add(file_size)
            .ok_or(ElfError::SegmentOutOfBounds)?;

        if file_end > bytes.len() as u64 {
            return Err(ElfError::SegmentOutOfBounds);
        }

        let memory_end = virtual_address
            .checked_add(memory_size)
            .ok_or(ElfError::AddressOutsideUserRange)?;

        if !is_canonical(virtual_address) || !is_canonical(memory_end - 1) {
            return Err(ElfError::NonCanonicalAddress);
        }

        if virtual_address < range.base || memory_end > range_end {
            return Err(ElfError::AddressOutsideUserRange);
        }

        if !is_power_of_two(align) {
            return Err(ElfError::InvalidAlignment);
        }

        if align > 1 && virtual_address % align != file_offset % align {
            return Err(ElfError::MisalignedSegment);
        }

        let segment = LoadSegment {
            file_offset,
            file_size,
            memory_size,
            virtual_address,
            readable: flags & PF_R != 0,
            writable: flags & PF_W != 0,
            executable: flags & PF_X != 0,
        };

        if segment.is_writable_and_executable() {
            return Err(ElfError::WritableExecutable);
        }

        let segment_start_page = virtual_address & !0xfff;
        let segment_end_page = match memory_end.checked_add(0xfff) {
            Some(value) => value & !0xfff,
            None => return Err(ElfError::AddressOutsideUserRange),
        };

        for previous in plan.segments() {
            let previous_start_page = previous.virtual_address & !0xfff;
            let previous_end_page = match previous
                .checked_memory_end()
                .and_then(|end| end.checked_add(0xfff))
            {
                Some(value) => value & !0xfff,
                None => return Err(ElfError::AddressOutsideUserRange),
            };

            if segment_start_page < previous_end_page && previous_start_page < segment_end_page {
                return Err(ElfError::OverlappingSegments);
            }
        }

        if entry >= virtual_address && entry < memory_end && segment.executable {
            executable_entry = true;
        }

        plan.segments[plan.count] = segment;
        plan.count += 1;
    }

    if !seen_load {
        return Err(ElfError::NoProgramHeaders);
    }

    if !plan.segments().iter().any(|segment| segment.executable) {
        return Err(ElfError::NoExecutableSegment);
    }

    if !executable_entry {
        return Err(ElfError::InvalidEntryPoint);
    }

    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x0000_0060_0000_0000;
    const RANGE_BYTES: u64 = 16 * 1024 * 1024;
    const CODE_OFFSET: u64 = 0x2000;

    struct Image {
        bytes: [u8; 16384],
        length: usize,
    }

    impl Image {
        fn new() -> Self {
            let mut image = Self {
                bytes: [0; 16384],
                length: CODE_OFFSET as usize + 64,
            };

            image.bytes[0..4].copy_from_slice(&MAGIC);
            image.bytes[4] = ELFCLASS64;
            image.bytes[5] = ELFDATA2LSB;
            image.bytes[6] = EV_CURRENT;
            image.set_u16(16, ET_EXEC);
            image.set_u16(18, EM_X86_64);
            image.set_u32(20, 1);
            image.set_u64(24, BASE + CODE_OFFSET);
            image.set_u64(32, ELF_HEADER_BYTES);
            image.set_u64(40, 0);
            image.set_u16(52, ELF_HEADER_BYTES as u16);
            image.set_u16(54, PROGRAM_HEADER_BYTES as u16);
            image.set_u16(56, 1);
            image.set_u16(58, PROGRAM_HEADER_BYTES as u16);
            image.set_u32(64, PT_LOAD);
            image.set_u32(68, PF_R | PF_X);
            image.set_u64(72, CODE_OFFSET);
            image.set_u64(80, BASE + CODE_OFFSET);
            image.set_u64(96, 16);
            image.set_u64(104, 32);
            image.set_u64(112, 1);

            image
        }

        fn set_u16(&mut self, offset: usize, value: u16) {
            self.bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }

        fn set_u32(&mut self, offset: usize, value: u32) {
            self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }

        fn set_u64(&mut self, offset: usize, value: u64) {
            self.bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }

        #[allow(clippy::too_many_arguments)]
        fn set_program_header(
            &mut self,
            index: usize,
            program_type: u32,
            flags: u32,
            file_offset: u64,
            virtual_address: u64,
            file_size: u64,
            memory_size: u64,
            align: u64,
        ) {
            let offset = ELF_HEADER_BYTES as usize + index * PROGRAM_HEADER_BYTES as usize;
            self.set_u32(offset, program_type);
            self.set_u32(offset + 4, flags);
            self.set_u64(offset + 8, file_offset);
            self.set_u64(offset + 16, virtual_address);
            self.set_u64(offset + 32, file_size);
            self.set_u64(offset + 40, memory_size);
            self.set_u64(offset + 48, align);
        }

        fn as_slice(&self) -> &[u8] {
            &self.bytes[..self.length]
        }
    }

    fn range() -> UserRange {
        UserRange {
            base: BASE,
            bytes: RANGE_BYTES,
        }
    }

    #[test]
    fn accepts_a_minimal_executable() {
        let image = Image::new();
        let plan = parse(image.as_slice(), range()).expect("a valid image");

        assert_eq!(plan.entry, BASE + CODE_OFFSET);
        assert_eq!(plan.segment_count(), 1);
        assert_eq!(plan.segments()[0].file_size, 16);
        assert_eq!(plan.segments()[0].memory_size, 32);
        assert!(plan.segments()[0].readable);
        assert!(plan.segments()[0].executable);
        assert!(!plan.segments()[0].writable);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut image = Image::new();
        image.bytes[0] = 0;

        assert_eq!(parse(image.as_slice(), range()), Err(ElfError::BadMagic));
    }

    #[test]
    fn rejects_a_32_bit_object() {
        let mut image = Image::new();
        image.bytes[4] = 1;

        assert_eq!(parse(image.as_slice(), range()), Err(ElfError::Not64Bit));
    }

    #[test]
    fn rejects_big_endian_encoding() {
        let mut image = Image::new();
        image.bytes[5] = 2;

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::NotLittleEndian)
        );
    }

    #[test]
    fn rejects_a_wrong_ident_version() {
        let mut image = Image::new();
        image.bytes[6] = 2;

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::BadIdentVersion)
        );
    }

    #[test]
    fn rejects_a_truncated_header() {
        let image = Image::new();

        assert_eq!(
            parse(&image.as_slice()[..32], range()),
            Err(ElfError::TruncatedHeader)
        );
    }

    #[test]
    fn rejects_a_wrong_header_version() {
        let mut image = Image::new();
        image.set_u32(20, 2);

        assert_eq!(parse(image.as_slice(), range()), Err(ElfError::BadVersion));
    }

    #[test]
    fn rejects_a_wrong_machine() {
        let mut image = Image::new();
        image.set_u16(18, 183);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::WrongMachine)
        );
    }

    #[test]
    fn rejects_an_object_file() {
        let mut image = Image::new();
        image.set_u16(16, 1);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::UnsupportedType)
        );
    }

    #[test]
    fn rejects_a_wrong_header_size() {
        let mut image = Image::new();
        image.set_u16(52, 52);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::BadHeaderSize)
        );
    }

    #[test]
    fn rejects_a_wrong_program_header_size() {
        let mut image = Image::new();
        image.set_u16(54, 32);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::BadProgramHeaderSize)
        );
    }

    #[test]
    fn rejects_a_missing_program_header_table() {
        let mut image = Image::new();
        image.set_u16(56, 0);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::NoProgramHeaders)
        );
    }

    #[test]
    fn rejects_a_program_header_table_outside_the_file() {
        let mut image = Image::new();
        image.set_u64(32, 0x4000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn rejects_too_many_program_headers() {
        let mut image = Image::new();
        image.set_u16(56, MAX_SEGMENTS as u16 + 1);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::TooManyProgramHeaders)
        );
    }

    #[test]
    fn rejects_a_segment_outside_the_file() {
        let mut image = Image::new();
        image.set_u64(72, 0x4000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::SegmentOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_file_offset_overflow() {
        let mut image = Image::new();
        image.set_u64(72, u64::MAX);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::SegmentOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_memory_size_smaller_than_the_file_size() {
        let mut image = Image::new();
        image.set_u64(96, 64);
        image.set_u64(104, 32);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::MemorySmallerThanFile)
        );
    }

    #[test]
    fn rejects_a_zero_memory_segment() {
        let mut image = Image::new();
        image.set_u64(96, 0);
        image.set_u64(104, 0);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::EmptySegment)
        );
    }

    #[test]
    fn rejects_a_non_power_of_two_alignment() {
        let mut image = Image::new();
        image.set_u64(112, 3);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InvalidAlignment)
        );
    }

    #[test]
    fn rejects_a_misaligned_segment() {
        let mut image = Image::new();
        image.set_u64(112, 0x1000);
        image.set_u64(72, 1);
        image.set_u64(96, 8);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::MisalignedSegment)
        );
    }

    #[test]
    fn rejects_a_noncanonical_segment() {
        let mut image = Image::new();
        image.set_u64(80, 0x0001_0000_0000_0000);
        image.set_u64(24, 0x0001_0000_0000_0000);

        assert!(!is_canonical(0x0001_0000_0000_0000));
        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InvalidEntryPoint)
        );
    }

    #[test]
    fn rejects_a_kernel_range_segment() {
        let mut image = Image::new();
        image.set_u64(80, 0xffff_ffff_8000_0000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::AddressOutsideUserRange)
        );
    }

    #[test]
    fn rejects_a_writable_executable_segment() {
        let mut image = Image::new();
        image.set_u32(68, PF_R | PF_W | PF_X);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::WritableExecutable)
        );
    }

    #[test]
    fn rejects_an_entry_outside_an_executable_segment() {
        let mut image = Image::new();
        image.set_u64(24, BASE + 0x1000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InvalidEntryPoint)
        );
    }

    #[test]
    fn rejects_a_non_executable_entry_segment() {
        let mut image = Image::new();
        image.set_u32(68, PF_R | PF_W);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::NoExecutableSegment)
        );
    }

    #[test]
    fn rejects_a_noncanonical_entry() {
        let mut image = Image::new();
        image.set_u64(24, 0x0001_0000_0000_0000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InvalidEntryPoint)
        );
    }

    #[test]
    fn rejects_dynamic_linking() {
        let mut image = Image::new();
        image.set_u32(64, PT_DYNAMIC);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::DynamicLinkingUnsupported)
        );
    }

    #[test]
    fn rejects_a_program_interpreter() {
        let mut image = Image::new();
        image.set_u32(64, PT_INTERP);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InterpreterUnsupported)
        );
    }

    #[test]
    fn reports_zero_fill_beyond_the_file_bytes() {
        let image = Image::new();
        let plan = parse(image.as_slice(), range()).expect("a valid image");
        let segment = plan.segments()[0];

        assert_eq!(segment.memory_size - segment.file_size, 16);
    }

    #[test]
    fn detects_a_reserved_range_overlap() {
        let image = Image::new();
        let plan = parse(image.as_slice(), range()).expect("a valid image");

        assert!(plan.overlaps(BASE + CODE_OFFSET, 1));
        assert!(!plan.overlaps(BASE + CODE_OFFSET + 0x2000, 1));
    }

    #[test]
    fn rejects_overlapping_segments() {
        let mut image = Image::new();
        image.length = CODE_OFFSET as usize + 256;
        image.set_u64(32, ELF_HEADER_BYTES);
        image.set_u16(56, 2);

        // Second header starts at 64 + 56 = 120.
        image.set_u32(120, PT_LOAD);
        image.set_u32(124, PF_R);
        image.set_u64(128, CODE_OFFSET);
        image.set_u64(136, BASE + CODE_OFFSET + 16);
        image.set_u64(152, 8);
        image.set_u64(160, 8);
        image.set_u64(168, 1);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::OverlappingSegments)
        );
    }

    #[test]
    fn rejects_short_or_partial_headers() {
        let image = Image::new();

        for length in [0, 1, 3, 4, 32, 63] {
            assert_eq!(
                parse(&image.as_slice()[..length], range()),
                Err(ElfError::TruncatedHeader)
            );
        }
    }

    #[test]
    fn rejects_an_unaligned_program_header_table() {
        let mut image = Image::new();
        image.set_u64(32, 65);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_program_header_table_offset_overflow() {
        let mut image = Image::new();
        image.set_u64(32, u64::MAX - 7);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_program_header_table_end_overflow() {
        let mut image = Image::new();
        image.set_u64(32, u64::MAX - 7);
        image.set_u16(56, 2);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_truncated_program_header_table() {
        let mut image = Image::new();
        image.length = ELF_HEADER_BYTES as usize;

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::ProgramHeaderTableOutOfBounds)
        );
    }

    #[test]
    fn accepts_a_zero_file_size_bss_segment() {
        let mut image = Image::new();
        image.set_u64(72, 0);
        image.set_u64(96, 0);
        image.set_u64(104, 32);

        let plan = parse(image.as_slice(), range()).expect("a BSS-only segment");
        let segment = plan.segments()[0];

        assert_eq!(segment.file_size, 0);
        assert_eq!(segment.memory_size, 32);
    }

    #[test]
    fn accepts_a_bss_segment_offset_at_end_of_file() {
        let mut image = Image::new();
        image.set_u64(72, image.length as u64);
        image.set_u64(96, 0);
        image.set_u64(104, 32);

        let plan = parse(image.as_slice(), range()).expect("an end-of-file BSS offset");
        assert_eq!(plan.segments()[0].file_size, 0);
    }

    #[test]
    fn rejects_a_segment_whose_file_end_crosses_the_file() {
        let mut image = Image::new();
        image.set_u64(96, 65);
        image.set_u64(104, 65);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::SegmentOutOfBounds)
        );
    }

    #[test]
    fn rejects_a_segment_memory_end_overflow() {
        let mut image = Image::new();
        image.set_u64(80, u64::MAX - 0xfff);
        image.set_u64(104, 0x2000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::AddressOutsideUserRange)
        );
    }

    #[test]
    fn rejects_a_segment_crossing_the_low_canonical_boundary() {
        let mut image = Image::new();
        image.set_u64(80, 0x0000_7fff_ffff_f800);
        image.set_u64(104, 0x1000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::NonCanonicalAddress)
        );
    }

    #[test]
    fn rejects_a_segment_below_the_user_range() {
        let mut image = Image::new();
        image.set_u64(80, BASE - 0x1000);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::AddressOutsideUserRange)
        );
    }

    #[test]
    fn rejects_a_segment_above_the_user_range() {
        let mut image = Image::new();
        image.set_u64(80, BASE + RANGE_BYTES);
        image.set_u64(96, 0);
        image.set_u64(104, 1);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::AddressOutsideUserRange)
        );
    }

    #[test]
    fn accepts_a_segment_ending_at_the_user_range_limit() {
        let mut image = Image::new();
        let end = BASE + RANGE_BYTES;
        image.set_u64(24, end - 0x1000);
        image.set_u64(80, end - 0x1000);
        image.set_u64(104, 0x1000);

        let plan = parse(image.as_slice(), range()).expect("exact range limit");
        assert_eq!(plan.segments()[0].memory_end(), end);
    }

    #[test]
    fn rejects_invalid_or_overflowing_user_ranges() {
        let image = Image::new();

        assert_eq!(
            parse(
                image.as_slice(),
                UserRange {
                    base: BASE,
                    bytes: 0,
                }
            ),
            Err(ElfError::AddressOutsideUserRange)
        );
        assert_eq!(
            parse(
                image.as_slice(),
                UserRange {
                    base: BASE,
                    bytes: u64::MAX,
                }
            ),
            Err(ElfError::AddressOutsideUserRange)
        );
        assert_eq!(
            parse(
                image.as_slice(),
                UserRange {
                    base: 0x0000_7fff_ffff_f000,
                    bytes: 0x2000,
                }
            ),
            Err(ElfError::AddressOutsideUserRange)
        );
    }

    #[test]
    fn user_range_contains_rejects_empty_overflowing_and_outside_ranges() {
        let range = range();

        assert!(!range.contains(BASE, 0));
        assert!(range.contains(BASE, 1));
        assert!(range.contains(BASE + RANGE_BYTES - 1, 1));
        assert!(!range.contains(BASE + RANGE_BYTES, 1));
        assert!(!range.contains(BASE, RANGE_BYTES + 1));
        assert!(!range.contains(u64::MAX, 2));
        assert!(!range.contains(0, 1));
    }

    #[test]
    fn overlaps_rejects_empty_ranges_and_guards_overflow() {
        let image = Image::new();
        let plan = parse(image.as_slice(), range()).expect("a valid image");
        let start = BASE + CODE_OFFSET;

        assert!(!plan.overlaps(start + 1, 0));
        assert!(!plan.overlaps(start & !0xfff, 0));
        assert!(plan.overlaps(u64::MAX, 1));
        assert!(plan.overlaps(start, 1));
        assert!(!plan.overlaps(start + 0x1000, 0x1000));
        assert!(plan.overlaps(start + 0x0fff, 1));
    }

    #[test]
    fn checked_memory_end_rejects_overflow() {
        let segment = LoadSegment {
            virtual_address: u64::MAX - 0x10,
            memory_size: 0x20,
            ..LoadSegment::EMPTY
        };

        assert_eq!(segment.checked_memory_end(), None);
    }

    #[test]
    fn overlaps_fails_closed_for_an_overflowing_segment_range() {
        let plan = LoadPlan {
            entry: BASE,
            segments: [
                LoadSegment {
                    virtual_address: u64::MAX - 0x10,
                    memory_size: 0x20,
                    ..LoadSegment::EMPTY
                },
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
            ],
            count: 1,
        };

        assert!(plan.overlaps(BASE, 1));
        assert!(!plan.overlaps(BASE, 0));
    }

    #[test]
    fn overlaps_fails_closed_when_page_rounding_overflows() {
        let plan = LoadPlan {
            entry: BASE,
            segments: [
                LoadSegment {
                    virtual_address: u64::MAX - 0xfff,
                    memory_size: 1,
                    ..LoadSegment::EMPTY
                },
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
                LoadSegment::EMPTY,
            ],
            count: 1,
        };

        assert!(plan.overlaps(BASE, 1));
    }

    #[test]
    fn accepts_a_segment_ending_exactly_at_a_page_boundary() {
        let mut image = Image::new();
        image.set_u64(104, 0x1000);

        let plan = parse(image.as_slice(), range()).expect("exact page boundary");
        let segment = plan.segments()[0];

        assert_eq!(segment.memory_end() & 0xfff, 0);
        assert_eq!(segment.memory_end(), BASE + CODE_OFFSET + 0x1000);
    }

    #[test]
    fn accepts_the_maximum_number_of_load_segments() {
        let mut image = Image::new();
        image.set_u64(24, BASE);
        image.set_u16(56, MAX_SEGMENTS as u16);

        for index in 0..MAX_SEGMENTS {
            let flags = if index == 0 { PF_R | PF_X } else { PF_R };
            image.set_program_header(
                index,
                PT_LOAD,
                flags,
                0,
                BASE + index as u64 * 0x1000,
                0,
                0x1000,
                1,
            );
        }

        let plan = parse(image.as_slice(), range()).expect("eight load segments");
        assert_eq!(plan.segment_count(), MAX_SEGMENTS);
        assert_eq!(
            plan.segments()[MAX_SEGMENTS - 1].memory_end(),
            BASE + MAX_SEGMENTS as u64 * 0x1000
        );
    }

    #[test]
    fn rejects_a_file_with_only_non_load_program_headers() {
        let mut image = Image::new();
        image.set_u32(64, 0);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::NoProgramHeaders)
        );
    }

    #[test]
    fn rejects_dynamic_and_interpreter_headers_after_a_load_segment() {
        let mut image = Image::new();
        image.set_u16(56, 2);
        image.set_program_header(1, PT_DYNAMIC, 0, 0, 0, 0, 0, 1);

        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::DynamicLinkingUnsupported)
        );

        image.set_program_header(1, PT_INTERP, 0, 0, 0, 0, 0, 1);
        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::InterpreterUnsupported)
        );
    }

    #[test]
    fn entry_point_is_exclusive_at_the_segment_end() {
        let segment_end = BASE + CODE_OFFSET + 32;
        let mut last = Image::new();
        last.set_u64(24, segment_end - 1);

        let plan = parse(last.as_slice(), range()).expect("last byte entry");
        assert_eq!(plan.entry, segment_end - 1);

        last.set_u64(24, segment_end);
        assert_eq!(
            parse(last.as_slice(), range()),
            Err(ElfError::InvalidEntryPoint)
        );
    }

    #[test]
    fn accepts_matching_large_alignment_and_rejects_mismatched_file_offset() {
        let mut image = Image::new();
        image.set_u64(72, CODE_OFFSET);
        image.set_u64(80, BASE + CODE_OFFSET);
        image.set_u64(104, 0x1000);
        image.set_u64(112, 0x1000);

        assert!(parse(image.as_slice(), range()).is_ok());

        image.set_u64(72, CODE_OFFSET + 8);
        assert_eq!(
            parse(image.as_slice(), range()),
            Err(ElfError::MisalignedSegment)
        );
    }

    #[test]
    fn all_rejected_images_have_a_description() {
        for error in [
            ElfError::BadMagic,
            ElfError::Not64Bit,
            ElfError::NotLittleEndian,
            ElfError::BadIdentVersion,
            ElfError::TruncatedHeader,
            ElfError::BadVersion,
            ElfError::UnsupportedType,
            ElfError::WrongMachine,
            ElfError::BadHeaderSize,
            ElfError::BadProgramHeaderSize,
            ElfError::NoProgramHeaders,
            ElfError::TooManyProgramHeaders,
            ElfError::ProgramHeaderTableOutOfBounds,
            ElfError::SegmentOutOfBounds,
            ElfError::EmptySegment,
            ElfError::MemorySmallerThanFile,
            ElfError::InvalidAlignment,
            ElfError::MisalignedSegment,
            ElfError::NonCanonicalAddress,
            ElfError::AddressOutsideUserRange,
            ElfError::WritableExecutable,
            ElfError::OverlappingSegments,
            ElfError::NoExecutableSegment,
            ElfError::InvalidEntryPoint,
            ElfError::DynamicLinkingUnsupported,
            ElfError::InterpreterUnsupported,
        ] {
            assert!(!error.description().is_empty());
        }
    }
}
