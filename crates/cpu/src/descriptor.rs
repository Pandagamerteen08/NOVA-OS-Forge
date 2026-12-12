//! Encoding and decoding for x86-64 descriptor-table entries.
//!
//! The kernel builds a GDT and an IDT from these values and then reads the
//! same values back from the active processor state. Keeping the encode and
//! decode functions together makes both directions testable on the host.

/// Access byte for a present, ring-0, available 64-bit TSS descriptor.
pub const TSS_ACCESS_AVAILABLE: u8 = 0x89;

/// Access byte written by the processor after `LTR` marks the TSS busy.
pub const TSS_ACCESS_BUSY: u8 = 0x8b;

/// Interrupt gate attributes: present, ring 0, 64-bit interrupt gate.
pub const INTERRUPT_GATE_ATTRIBUTES: u8 = 0x8e;

/// Interrupt gate attributes: present, ring 3, 64-bit interrupt gate.
pub const USER_INTERRUPT_GATE_ATTRIBUTES: u8 = 0xee;

/// A 64-bit task-state segment descriptor split across two GDT entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TssDescriptor {
    /// Segment base address.
    pub base: u64,
    /// Segment limit. The processor uses `limit` plus one byte.
    pub limit: u32,
    /// Access byte.
    pub access: u8,
    /// Granularity and flag nibble.
    pub flags: u8,
}

impl TssDescriptor {
    /// Returns the descriptor type field from the access byte.
    pub const fn descriptor_type(self) -> u8 {
        self.access & 0x0f
    }

    /// Returns true when the present bit is set.
    pub const fn is_present(self) -> bool {
        self.access & 0x80 != 0
    }

    /// Returns true when the descriptor is marked busy by `LTR`.
    pub const fn is_busy(self) -> bool {
        self.descriptor_type() & 0x02 != 0
    }
}

/// Builds the two GDT entries for a 64-bit available TSS descriptor.
pub const fn build_tss_descriptor(base: u64, limit: u32) -> [u64; 2] {
    let low = (limit as u64 & 0xffff)
        | ((base & 0xffff) << 16)
        | (((base >> 16) & 0xff) << 32)
        | ((TSS_ACCESS_AVAILABLE as u64) << 40)
        | (((limit as u64 >> 16) & 0x0f) << 48)
        | (((base >> 24) & 0xff) << 56);

    let high = base >> 32;

    [low, high]
}

/// Decodes a 64-bit TSS descriptor from its two GDT entries.
pub const fn decode_tss_descriptor(low: u64, high: u64) -> TssDescriptor {
    let base = (low >> 16) & 0xffff
        | (((low >> 32) & 0xff) << 16)
        | (((low >> 56) & 0xff) << 24)
        | (high << 32);
    let limit = (low & 0xffff) as u32 | ((((low >> 48) & 0x0f) as u32) << 16);

    TssDescriptor {
        base,
        limit,
        access: ((low >> 40) & 0xff) as u8,
        flags: ((low >> 52) & 0x0f) as u8,
    }
}

/// A 64-bit interrupt gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C, packed)]
pub struct IdtGate {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtGate {
    /// An absent gate. The processor raises a general-protection fault when
    /// software raises or receives this vector.
    pub const ABSENT: Self = Self {
        offset_low: 0,
        selector: 0,
        ist: 0,
        attributes: 0,
        offset_middle: 0,
        offset_high: 0,
        reserved: 0,
    };

    /// Builds a present ring-0 interrupt gate.
    pub const fn new(handler: u64, selector: u16, ist_index: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector,
            ist: ist_index & 0x07,
            attributes: INTERRUPT_GATE_ATTRIBUTES,
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }

    /// Builds a present ring-3 interrupt gate that software can call.
    pub const fn new_user(handler: u64, selector: u16, ist_index: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector,
            ist: ist_index & 0x07,
            attributes: USER_INTERRUPT_GATE_ATTRIBUTES,
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }

