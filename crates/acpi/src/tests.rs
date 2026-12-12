use std::{vec, vec::Vec};

use crate::AcpiError;
use crate::dsdt::Dsdt;
use crate::fadt::Fadt;
use crate::madt::Madt;
use crate::mcfg::Mcfg;
use crate::rsdp::Rsdp;
use crate::sdt::RootTable;
use crate::table::Table;

/// Builds a table with a common header and a valid checksum.
fn table(signature: &[u8; 4], body: &[u8]) -> Vec<u8> {
    table_rev(signature, 2, body)
}

/// Builds a table with a chosen revision.
fn table_rev(signature: &[u8; 4], revision: u8, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0u8; 36];
    bytes[..4].copy_from_slice(signature);
    bytes[8] = revision;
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

/// Builds a FADT body: length 116 for revision 1 and 276 from revision 2.
fn fadt_body(revision: u8, dsdt: u32, x_dsdt: u64, sci_interrupt: u16, flags: u32) -> Vec<u8> {
    let size = if revision >= 2 { 240 } else { 80 };
    let mut body = vec![0u8; size];

    body[4..8].copy_from_slice(&dsdt.to_le_bytes());
    body[10..12].copy_from_slice(&sci_interrupt.to_le_bytes());
    body[76..80].copy_from_slice(&flags.to_le_bytes());

    if revision >= 2 {
        body[104..112].copy_from_slice(&x_dsdt.to_le_bytes());
    }

    body
}

/// Builds one MCFG allocation entry.
fn mcfg_entry(base: u64, segment: u16, first_bus: u8, last_bus: u8) -> Vec<u8> {
    let mut entry = vec![0u8; 16];
    entry[0..8].copy_from_slice(&base.to_le_bytes());
    entry[8..10].copy_from_slice(&segment.to_le_bytes());
    entry[10] = first_bus;
    entry[11] = last_bus;

    entry
}

