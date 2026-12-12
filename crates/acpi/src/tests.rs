use std::{vec, vec::Vec};

use crate::AcpiError;
use crate::madt::Madt;
use crate::rsdp::Rsdp;
use crate::sdt::RootTable;

/// Builds a table with a common header and a valid checksum.
fn table(signature: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 36];
    bytes[..4].copy_from_slice(signature);
    bytes[8] = 2;
    bytes[10..16].copy_from_slice(b"NOVAT ");
    bytes[16..24].copy_from_slice(b"TESTTABL");
    bytes.extend_from_slice(body);

    let length = bytes.len() as u32;
    bytes[4..8].copy_from_slice(&length.to_le_bytes());
    fix_checksum(&mut bytes, 9);

    bytes
}

/// Builds an RSDP with the requested revision and root addresses.
fn rsdp(revision: u8, rsdt: u32, xsdt: u64) -> Vec<u8> {
    let size = if revision >= 2 { 36 } else { 20 };
    let mut bytes = vec![0u8; size];
    bytes[..8].copy_from_slice(b"RSD PTR ");
    bytes[15] = revision;
    bytes[16..20].copy_from_slice(&rsdt.to_le_bytes());

    if revision >= 2 {
        bytes[20..24].copy_from_slice(&(36u32).to_le_bytes());
        bytes[24..32].copy_from_slice(&xsdt.to_le_bytes());
    }

    fix_checksum(&mut bytes[..20], 8);

    if revision >= 2 {
        fix_checksum(&mut bytes, 32);
    }

    bytes
}

/// Sets one checksum byte so that the slice sums to zero.
fn fix_checksum(bytes: &mut [u8], index: usize) {
    bytes[index] = 0;
    let sum = bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));
    bytes[index] = 0u8.wrapping_sub(sum);
}

/// Builds one MADT entry: type, length and data.
fn entry(entry_type: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![entry_type, (data.len() + 2) as u8];
    bytes.extend_from_slice(data);
    bytes
}

/// Builds a MADT body: local APIC address, flags and entries.
fn madt_body(base: u32, flags: u32, entries: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&base.to_le_bytes());
    bytes.extend_from_slice(&flags.to_le_bytes());

    for entry in entries {
        bytes.extend_from_slice(entry);
    }

    bytes
}

/// Builds a processor local APIC entry.
fn local_apic(processor_id: u8, apic_id: u8, flags: u32) -> Vec<u8> {
    let mut data = vec![processor_id, apic_id];
    data.extend_from_slice(&flags.to_le_bytes());
    entry(0, &data)
}

/// Builds an I/O APIC entry.
fn io_apic(id: u8, address: u32, gsi_base: u32) -> Vec<u8> {
    let mut data = vec![id, 0];
    data.extend_from_slice(&address.to_le_bytes());
    data.extend_from_slice(&gsi_base.to_le_bytes());
    entry(1, &data)
}

/// Builds an interrupt source override entry.
fn interrupt_override(bus: u8, source: u8, gsi: u32, flags: u16) -> Vec<u8> {
    let mut data = vec![bus, source];
    data.extend_from_slice(&gsi.to_le_bytes());
    data.extend_from_slice(&flags.to_le_bytes());
    entry(2, &data)
}

#[test]
fn parses_a_valid_acpi_1_rsdp() {
    let bytes = rsdp(0, 0x1234_5000, 0);
    let parsed = Rsdp::parse(&bytes).expect("valid RSDP");

    assert_eq!(parsed.revision, 0);
    assert_eq!(parsed.rsdt_address, 0x1234_5000);
    assert_eq!(parsed.xsdt_address, 0);
    assert_eq!(parsed.length, 20);
    assert!(!parsed.has_xsdt());
}

#[test]
fn parses_a_valid_acpi_2_rsdp() {
    let bytes = rsdp(2, 0x1234_5000, 0x0000_0001_2345_6000);
    let parsed = Rsdp::parse(&bytes).expect("valid RSDP");

    assert_eq!(parsed.revision, 2);
    assert_eq!(parsed.xsdt_address, 0x0000_0001_2345_6000);
    assert_eq!(parsed.length, 36);
    assert!(parsed.has_xsdt());
}

#[test]
fn rejects_a_bad_rsdp_signature() {
    let mut bytes = rsdp(0, 0x1000, 0);
    bytes[0] = b'X';

    assert_eq!(Rsdp::parse(&bytes), Err(AcpiError::BadSignature));
}

#[test]
fn rejects_a_bad_rsdp_checksum() {
    let mut bytes = rsdp(0, 0x1000, 0);
    bytes[8] ^= 0xff;

    assert_eq!(Rsdp::parse(&bytes), Err(AcpiError::BadChecksum));
}

#[test]
fn rejects_a_truncated_acpi_2_rsdp() {
    let bytes = rsdp(2, 0x1000, 0x2000);

    assert_eq!(Rsdp::parse(&bytes[..20]), Err(AcpiError::TooShort));
}

#[test]
fn rejects_a_bad_extended_rsdp_checksum() {
    let mut bytes = rsdp(2, 0x1000, 0x2000);
    bytes[32] ^= 0xff;

    assert_eq!(Rsdp::parse(&bytes), Err(AcpiError::BadChecksum));
}

