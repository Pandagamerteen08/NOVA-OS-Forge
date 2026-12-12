//! Kernel virtual layout and protection policy.
//!
//! The linker script gives the kernel image boundaries. This module turns them
//! into named regions, validates the order and alignment, assigns page
//! permissions, and places the fixed kernel heap window. It touches no page
//! table and no control register, so every rule is host-testable.

use crate::address::{VirtualAddress, VirtualAddressWidth};
use crate::paging::flags::PagePermissions;

/// Size of one page in bytes.
pub const PAGE_BYTES: u64 = 4096;

/// Base address of the fixed kernel heap window.
///
/// It is a canonical higher-half address in an unused PML4 entry. It is far
/// above the kernel image and the HHDM.
pub const HEAP_BASE: u64 = 0xffff_9000_0000_0000;

/// Size of the kernel heap window in bytes.
pub const HEAP_BYTES: u64 = 1024 * 1024;

/// Unmapped guard page directly below the heap.
pub const HEAP_GUARD_LOW: u64 = HEAP_BASE - PAGE_BYTES;

/// Unmapped guard page directly above the heap.
pub const HEAP_GUARD_HIGH: u64 = HEAP_BASE + HEAP_BYTES;

/// Maximum number of layout regions.
pub const MAX_REGIONS: usize = 6;

/// One named region of the kernel virtual layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KernelRegionKind {
    /// Limine requests and early boot data. Writable, not executable.
    BootRequests,
    /// Executable kernel code.
    Text,
    /// Read-only kernel data.
    ReadOnlyData,
    /// Writable initialized data.
    Data,
    /// Writable zero-initialized data.
    Bss,
    /// The kernel heap window.
    Heap,
}

impl KernelRegionKind {
    /// Returns a short name for diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::BootRequests => "boot requests",
            Self::Text => "text",
            Self::ReadOnlyData => "rodata",
            Self::Data => "data",
            Self::Bss => "bss",
            Self::Heap => "heap",
        }
    }

    /// Returns the page permissions that the region requires.
    pub const fn permissions(self) -> PagePermissions {
        match self {
            Self::Text => PagePermissions::KERNEL_READ_EXECUTE,
            Self::BootRequests | Self::Data | Self::Bss | Self::Heap => {
                PagePermissions::KERNEL_READ_WRITE
            }
            Self::ReadOnlyData => PagePermissions::KERNEL_READ_ONLY,
        }
    }
}

/// One region of the kernel virtual layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelRegion {
    /// What the region holds.
    pub kind: KernelRegionKind,
    /// First virtual address in the region.
    pub start: u64,
    /// Address one past the last byte.
    pub end: u64,
}

impl KernelRegion {
    /// Returns the region size in bytes.
    pub const fn bytes(self) -> u64 {
        self.end - self.start
    }

    /// Returns the number of pages in the region.
    pub const fn pages(self) -> u64 {
        self.bytes() / PAGE_BYTES
    }

    /// Returns true when the address is inside the region.
    pub const fn contains(self, address: u64) -> bool {
        address >= self.start && address < self.end
    }
}

/// Raw section starts taken from the linker script.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelSections {
    /// First byte of the kernel image.
    pub kernel_start: u64,
    /// Start of executable code.
    pub text_start: u64,
    /// Start of read-only data.
    pub rodata_start: u64,
    /// Start of writable initialized data.
    pub data_start: u64,
    /// Start of zero-initialized data.
    pub bss_start: u64,
    /// End of the kernel image.
    pub kernel_end: u64,
    /// Start of the heap window.
    pub heap_start: u64,
    /// Size of the heap window.
    pub heap_bytes: u64,
}

/// A rejected layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutError {
    /// A boundary is not page aligned.
    UnalignedBoundary,
    /// A region is empty.
    EmptyRegion,
    /// The boundaries are not in increasing order.
    OutOfOrder,
    /// A virtual address is not canonical.
    NonCanonical,
    /// The heap overlaps the kernel image or its guard pages do.
    HeapOverlap,
    /// The heap size is zero, unaligned or above the fixed window.
    InvalidHeap,
}

impl LayoutError {
    /// Returns a diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnalignedBoundary => "a kernel layout boundary is not page aligned",
            Self::EmptyRegion => "a kernel layout region is empty",
            Self::OutOfOrder => "kernel layout boundaries are not in order",
            Self::NonCanonical => "a kernel layout address is not canonical",
            Self::HeapOverlap => "the kernel heap overlaps the kernel image",
            Self::InvalidHeap => "the kernel heap window is invalid",
        }
    }
}

