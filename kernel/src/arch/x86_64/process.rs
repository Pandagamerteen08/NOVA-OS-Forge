//! Process address spaces and user-memory access.
//!
//! An address space is a private page-table root. It copies the kernel,
//! HHDM and APIC register-window root entries from the active kernel tree and
//! owns every table below one approved user window. The process loader maps
//! executable segments and the user stack into that window.
//!
//! The module also validates user pointers and copies bytes from user memory.
//! A syscall must use these helpers; it must never dereference a user pointer.
//! All page-table writes go through the HHDM. The frames are tracked so that
//! [`AddressSpace::destroy`] can release them after the CPU has left the
//! address space.

use core::ptr;

use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::frame::release_tracked_frames;
use nova_memory::paging::capabilities::PagingCapabilities;
use nova_memory::paging::levels::PageTableLevel;
use nova_memory::paging::reader::{PageTableIndex, PageTableReader};
use nova_memory::paging::supervisor::{SupervisorMappingError, validate_supervisor_subtree};

use super::paging::layout::USER_CODE_BASE;
use super::paging::switch;

/// Bytes in one page.
pub const PAGE_BYTES: u64 = 4096;

/// First virtual address of the approved user window.
pub const USER_WINDOW_BASE: u64 = USER_CODE_BASE;

/// Size of the approved user window.
pub const USER_WINDOW_BYTES: u64 = 64 * 1024 * 1024;

/// First byte after the approved user window.
pub const USER_WINDOW_END: u64 = USER_WINDOW_BASE + USER_WINDOW_BYTES;

/// Top of the user stack.
pub const USER_STACK_TOP: u64 = USER_WINDOW_END;

/// Number of pages in the user stack.
pub const USER_STACK_PAGES: usize = 4;

/// Maximum number of page-table frames that one space may own.
///
/// The window spans 64 MiB inside one 1 GiB PDPT entry, so it needs at most
/// 32 page tables plus the root. Extra room keeps the limit simple.
pub const MAX_TABLE_FRAMES: usize = 96;

/// Maximum number of user data frames that one space may own.
///
/// Measured budget: the trusted accounts service loads 6,741 frames (an ELF
/// with a 26 MiB static Argon2id workspace, other static data, and a 32-page
/// service stack). 7,168 frames (28 MiB) leaves 427 frames of headroom.
/// The static frame list grows by 16 processes * (7,168 - 512) * 8 = 851,968
/// bytes of kernel BSS; physical RAM is consumed only by mapped frames.
pub const MAX_USER_FRAMES: usize = 7_168;

/// Maximum number of graphics shared-surface mappings in one address space.
///
/// Four 1280x768 double-buffered windows need at most 8 active mappings, the
/// display output surface adds one, and resize retirement adds two more
/// (11). Twelve gives one spare slot with a small static cost.
pub const MAX_SHARED_MAPPINGS: usize = 12;

/// One bounded shared-surface mapping owned by this address space.
///
/// The frames belong to the shared-surface object, not to the space. Tearing
/// down the space drops these table entries without releasing the frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SharedMapping {
    /// Kernel shared-surface object identifier.
    pub surface_id: u32,
    /// First virtual address of the mapping in the user window.
    pub base: u64,
    /// Number of mapped pages.
    pub pages: u32,
    /// Logical pixel byte length of the surface.
    pub byte_len: u32,
    /// True when the mapping is writable by ring 3.
    pub writable: bool,
}

impl SharedMapping {
    /// Empty mapping placeholder.
    pub const EMPTY: Self = Self {
        surface_id: 0,
        base: 0,
        pages: 0,
        byte_len: 0,
        writable: false,
    };
}

/// Present page-table entry.
const PRESENT: u64 = 1;

/// Writable page-table entry.
const WRITABLE: u64 = 1 << 1;

/// User-accessible page-table entry.
const USER: u64 = 1 << 2;

/// No-execute page-table entry.
const NO_EXECUTE: u64 = 1 << 63;

/// Mask for the physical address in a page-table entry.
const ADDRESS_MASK: u64 = 0x000f_ffff_ffff_f000;

/// Bits that must be clear in an intermediate user page-table entry.
///
/// Bits 52..63 include the protection-key and no-execute range; NOVA never
/// sets them on intermediate entries. Rejecting them prevents a corrupted
/// entry from being treated as a table pointer or silently ignored.
const INTERMEDIATE_RESERVED_MASK: u64 = 0xfff0_0000_0000_0000;

/// Bits that must be clear in a user leaf entry. Bit 63 (NX) is valid on a
/// leaf, so only bits 52..62 are reserved here.
const LEAF_RESERVED_MASK: u64 = 0x7ff0_0000_0000_0000;

/// One permission request for a user page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserPermissions {
    /// The page is writable.
    pub writable: bool,
    /// The page is executable.
    pub executable: bool,
}

impl UserPermissions {
    /// Read/write, non-executable permissions.
    pub const READ_WRITE: Self = Self {
        writable: true,
        executable: false,
    };

    /// Returns true when the request would violate write-xor-execute.
    pub const fn violates_wxorx(self) -> bool {
        self.writable && self.executable
    }
}

/// Why a page operation failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpaceError {
    /// The HHDM is not recorded.
    NoHhdm,
    /// The active kernel root is not recorded.
    NoKernelRoot,
    /// The active tree does not map the kernel and HHDM entries.
    MissingSharedMapping,
    /// The frame allocator is out of memory.
    OutOfMemory,
    /// A frame address is not page aligned.
    MisalignedFrame,
    /// A virtual address is not page aligned.
    MisalignedAddress,
    /// The address is outside the user window.
    OutsideUserWindow,
    /// The request violates write-xor-execute.
    WritableExecutable,
    /// The table frame capacity is reached.
    TableCapacity,
    /// The user frame capacity is reached.
    FrameCapacity,
    /// The address is already mapped.
    AlreadyMapped,
    /// The address is not mapped.
    NotMapped,
    /// A page-table entry is not a table entry.
    HugePageInPath,
    /// The range length overflows.
    LengthOverflow,
    /// The range is too large for a syscall buffer.
    RangeTooLarge,
    /// The mapping does not allow the requested access.
    PermissionDenied,
    /// The tree is active and cannot be destroyed.
    SpaceActive,
    /// A frame could not be released.
    ReleaseFailed,
    /// The shared tree verification failed.
    VerifyFailed,
    /// A page-table entry has invalid reserved bits or a zero table address.
    CorruptedEntry,
    /// Five-level paging is active and process address spaces assume four.
    FiveLevelPaging,
    /// The space is being destroyed and cannot be mapped or executed again.
    Destroying,
    /// A shared kernel mapping is reachable from ring 3.
    SharedUserAccess,
}

