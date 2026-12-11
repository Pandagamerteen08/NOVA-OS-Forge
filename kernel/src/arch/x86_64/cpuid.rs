//! x86-64 CPU identification through CPUID.
//!
//! Detection only. This module never enables a processor facility that it
//! reports. AVX, XSAVE and the rest stay inactive until a later milestone
//! takes responsibility for the required state setup.

use core::arch::x86_64::__cpuid;

use nova_cpu::cpuid::{CpuFeatures, Feature, ProcessorSignature, Vendor};

/// The CPU information that NOVA OS reports during early boot.
#[derive(Clone, Copy)]
pub struct CpuInformation {
    /// Vendor string reported by CPUID leaf 0.
    pub vendor: Vendor,
    /// Family, model and stepping reported by CPUID leaf 1.
    pub signature: ProcessorSignature,
    /// Maximum basic CPUID leaf that the processor supports.
    pub max_basic_leaf: u32,
    /// Maximum extended CPUID leaf that the processor supports.
    pub max_extended_leaf: u32,
    /// Feature set decoded from the leaves that exist on this processor.
    pub features: CpuFeatures,
}

/// Returns the highest extended leaf, or zero when the processor has none.
fn maximum_extended_leaf() -> u32 {
    // CPUID always exists on x86-64, and leaf 0x8000_0000 is safe to query.
    __cpuid(0x8000_0000).eax
}

/// Reads CPUID leaves that this processor reports as supported.
pub fn detect() -> CpuInformation {
    let leaf0 = __cpuid(0);

    let mut vendor_bytes = [0u8; 12];
    vendor_bytes[0..4].copy_from_slice(&leaf0.ebx.to_le_bytes());
    vendor_bytes[4..8].copy_from_slice(&leaf0.edx.to_le_bytes());
    vendor_bytes[8..12].copy_from_slice(&leaf0.ecx.to_le_bytes());

    let max_basic_leaf = leaf0.eax;
    let max_extended_leaf = maximum_extended_leaf();

    // Leaf 1 exists on every x86-64 processor, but the check keeps the
    // dependency explicit if that assumption ever changes.
    let leaf1 = if max_basic_leaf >= 1 {
        __cpuid(1)
    } else {
        return CpuInformation {
            vendor: Vendor::from_bytes(vendor_bytes),
            signature: ProcessorSignature {
                stepping: 0,
                model: 0,
                family: 0,
            },
            max_basic_leaf,
            max_extended_leaf,
            features: CpuFeatures::decode(0, 0, 0),
        };
    };

    let extended_1_edx = if max_extended_leaf >= 0x8000_0001 {
        __cpuid(0x8000_0001).edx
    } else {
        0
    };

    CpuInformation {
        vendor: Vendor::from_bytes(vendor_bytes),
        signature: nova_cpu::cpuid::decode_signature(leaf1.eax),
        max_basic_leaf,
        max_extended_leaf,
        features: CpuFeatures::decode(leaf1.ecx, leaf1.edx, extended_1_edx),
    }
}

/// Reports detected CPU identity and features over COM1.
///
/// Returns the detected information so later code can use it without a
/// second CPUID pass.
pub fn report() -> CpuInformation {
    let cpu = detect();

    unsafe {
        crate::serial::write_string("[CPU] Vendor: ");
        crate::serial::write_line(cpu.vendor.name());

        crate::serial::write_string("[CPU] Family: ");
        crate::write_number(cpu.signature.family as u64);

        crate::serial::write_string(" Model: ");
        crate::write_number(cpu.signature.model as u64);

        crate::serial::write_string(" Stepping: ");
        crate::write_number(cpu.signature.stepping as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[CPU] Maximum basic leaf: ");
        crate::write_hex_u64(cpu.max_basic_leaf as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[CPU] Maximum extended leaf: ");
        crate::write_hex_u64(cpu.max_extended_leaf as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[CPU] Features:");
    }

    for feature in Feature::ALL {
        if cpu.features.contains(feature) {
            unsafe {
                crate::serial::write_string(" ");
                crate::serial::write_string(feature.name());
            }
        }
    }

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[CPU] Features detected: ");
        crate::write_number(cpu.features.count() as u64);
        crate::serial::write_string(" of ");
        crate::write_number(Feature::ALL.len() as u64);
        crate::serial::write_line("");

        if cpu.features.contains(Feature::LongMode) {
            crate::serial::write_line("[CPU] Long mode: supported.");
        } else {
            crate::serial::write_line("[CPU] Long mode: NOT REPORTED.");
        }
    }

    cpu
}
