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

/// First page of the user stack.
pub const USER_STACK_BASE: u64 = USER_STACK_TOP - USER_STACK_PAGES as u64 * PAGE_BYTES;

/// Maximum number of page-table frames that one space may own.
///
/// The window spans 64 MiB inside one 1 GiB PDPT entry, so it needs at most
/// 32 page tables plus the root. Extra room keeps the limit simple.
pub const MAX_TABLE_FRAMES: usize = 40;

/// Maximum number of user data frames that one space may own.
pub const MAX_USER_FRAMES: usize = 128;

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
    /// Five-level paging is active and process address spaces assume four.
    FiveLevelPaging,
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
            Self::FiveLevelPaging => "five-level paging is not supported for process spaces",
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

/// Creates one empty address space with the shared kernel entries.
pub fn create() -> Result<AddressSpace, SpaceError> {
    if five_level_paging_enabled() {
        return Err(SpaceError::FiveLevelPaging);
    }

    let hhdm = switch::hhdm_offset();

    if hhdm == 0 {
        return Err(SpaceError::NoHhdm);
    }

    let active_root = switch::active_root_physical();

    if active_root == 0 {
        return Err(SpaceError::NoKernelRoot);
    }

    let kernel_index = index_at(crate::_start as *const () as u64, 39);
    let hhdm_index = index_at(hhdm, 39);
    let apic_index = index_at(nova_apic::MMIO_VIRTUAL_BASE, 39);

    // Safety: the active tree is live and the indices are below 512. Read the
    // shared entries before allocating a root so a missing mapping cannot leak
    // a frame on an error path.
    let (kernel_entry, hhdm_entry, apic_entry) = unsafe {
        (
            read_entry(hhdm, active_root, kernel_index),
            read_entry(hhdm, active_root, hhdm_index),
            read_entry(hhdm, active_root, apic_index),
        )
    };

    // The APIC window is supervisor-only and every interrupt handler needs it
    // to send end-of-interrupt, including when ring 3 is interrupted.
    if kernel_entry == 0 || hhdm_entry == 0 || apic_entry == 0 {
        return Err(SpaceError::MissingSharedMapping);
    }

    let root = allocate_frame()?;

    // Safety: the root is owned, zeroed and a valid table frame.
    unsafe {
        write_entry(hhdm, root, kernel_index, kernel_entry);
        write_entry(hhdm, root, hhdm_index, hhdm_entry);
        write_entry(hhdm, root, apic_index, apic_entry);
    }

    let mut space = AddressSpace::EMPTY;
    space.root = root;
    space.hhdm = hhdm;
    space.table_frames[0] = root;
    space.table_count = 1;

    Ok(space)
}

impl AddressSpace {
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
    /// The frame is zeroed and owned by the space. If the mapping fails after
    /// the allocation, the frame stays tracked and `destroy` releases it.
    pub fn map_new_page(
        &mut self,
        address: u64,
        permissions: UserPermissions,
    ) -> Result<u64, SpaceError> {
        if permissions.violates_wxorx() {
            return Err(SpaceError::WritableExecutable);
        }

        self.check_range(address, PAGE_BYTES)?;

        let root_index = index_at(address, 39);
        let pdpt_index = index_at(address, 30);
        let pd_index = index_at(address, 21);
        let pt_index = index_at(address, 12);

        let hhdm = self.hhdm;
        let root = self.root;

        // Safety: every table below is owned by this space and every index is
        // below 512. Missing tables are allocated and linked with user access,
        // so the leaf walk is legal from ring 3.
        unsafe {
            let mut table = root;

            for index in [root_index, pdpt_index, pd_index] {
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

                    if entry & USER == 0 || (permissions.writable && entry & WRITABLE == 0) {
                        return Err(SpaceError::PermissionDenied);
                    }

                    table = entry & ADDRESS_MASK;
                }
            }

            if read_entry(hhdm, table, pt_index) & PRESENT != 0 {
                return Err(SpaceError::AlreadyMapped);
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

                if entry & USER == 0 {
                    return Err(SpaceError::PermissionDenied);
                }

                if require_writable && entry & WRITABLE == 0 {
                    return Err(SpaceError::PermissionDenied);
                }

                table = entry & ADDRESS_MASK;
            }

            let index = index_at(address, 12);
            let entry = read_entry(hhdm, table, index);

            if entry & PRESENT == 0 {
                return Err(SpaceError::NotMapped);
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
        if self.root == 0 {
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

    /// Verifies the shared root entries.
    pub fn verify(&self) -> Result<(), SpaceError> {
        if five_level_paging_enabled() {
            return Err(SpaceError::FiveLevelPaging);
        }

        if self.root == 0 || self.root == switch::active_root_physical() {
            return Err(SpaceError::VerifyFailed);
        }

        let hhdm = self.hhdm;
        let active = switch::active_root_physical();

        if hhdm == 0 || active == 0 {
            return Err(SpaceError::VerifyFailed);
        }

        let kernel_index = index_at(crate::_start as *const () as u64, 39);
        let hhdm_index = index_at(hhdm, 39);
        let apic_index = index_at(nova_apic::MMIO_VIRTUAL_BASE, 39);

        // Safety: both roots are table frames and the indices are below 512.
        unsafe {
            if read_entry(hhdm, self.root, kernel_index) != read_entry(hhdm, active, kernel_index)
                || read_entry(hhdm, self.root, hhdm_index) != read_entry(hhdm, active, hhdm_index)
                || read_entry(hhdm, self.root, apic_index) != read_entry(hhdm, active, apic_index)
            {
                return Err(SpaceError::VerifyFailed);
            }
        }

        Ok(())
    }

    /// Releases every owned frame after the CPU has left this root.
    ///
    /// The operation is retryable: each frame leaves its ownership array only
    /// after the allocator confirms the release. If any release fails, the
    /// remaining frames and the root stay recorded for a later retry. Child
    /// tables are released before the root, and user frames before tables.
    pub fn destroy(&mut self) -> Result<(), SpaceError> {
        if self.root == 0 {
            return Ok(());
        }

        if self.is_active() || self.root == switch::active_root_physical() {
            return Err(SpaceError::SpaceActive);
        }

        let mut first_error = None;
        let mut index = 0;

        while index < self.user_count {
            let frame = self.user_frames[index];

            match release_frame(frame) {
                Ok(()) => {
                    self.user_count -= 1;
                    self.user_frames[index] = self.user_frames[self.user_count];
                    self.user_frames[self.user_count] = 0;
                }
                Err(error) => {
                    first_error = first_error.or(Some(error));
                    index += 1;
                }
            }
        }

        // Keep the root at index 0 and release every child table first.
        let mut index = 1;

        while index < self.table_count {
            let frame = self.table_frames[index];

            match release_frame(frame) {
                Ok(()) => {
                    self.table_count -= 1;
                    self.table_frames[index] = self.table_frames[self.table_count];
                    self.table_frames[self.table_count] = 0;
                }
                Err(error) => {
                    first_error = first_error.or(Some(error));
                    index += 1;
                }
            }
        }

        if first_error.is_some() {
            return Err(first_error.unwrap_or(SpaceError::ReleaseFailed));
        }

        let root = self.table_frames[0];
        release_frame(root)?;
        self.table_frames[0] = 0;
        self.table_count = 0;
        self.user_count = 0;
        self.root = 0;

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