/// A validated kernel virtual layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KernelLayout {
    regions: [KernelRegion; MAX_REGIONS],
    count: usize,
}

impl KernelLayout {
    /// Builds and validates the layout from linker section starts.
    pub fn new(sections: KernelSections, width: VirtualAddressWidth) -> Result<Self, LayoutError> {
        let starts = [
            sections.kernel_start,
            sections.text_start,
            sections.rodata_start,
            sections.data_start,
            sections.bss_start,
            sections.kernel_end,
        ];

        for pair in starts.windows(2) {
            if pair[0] > pair[1] {
                return Err(LayoutError::OutOfOrder);
            }
        }

        for address in starts {
            if !address.is_multiple_of(PAGE_BYTES) {
                return Err(LayoutError::UnalignedBoundary);
            }

            if VirtualAddress::new(address, width).is_err() {
                return Err(LayoutError::NonCanonical);
            }
        }

        if VirtualAddress::new(sections.kernel_end - 1, width).is_err() {
            return Err(LayoutError::NonCanonical);
        }

        if sections.heap_bytes == 0
            || !sections.heap_bytes.is_multiple_of(PAGE_BYTES)
            || sections.heap_bytes > HEAP_BYTES
            || !sections.heap_start.is_multiple_of(PAGE_BYTES)
        {
            return Err(LayoutError::InvalidHeap);
        }

        if VirtualAddress::new(sections.heap_start, width).is_err()
            || VirtualAddress::new(sections.heap_start + sections.heap_bytes - 1, width).is_err()
        {
            return Err(LayoutError::NonCanonical);
        }

        let heap_end = sections
            .heap_start
            .checked_add(sections.heap_bytes)
            .ok_or(LayoutError::InvalidHeap)?;
        let guard_low = sections
            .heap_start
            .checked_sub(PAGE_BYTES)
            .ok_or(LayoutError::InvalidHeap)?;

        if guard_low < sections.kernel_end && heap_end > sections.kernel_start {
            return Err(LayoutError::HeapOverlap);
        }

        let kinds = [
            KernelRegionKind::BootRequests,
            KernelRegionKind::Text,
            KernelRegionKind::ReadOnlyData,
            KernelRegionKind::Data,
            KernelRegionKind::Bss,
        ];

        let mut regions = [KernelRegion {
            kind: KernelRegionKind::BootRequests,
            start: 0,
            end: 0,
        }; MAX_REGIONS];
        let mut count = 0usize;

        for (index, kind) in kinds.iter().enumerate() {
            let start = starts[index];
            let end = starts[index + 1];

            if start == end {
                return Err(LayoutError::EmptyRegion);
            }

            regions[count] = KernelRegion {
                kind: *kind,
                start,
                end,
            };
            count += 1;
        }

        regions[count] = KernelRegion {
            kind: KernelRegionKind::Heap,
            start: sections.heap_start,
            end: heap_end,
        };
        count += 1;

        Ok(Self { regions, count })
    }

    /// Returns the populated regions in address order.
    pub fn regions(&self) -> &[KernelRegion] {
        &self.regions[..self.count]
    }

    /// Returns the region that contains the address.
    pub fn region_at(&self, address: u64) -> Option<KernelRegionKind> {
        self.regions()
            .iter()
            .find(|region| region.contains(address))
            .map(|region| region.kind)
    }

    /// Returns the number of pages assigned to one region kind.
    pub fn page_count(&self, kind: KernelRegionKind) -> u64 {
        self.regions()
            .iter()
            .filter(|region| region.kind == kind)
            .map(|region| region.pages())
            .sum()
    }

    /// Returns the first and last byte of the kernel image.
    pub fn image_range(&self) -> (u64, u64) {
        let first = self.regions[0];
        let last = self.regions[self.count - 2];

        (first.start, last.end)
    }

