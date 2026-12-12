//! Apply the kernel virtual layout to the NOVA-owned page tables.
//!
//! The linker script marks the kernel image boundaries. This module validates
//! the layout, replaces every image permission with the layout policy, maps
//! the fixed heap window, and checks the result before CR3 is loaded.
//!
//! The kernel image is cloned with 4 KiB leaves, so each page can receive its
//! own permissions. A page that is not mapped with a 4 KiB leaf stops boot:
//! changing a 2 MiB leaf would also change its neighbours.

use core::ptr;

use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::flags::PagePermissions;
use nova_memory::paging::layout::{
    HEAP_BASE, HEAP_BYTES, KernelLayout, KernelRegionKind, KernelSections, PAGE_BYTES,
};
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::translate;

use super::reader::HhdmPageTableReader;
use super::store::{PageTableFrameStore, describe_table_error};

unsafe extern "C" {
    static __kernel_start: u8;
    static __text_start: u8;
    static __rodata_start: u8;
    static __data_start: u8;
    static __bss_start: u8;
    static __kernel_end: u8;
}

/// Base of the ring-3 code page.
pub const USER_CODE_BASE: u64 = 0x0000_0060_0000_0000;

/// Base of the ring-3 stack page.
pub const USER_STACK_BASE: u64 = USER_CODE_BASE + PAGE_BYTES;

/// Top of the ring-3 stack.
pub const USER_STACK_TOP: u64 = USER_STACK_BASE + PAGE_BYTES;

/// Number of pages in the ring-3 test window.
pub const USER_PAGES: usize = 2;

/// Returns the linker-provided section starts.
fn linker_sections() -> KernelSections {
    KernelSections {
        kernel_start: ptr::addr_of!(__kernel_start) as u64,
        text_start: ptr::addr_of!(__text_start) as u64,
        rodata_start: ptr::addr_of!(__rodata_start) as u64,
        data_start: ptr::addr_of!(__data_start) as u64,
        bss_start: ptr::addr_of!(__bss_start) as u64,
        kernel_end: ptr::addr_of!(__kernel_end) as u64,
        heap_start: HEAP_BASE,
        heap_bytes: HEAP_BYTES,
    }
}