/// Builds an MCFG body: eight reserved bytes and the allocation entries.
fn mcfg_body(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut body = vec![0u8; 8];

    for entry in entries {
        body.extend_from_slice(entry);
    }

    body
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

#[test]
fn reads_checked_fields_from_a_validated_table() {
    let bytes = table(b"TEST", &[1, 2, 3, 4, 5, 6, 7, 8]);
    let parsed = Table::parse(&bytes, b"TEST").expect("valid table");

    assert_eq!(parsed.length(), bytes.len());
    assert_eq!(parsed.body().len(), 8);
    assert_eq!(parsed.u8_at(36), Ok(1));
    assert_eq!(parsed.u16_at(36), Ok(0x0201));
    assert_eq!(parsed.u32_at(36), Ok(0x0403_0201));
    assert_eq!(parsed.u64_at(36), Ok(0x0807_0605_0403_0201));
    assert_eq!(parsed.u32_at(41), Err(AcpiError::MissingField));
    assert_eq!(parsed.u64_at(usize::MAX), Err(AcpiError::RangeOverflow));
}

#[test]
fn rejects_a_table_length_beyond_the_buffer() {
    let bytes = table(b"TEST", &[0u8; 8]);

    assert_eq!(
        Table::parse(&bytes[..40], b"TEST").err(),
        Some(AcpiError::BadLength)
    );
}

#[test]
fn rejects_a_wrong_table_signature() {
    let bytes = table(b"TEST", &[0u8; 8]);

    assert_eq!(
        Table::parse(&bytes, b"FAIL").err(),
        Some(AcpiError::BadSignature)
    );
}

#[test]
fn parses_a_revision_1_fadt() {
    let body = fadt_body(1, 0x7fe4_e000, 0, 9, 0);
    let bytes = table_rev(b"FACP", 1, &body);

    let fadt = Fadt::parse(&bytes).expect("valid FADT");

    assert_eq!(fadt.revision(), 1);
    assert_eq!(fadt.dsdt_address(), 0x7fe4_e000);
    assert_eq!(fadt.sci_interrupt(), 9);
    assert!(!fadt.hardware_reduced_acpi());
}

#[test]
fn prefers_the_extended_fadt_dsdt_address() {
    let body = fadt_body(6, 0x1000, 0x1_2345_6000, 9, 1 << 20);
    let bytes = table_rev(b"FACP", 6, &body);

    let fadt = Fadt::parse(&bytes).expect("valid FADT");

    assert_eq!(fadt.dsdt_address(), 0x1_2345_6000);
    assert!(fadt.hardware_reduced_acpi());
}

#[test]
fn falls_back_to_the_32_bit_fadt_dsdt_address() {
    let body = fadt_body(6, 0x2000, 0, 9, 0);
    let bytes = table_rev(b"FACP", 6, &body);

    let fadt = Fadt::parse(&bytes).expect("valid FADT");

    assert_eq!(fadt.dsdt_address(), 0x2000);
}

#[test]
fn rejects_a_fadt_without_a_dsdt() {
    let body = fadt_body(1, 0, 0, 9, 0);
    let bytes = table_rev(b"FACP", 1, &body);

    assert_eq!(Fadt::parse(&bytes), Err(AcpiError::NoDsdt));
}

#[test]
fn rejects_a_fadt_shorter_than_acpi_1_0() {
    let body = fadt_body(1, 0x1000, 0, 9, 0);
    let mut bytes = table_rev(b"FACP", 1, &body);

    bytes.truncate(100);
    bytes[4..8].copy_from_slice(&100u32.to_le_bytes());
    fix_checksum(&mut bytes, 9);

    assert_eq!(Fadt::parse(&bytes), Err(AcpiError::BadLength));
}

#[test]
fn rejects_a_truncated_extended_fadt() {
    let mut body = fadt_body(6, 0x1000, 0, 9, 0);

    // Length 132: the revision claims the extended fields but the table ends
    // before the 64-bit DSDT address.
    body.truncate(96);
    let bytes = table_rev(b"FACP", 6, &body);

    assert_eq!(Fadt::parse(&bytes), Err(AcpiError::BadLength));
}

#[test]
fn parses_a_single_ecam_region() {
    let body = mcfg_body(&[mcfg_entry(0xb000_0000, 0, 0, 255)]);
    let bytes = table(b"MCFG", &body);

    let mcfg = Mcfg::parse(&bytes).expect("valid MCFG");
    let region = mcfg.regions()[0];

    assert_eq!(mcfg.regions().len(), 1);
    assert_eq!(region.base(), 0xb000_0000);
    assert_eq!(region.segment(), 0);
    assert_eq!(region.bus_count(), 256);
    assert_eq!(region.bytes(), 256 << 20);
    assert_eq!(mcfg.config_offset(0, 3, 2, 1, 0x40), Some(0xb031_1040));
}

#[test]
fn computes_offsets_across_two_segments() {
    let body = mcfg_body(&[
        mcfg_entry(0xb000_0000, 0, 0, 127),
        mcfg_entry(0xc000_0000, 1, 0, 255),
    ]);
    let mcfg = Mcfg::parse(&table(b"MCFG", &body)).expect("valid MCFG");

    assert!(mcfg.region_for(0, 127).is_some());
    assert!(mcfg.region_for(0, 128).is_none());
    assert!(mcfg.region_for(1, 255).is_some());
    assert!(mcfg.region_for(2, 0).is_none());

    assert_eq!(mcfg.config_offset(1, 5, 2, 3, 0x40), Some(0xc051_3040));
    assert_eq!(mcfg.config_offset(0, 0, 32, 0, 0), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 8, 0), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 0, 2), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 0, 0x1000), None);
}

#[test]
fn applies_the_mcfg_starting_bus_offset() {
    let body = mcfg_body(&[mcfg_entry(0xb000_0000, 0, 16, 31)]);
    let mcfg = Mcfg::parse(&table(b"MCFG", &body)).expect("valid MCFG");
    let region = mcfg.regions()[0];

    assert_eq!(region.bus_base(16), Some(0xb000_0000));
    assert_eq!(region.bus_base(17), Some(0xb010_0000));
    assert_eq!(region.bus_base(15), None);
    assert_eq!(region.bus_base(32), None);
    assert_eq!(mcfg.config_offset(0, 16, 0, 0, 0), Some(0xb000_0000));
    assert_eq!(mcfg.config_offset(0, 17, 0, 0, 0), Some(0xb010_0000));
}