impl SpaceError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::NoHhdm => "the HHDM offset is not recorded",
            Self::NoKernelRoot => "the kernel root is not active",
            Self::MissingSharedMapping => "the active tree does not map the kernel and HHDM",
            Self::OutOfMemory => "the frame allocator is out of memory",
            Self::MisalignedFrame => "a frame address is not page aligned",
            Self::MisalignedAddress => "a virtual address is not page aligned",
            Self::OutsideUserWindow => "the address is outside the user window",
            Self::WritableExecutable => "the page would be writable and executable",
            Self::TableCapacity => "the process page-table capacity is full",
            Self::FrameCapacity => "the process data-frame capacity is full",
            Self::AlreadyMapped => "the address is already mapped",
            Self::NotMapped => "the address is not mapped",
            Self::HugePageInPath => "a large-page entry is in the mapping path",
            Self::LengthOverflow => "the buffer length overflows the address space",
            Self::RangeTooLarge => "the buffer is too large for one request",
            Self::PermissionDenied => "the mapping does not allow the requested access",
            Self::SpaceActive => "the address space is still active",
            Self::ReleaseFailed => "a process frame could not be released",
            Self::VerifyFailed => "the process address space did not verify",
            Self::CorruptedEntry => "a user page-table entry is corrupted",
            Self::FiveLevelPaging => "five-level paging is not supported for process spaces",
            Self::Destroying => "the address space is being destroyed",
            Self::SharedUserAccess => "a shared kernel mapping is accessible from ring 3",
        }
    }
}

/// One process address space.
pub struct AddressSpace {
    root: u64,
    hhdm: u64,
    table_frames: [u64; MAX_TABLE_FRAMES],
    table_count: usize,
    user_frames: [u64; MAX_USER_FRAMES],
    user_count: usize,
    shared_mappings: [SharedMapping; MAX_SHARED_MAPPINGS],
    shared_count: usize,
    destroying: bool,
}

impl AddressSpace {
    /// An empty address space.
    pub const EMPTY: Self = Self {
        root: 0,
        hhdm: 0,
        table_frames: [0; MAX_TABLE_FRAMES],
        table_count: 0,
        user_frames: [0; MAX_USER_FRAMES],
        user_count: 0,
        shared_mappings: [SharedMapping::EMPTY; MAX_SHARED_MAPPINGS],
        shared_count: 0,
        destroying: false,
    };

    /// Returns the physical root address.
    pub const fn root(&self) -> u64 {
        self.root
    }

    /// Returns the number of owned page-table frames.
    pub const fn table_frames(&self) -> usize {
        self.table_count
    }

    /// Returns the number of owned user data frames.
    pub const fn user_frames(&self) -> usize {
        self.user_count
    }

    /// Returns true when the space has no root.
    pub const fn is_empty(&self) -> bool {
        self.root == 0
    }
}

/// Returns a writable HHDM pointer for one physical frame.
fn frame_ptr(hhdm: u64, frame: u64) -> *mut u8 {
    (hhdm + frame) as *mut u8
}

/// Reads one page-table entry.
///
/// # Safety
///
/// `table` must be a page-aligned table frame and `index` must be below 512.
unsafe fn read_entry(hhdm: u64, table: u64, index: usize) -> u64 {
    unsafe { ptr::read_volatile(frame_ptr(hhdm, table).cast::<u64>().add(index)) }
}

/// Writes one page-table entry.
///
/// # Safety
///
/// `table` must be an owned, zeroed table frame and `index` must be below 512.
unsafe fn write_entry(hhdm: u64, table: u64, index: usize, value: u64) {
    unsafe {
        ptr::write_volatile(frame_ptr(hhdm, table).cast::<u64>().add(index), value);
    }
}

/// Returns the 9-bit index of one address at one level.
const fn index_at(address: u64, shift: u32) -> usize {
    ((address >> shift) & 0x1ff) as usize
}

/// Returns true when CR4.LA57 enables five-level paging.
///
/// Process address spaces use four-level root indices. A five-level root
/// would be indexed at the wrong level, so creation fails explicitly instead
/// of walking or mapping the wrong table.
fn five_level_paging_enabled() -> bool {
    let cr4: u64;

    // Safety: reading CR4 changes no state.
    unsafe {
        core::arch::asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
    }

    (cr4 & (1 << 12)) != 0
}

