# Storage Capacity Reporting Specification

## Purpose

Provide accurate, understandable capacity information without mixing decimal
and binary units.

## Source value

Use an unsigned 64-bit or wider byte count obtained from the device or storage
stack. Do not use floating-point values as the canonical capacity.

## Required labels

- `Device capacity`: bytes reported by the device or controller.
- `Decimal capacity`: formatted using TB, GB, MB, or kB, base 1000.
- `Binary equivalent`: formatted using TiB, GiB, MiB, or KiB, base 1024.
- `Partition capacity`: bytes assigned to the selected partition.
- `Filesystem capacity`: bytes recognized by the filesystem.
- `Available space`: bytes available for new user data under filesystem rules.

## Four-terabyte example

For exactly 4,000,000,000,000 bytes:

- Decimal: 4.00 TB.
- Binary: approximately 3.64 TiB.

The display must not relabel 3.64 TiB as 4.00 TiB. It may show both values
together so the user understands why different operating systems report
different-looking numbers.

## Rounding

Keep the original byte count for calculations. Round only for display. Do not
calculate free space by subtracting rounded display values.

## Overhead

Show filesystem and partition overhead separately when the implementation can
measure it. If it cannot measure a category reliably, label it unknown or
estimated rather than inventing a number.

## Testing

Include unit tests for decimal/binary conversion, rounding boundaries, zero,
large values, and overflow protection.
