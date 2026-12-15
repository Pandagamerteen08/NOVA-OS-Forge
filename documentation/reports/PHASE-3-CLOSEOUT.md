# Phase 3 Close-Out Review

> **Historical record:** This is the Phase 3 close-out state on 2026-12-13. Its
> uncommitted/pending-CI wording describes that day, not current `main`. Later
> work was committed and CI-verified; see
> [KERNEL-V1-READINESS](KERNEL-V1-READINESS.md) for current state.

**Review date:** 2026-12-13
**Baseline:** `main` at `1f66edca1955eff066ac0203abc3d95a21fa1bbd`, plus the
uncommitted working tree for this assignment.
**Decision:** Phase 3 D3.1 through D3.6 is complete on local build and QEMU
evidence. GitHub CI confirmation of the repaired Windows boot harness is
pending because the working tree was not committed or pushed.

## Scope

The review checked the implementations and evidence, not only the
documentation:

- D3.1 ACPI RSDP, XSDT, FADT, MCFG, DSDT and MADT validation and bounds.
- D3.2 PCI Express ECAM window mapping, reservation checks and read bounds.
- D3.3 BAR decoding, controlled size probing, restore and resource claims.
- D3.4 driver matching, BAR ownership, MSI parsing, masking and cleanup.
- D3.5 DMA range validation, completion timeout and bus-master restore.
- D3.6 ATA IDENTIFY parsing, read bounds and ordinary-boot isolation.
- The six-test consolidated Windows QEMU harness and its failure path.

## Windows harness defect

The failed run `49122907456` at `1f66edc` logged
`QEMU monitor did not accept a connection on 127.0.0.1:53783`. The normal
kernel had booted, but menu selection could not be confirmed. A local TCP
probe connected in about 0.74 seconds, and occupying the port made QEMU exit
before boot. The exact CI timing cause is not fully proven, so it is recorded
as a monitor-startup race rather than a kernel defect.

The harness now uses `-monitor stdio`, waits for the target Limine label,
sends the menu keys through QEMU stdin, and verifies the loaded kernel path
from the serial log. A default boot cannot satisfy the test. This was a
test-harness failure, not an operating-system failure.

## Findings

- ACPI, ECAM, BAR, MSI, DMA and ATA code paths use checked arithmetic for
  request ranges, table walks and resource ends. No unchecked user-controlled
  addition was found in the reviewed paths.
- BAR sizing disables decode, saves the original value, probes, restores and
  verifies. A failed restore halts. Resource claims reject overlaps and
  overflow.
- MSI cleanup masks the vector and restores saved fields. A failed restore
  retains the handler and mapping instead of unmapping memory a device may
  still use.
- DMA completion has a bounded timeout. A timeout does not release the frame.
  Bus mastering is restored and read back.
- ATA IDENTIFY parsing validates the signature and capacity. Reads are checked
  against capacity, a 128-sector limit, zero length and overflow. The source
  contains no write command.
- Ordinary boot contains no ATA module or call. The harness checks for the
  absence of `[ATA]` and `[STORAGE]` output.
- No new functional defect was found in the reviewed Phase 3 paths.

## Corrections made

- The Windows boot harness replaced a preallocated TCP QEMU monitor with
  `-monitor stdio`. It now waits for the target Limine label, verifies the
  actual loaded kernel path from the serial log, and terminates the process
  tree safely. It does not accept a default-boot fallback as menu selection.
- Stale baseline, milestone, test-count, CI and artifact statements were
  corrected in `ROADMAP.md`, `PROJECT-STATUS.md`, `CHANGELOG.md`, `README.md`,
  the testing strategy, the engineering standards, the device-driver record
  and the storage architecture.
- The Phase 4 read-only block interface and its ATA integration were added;
  see [BLOCK-DEVICE.md](../storage/BLOCK-DEVICE.md).

## Validation

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 625 passed, 0 failed |
| `nova-storage` tests | 12 passed |
| `nova-drivers` tests | 60 passed |
| `nova-acpi` tests | 47 passed |
| Host Clippy, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova check` | Pass |
| `nova verify` | Pass |
| Language summary check | Pass |
| Python tooling compile check | Pass |
| Six-test consolidated QEMU suite | Pass |

The candidate ISO is 19,001,344 bytes with SHA-256
`623ce1493394b67a863f914050906de56a3be2a5f31c8e146a62ee1dfaa74f0c`.
The known-good ISO remains 18,962,432 bytes with SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
The candidate was not promoted.

QEMU recorded five PCI devices on the normal entry, three claimed resources,
256 ECAM buses with five matching devices, the `edu` driver and DMA checks, and
the block entry's 2048-sector generic read with an unchanged disposable image.

## Remaining limitations

- No physical-hardware validation. QEMU results are not hardware results.
- One `edu` device, one MSI route, one DMA buffer and no IOMMU isolation.
- One ATA primary master, LBA28, one sector per command and polling.
- No GPT, partition table, filesystem, write path, hotplug or recovery.
- The GitHub Actions run for the repaired harness is pending.
- The candidate remains unpromoted pending owner review.

## Conclusion

The Phase 3 exit criteria are supported by local implementation review, host
tests and QEMU evidence. Phase 3 is closed locally. Phase 4 item 1 is complete;
GPT parsing is the next separately reviewed milestone.

[Back to top](#phase-3-close-out-review)
