//! CPU identification values decoded from CPUID leaf results.

/// The vendor reported by CPUID leaf 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    /// `GenuineIntel`
    Intel,
    /// `AuthenticAMD`
    Amd,
    /// `HygonGenuine`
    Hygon,
    /// `CentaurHauls`
    Centaur,
    /// `VIA VIA VIA `
    Via,
    /// A vendor string this crate does not name.
    Other,
}

impl Vendor {
    /// Decodes the 12 vendor bytes returned in EBX, EDX and ECX of leaf 0.
    pub fn from_bytes(bytes: [u8; 12]) -> Self {
        match &bytes {
            b"GenuineIntel" => Self::Intel,
            b"AuthenticAMD" => Self::Amd,
            b"HygonGenuine" => Self::Hygon,
            b"CentaurHauls" => Self::Centaur,
            b"VIA VIA VIA " => Self::Via,
            _ => Self::Other,
        }
    }

    /// Returns the vendor name as a printable string.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Intel => "GenuineIntel",
            Self::Amd => "AuthenticAMD",
            Self::Hygon => "HygonGenuine",
            Self::Centaur => "CentaurHauls",
            Self::Via => "VIA VIA VIA",
            Self::Other => "unknown vendor",
        }
    }
}

/// Processor family, model and stepping decoded from CPUID leaf 1 EAX.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessorSignature {
    /// Stepping identifier.
    pub stepping: u8,
    /// Model after the extended-model rule is applied.
    pub model: u8,
    /// Family after the extended-family rule is applied.
    pub family: u8,
}

/// Decodes family, model and stepping from leaf 1 EAX.
///
/// The extended family and extended model fields are folded into the base
/// values only when Intel and AMD define that rule.
pub fn decode_signature(eax: u32) -> ProcessorSignature {
    let stepping = (eax & 0x0f) as u8;
    let mut model = ((eax >> 4) & 0x0f) as u8;
    let mut family = ((eax >> 8) & 0x0f) as u8;
    let extended_model = ((eax >> 16) & 0x0f) as u8;
    let extended_family = ((eax >> 20) & 0xff) as u8;

    if family == 0x0f {
        family = family.wrapping_add(extended_family);
    }

    if family == 0x06 || family == 0x0f {
        model |= extended_model << 4;
    }

    ProcessorSignature {
        stepping,
        model,
        family,
    }
}

/// A processor capability that NOVA OS reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Feature {
    /// Time Stamp Counter.
    Tsc = 0,
    /// Local APIC.
    Apic,
    /// Model Specific Registers.
    Msr,
    /// Physical Address Extension.
    Pae,
    /// Page Attribute Table.
    Pat,
    /// Global pages.
    Pge,
    /// Streaming SIMD Extensions.
    Sse,
    /// Streaming SIMD Extensions 2.
    Sse2,
    /// Streaming SIMD Extensions 3.
    Sse3,
    /// Supplemental Streaming SIMD Extensions 3.
    Ssse3,
    /// Streaming SIMD Extensions 4.1.
    Sse41,
    /// Streaming SIMD Extensions 4.2.
    Sse42,
    /// XSAVE and XRSTOR.
    Xsave,
    /// Advanced Vector Extensions.
    Avx,
    /// Extended xAPIC.
    X2Apic,
    /// No-Execute page protection.
    Nx,
    /// Long mode.
    LongMode,
    /// Read Time-Stamp Counter and Processor ID.
    Rdtscp,
}

impl Feature {
    /// Every feature that this decoder reports, in report order.
    pub const ALL: [Feature; 18] = [
        Feature::Tsc,
        Feature::Apic,
        Feature::Msr,
        Feature::Pae,
        Feature::Pat,
        Feature::Pge,
        Feature::Sse,
        Feature::Sse2,
        Feature::Sse3,
        Feature::Ssse3,
        Feature::Sse41,
        Feature::Sse42,
        Feature::Xsave,
        Feature::Avx,
        Feature::X2Apic,
        Feature::Nx,
        Feature::LongMode,
        Feature::Rdtscp,
    ];

    /// Returns the printable name of the feature.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tsc => "TSC",
            Self::Apic => "APIC",
            Self::Msr => "MSR",
            Self::Pae => "PAE",
            Self::Pat => "PAT",
            Self::Pge => "PGE",
            Self::Sse => "SSE",
            Self::Sse2 => "SSE2",
            Self::Sse3 => "SSE3",
            Self::Ssse3 => "SSSE3",
            Self::Sse41 => "SSE4.1",
            Self::Sse42 => "SSE4.2",
            Self::Xsave => "XSAVE",
            Self::Avx => "AVX",
            Self::X2Apic => "x2APIC",
            Self::Nx => "NX",
            Self::LongMode => "Long mode",
            Self::Rdtscp => "RDTSCP",
        }
    }

    const fn bit(self) -> u64 {
        1 << (self as u64)
    }
}

/// The feature set decoded from CPUID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuFeatures(u64);