    /// Returns the heap region.
    pub fn heap(&self) -> KernelRegion {
        self.regions[self.count - 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sections() -> KernelSections {
        let base = 0xffff_ffff_8000_0000;

        KernelSections {
            kernel_start: base,
            text_start: base + 0x3000,
            rodata_start: base + 0x9000,
            data_start: base + 0xc000,
            bss_start: base + 0xf000,
            kernel_end: base + 0x12000,
            heap_start: HEAP_BASE,
            heap_bytes: HEAP_BYTES,
        }
    }

    #[test]
    fn builds_the_six_regions_in_order() {
        let layout = KernelLayout::new(sections(), VirtualAddressWidth::FourLevel)
            .expect("the layout is valid");

        assert_eq!(layout.regions().len(), MAX_REGIONS);
        assert_eq!(layout.regions()[0].kind, KernelRegionKind::BootRequests);
        assert_eq!(layout.regions()[1].kind, KernelRegionKind::Text);
        assert_eq!(layout.regions()[2].kind, KernelRegionKind::ReadOnlyData);
        assert_eq!(layout.regions()[3].kind, KernelRegionKind::Data);
        assert_eq!(layout.regions()[4].kind, KernelRegionKind::Bss);
        assert_eq!(layout.regions()[5].kind, KernelRegionKind::Heap);
        assert_eq!(layout.regions()[5].start, HEAP_BASE);
        assert_eq!(layout.regions()[5].end, HEAP_BASE + HEAP_BYTES);
    }

    #[test]
    fn counts_pages_by_region() {
        let layout = KernelLayout::new(sections(), VirtualAddressWidth::FourLevel)
            .expect("the layout is valid");

        assert_eq!(layout.page_count(KernelRegionKind::BootRequests), 3);
        assert_eq!(layout.page_count(KernelRegionKind::Text), 6);
        assert_eq!(layout.page_count(KernelRegionKind::ReadOnlyData), 3);
        assert_eq!(layout.page_count(KernelRegionKind::Data), 3);
        assert_eq!(layout.page_count(KernelRegionKind::Bss), 3);
        assert_eq!(layout.page_count(KernelRegionKind::Heap), 256);
    }

    #[test]
    fn finds_the_region_at_each_boundary() {
        let layout = KernelLayout::new(sections(), VirtualAddressWidth::FourLevel)
            .expect("the layout is valid");
        let base = sections().kernel_start;

        assert_eq!(layout.region_at(base), Some(KernelRegionKind::BootRequests));
        assert_eq!(
            layout.region_at(base + 0x3000),
            Some(KernelRegionKind::Text)
        );
        assert_eq!(
            layout.region_at(base + 0x8fff),
            Some(KernelRegionKind::Text)
        );
        assert_eq!(
            layout.region_at(base + 0x9000),
            Some(KernelRegionKind::ReadOnlyData)
        );
        assert_eq!(layout.region_at(HEAP_BASE), Some(KernelRegionKind::Heap));
        assert_eq!(layout.region_at(HEAP_BASE + HEAP_BYTES), None);
        assert_eq!(layout.region_at(HEAP_GUARD_LOW), None);
    }

    #[test]
    fn permissions_follow_the_protection_policy() {
        assert_eq!(
            KernelRegionKind::Text.permissions(),
            PagePermissions::KERNEL_READ_EXECUTE
        );
        assert_eq!(
            KernelRegionKind::ReadOnlyData.permissions(),
            PagePermissions::KERNEL_READ_ONLY
        );

        for kind in [
            KernelRegionKind::BootRequests,
            KernelRegionKind::Data,
            KernelRegionKind::Bss,
            KernelRegionKind::Heap,
        ] {
            assert_eq!(
                kind.permissions(),
                PagePermissions::KERNEL_READ_WRITE,
                "{} must be writable and non-executable",
                kind.name()
            );
        }
    }

    #[test]
    fn rejects_unaligned_boundaries() {
        let mut value = sections();
        value.text_start += 1;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::UnalignedBoundary)
        );
    }

    #[test]
    fn rejects_an_empty_region() {
        let mut value = sections();
        value.rodata_start = value.text_start;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::EmptyRegion)
        );
    }

    #[test]
    fn rejects_out_of_order_sections() {
        let mut value = sections();
        value.data_start = value.rodata_start - PAGE_BYTES;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::OutOfOrder)
        );
    }

    #[test]
    fn rejects_a_heap_inside_the_image() {
        let mut value = sections();
        value.heap_start = value.kernel_start + PAGE_BYTES;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::HeapOverlap)
        );
    }

    #[test]
    fn rejects_a_non_canonical_heap() {
        let mut value = sections();
        value.heap_start = 0x0000_8000_0000_0000;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::NonCanonical)
        );
    }

    #[test]
    fn rejects_an_invalid_heap_size() {
        let mut value = sections();
        value.heap_bytes = PAGE_BYTES + 1;

        assert_eq!(
            KernelLayout::new(value, VirtualAddressWidth::FourLevel),
            Err(LayoutError::InvalidHeap)
        );
    }

    #[test]
    fn reports_the_image_range() {
        let value = sections();
        let layout =
            KernelLayout::new(value, VirtualAddressWidth::FourLevel).expect("the layout is valid");

        assert_eq!(layout.image_range(), (value.kernel_start, value.kernel_end));
        assert_eq!(layout.heap().start, HEAP_BASE);
    }
}