/// Applies permissions to the kernel image and maps the heap.
///
/// The tree must not be active yet. All TLB entries are still empty, so no
/// invalidation is needed.
// The arguments describe one immutable snapshot of the boot configuration.
// Splitting them into a struct would not make the call site clearer.
#[allow(clippy::too_many_arguments)]
pub fn install(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    source_root: PhysicalAddress,
    source: &mut PageTableEntryReader<HhdmPageTableReader>,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    heap_frames: &[u64],
    user_frames: &[u64; USER_PAGES],
) -> Result<(), &'static str> {
    let layout =
        KernelLayout::new(linker_sections(), width).map_err(|error| error.description())?;

    if heap_frames.len() as u64 != HEAP_BYTES / PAGE_BYTES {
        return Err("the heap frame count does not match the heap window");
    }

    let (image_start, image_end) = layout.image_range();

    let mut boot_pages = 0u64;
    let mut text_pages = 0u64;
    let mut rodata_pages = 0u64;
    let mut data_pages = 0u64;
    let mut address = image_start;

    while address < image_end {
        let virtual_address = VirtualAddress::new(address, width)
            .map_err(|_| "a kernel image page is not canonical")?;
        let kind = layout
            .region_at(address)
            .ok_or("the kernel image has an unassigned page")?;

        let translation = translate(source_root, virtual_address, capabilities, state, source)
            .map_err(|_| "Limine does not map a kernel image page")?;

        if translation.page_size != PageSize::Size4KiB {
            return Err("the kernel image is not mapped in 4 KiB pages");
        }

        table
            .protect(virtual_address, kind.permissions())
            .map_err(|error| describe_table_error(&error))?;

        match kind {
            KernelRegionKind::BootRequests => boot_pages += 1,
            KernelRegionKind::Text => text_pages += 1,
            KernelRegionKind::ReadOnlyData => rodata_pages += 1,
            KernelRegionKind::Data | KernelRegionKind::Bss => data_pages += 1,
            KernelRegionKind::Heap => return Err("the heap is inside the kernel image"),
        }

        address += PAGE_BYTES;
    }

    // Every region must now report exactly its policy.
    {
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        for region in layout.regions() {
            if region.kind == KernelRegionKind::Heap {
                continue;
            }

            let virtual_address = VirtualAddress::new(region.start, width)
                .map_err(|_| "a kernel region start is not canonical")?;
            let translation = translate(root, virtual_address, capabilities, state, &mut reader)
                .map_err(|_| "a protected kernel page does not translate")?;

            if translation.permissions != region.kind.permissions() {
                return Err("a kernel page does not have its required permissions");
            }
        }
    }

    let mut heap_page = 0u64;

    for frame in heap_frames {
        let address = HEAP_BASE + heap_page * PAGE_BYTES;
        let virtual_address =
            VirtualAddress::new(address, width).map_err(|_| "a heap page is not canonical")?;
        let physical_address = PhysicalAddress::new(*frame, capabilities.physical_address_bits)
            .map_err(|_| "a heap frame is outside the physical address range")?;

        table
            .map(
                virtual_address,
                physical_address,
                PageSize::Size4KiB,
                KernelRegionKind::Heap.permissions(),
            )
            .map_err(|error| describe_table_error(&error))?;

        heap_page += 1;
    }

    // Map the ring-3 test window. The code page is writable so the boot code
    // can copy the program in, and executable. The stack page is writable and
    // not executable. Both pages are user accessible.
    let user_pages = [
        (
            USER_CODE_BASE,
            user_frames[0],
            PagePermissions {
                writable: true,
                user_accessible: true,
                executable: true,
            },
        ),
        (
            USER_STACK_BASE,
            user_frames[1],
            PagePermissions {
                writable: true,
                user_accessible: true,
                executable: false,
            },
        ),
    ];

    for (address, frame, permissions) in user_pages {
        let virtual_address =
            VirtualAddress::new(address, width).map_err(|_| "a user page is not canonical")?;
        let physical_address = PhysicalAddress::new(frame, capabilities.physical_address_bits)
            .map_err(|_| "a user frame is outside the physical address range")?;

        table
            .map(
                virtual_address,
                physical_address,
                PageSize::Size4KiB,
                permissions,
            )
            .map_err(|error| describe_table_error(&error))?;
    }

    // The code page must be user executable and the stack page must not be
    // executable. Both must resolve to their allocated frames.
    for (address, frame, permissions) in user_pages {
        let virtual_address =
            VirtualAddress::new(address, width).map_err(|_| "a user page is not canonical")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(root, virtual_address, capabilities, state, &mut reader)
            .map_err(|_| "a user page does not translate")?;

        if translation.permissions != permissions {
            return Err("a user page has the wrong permissions");
        }

        if translation.physical_address.get() != frame {
            return Err("a user page maps the wrong frame");
        }
    }

    unsafe {
        crate::serial::write_string("[MEMORY] User window mapped: ");
        crate::write_number(USER_PAGES as u64);
        crate::serial::write_string(" pages at ");
        crate::write_hex_u64(USER_CODE_BASE);
        crate::serial::write_line(".");
    }

    // The guard pages must stay absent. A failed walk is the expected result.
    let root = table.root();

    for guard in [
        VirtualAddress::new(nova_memory::paging::layout::HEAP_GUARD_LOW, width)
            .map_err(|_| "the low heap guard page is not canonical")?,
        VirtualAddress::new(nova_memory::paging::layout::HEAP_GUARD_HIGH, width)
            .map_err(|_| "the high heap guard page is not canonical")?,
    ] {
        let mut reader = PageTableEntryReader::new(table.store_mut());

        if translate(root, guard, capabilities, state, &mut reader).is_ok() {
            return Err("a heap guard page is mapped");
        }
    }

    // The last heap page must resolve to the last allocated frame.
    {
        let last = HEAP_BASE + HEAP_BYTES - PAGE_BYTES;
        let virtual_address =
            VirtualAddress::new(last, width).map_err(|_| "the last heap page is not canonical")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(root, virtual_address, capabilities, state, &mut reader)
            .map_err(|_| "the last heap page does not translate")?;

        if translation.physical_address.get()
            != *heap_frames.last().ok_or("the heap has no frames")?
        {
            return Err("the last heap page maps the wrong frame");
        }

        if translation.permissions != KernelRegionKind::Heap.permissions() {
            return Err("the heap page permissions are wrong");
        }
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Kernel layout validated: ");
        crate::write_number(layout.regions().len() as u64);
        crate::serial::write_line(" regions.");

        crate::serial::write_string("[MEMORY] Kernel text protected: ");
        crate::write_number(text_pages);
        crate::serial::write_line(" pages.");

        crate::serial::write_string("[MEMORY] Kernel rodata protected: ");
        crate::write_number(rodata_pages);
        crate::serial::write_line(" pages.");

        crate::serial::write_string("[MEMORY] Kernel boot data protected: ");
        crate::write_number(boot_pages);
        crate::serial::write_line(" pages.");

        crate::serial::write_string("[MEMORY] Kernel data protected: ");
        crate::write_number(data_pages);
        crate::serial::write_line(" pages.");

        crate::serial::write_string("[MEMORY] Heap mapped: ");
        crate::write_number(heap_page);
        crate::serial::write_string(" pages at ");
        crate::write_hex_u64(HEAP_BASE);
        crate::serial::write_line(".");

        crate::serial::write_line("[MEMORY] Heap guard pages are unmapped.");
    }

    Ok(())
}