#[test]
fn validates_ecam_device_function_and_register_boundaries() {
    let body = mcfg_body(&[mcfg_entry(0xb000_0000, 0, 0, 255)]);
    let mcfg = Mcfg::parse(&table(b"MCFG", &body)).expect("valid MCFG");

    assert_eq!(mcfg.config_offset(0, 0, 31, 7, 0xffc), Some(0xb00f_fffc));
    assert_eq!(mcfg.config_offset(0, 0, 32, 0, 0), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 8, 0), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 0, 0x1000), None);
    assert_eq!(mcfg.config_offset(0, 0, 0, 0, 0xffe), None);
    assert_eq!(mcfg.config_offset(1, 0, 0, 0, 0), None);
}

#[test]
fn rejects_an_unaligned_ecam_base() {
    let body = mcfg_body(&[mcfg_entry(0xb000_1000, 0, 0, 255)]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::BadAlignment)
    );
}

#[test]
fn rejects_a_zero_ecam_base() {
    let body = mcfg_body(&[mcfg_entry(0, 0, 0, 255)]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::BadAddress)
    );
}

#[test]
fn rejects_a_reversed_ecam_bus_range() {
    let body = mcfg_body(&[mcfg_entry(0xb000_0000, 0, 200, 100)]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::BadEntry)
    );
}

#[test]
fn rejects_an_mcfg_without_a_region() {
    let body = mcfg_body(&[]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::NoEcamRegion)
    );
}

#[test]
fn rejects_a_partial_mcfg_entry() {
    let mut body = mcfg_body(&[mcfg_entry(0xb000_0000, 0, 0, 255)]);

    body.push(0);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::BadLength)
    );
}

#[test]
fn rejects_a_nonzero_mcfg_reserved_field() {
    let mut entry = mcfg_entry(0xb000_0000, 0, 0, 255);

    entry[12] = 1;
    let body = mcfg_body(&[entry]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::BadReservedBits)
    );
}

#[test]
fn rejects_overlapping_ecam_windows() {
    let body = mcfg_body(&[
        mcfg_entry(0xb000_0000, 0, 0, 127),
        mcfg_entry(0xb080_0000, 0, 128, 255),
    ]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::OverlappingRanges)
    );
}

#[test]
fn rejects_a_wrapping_ecam_window() {
    let base = !(crate::mcfg::BUS_BYTES - 1);
    let body = mcfg_body(&[mcfg_entry(base, 0, 0, 255)]);

    assert_eq!(
        Mcfg::parse(&table(b"MCFG", &body)),
        Err(AcpiError::RangeOverflow)
    );
}

#[test]
fn parses_a_dsdt() {
    let bytes = table(b"DSDT", &[0u8; 20]);
    let dsdt = Dsdt::parse(&bytes).expect("valid DSDT");

    assert_eq!(dsdt.length(), 56);
    assert_eq!(dsdt.aml_len(), 20);
}

#[test]
fn rejects_a_dsdt_with_a_bad_checksum() {
    let mut bytes = table(b"DSDT", &[0u8; 20]);

    bytes[40] ^= 0xff;

    assert_eq!(Dsdt::parse(&bytes), Err(AcpiError::BadChecksum));
}

#[test]
fn rejects_a_truncated_dsdt_copy() {
    let bytes = table(b"DSDT", &[0u8; 20]);

    assert_eq!(Dsdt::parse(&bytes[..40]), Err(AcpiError::BadLength));
}

#[test]
fn validates_a_dsdt_header_without_the_aml_body() {
    let bytes = table(b"DSDT", &[0u8; 20]);
    let header = Dsdt::parse_header(&bytes[..36]).expect("valid header");

    assert_eq!(header.length(), 56);
    assert_eq!(header.aml_len(), 20);
}

#[test]
fn rejects_a_dsdt_header_with_a_wrong_signature() {
    let bytes = table(b"SSDT", &[0u8; 20]);

    assert_eq!(Dsdt::parse_header(&bytes), Err(AcpiError::BadSignature));
}

#[test]
fn describes_the_new_errors() {
    assert_eq!(
        AcpiError::MissingField.description(),
        "a required ACPI field is outside the table"
    );
    assert_eq!(
        AcpiError::BadAlignment.description(),
        "an ACPI address is not aligned"
    );
    assert_eq!(
        AcpiError::OverlappingRanges.description(),
        "two ACPI ranges overlap"
    );
    assert_eq!(
        AcpiError::NoEcamRegion.description(),
        "the MCFG has no ECAM region"
    );
}