/// Allocates and zeroes one frame.
pub fn allocate_frame() -> Result<u64, SpaceError> {
    let hhdm = switch::hhdm_offset();

    if hhdm == 0 {
        return Err(SpaceError::NoHhdm);
    }

    // Safety: the allocator was initialized once and this boot path has
    // exclusive access.
    let allocator =
        unsafe { (&mut *core::ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    let frame = allocator
        .allocate_frame()
        .map_err(|_| SpaceError::OutOfMemory)?;

    // Safety: the allocator returned an owned frame and the HHDM maps it.
    unsafe {
        ptr::write_bytes(frame_ptr(hhdm, frame), 0, PAGE_BYTES as usize);
    }

    Ok(frame)
}

/// Releases one physical frame.
pub fn release_frame(frame: u64) -> Result<(), SpaceError> {
    if frame == 0 || !frame.is_multiple_of(PAGE_BYTES) {
        return Err(SpaceError::MisalignedFrame);
    }

    // Safety: the caller owns the frame and this boot path has exclusive
    // access to the allocator.
    let allocator =
        unsafe { (&mut *core::ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };

    allocator
        .free_frame(frame)
        .map_err(|_| SpaceError::ReleaseFailed)
}

/// Reads shared page tables directly through the HHDM for validation.
struct SharedTableReader {
    hhdm: u64,
}

impl PageTableReader for SharedTableReader {
    type Error = ();

    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        let frame = table.get();

        if frame == 0 || !frame.is_multiple_of(PAGE_BYTES) {
            return Err(());
        }

        // Only frames owned by the active NOVA-owned kernel tree may be read.
        // A corrupted copied entry that points at an arbitrary physical page
        // must not turn validation into an HHDM read of unrelated memory.
        if !switch::owns_active_table(frame) {
            return Err(());
        }

        let alias = self.hhdm.checked_add(frame).ok_or(())?;

        if VirtualAddress::new(alias, VirtualAddressWidth::FourLevel).is_err() {
            return Err(());
        }

        // Safety: the frame is aligned, owned by the active page-table tree and
        // mapped by the HHDM. Shared tables are live kernel tables and are not
        // concurrently modified.
        Ok(unsafe { read_entry(self.hhdm, frame, index.get()) })
    }
}

/// Capabilities used to validate shared kernel tables.
///
/// Architecture-structural validation is deliberately independent of optional
/// CPU features: NX and both large-page sizes are allowed, and the physical
/// mask uses the architectural maximum. Any address that the active CPU
/// cannot use is still rejected by the boot paging checks.
const fn shared_validation_capabilities() -> PagingCapabilities {
    PagingCapabilities {
        physical_address_bits: 52,
        nx_supported: true,
        page_2m_supported: true,
        page_1g_supported: true,
        five_level_supported: false,
        pcid_supported: false,
    }
}

fn shared_mapping_error(error: SupervisorMappingError<()>) -> SpaceError {
    match error {
        SupervisorMappingError::MissingEntry => SpaceError::MissingSharedMapping,
        SupervisorMappingError::UserAccessible { .. } => SpaceError::SharedUserAccess,
        SupervisorMappingError::Entry(_)
        | SupervisorMappingError::Read(())
        | SupervisorMappingError::InvalidTableAddress
        | SupervisorMappingError::TableBudgetExceeded => SpaceError::CorruptedEntry,
    }
}

/// Validates that one copied shared root entry is well-formed and entirely
/// supervisor-only in effect.
fn validate_shared_root_entry(hhdm: u64, raw_entry: u64) -> Result<(), SpaceError> {
    if raw_entry == 0 {
        return Err(SpaceError::MissingSharedMapping);
    }

    let mut reader = SharedTableReader { hhdm };
    validate_supervisor_subtree(
        raw_entry,
        PageTableLevel::Pml4,
        shared_validation_capabilities(),
        &mut reader,
    )
    .map_err(shared_mapping_error)
}

/// Initializes one empty address space with the shared kernel entries in place.
///
/// The owner passes a slot from the kernel's static address-space table so
/// creation never copies the multi-kilobyte frame list through the kernel
/// stack.
pub fn initialize(space: &mut AddressSpace) -> Result<(), SpaceError> {
    if five_level_paging_enabled() {
        return Err(SpaceError::FiveLevelPaging);
    }

    let hhdm = switch::hhdm_offset();

    if hhdm == 0 {
        return Err(SpaceError::NoHhdm);
    }

    let active_root = switch::active_root_physical();

    if active_root == 0 || !switch::owns_active_table(active_root) {
        return Err(SpaceError::NoKernelRoot);
    }

    let kernel_index = index_at(crate::_start as *const () as u64, 39);
    let hhdm_index = index_at(hhdm, 39);
    let apic_index = index_at(nova_apic::MMIO_VIRTUAL_BASE, 39);
    let hardware_index = index_at(crate::hardware::HW_WINDOW_BASE, 39);

    // Safety: the active tree is live and the indices are below 512. Read the
    // shared entries before allocating a root so a missing mapping cannot leak
    // a frame on an error path.
    let (kernel_entry, hhdm_entry, apic_entry, hardware_entry) = unsafe {
        (
            read_entry(hhdm, active_root, kernel_index),
            read_entry(hhdm, active_root, hhdm_index),
            read_entry(hhdm, active_root, apic_index),
            read_entry(hhdm, active_root, hardware_index),
        )
    };

    // The kernel, HHDM, APIC and hardware MMIO windows must be present,
    // structurally valid and supervisor-only in effect before they are copied
    // into every process address space. Hardware MMIO is needed by kernel
    // syscalls and polling even while a ring-3 address space is active, but
    // ring 3 must never reach it.
    validate_shared_root_entry(hhdm, kernel_entry)?;
    validate_shared_root_entry(hhdm, hhdm_entry)?;
    validate_shared_root_entry(hhdm, apic_entry)?;
    // Hardware MMIO is initialized after the earliest boot self-tests create
    // their temporary address spaces. Share the window entry when present.
    if hardware_entry != 0 {
        validate_shared_root_entry(hhdm, hardware_entry)?;
    }

    let root = allocate_frame()?;

    // Safety: the root is owned, zeroed and a valid table frame.
    unsafe {
        write_entry(hhdm, root, kernel_index, kernel_entry);
        write_entry(hhdm, root, hhdm_index, hhdm_entry);
        write_entry(hhdm, root, apic_index, apic_entry);
        if hardware_entry != 0 {
            write_entry(hhdm, root, hardware_index, hardware_entry);
        }
    }

    space.reset();
    space.root = root;
    space.hhdm = hhdm;
    space.table_frames[0] = root;
    space.table_count = 1;
    space.destroying = false;

    Ok(())
}

impl AddressSpace {
    /// Resets this slot to the empty state without copying the frame list.
    ///
    /// Slots are reset only after the previous owner has released its frames
    /// or before the first use. Count fields define the live prefix, so stale
    /// backing-array entries are unreachable.
    pub fn reset(&mut self) {
        self.root = 0;
        self.hhdm = 0;
        self.table_count = 0;
        self.user_count = 0;
        self.shared_count = 0;
        self.destroying = false;
    }
    /// Returns true when a frame is one of this space's owned table frames.
    fn owns_table_frame(&self, frame: u64) -> bool {
        frame != 0 && self.table_frames[..self.table_count].contains(&frame)
    }

    /// Returns true when a frame is one of this space's owned user frames.
    fn owns_user_frame(&self, frame: u64) -> bool {
        frame != 0 && self.user_frames[..self.user_count].contains(&frame)
    }

    /// Allocates and tracks one zeroed table frame.
    fn allocate_table(&mut self) -> Result<u64, SpaceError> {
        if self.table_count == MAX_TABLE_FRAMES {
            return Err(SpaceError::TableCapacity);
        }

        let frame = allocate_frame()?;
        self.table_frames[self.table_count] = frame;
        self.table_count += 1;

        Ok(frame)
    }

    /// Allocates and tracks one zeroed user data frame.
    fn allocate_user_frame(&mut self) -> Result<u64, SpaceError> {
        if self.user_count == MAX_USER_FRAMES {
            return Err(SpaceError::FrameCapacity);
        }

        let frame = allocate_frame()?;
        self.user_frames[self.user_count] = frame;
        self.user_count += 1;

        Ok(frame)
    }

    /// Stops tracking one child table frame after it has been released.
    ///
    /// The root stays at index 0. A frame that could not be released stays
    /// tracked so `destroy` can retry it later.
    fn untrack_table_frame(&mut self, frame: u64) {
        let Some(position) = self.table_frames[1..self.table_count]
            .iter()
            .position(|owned| *owned == frame)
        else {
            return;
        };
        let position = position + 1;

        self.table_count -= 1;
        self.table_frames[position] = self.table_frames[self.table_count];
        self.table_frames[self.table_count] = 0;
    }

    /// Checks that an address is aligned and inside the user window.
    pub fn check_range(&self, address: u64, bytes: u64) -> Result<(), SpaceError> {
        if bytes == 0 {
            return Ok(());
        }

        if !address.is_multiple_of(PAGE_BYTES) {
            return Err(SpaceError::MisalignedAddress);
        }

        let end = address
            .checked_add(bytes)
            .ok_or(SpaceError::LengthOverflow)?;

        if address < USER_WINDOW_BASE || end > USER_WINDOW_END {
            return Err(SpaceError::OutsideUserWindow);
        }

        Ok(())
    }

    /// Maps one new user page and returns its physical frame.
    ///
    /// The frame is zeroed and owned by the space. If allocation fails after
    /// intermediate tables were created, those tables are detached and
    /// released immediately. A table whose release fails stays tracked, so
    /// `destroy` releases it exactly once later; a failed map never leaks an
    /// untracked frame and never double-releases a tracked frame.
    pub fn map_new_page(
        &mut self,
        address: u64,
        permissions: UserPermissions,
    ) -> Result<u64, SpaceError> {
        if permissions.violates_wxorx() {
            return Err(SpaceError::WritableExecutable);
        }

        if self.destroying {
            return Err(SpaceError::Destroying);
        }

        if self.root == 0 {
            return Err(SpaceError::NoKernelRoot);
        }

        if self.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }

        self.check_range(address, PAGE_BYTES)?;

        let root_index = index_at(address, 39);
        let pdpt_index = index_at(address, 30);
        let pd_index = index_at(address, 21);
        let pt_index = index_at(address, 12);

        let hhdm = self.hhdm;
        let root = self.root;
        let mut created = [(0u64, 0usize, 0u64); 3];
        let mut created_count = 0usize;

        // Safety: every table below is owned by this space and every index is
        // below 512. Missing tables are allocated and linked with user access,
        // so the leaf walk is legal from ring 3.
        let mapped = (|| -> Result<u64, SpaceError> {
            unsafe {
                let mut table = root;

                for index in [root_index, pdpt_index, pd_index] {
                    let entry = read_entry(hhdm, table, index);

                    if entry == 0 {
                        let parent = table;
                        let child = self.allocate_table()?;

                        if created_count < created.len() {
                            created[created_count] = (parent, index, child);
                            created_count += 1;
                        }

                        write_entry(hhdm, parent, index, child | PRESENT | WRITABLE | USER);
                        table = child;
                    } else {
                        if entry & PRESENT == 0 {
                            return Err(SpaceError::NotMapped);
                        }

                        if entry & (1 << 7) != 0 {
                            return Err(SpaceError::HugePageInPath);
                        }

                        if entry & INTERMEDIATE_RESERVED_MASK != 0 {
                            return Err(SpaceError::CorruptedEntry);
                        }

                        if entry & USER == 0 || (permissions.writable && entry & WRITABLE == 0) {
                            return Err(SpaceError::PermissionDenied);
                        }

                        let next = entry & ADDRESS_MASK;

                        if !self.owns_table_frame(next) {
                            return Err(SpaceError::CorruptedEntry);
                        }

                        table = next;
                    }
                }

                let existing = read_entry(hhdm, table, pt_index);

                if existing != 0 {
                    if existing & PRESENT != 0 {
                        return Err(SpaceError::AlreadyMapped);
                    }

                    return Err(SpaceError::CorruptedEntry);
                }

                let frame = self.allocate_user_frame()?;
                let mut flags = PRESENT | USER;

                if permissions.writable {
                    flags |= WRITABLE;
                }

                if !permissions.executable {
                    flags |= NO_EXECUTE;
                }

                write_entry(hhdm, table, pt_index, frame | flags);

                Ok(frame)
            }
        })();

        if let Err(error) = mapped {
            // Detach and release the newly created chain from the leaf upward.
            // A release failure leaves the frame in the ownership array for
            // destroy, so retrying cleanup cannot release it twice.
            for &(parent, index, child) in created[..created_count].iter().rev() {
                // Safety: the parent and child were created by this call and
                // the index is a root or intermediate index below 512.
                unsafe {
                    write_entry(hhdm, parent, index, 0);
                }

                if release_frame(child).is_ok() {
                    self.untrack_table_frame(child);
                }
            }

            return Err(error);
        }

        mapped
    }

    /// Returns the shared mapping that covers one virtual address.
    fn shared_mapping_at(&self, address: u64) -> Option<SharedMapping> {
        for mapping in self.shared_mappings[..self.shared_count].iter() {
            let span = u64::from(mapping.pages).saturating_mul(PAGE_BYTES);
            if address >= mapping.base && address - mapping.base < span {
                return Some(*mapping);
            }
        }
        None
    }

    /// Returns true when a leaf frame belongs to the shared surface mapped at
    /// this virtual address.
    fn shared_frame_matches(&self, address: u64, frame: u64) -> bool {
        let Some(mapping) = self.shared_mapping_at(address) else {
            return false;
        };
        let page_index = ((address - mapping.base) / PAGE_BYTES) as usize;
        crate::shared_surface::frame_for(mapping.surface_id, page_index) == Some(frame)
    }

    /// Returns true when one virtual page has no present leaf.
    fn page_is_unmapped(&self, address: u64) -> Result<bool, SpaceError> {
        if self.destroying {
            return Err(SpaceError::Destroying);
        }
        if self.root == 0 {
            return Err(SpaceError::NoKernelRoot);
        }
        if self.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }
        self.check_range(address, PAGE_BYTES)?;
        let hhdm = self.hhdm;
        let mut table = self.root;
        // Safety: every table reached is owned by this space and indices are
        // below 512.
        unsafe {
            for shift in [39, 30, 21] {
                let entry = read_entry(hhdm, table, index_at(address, shift));
                if entry & PRESENT == 0 {
                    return Ok(true);
                }
                if entry & (1 << 7) != 0
                    || entry & INTERMEDIATE_RESERVED_MASK != 0
                    || entry & USER == 0
                {
                    return Err(SpaceError::CorruptedEntry);
                }
                let next = entry & ADDRESS_MASK;
                if !self.owns_table_frame(next) {
                    return Err(SpaceError::CorruptedEntry);
                }
                table = next;
            }
            let entry = read_entry(hhdm, table, index_at(address, 12));
            if entry & PRESENT != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Finds a contiguous free virtual range for a shared surface.
    fn find_free_shared_range(&self, pages: usize) -> Result<u64, SpaceError> {
        let bytes = (pages as u64)
            .checked_mul(PAGE_BYTES)
            .ok_or(SpaceError::LengthOverflow)?;
        let mut candidate = USER_WINDOW_BASE;
        while candidate
            .checked_add(bytes)
            .is_some_and(|end| end <= USER_WINDOW_END)
        {
            let mut free = true;
            for index in 0..pages {
                let address = candidate + (index as u64) * PAGE_BYTES;
                if !self.page_is_unmapped(address)? {
                    free = false;
                    break;
                }
            }
            if free {
                return Ok(candidate);
            }
            candidate += PAGE_BYTES;
        }
        Err(SpaceError::FrameCapacity)
    }

    /// Maps one kernel-owned shared surface into this address space.
    ///
    /// The surface frames are borrowed, never released by this space. The
    /// returned address is inside the user window and page aligned. A failure
    /// removes every leaf written by this call and leaves no mapping record.
    pub fn map_shared_range(
        &mut self,
        surface_id: u32,
        frames: &[u64],
        byte_len: u32,
        writable: bool,
    ) -> Result<u64, SpaceError> {
        if self.destroying {
            return Err(SpaceError::Destroying);
        }
        if self.root == 0 {
            return Err(SpaceError::NoKernelRoot);
        }
        if self.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }
        if surface_id == 0 || frames.is_empty() || frames.len() > 1024 || byte_len == 0 {
            return Err(SpaceError::LengthOverflow);
        }
        if self.shared_count >= MAX_SHARED_MAPPINGS {
            return Err(SpaceError::FrameCapacity);
        }
        let base = self.find_free_shared_range(frames.len())?;
        let hhdm = self.hhdm;
        let root = self.root;
        let mut mapped = 0usize;
        let result = (|| -> Result<(), SpaceError> {
            for (page_index, frame) in frames.iter().enumerate() {
                if *frame == 0 || !frame.is_multiple_of(PAGE_BYTES) {
                    return Err(SpaceError::MisalignedFrame);
                }
                let address = base + (page_index as u64) * PAGE_BYTES;
                let mut table = root;
                // Safety: all child tables are owned by this space, indices
                // are below 512 and missing path tables are allocated here.
                unsafe {
                    for shift in [39, 30, 21] {
                        let index = index_at(address, shift);
                        let entry = read_entry(hhdm, table, index);
                        if entry == 0 {
                            let child = self.allocate_table()?;
                            write_entry(hhdm, table, index, child | PRESENT | WRITABLE | USER);
                            table = child;
                        } else {
                            if entry & PRESENT == 0 {
                                return Err(SpaceError::NotMapped);
                            }
                            if entry & (1 << 7) != 0 {
                                return Err(SpaceError::HugePageInPath);
                            }
                            if entry & INTERMEDIATE_RESERVED_MASK != 0 {
                                return Err(SpaceError::CorruptedEntry);
                            }
                            if entry & USER == 0 {
                                return Err(SpaceError::PermissionDenied);
                            }
                            let next = entry & ADDRESS_MASK;
                            if !self.owns_table_frame(next) {
                                return Err(SpaceError::CorruptedEntry);
                            }
                            table = next;
                        }
                    }
                    let leaf_index = index_at(address, 12);
                    if read_entry(hhdm, table, leaf_index) != 0 {
                        return Err(SpaceError::AlreadyMapped);
                    }
                    let mut flags = PRESENT | USER | NO_EXECUTE;
                    if writable {
                        flags |= WRITABLE;
                    }
                    write_entry(hhdm, table, leaf_index, *frame | flags);
                    core::arch::asm!(
                        "invlpg [{}]",
                        in(reg) address,
                        options(nostack, preserves_flags)
                    );
                }
                mapped += 1;
            }
            Ok(())
        })();
        if let Err(error) = result {
            for page_index in 0..mapped {
                let address = base + (page_index as u64) * PAGE_BYTES;
                // Safety: best-effort rollback of leaf entries this call wrote.
                unsafe {
                    let mut table = root;
                    for shift in [39, 30, 21] {
                        let entry = read_entry(hhdm, table, index_at(address, shift));
                        table = entry & ADDRESS_MASK;
                    }
                    write_entry(hhdm, table, index_at(address, 12), 0);
                    core::arch::asm!(
                        "invlpg [{}]",
                        in(reg) address,
                        options(nostack, preserves_flags)
                    );
                }
            }
            return Err(error);
        }
        self.shared_mappings[self.shared_count] = SharedMapping {
            surface_id,
            base,
            pages: frames.len() as u32,
            byte_len,
            writable,
        };
        self.shared_count += 1;
        Ok(base)
    }

    /// Removes one shared mapping without releasing its borrowed frames.
    ///
    /// Returns the shared-surface identifier after the mapping record and all
    /// leaf entries are removed. The byte count must match the mapping.
    pub fn unmap_shared_range(&mut self, base: u64, byte_len: u32) -> Result<u32, SpaceError> {
        if self.destroying {
            return Err(SpaceError::Destroying);
        }
        let Some(position) = self.shared_mappings[..self.shared_count]
            .iter()
            .position(|mapping| mapping.base == base && mapping.byte_len == byte_len)
        else {
            return Err(SpaceError::NotMapped);
        };
        let mapping = self.shared_mappings[position];
        let hhdm = self.hhdm;
        for page_index in 0..mapping.pages {
            let address = base + u64::from(page_index) * PAGE_BYTES;
            // Safety: the mapping record was created with a valid path and
            // each leaf is present; this single-core path owns the space.
            unsafe {
                let mut table = self.root;
                for shift in [39, 30, 21] {
                    let entry = read_entry(hhdm, table, index_at(address, shift));
                    if entry & PRESENT == 0 {
                        return Err(SpaceError::CorruptedEntry);
                    }
                    table = entry & ADDRESS_MASK;
                }
                let leaf_index = index_at(address, 12);
                if read_entry(hhdm, table, leaf_index) == 0 {
                    return Err(SpaceError::CorruptedEntry);
                }
                write_entry(hhdm, table, leaf_index, 0);
                core::arch::asm!(
                    "invlpg [{}]",
                    in(reg) address,
                    options(nostack, preserves_flags)
                );
            }
        }
        self.shared_count -= 1;
        self.shared_mappings[position] = self.shared_mappings[self.shared_count];
        self.shared_mappings[self.shared_count] = SharedMapping::EMPTY;
        Ok(mapping.surface_id)
    }

    /// Detaches every shared mapping record before address-space teardown.
    ///
    /// The page-table root is still destroyed by the normal path, but the
    /// borrowed surface frames are not released here. The caller must notify
    /// the shared-surface subsystem for each returned mapping.
    pub fn take_shared_mappings(&mut self) -> ([SharedMapping; MAX_SHARED_MAPPINGS], usize) {
        let count = self.shared_count;
        let mappings = self.shared_mappings;
        self.shared_mappings = [SharedMapping::EMPTY; MAX_SHARED_MAPPINGS];
        self.shared_count = 0;
        (mappings, count)
    }

    /// Walks one mapped user page and validates every level of the path.
    ///
    /// The space must have an initialised root and HHDM. Every intermediate
    /// entry and the leaf must be present and user accessible. When
    /// `require_writable` is set, the whole path must also be writable.
    fn walk_leaf(
        &self,
        address: u64,
        require_writable: bool,
    ) -> Result<(u64, usize, u64), SpaceError> {
        if self.destroying {
            return Err(SpaceError::Destroying);
        }

        self.check_range(address, PAGE_BYTES)?;

        if self.root == 0 {
            return Err(SpaceError::NoKernelRoot);
        }

        if self.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }

        let hhdm = self.hhdm;
        let mut table = self.root;

        // Safety: the root and every child table are owned by this space and
        // every index is below 512.
        unsafe {
            for shift in [39, 30, 21] {
                let entry = read_entry(hhdm, table, index_at(address, shift));

                if entry & PRESENT == 0 {
                    return Err(SpaceError::NotMapped);
                }

                if entry & (1 << 7) != 0 {
                    return Err(SpaceError::HugePageInPath);
                }

                if entry & INTERMEDIATE_RESERVED_MASK != 0 {
                    return Err(SpaceError::CorruptedEntry);
                }

                if entry & USER == 0 {
                    return Err(SpaceError::PermissionDenied);
                }

                if require_writable && entry & WRITABLE == 0 {
                    return Err(SpaceError::PermissionDenied);
                }

                let next = entry & ADDRESS_MASK;

                if !self.owns_table_frame(next) {
                    return Err(SpaceError::CorruptedEntry);
                }

                table = next;
            }

            let index = index_at(address, 12);
            let entry = read_entry(hhdm, table, index);

            if entry & PRESENT == 0 {
                return Err(SpaceError::NotMapped);
            }

            let frame = entry & ADDRESS_MASK;
            if entry & LEAF_RESERVED_MASK != 0
                || (!self.owns_user_frame(frame) && !self.shared_frame_matches(address, frame))
            {
                return Err(SpaceError::CorruptedEntry);
            }

            if entry & USER == 0 {
                return Err(SpaceError::PermissionDenied);
            }

            if require_writable && entry & WRITABLE == 0 {
                return Err(SpaceError::PermissionDenied);
            }

            Ok((entry, index, table))
        }
    }

    /// Returns the leaf entry for one mapped user page.
    fn leaf(&self, address: u64) -> Result<(u64, usize, u64), SpaceError> {
        self.walk_leaf(address, false)
    }

    /// Returns the physical frame and permissions of one mapped page.
    pub fn translate(&self, address: u64) -> Option<(u64, UserPermissions)> {
        let (entry, _, _) = self.leaf(address).ok()?;
        let permissions = UserPermissions {
            writable: entry & WRITABLE != 0,
            executable: entry & NO_EXECUTE == 0,
        };

        Some((entry & ADDRESS_MASK, permissions))
    }

    /// Changes the permissions of one mapped page and invalidates its TLB
    /// entry when this space is active.
    pub fn protect(
        &mut self,
        address: u64,
        permissions: UserPermissions,
    ) -> Result<(), SpaceError> {
        if permissions.violates_wxorx() {
            return Err(SpaceError::WritableExecutable);
        }

        let (entry, index, table) = self.leaf(address)?;
        let mut updated = entry & !(WRITABLE | NO_EXECUTE);

        if permissions.writable {
            updated |= WRITABLE;
        }

        if !permissions.executable {
            updated |= NO_EXECUTE;
        }

        // Safety: the table and index came from a present leaf walk.
        unsafe {
            write_entry(self.hhdm, table, index, updated);
        }

        if self.is_active() {
            // Safety: the address is canonical and inside the user window.
            // The invalidation follows the write so a later refill cannot
            // cache the stale permission.
            unsafe {
                core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
            }
        }

        Ok(())
    }

    /// Removes one user mapping and releases its data frame.
    ///
    /// The intermediate tables stay owned by the space and are released by
    /// [`AddressSpace::destroy`]. The frame leaves the ownership list in the
    /// same step, so a later destroy cannot release it twice.
    pub fn unmap(&mut self, address: u64) -> Result<u64, SpaceError> {
        let (entry, index, table) = self.leaf(address)?;
        let frame = entry & ADDRESS_MASK;

        let position = self.user_frames[..self.user_count]
            .iter()
            .position(|owned| *owned == frame)
            .ok_or(SpaceError::NotMapped)?;

        // Safety: the table and index came from a present leaf walk.
        unsafe {
            write_entry(self.hhdm, table, index, 0);
        }

        let active = self.is_active();

        if active {
            // Safety: the address is canonical and inside the user window.
            // The invalidation follows the write so the stale mapping is
            // discarded after it is removed from the page table.
            unsafe {
                core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
            }
        }

        if let Err(error) = release_frame(frame) {
            // Restore the mapping and keep ownership when the allocator rejects
            // the release, so the caller can retry or destroy the space later.
            unsafe {
                write_entry(self.hhdm, table, index, entry);

                if active {
                    core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
                }
            }

            return Err(error);
        }

        self.user_frames[position] = self.user_frames[self.user_count - 1];
        self.user_count -= 1;

        Ok(frame)
    }

    /// Copies bytes into one owned user frame.
    ///
    /// The caller must have allocated `frame` from this space and must keep
    /// the write inside one page.
    pub fn write_frame(&self, frame: u64, offset: usize, bytes: &[u8]) -> Result<(), SpaceError> {
        if self.destroying {
            return Err(SpaceError::Destroying);
        }

        if self.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }

        if offset
            .checked_add(bytes.len())
            .is_none_or(|end| end > PAGE_BYTES as usize)
        {
            return Err(SpaceError::LengthOverflow);
        }

        if !self.user_frames[..self.user_count].contains(&frame) {
            return Err(SpaceError::NotMapped);
        }

        // Safety: the frame is owned by this space, the HHDM maps it, and the
        // checked offset and length stay inside the page.
        unsafe {
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                frame_ptr(self.hhdm, frame).add(offset),
                bytes.len(),
            );
        }

        Ok(())
    }

    /// Returns true when this root is the current CR3 root.
    pub fn is_active(&self) -> bool {
        if self.root == 0 || self.destroying {
            return false;
        }

        let cr3: u64;

        // Safety: reading CR3 changes no state.
        unsafe {
            core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        }

        cr3 & !0x0fff == self.root
    }

    /// Validates a user range for one access.
    ///
    /// Every page in the range must be present, user accessible and, for a
    /// write, writable. The range is checked page by page; checking only the
    /// first byte is not sufficient.
    pub fn validate_user_range(
        &self,
        address: u64,
        bytes: u64,
        write: bool,
    ) -> Result<(), SpaceError> {
        if bytes == 0 {
            return Err(SpaceError::RangeTooLarge);
        }

        let end = address
            .checked_add(bytes)
            .ok_or(SpaceError::LengthOverflow)?;

        if address < USER_WINDOW_BASE || end > USER_WINDOW_END {
            return Err(SpaceError::OutsideUserWindow);
        }

        let first = address & !0xfff;
        let last = (end - 1) & !0xfff;
        let mut page = first;

        loop {
            let (entry, _, _) = self.walk_leaf(page, write)?;

            if entry & USER == 0 {
                return Err(SpaceError::PermissionDenied);
            }

            if write && entry & WRITABLE == 0 {
                return Err(SpaceError::PermissionDenied);
            }

            if page == last {
                break;
            }

            page = page
                .checked_add(PAGE_BYTES)
                .ok_or(SpaceError::LengthOverflow)?;
        }

        Ok(())
    }

    /// Copies bytes from a validated user range into one kernel buffer.
    pub fn copy_from_user(&self, address: u64, destination: &mut [u8]) -> Result<(), SpaceError> {
        self.validate_user_range(address, destination.len() as u64, false)?;

        let mut copied = 0usize;

        while copied < destination.len() {
            let current = address
                .checked_add(copied as u64)
                .ok_or(SpaceError::LengthOverflow)?;
            let (frame, _) = self
                .translate(current & !0xfff)
                .ok_or(SpaceError::NotMapped)?;
            let page_offset = (current & 0xfff) as usize;
            let page_left = PAGE_BYTES as usize - page_offset;
            let remaining = destination.len() - copied;
            let length = page_left.min(remaining);

            // Safety: the source is a present user page, the physical frame is
            // mapped by the HHDM, and the destination buffer has room.
            unsafe {
                ptr::copy_nonoverlapping(
                    frame_ptr(self.hhdm, frame).add(page_offset),
                    destination.as_mut_ptr().add(copied),
                    length,
                );
            }

            copied += length;
        }

        Ok(())
    }

    /// Copies bytes from one kernel buffer into a validated user range.
    ///
    /// Every destination page must be present, user accessible and writable.
    /// The range is validated completely before the first byte is written, so
    /// a rejected call changes no user memory.
    pub fn copy_to_user(&self, address: u64, source: &[u8]) -> Result<(), SpaceError> {
        self.validate_user_range(address, source.len() as u64, true)?;

        let mut copied = 0usize;

        while copied < source.len() {
            let current = address
                .checked_add(copied as u64)
                .ok_or(SpaceError::LengthOverflow)?;
            let (frame, _) = self
                .translate(current & !0xfff)
                .ok_or(SpaceError::NotMapped)?;
            let page_offset = (current & 0xfff) as usize;
            let page_left = PAGE_BYTES as usize - page_offset;
            let remaining = source.len() - copied;
            let length = page_left.min(remaining);

            // Safety: the destination is a present writable user page,
            // validated above, the physical frame is mapped by the HHDM and
            // the source slice has room.
            unsafe {
                ptr::copy_nonoverlapping(
                    source.as_ptr().add(copied),
                    frame_ptr(self.hhdm, frame).add(page_offset),
                    length,
                );
            }

            copied += length;
        }

        Ok(())
    }

    /// Copies bytes directly from one address space into this address space.
    ///
    /// Both complete ranges are validated before the first byte moves: the
    /// source range must be user-readable and the destination range must be
    /// user-writable. A failed validation exposes no partial data. The copy
    /// walks both page tables directly through the HHDM and uses no persistent
    /// intermediate buffer.
    pub fn copy_from_space(
        &self,
        destination_address: u64,
        source: &AddressSpace,
        source_address: u64,
        bytes: u64,
    ) -> Result<(), SpaceError> {
        if bytes == 0 {
            return Ok(());
        }

        self.validate_user_range(destination_address, bytes, true)?;
        source.validate_user_range(source_address, bytes, false)?;

        if self.hhdm == 0 || source.hhdm == 0 {
            return Err(SpaceError::NoHhdm);
        }

        if self.hhdm != source.hhdm {
            return Err(SpaceError::CorruptedEntry);
        }

        let mut copied = 0u64;

        while copied < bytes {
            let source_current = source_address
                .checked_add(copied)
                .ok_or(SpaceError::LengthOverflow)?;
            let destination_current = destination_address
                .checked_add(copied)
                .ok_or(SpaceError::LengthOverflow)?;
            let (source_frame, _) = source
                .translate(source_current & !0xfff)
                .ok_or(SpaceError::NotMapped)?;
            let (destination_frame, _) = self
                .translate(destination_current & !0xfff)
                .ok_or(SpaceError::NotMapped)?;
            let source_offset = (source_current & 0xfff) as usize;
            let destination_offset = (destination_current & 0xfff) as usize;
            let page_left =
                (PAGE_BYTES as usize - source_offset).min(PAGE_BYTES as usize - destination_offset);
            let remaining = (bytes - copied) as usize;
            let length = page_left.min(remaining);

            // Safety: both full ranges were validated above, so both pages
            // are present user frames owned by their spaces and mapped by the
            // shared HHDM. `ptr::copy` tolerates a same-space overlapping copy.
            unsafe {
                ptr::copy(
                    frame_ptr(source.hhdm, source_frame).add(source_offset),
                    frame_ptr(self.hhdm, destination_frame).add(destination_offset),
                    length,
                );
            }

            copied += length as u64;
        }

        Ok(())
    }

    /// Verifies the shared root entries.
    pub fn verify(&self) -> Result<(), SpaceError> {
        if five_level_paging_enabled() {
            return Err(SpaceError::FiveLevelPaging);
        }

        if self.destroying || self.root == 0 || self.root == switch::active_root_physical() {
            return Err(SpaceError::VerifyFailed);
        }

        let hhdm = self.hhdm;
        let active = switch::active_root_physical();

        if hhdm == 0 || active == 0 {
            return Err(SpaceError::VerifyFailed);
        }

        if !self.owns_table_frame(self.root) || !switch::owns_active_table(active) {
            return Err(SpaceError::VerifyFailed);
        }

        let kernel_index = index_at(crate::_start as *const () as u64, 39);
        let hhdm_index = index_at(hhdm, 39);
        let apic_index = index_at(nova_apic::MMIO_VIRTUAL_BASE, 39);
        let hardware_index = index_at(crate::hardware::HW_WINDOW_BASE, 39);

        // Safety: both roots are table frames and the indices are below 512.
        let entries = unsafe {
            [
                read_entry(hhdm, self.root, kernel_index),
                read_entry(hhdm, self.root, hhdm_index),
                read_entry(hhdm, self.root, apic_index),
                read_entry(hhdm, self.root, hardware_index),
                read_entry(hhdm, active, kernel_index),
                read_entry(hhdm, active, hhdm_index),
                read_entry(hhdm, active, apic_index),
                read_entry(hhdm, active, hardware_index),
            ]
        };

        if entries[0] != entries[4]
            || entries[1] != entries[5]
            || entries[2] != entries[6]
            || entries[3] != entries[7]
        {
            return Err(SpaceError::VerifyFailed);
        }

        // Revalidate the copied subtrees themselves: a malformed or
        // user-accessible shared mapping must fail verification even when the
        // active tree holds the same bad entry. The hardware entry may be
        // absent only in address spaces created before hardware init.
        for raw_entry in [entries[0], entries[1], entries[2], entries[3]] {
            if raw_entry == 0 {
                continue;
            }
            validate_shared_root_entry(hhdm, raw_entry).map_err(|_| SpaceError::VerifyFailed)?;
        }

        Ok(())
    }

    /// Releases every owned frame after the CPU has left this root.
    ///
    /// The operation is retryable: each frame leaves its ownership array only
    /// after the allocator confirms the release. If any release fails, the
    /// remaining frames and the root stay recorded for a later retry. Child
    /// tables are released before the root, and user frames before tables.
    ///
    /// Once destruction starts the space is marked unusable for mapping,
    /// execution, translation and user copies. A failed teardown therefore
    /// leaves a quarantined, retryable space instead of a live space whose
    /// page tables can point at freed or recycled frames.
    pub fn destroy(&mut self) -> Result<(), SpaceError> {
        if self.root == 0 {
            return Ok(());
        }

        if self.is_active() || self.root == switch::active_root_physical() {
            return Err(SpaceError::SpaceActive);
        }

        self.destroying = true;

        // Release user frames first. If one fails, keep the page tables and
        // root intact so the space is still consistent for a later retry.
        release_tracked_frames(
            &mut self.user_frames,
            &mut self.user_count,
            0,
            release_frame,
        )?;

        // Keep the root at index 0 and release every child table first.
        release_tracked_frames(
            &mut self.table_frames,
            &mut self.table_count,
            1,
            release_frame,
        )?;

        let root = self.table_frames[0];
        release_frame(root)?;
        self.table_frames[0] = 0;
        self.table_count = 0;
        self.user_count = 0;
        self.root = 0;
        self.destroying = false;

        Ok(())
    }
}

