//! ELF64 user-program loader.
//!
//! `nova-elf` validates the executable and returns a load plan. This module
//! allocates and maps the plan into a process address space, copies file bytes,
//! zeroes the memory beyond them, and creates a non-executable stack.
//!
//! The image comes from an explicit in-memory source. The boot tests build
//! their small ELF images in kernel memory. NOVA has a read-only FAT mount
//! boundary in the block-test build, but it has no filesystem-backed ELF
//! loader and no application file ABI.

use nova_elf::{ElfError, UserRange, parse};

use super::process::{
    AddressSpace, PAGE_BYTES, SpaceError, USER_STACK_BASE, USER_STACK_PAGES, USER_STACK_TOP,
    USER_WINDOW_BASE, USER_WINDOW_BYTES, UserPermissions,
};

/// Maximum bytes that one test image may occupy.
pub const MAX_IMAGE_BYTES: u64 = 512 * 1024;

/// Why a program could not be loaded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadError {
    /// The ELF parser rejected the image.
    Elf(ElfError),
    /// The address space rejected an operation.
    Space(SpaceError),
    /// The image is larger than the loader limit.
    ImageTooLarge,
    /// A segment overlaps the stack window.
    StackOverlap,
    /// The stack could not be created.
    StackFailed,
    /// The entry point is not mapped.
    EntryNotMapped,
    /// The entry point is writable.
    EntryWritable,
    /// The entry point is not executable.
    EntryNotExecutable,
}

impl LoadError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Elf(error) => error.description(),
            Self::Space(error) => error.description(),
            Self::ImageTooLarge => "the executable image is too large",
            Self::StackOverlap => "a segment overlaps the user stack",
            Self::StackFailed => "the user stack could not be created",
            Self::EntryNotMapped => "the entry point is not mapped",
            Self::EntryWritable => "the entry point is writable",
            Self::EntryNotExecutable => "the entry point is not executable",
        }
    }
}

impl From<ElfError> for LoadError {
    fn from(error: ElfError) -> Self {
        Self::Elf(error)
    }
}

impl From<SpaceError> for LoadError {
    fn from(error: SpaceError) -> Self {
        Self::Space(error)
    }
}

/// One loaded program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoadedProgram {
    /// First instruction.
    pub entry: u64,
    /// Initial stack pointer.
    pub stack_top: u64,
    /// Number of mapped segments.
    pub segments: usize,
    /// Number of mapped user pages, including the stack.
    pub pages: u64,
    /// Bytes copied from the image.
    pub file_bytes: u64,
    /// Zero-filled bytes after the copied bytes.
    pub zero_bytes: u64,
}

/// Returns the ELF policy range for the boot test.
pub const fn user_range() -> UserRange {
    UserRange {
        base: USER_WINDOW_BASE,
        bytes: USER_WINDOW_BYTES,
    }
}

/// Loads one executable image into a fresh address space.
///
/// The caller owns `space` on failure and must destroy it. Every frame that
/// the loader allocated is tracked by the space, so `destroy` releases it even
/// after a partial load.
pub fn load(space: &mut AddressSpace, image: &[u8]) -> Result<LoadedProgram, LoadError> {
    if image.len() as u64 > MAX_IMAGE_BYTES {
        return Err(LoadError::ImageTooLarge);
    }

    let plan = parse(image, user_range())?;

    if plan.overlaps(USER_STACK_BASE, USER_STACK_PAGES as u64 * PAGE_BYTES) {
        return Err(LoadError::StackOverlap);
    }

    let mut pages = 0u64;
    let mut file_bytes = 0u64;
    let mut zero_bytes = 0u64;

    for segment in plan.segments() {
        let first = segment.virtual_address & !0xfff;
        let end = segment
            .virtual_address
            .checked_add(segment.memory_size)
            .ok_or(LoadError::Space(SpaceError::LengthOverflow))?;
        let last = end.saturating_add(0xfff) & !0xfff;
        let mut page = first;

        while page < last {
            let permissions = UserPermissions {
                writable: segment.writable,
                executable: segment.executable,
            };
            let frame = space.map_new_page(page, permissions)?;
            pages += 1;

            // The file bytes for this page start at the segment file offset
            // plus the distance from the segment start to the page start.
            let page_file_start = page.saturating_sub(segment.virtual_address);
            let copy_from = page_file_start.min(segment.file_size);
            let copy_end = segment
                .file_size
                .min(page_file_start.saturating_add(PAGE_BYTES));

            if copy_end > copy_from {
                let length = (copy_end - copy_from) as usize;
                let file_start = segment
                    .file_offset
                    .checked_add(copy_from)
                    .ok_or(LoadError::Space(SpaceError::LengthOverflow))?
                    as usize;
                let file_end = file_start + length;

                if file_end > image.len() {
                    return Err(LoadError::Elf(ElfError::SegmentOutOfBounds));
                }

                let offset = (segment.virtual_address + copy_from - page) as usize;
                space.write_frame(frame, offset, &image[file_start..file_end])?;
                file_bytes += length as u64;
            }

            zero_bytes += PAGE_BYTES - (copy_end - copy_from);

            page = page
                .checked_add(PAGE_BYTES)
                .ok_or(LoadError::Space(SpaceError::LengthOverflow))?;
        }
    }

    for index in 0..USER_STACK_PAGES {
        space
            .map_new_page(
                USER_STACK_BASE + index as u64 * PAGE_BYTES,
                UserPermissions::READ_WRITE,
            )
            .map_err(|error| match error {
                SpaceError::OutOfMemory | SpaceError::FrameCapacity => LoadError::StackFailed,
                other => LoadError::Space(other),
            })?;
        pages += 1;
    }

    let (_, entry_permissions) = space
        .translate(plan.entry & !0xfff)
        .ok_or(LoadError::EntryNotMapped)?;

    if entry_permissions.writable {
        return Err(LoadError::EntryWritable);
    }

    if !entry_permissions.executable {
        return Err(LoadError::EntryNotExecutable);
    }

    Ok(LoadedProgram {
        entry: plan.entry,
        stack_top: USER_STACK_TOP,
        segments: plan.segment_count(),
        pages,
        file_bytes,
        zero_bytes,
    })
}