impl CpuFeatures {
    /// Builds the feature set from the registers that describe it.
    ///
    /// - `leaf1_ecx`: CPUID leaf 1 ECX.
    /// - `leaf1_edx`: CPUID leaf 1 EDX.
    /// - `extended_1_edx`: CPUID leaf 0x8000_0001 EDX.
    pub fn decode(leaf1_ecx: u32, leaf1_edx: u32, extended_1_edx: u32) -> Self {
        let mut bits = 0u64;

        let mut set = |feature: Feature, present: bool| {
            if present {
                bits |= feature.bit();
            }
        };

        // Leaf 1 EDX.
        set(Feature::Tsc, leaf1_edx & (1 << 4) != 0);
        set(Feature::Msr, leaf1_edx & (1 << 5) != 0);
        set(Feature::Pae, leaf1_edx & (1 << 6) != 0);
        set(Feature::Apic, leaf1_edx & (1 << 9) != 0);
        set(Feature::Pge, leaf1_edx & (1 << 13) != 0);
        set(Feature::Pat, leaf1_edx & (1 << 16) != 0);
        set(Feature::Sse, leaf1_edx & (1 << 25) != 0);
        set(Feature::Sse2, leaf1_edx & (1 << 26) != 0);

        // Leaf 1 ECX.
        set(Feature::Sse3, leaf1_ecx & (1 << 0) != 0);
        set(Feature::Ssse3, leaf1_ecx & (1 << 9) != 0);
        set(Feature::Sse41, leaf1_ecx & (1 << 19) != 0);
        set(Feature::Sse42, leaf1_ecx & (1 << 20) != 0);
        set(Feature::X2Apic, leaf1_ecx & (1 << 21) != 0);
        set(Feature::Xsave, leaf1_ecx & (1 << 26) != 0);
        set(Feature::Avx, leaf1_ecx & (1 << 28) != 0);

        // Extended leaf 0x8000_0001 EDX.
        set(Feature::Rdtscp, extended_1_edx & (1 << 27) != 0);
        set(Feature::LongMode, extended_1_edx & (1 << 29) != 0);
        set(Feature::Nx, extended_1_edx & (1 << 20) != 0);

        Self(bits)
    }

    /// Returns true when the processor reports the feature.
    pub const fn contains(self, feature: Feature) -> bool {
        self.0 & feature.bit() != 0
    }

    /// Returns the number of reported features.
    pub const fn count(self) -> u32 {
        self.0.count_ones()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vendor(text: &[u8; 12]) -> Vendor {
        Vendor::from_bytes(*text)
    }

    #[test]
    fn known_vendor_strings_decode() {
        assert_eq!(vendor(b"GenuineIntel"), Vendor::Intel);
        assert_eq!(vendor(b"AuthenticAMD"), Vendor::Amd);
        assert_eq!(vendor(b"HygonGenuine"), Vendor::Hygon);
        assert_eq!(vendor(b"CentaurHauls"), Vendor::Centaur);
        assert_eq!(vendor(b"VIA VIA VIA "), Vendor::Via);
        assert_eq!(vendor(b"NOVANOVANOVA"), Vendor::Other);
    }

    #[test]
    fn vendor_names_match_the_known_strings() {
        assert_eq!(Vendor::Intel.name(), "GenuineIntel");
        assert_eq!(Vendor::Amd.name(), "AuthenticAMD");
        assert_eq!(Vendor::Other.name(), "unknown vendor");
    }

    #[test]
    fn family_six_model_is_extended_for_modern_intel() {
        // Family 6, model 0xA, stepping 0xA, no extended bits.
        let signature = decode_signature(0x0000_06aa);
        assert_eq!(
            signature,
            ProcessorSignature {
                stepping: 0x0a,
                model: 0x0a,
                family: 0x06,
            }
        );
    }

    #[test]
    fn extended_model_folds_into_family_six() {
        // Family 6, extended model 0x5, base model 0xA -> model 0x5A.
        let signature = decode_signature(0x0005_06aa);
        assert_eq!(signature.family, 0x06);
        assert_eq!(signature.model, 0x5a);
        assert_eq!(signature.stepping, 0x0a);
    }

    #[test]
    fn extended_family_folds_into_family_fifteen() {
        // Family 0xF with extended family 0x8 -> family 0x17 (0x0F + 0x08).
        let signature = decode_signature(0x0080_0f00);
        assert_eq!(signature.family, 0x17);
    }

    #[test]
    fn no_feature_bits_means_an_empty_set() {
        let features = CpuFeatures::decode(0, 0, 0);
        assert_eq!(features.count(), 0);
        for feature in Feature::ALL {
            assert!(!features.contains(feature), "{}", feature.name());
        }
    }

    #[test]
    fn leaf_one_edx_bits_decode() {
        let edx = (1 << 4)
            | (1 << 5)
            | (1 << 6)
            | (1 << 9)
            | (1 << 13)
            | (1 << 16)
            | (1 << 25)
            | (1 << 26);
        let features = CpuFeatures::decode(0, edx, 0);

        for feature in [
            Feature::Tsc,
            Feature::Msr,
            Feature::Pae,
            Feature::Apic,
            Feature::Pge,
            Feature::Pat,
            Feature::Sse,
            Feature::Sse2,
        ] {
            assert!(features.contains(feature), "{}", feature.name());
        }
        assert!(!features.contains(Feature::Avx));
    }

    #[test]
    fn leaf_one_ecx_bits_decode() {
        let ecx = (1 << 0) | (1 << 9) | (1 << 19) | (1 << 20) | (1 << 21) | (1 << 26) | (1 << 28);
        let features = CpuFeatures::decode(ecx, 0, 0);

        for feature in [
            Feature::Sse3,
            Feature::Ssse3,
            Feature::Sse41,
            Feature::Sse42,
            Feature::X2Apic,
            Feature::Xsave,
            Feature::Avx,
        ] {
            assert!(features.contains(feature), "{}", feature.name());
        }
    }

    #[test]
    fn extended_leaf_bits_decode() {
        let edx = (1 << 20) | (1 << 27) | (1 << 29);
        let features = CpuFeatures::decode(0, 0, edx);

        assert!(features.contains(Feature::Nx));
        assert!(features.contains(Feature::Rdtscp));
        assert!(features.contains(Feature::LongMode));
        assert!(!features.contains(Feature::Sse2));
        assert_eq!(features.count(), 3);
    }
}