/// Loads the process root and returns the previous CR3 value.
///
/// The low 12 CR3 bits hold the PCID when CR4.PCIDE is enabled. They stay the
/// same, so the process uses its own address-space tag.
///
/// # Safety
///
/// The root must be valid and must map the running kernel code and stack.
/// Interrupts must be disabled.
pub unsafe fn enter(root: u64) -> u64 {
    let old: u64;

    // Safety: reading CR3 changes no state.
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) old, options(nomem, nostack, preserves_flags));
    }

    let new = root | (old & 0x0fff);

    // Safety: the caller guarantees the new root maps all live kernel memory.
    unsafe {
        core::arch::asm!("mov cr3, {}", in(reg) new, options(nostack, preserves_flags));
    }

    flush_all_contexts();

    old
}

/// Restores one saved CR3 value.
///
/// # Safety
///
/// The value must be a live root that maps the running code and stack.
pub unsafe fn restore(cr3: u64) {
    unsafe {
        core::arch::asm!("mov cr3, {}", in(reg) cr3, options(nostack, preserves_flags));
    }

    flush_all_contexts();
}

/// Flushes every cached translation after a process root change.
///
/// Keeping the PCID for a process switch would leave old user translations in
/// the TLB. NOVA flushes all contexts after every user/kernel root change, so
/// a later process cannot see a stale mapping from an earlier space.
fn flush_all_contexts() {
    if let Err(reason) = super::paging::tlb::invalidate_all() {
        unsafe {
            crate::serial::write_string("[PROCESS] TLB flush failed: ");
            crate::serial::write_line(reason);
        }

        crate::halt();
    }
}

