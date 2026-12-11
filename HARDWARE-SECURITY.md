# Hardware Security

## Current scope

NOVA OS is an experimental x86-64 UEFI project. Hardware security features
are not implemented merely because a processor or firmware exposes them.

The current baseline does not claim support for:

- Secure Boot policy management or image signing.
- TPM attestation or measured boot.
- Full disk encryption.
- Secure enclaves or confidential computing.
- IOMMU-backed DMA isolation.
- Hardware-backed key storage.
- Firmware update or rollback protection.
- Production-quality physical anti-tamper controls.

## Safe testing

Use QEMU with OVMF before physical hardware. Never write an experimental ISO
or variables image to a disk containing data that cannot be lost.
Physical-hardware testing requires explicit ownership or permission.

## Firmware and peripherals

NOVA treats firmware-provided memory maps and ACPI or PCI information as
untrusted input until validation and provenance requirements are implemented.
Do not assume that a peripheral, firmware table or device DMA request is safe.

## Reporting

Report suspected security defects through [SECURITY.md](SECURITY.md).
Do not publish exploitation details before a fix or mitigation is available.