#[test]
fn parses_an_xsdt_address_list() {
    let mut body = Vec::new();
    body.extend_from_slice(&0x1000u64.to_le_bytes());
    body.extend_from_slice(&0x2000u64.to_le_bytes());
    let bytes = table(b"XSDT", &body);

    let root = RootTable::parse(&bytes, true).expect("valid XSDT");

    assert_eq!(root.count(), 2);
    assert_eq!(root.address(0), Some(0x1000));
    assert_eq!(root.address(1), Some(0x2000));
    assert_eq!(root.address(2), None);
}

#[test]
fn parses_an_rsdt_address_list() {
    let mut body = Vec::new();
    body.extend_from_slice(&0x3000u32.to_le_bytes());
    let bytes = table(b"RSDT", &body);

    let root = RootTable::parse(&bytes, false).expect("valid RSDT");

    assert_eq!(root.count(), 1);
    assert_eq!(root.address(0), Some(0x3000));
}

#[test]
fn rejects_a_root_table_with_a_bad_checksum() {
    let mut body = Vec::new();
    body.extend_from_slice(&0x1000u32.to_le_bytes());
    let mut bytes = table(b"RSDT", &body);
    bytes[9] ^= 0xff;

    assert_eq!(RootTable::parse(&bytes, false), Err(AcpiError::BadChecksum));
}

#[test]
fn rejects_a_root_table_with_a_partial_entry() {
    let bytes = table(b"XSDT", &[0u8; 12]);

    assert_eq!(RootTable::parse(&bytes, true), Err(AcpiError::BadLength));
}

#[test]
fn parses_a_madt_topology() {
    let body = madt_body(
        0xfee0_0000,
        1,
        &[
            local_apic(0, 0, 1),
            io_apic(0, 0xfec0_0000, 0),
            interrupt_override(0, 0, 2, 0),
        ],
    );
    let bytes = table(b"APIC", &body);

    let madt = Madt::parse(&bytes).expect("valid MADT");
    let summary = madt.summary();

    assert_eq!(summary.local_apic_address, 0xfee0_0000);
    assert_eq!(summary.local_apic_count, 1);
    assert_eq!(summary.enabled_local_apics, 1);
    assert_eq!(summary.io_apic_count, 1);
    assert_eq!(summary.override_count, 1);
    assert!(madt.has_legacy_pic());
    assert_eq!(madt.local_apics()[0].apic_id, 0);
    assert_eq!(madt.io_apics()[0].address, 0xfec0_0000);
    assert_eq!(madt.overrides()[0].gsi, 2);
}

#[test]
fn parses_an_x2apic_entry() {
    let mut data = vec![0, 0];
    data.extend_from_slice(&0x1234u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&7u32.to_le_bytes());
    let body = madt_body(0xfee0_0000, 0, &[entry(9, &data)]);
    let bytes = table(b"APIC", &body);

    let madt = Madt::parse(&bytes).expect("valid MADT");
    let apic = madt.local_apics()[0];

    assert_eq!(apic.apic_id, 0x1234);
    assert_eq!(apic.processor_id, 7);
    assert!(apic.enabled);
    assert!(apic.x2apic);
}

#[test]
fn applies_a_local_apic_address_override() {
    let mut data = vec![0, 0];
    data.extend_from_slice(&0xfee0_1000u64.to_le_bytes());
    let body = madt_body(0xfee0_0000, 0, &[entry(5, &data), local_apic(0, 0, 1)]);
    let bytes = table(b"APIC", &body);

    let madt = Madt::parse(&bytes).expect("valid MADT");

    assert_eq!(madt.local_apic_address(), 0xfee0_1000);
}

#[test]
fn rejects_a_madt_without_a_local_apic_address() {
    let body = madt_body(0, 0, &[local_apic(0, 0, 1)]);
    let bytes = table(b"APIC", &body);

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::MissingLocalApicAddress));
}

#[test]
fn rejects_a_madt_with_a_bad_checksum() {
    let body = madt_body(0xfee0_0000, 0, &[local_apic(0, 0, 1)]);
    let mut bytes = table(b"APIC", &body);
    bytes[9] ^= 0xff;

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::BadChecksum));
}

#[test]
fn rejects_a_madt_entry_with_a_zero_length() {
    let mut body = madt_body(0xfee0_0000, 0, &[local_apic(0, 0, 1)]);
    body[9] = 0;
    let bytes = table(b"APIC", &body);

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::BadEntry));
}

#[test]
fn rejects_a_madt_entry_that_runs_past_the_table() {
    let mut body = madt_body(0xfee0_0000, 0, &[local_apic(0, 0, 1)]);
    body[9] = 200;
    let bytes = table(b"APIC", &body);

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::BadEntry));
}

#[test]
fn rejects_a_short_known_entry() {
    let body = madt_body(0xfee0_0000, 0, &[entry(0, &[0, 0])]);
    let bytes = table(b"APIC", &body);

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::BadEntry));
}

#[test]
fn skips_an_unknown_entry() {
    let body = madt_body(
        0xfee0_0000,
        0,
        &[entry(0x80, &[1, 2, 3]), local_apic(0, 0, 1)],
    );
    let bytes = table(b"APIC", &body);

    let madt = Madt::parse(&bytes).expect("valid MADT");

    assert_eq!(madt.local_apics().len(), 1);
}

#[test]
fn rejects_too_many_local_apics() {
    let mut entries = Vec::new();

    for index in 0..=crate::madt::MAX_LOCAL_APICS {
        entries.push(local_apic(index as u8, index as u8, 1));
    }

    let body = madt_body(0xfee0_0000, 0, &entries);
    let bytes = table(b"APIC", &body);

    assert_eq!(Madt::parse(&bytes), Err(AcpiError::TooManyLocalApics));
}