/// Returns true when the saved kernel root is active again.
pub fn kernel_root_active() -> bool {
    let cr3: u64;

    // Safety: reading CR3 changes no state.
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
    }

    cr3 & !0x0fff == switch::active_root_physical()
}

/// Clears the writable bit of one leaf in the active kernel tree.
///
/// The K4.10 fixed program is copied into a writable code page, then made
/// read-only before ring 3 starts. The general loader writes through the HHDM
/// before it maps a page and does not need this helper.
pub fn protect_active(address: u64) -> Result<(), SpaceError> {
    if five_level_paging_enabled() {
        return Err(SpaceError::FiveLevelPaging);
    }

    let hhdm = switch::hhdm_offset();
    let active = switch::active_root_physical();

    if hhdm == 0 || active == 0 {
        return Err(SpaceError::NoKernelRoot);
    }

    let mut table = active;

    // Safety: the active tree is live, every index is below 512, and the
    // address is page aligned.
    unsafe {
        for shift in [39, 30, 21] {
            let entry = read_entry(hhdm, table, index_at(address, shift));

            if entry & PRESENT == 0 || entry & (1 << 7) != 0 {
                return Err(SpaceError::NotMapped);
            }

            table = entry & ADDRESS_MASK;
        }

        let index = index_at(address, 12);
        let entry = read_entry(hhdm, table, index);

        if entry & PRESENT == 0 {
            return Err(SpaceError::NotMapped);
        }

        write_entry(hhdm, table, index, entry & !WRITABLE);

        core::arch::asm!("invlpg [{}]", in(reg) address, options(nostack, preserves_flags));
    }

    Ok(())
}
