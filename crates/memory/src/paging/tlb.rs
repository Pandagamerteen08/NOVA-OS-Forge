//! Which TLB invalidation a page-table change requires.
//!
//! The processor caches translations in the translation lookaside buffer
//! (TLB). A write to a page-table entry does not change a cached translation,
//! so the kernel must invalidate the affected entry after the write.
//!
//! The rules that this module encodes:
//!
//! - A new mapping in an entry that was not present needs no invalidation.
//!   The processor does not cache translations for non-present entries.
//! - Removing a present mapping, or replacing one, needs `invlpg` for the
//!   page. One address is enough for a 2 MiB or 1 GiB page: the instruction
//!   discards the whole translation that covers the address.
//! - Changing permissions of a present mapping needs `invlpg` for the page.
//! - Loading a different root table needs a full invalidation when a stale
//!   translation could remain. The kernel skips it only when every leaf in
//!   the new tree is identical to the old one.
//!
//! This module decides *what* must be invalidated. The kernel performs the
//! privileged instructions. It contains no control-register access, so every
//! rule is testable on the host.

use crate::address::VirtualAddress;

/// One change to a page table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TranslationChange {
    /// A mapping was added where the entry was not present.
    MapNew,
    /// A present mapping was removed or replaced.
    Replace(VirtualAddress),
    /// Permission bits changed for a present mapping.
    Protect(VirtualAddress),
    /// A different root table became active and its translations differ.
    SwitchRoot,
}

/// The invalidation that a page-table change requires.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TlbInvalidation {
    /// No cached translation can be stale.
    None,
    /// One page must be invalidated.
    Page(VirtualAddress),
    /// Every cached translation must be discarded.
    All,
}

/// Returns the invalidation that one change requires.
pub const fn required(change: TranslationChange) -> TlbInvalidation {
    match change {
        TranslationChange::MapNew => TlbInvalidation::None,
        TranslationChange::Replace(address) | TranslationChange::Protect(address) => {
            TlbInvalidation::Page(address)
        }
        TranslationChange::SwitchRoot => TlbInvalidation::All,
    }
}

/// How a full address-space invalidation is performed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressSpaceFlush {
    /// PCIDE is disabled. A CR3 load discards every non-global entry.
    ReloadCr3,
    /// PCIDE is enabled and INVLPCID is available. Type 2 discards every
    /// entry, including global entries, for every PCID.
    InvpcidAllContexts,
    /// PCIDE is enabled but the CPU does not report INVLPCID. A CR3 load
    /// would keep entries for the current PCID, so the kernel must refuse the
    /// flush instead of claiming success.
    Unsupported,
}

/// Selects the full address-space flush for the processor state.
///
/// `pcid_enabled` is CR4.PCIDE. `invpcid_supported` is CPUID leaf 7, EBX bit
/// 10. Without PCID, a CR3 load is enough. With PCID, a CR3 load would keep
/// entries for the current PCID, so INVLPCID type 2 is required.
pub const fn full_flush(pcid_enabled: bool, invpcid_supported: bool) -> AddressSpaceFlush {
    if !pcid_enabled {
        AddressSpaceFlush::ReloadCr3
    } else if invpcid_supported {
        AddressSpaceFlush::InvpcidAllContexts
    } else {
        AddressSpaceFlush::Unsupported
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::VirtualAddressWidth;

    fn address(value: u64) -> VirtualAddress {
        VirtualAddress::new(value, VirtualAddressWidth::FourLevel)
            .expect("the test address is canonical")
    }

    #[test]
    fn a_new_mapping_needs_no_invalidation() {
        assert_eq!(required(TranslationChange::MapNew), TlbInvalidation::None);
    }

    #[test]
    fn replacing_a_present_mapping_invalidates_its_page() {
        let page = address(0xffff_8000_0040_0000);

        assert_eq!(
            required(TranslationChange::Replace(page)),
            TlbInvalidation::Page(page)
        );
    }

    #[test]
    fn protecting_a_present_mapping_invalidates_its_page() {
        let page = address(0xffff_8000_0080_0000);

        assert_eq!(
            required(TranslationChange::Protect(page)),
            TlbInvalidation::Page(page)
        );
    }

    #[test]
    fn a_different_root_needs_a_full_invalidation() {
        assert_eq!(
            required(TranslationChange::SwitchRoot),
            TlbInvalidation::All
        );
    }

    #[test]
    fn a_full_flush_without_pcid_reloads_cr3() {
        assert_eq!(full_flush(false, false), AddressSpaceFlush::ReloadCr3);
        assert_eq!(full_flush(false, true), AddressSpaceFlush::ReloadCr3);
    }

    #[test]
    fn a_full_flush_with_pcid_uses_invpcid() {
        assert_eq!(
            full_flush(true, true),
            AddressSpaceFlush::InvpcidAllContexts
        );
    }

    #[test]
    fn pcid_without_invpcid_is_refused() {
        assert_eq!(full_flush(true, false), AddressSpaceFlush::Unsupported);
    }
}