    /// Returns the handler address assembled from the three offset fields.
    pub const fn handler(self) -> u64 {
        self.offset_low as u64
            | ((self.offset_middle as u64) << 16)
            | ((self.offset_high as u64) << 32)
    }

    /// Returns the code selector.
    pub const fn selector(self) -> u16 {
        self.selector
    }

    /// Returns the IST index stored in the gate.
    pub const fn ist_index(self) -> u8 {
        self.ist & 0x07
    }

    /// Returns the raw attribute byte.
    pub const fn attributes(self) -> u8 {
        self.attributes
    }

    /// Returns the reserved field. It must stay zero.
    pub const fn reserved(self) -> u32 {
        self.reserved
    }

    /// Returns true when the present bit is set.
    pub const fn is_present(self) -> bool {
        self.attributes & 0x80 != 0
    }

    /// Returns true when the gate is a 64-bit interrupt gate.
    pub const fn is_interrupt_gate(self) -> bool {
        self.attributes & 0x0f == 0x0e
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tss_descriptor_round_trips_base_and_limit() {
        let base = 0x0000_0000_1234_5678u64;
        let limit = 0x67u32;
        let [low, high] = build_tss_descriptor(base, limit);
        let decoded = decode_tss_descriptor(low, high);

        assert_eq!(decoded.base, base);
        assert_eq!(decoded.limit, limit);
        assert_eq!(decoded.access, TSS_ACCESS_AVAILABLE);
        assert!(decoded.is_present());
        assert!(!decoded.is_busy());
        assert_eq!(decoded.descriptor_type(), 0x09);
    }

    #[test]
    fn tss_descriptor_round_trips_a_high_base() {
        let base = 0xffff_8000_0000_4000u64;
        let [low, high] = build_tss_descriptor(base, 0x67);
        assert_eq!(decode_tss_descriptor(low, high).base, base);
        assert_ne!(high, 0);
    }

    #[test]
    fn busy_tss_descriptor_is_detected() {
        let descriptor = TssDescriptor {
            base: 0,
            limit: 0x67,
            access: TSS_ACCESS_BUSY,
            flags: 0,
        };

        assert!(descriptor.is_busy());
        assert_eq!(descriptor.descriptor_type(), 0x0b);
    }

    #[test]
    fn absent_gate_has_no_present_bit() {
        assert!(!IdtGate::ABSENT.is_present());
        assert_eq!(IdtGate::ABSENT.handler(), 0);
        assert_eq!(IdtGate::ABSENT.selector(), 0);
        assert_eq!(IdtGate::ABSENT.ist_index(), 0);
    }

    #[test]
    fn interrupt_gate_round_trips_its_fields() {
        let handler = 0xffff_8000_0012_3456u64;
        let gate = IdtGate::new(handler, 0x08, 2);

        assert_eq!(gate.handler(), handler);
        assert_eq!(gate.selector(), 0x08);
        assert_eq!(gate.ist_index(), 2);
        assert_eq!(gate.attributes(), INTERRUPT_GATE_ATTRIBUTES);
        assert!(gate.is_present());
        assert!(gate.is_interrupt_gate());
        assert_eq!(gate.reserved(), 0);
    }

    #[test]
    fn ist_index_is_limited_to_three_bits() {
        let gate = IdtGate::new(0x1000, 0x08, 0xff);
        assert_eq!(gate.ist_index(), 7);
    }

    #[test]
    fn gate_is_sixteen_bytes() {
        assert_eq!(core::mem::size_of::<IdtGate>(), 16);
    }

    #[test]
    fn user_gate_allows_ring_three_calls() {
        let gate = IdtGate::new_user(0x1000, 0x08, 0);

        assert!(gate.is_present());
        assert!(gate.is_interrupt_gate());
        assert_eq!(gate.attributes(), USER_INTERRUPT_GATE_ATTRIBUTES);
        assert_eq!(gate.attributes() & 0x60, 0x60);
    }
}
