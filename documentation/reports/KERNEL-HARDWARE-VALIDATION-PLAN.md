# NOVA OS Physical-Hardware Validation Plan

**Status:** Preparation plan. No physical-hardware validation has been run.
**Date:** 2026-12-15.
**Scope:** Exact owner-assisted procedure for the open P1 to P12 tests in the
[hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md).

This plan does not change the readiness classification. QEMU/OVMF results are
not physical-hardware evidence. A test item passes only when the recorded
artifact, machine, firmware, serial log and observable result are complete.
Keep the known-good ISO unchanged at 18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
Do not promote a candidate as part of hardware testing.

## 1. Preconditions and owner approvals

Obtain these before touching a test machine:

1. A representative UEFI x86-64 machine that the owner permits for USB or
   optical boot, firmware setting changes and serial capture. Record that it is
   a disposable or explicitly approved test system.
2. Permission to write the NOVA ISO to a USB device or optical disc. Confirm
   the exact device path before writing; a wrong device destroys data.
3. A COM1 serial connection or firmware serial-over-LAN path that can capture
   the full boot at **38400 baud, 8 data bits, no parity, one stop bit
   (38400 8N1)**. The kernel initializes COM1 to that setting.
4. A PS/2 keyboard or an adapter that presents an i8042-compatible keyboard.
   A USB-only keyboard cannot satisfy P6 without a future USB/HID driver.
5. For P8 and P9, a disposable legacy IDE/ATA-compatible test disk or adapter
   and permission to overwrite it. AHCI-only systems are blocked for the
   current block-test kernel.
6. A review of the current reviewed commit and a clean candidate build. The
   final testing candidate must be built from a clean, identified commit, have
   a passing seven-test sequential QEMU suite, and have a passing GitHub Actions
   run with all six jobs successful before physical testing. Record
   `source_commit`, `source_dirty: false`, size and SHA-256 from
   `build/testing/nova-os-uefi-candidate.json` and the matching `.sha256`
   file. Do not copy hashes from old reports.

Stop and ask the owner before changing Secure Boot, TPM, storage-controller
mode, virtualization settings or firmware passwords; before writing any disk;
and before attempting any deliberate NMI, double-fault or machine-check test.
Those are owner-level and potentially destructive decisions.

## 2. Identify and verify the exact artifact

Run these commands in the repository root and record the exact output:

```sh
sha256sum build/testing/nova-os-uefi-candidate.iso
(cd build/testing && sha256sum -c nova-os-uefi-candidate.iso.sha256)
cat build/testing/nova-os-uefi-candidate.json
```

On Windows PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 build/testing/nova-os-uefi-candidate.iso
Get-Content build/testing/nova-os-uefi-candidate.iso.sha256
Get-Content build/testing/nova-os-uefi-candidate.json
```

Record all of these in the test ledger:

- ISO path and size in bytes.
- ISO SHA-256 and checksum-file match.
- Manifest `source_commit` and `source_dirty` (must be `false`).
- Git commit, CI run ID and seven-test QEMU result for that commit.
- Copy the ISO to a read-only test directory or record a second hash after
  copying to the USB/disc image. The tested media must match that hash.

Do not test an ISO whose manifest, checksum file, size and hash disagree. Do
not use the known-good ISO as a substitute; it is preserved for rollback.

## 3. Prepare boot media and serial capture

### USB or optical media

- Linux: identify the device with `lsblk`, confirm the model and size with the
  owner, unmount every partition, then write the ISO in raw mode. Example only:
  `sudo dd if=build/testing/nova-os-uefi-candidate.iso of=/dev/sdX bs=4M status=progress conv=fsync`.
  Replace `/dev/sdX` with the confirmed device and nothing else.
- Windows: use Rufus or equivalent in **DD image mode**, GPT/UEFI target, and
  verify the selected device with the owner. Do not use file-copy mode.
- Optical: burn the ISO as a bootable image and verify the media readback.
- Firmware virtual media over IPMI is acceptable only when it boots the real
  target machine and the real firmware/device path is exercised; record that
  method explicitly. It is not a QEMU result, but it is also not a test of a
  physical USB port or optical drive.

### Serial capture

Capture the entire session from power-on to the final halt or failure. Keep
raw logs outside tracked paths, then record each log name, size and SHA-256.

Linux example with a USB serial adapter:

```sh
stty -F /dev/ttyUSB0 38400 cs8 -cstopb -parenb raw
cat /dev/ttyUSB0 | tee physical-YYYYMMDD-runNN.log
```

Use the actual adapter path. On Windows, use PuTTY or Tera Term on the COM port
at 38400 8N1 with session logging enabled, or `mode COM1 BAUD=38400
PARITY=n DATA=8 STOP=1` before opening the logger. For IPMI serial-over-LAN,
start the vendor console with logging enabled and record the console type.

Before booting NOVA, confirm the serial path shows firmware output or a test
character. No serial output is a capture failure until the cable, port,
firmware console redirection and 38400 8N1 setting are checked.

### Firmware baseline

Record firmware vendor, version, date, boot mode (UEFI vs CSM), Secure Boot
state, TPM state, fast boot, virtualization/IOMMU setting, SATA mode and USB
legacy setting. Use these starting rules:

- UEFI boot only; disable CSM/legacy boot where the firmware allows it.
- Disable Secure Boot only with owner approval. The current ISO is not signed;
  a Secure Boot failure is a documented support boundary, not a kernel pass or
  an automatic instruction to weaken security.
- Disable fast boot and firmware boot logos if they interfere with serial or framebuffer capture; the production ISO auto-boots its single `NOVA OS` entry without a menu.
- Leave the storage controller in its normal mode unless the test explicitly
  needs legacy IDE/ATA for the block entry. Record the mode; AHCI-only systems
  are expected to block P8 and P9.
- Record whether VT-d/IOMMU or memory encryption is enabled. The current
  kernel has no IOMMU confinement; do not claim support for an enabled IOMMU
  configuration without evidence.
- Connect the serial cable before power-on and start logging before the first
  boot attempt.

## 4. Boot matrix and procedure

The production ISO has one Limine entry named `NOVA OS` (`default_entry: 1`,
`timeout: 0`) with kernel path `boot():/boot/limine/nova-kernel`. It auto-boots
without a menu. The exception, page-fault, block and storage-probe diagnostic
kernels are not in the production ISO; the automated harness builds temporary
single-entry images outside the repository for those tests. Physical
validation of the production entry covers P1, P2, P4, P5, P6, P7, P10, P11
and P12; P3/P8/P9 diagnostic paths are QEMU-tested and require a dedicated
diagnostic image and, for block tests, a disposable disk.

Confirm the Limine line showing the loaded kernel path
`boot():/boot/limine/nova-kernel` and record it. Do not assume the entry was
selected because the screen looked similar.

The `driver` and `dma` QEMU entries are device tests for QEMU's emulated `edu`
device, not separate Limine menu entries. On physical hardware, use the normal
entry and record that `edu` is absent or skipped; do not report QEMU driver/DMA
evidence as physical hardware evidence.

### P1. UEFI, Limine handoff and early boot

1. Boot the production ISO with serial capture running; Limine `timeout: 0`
   auto-boots the single `NOVA OS` entry without input.
2. Record firmware output, Limine version, loaded kernel path
   `boot():/boot/limine/nova-kernel` and the startup overlay/Terminal markers.
3. Confirm the serial log reaches `[BOOT] Kernel entry point reached.`,
   memory-map validation, HHDM self-translation, framebuffer translation,
   descriptor validation and the liveness line.
4. Record the memory-map entry count, usable memory, HHDM base, framebuffer
   physical address and ACPI RSDP revision if printed.
5. If firmware cannot boot the ISO or the single entry, record the exact
   firmware error and mark the item blocked/failed. Do not infer a kernel
   result from a failed bootloader handoff.

### P2. CPU features and paging mode

1. On the normal entry, copy the exact `[CPU] Vendor`, `[CPU] Features
   detected`, paging capability, physical address width and active paging
   lines.
2. Record whether the CPU exposes 4-level or 5-level paging and whether LA57
   is enabled. The kernel is expected to reject unsupported five-level user
   address-space assumptions; record an explicit rejection as a restriction
   result, not as a pass for a five-level user profile.
3. Record whether NX, PAT, FXSR/SSE support, PCID and INVPCID are reported.
   If `CR4.PCIDE` is active, full address-space invalidation requires INVPCID;
   a fail-closed refusal without INVPCID is expected.
4. Confirm the live checks for kernel entry, HHDM and framebuffer translation
   passed. If a required CPU feature is absent, record the exact failing
   feature and mark the machine unsupported until reviewed.

### P3. Descriptor tables and controlled exceptions

1. On the normal entry, record GDTR, IDTR, CS/DS/ES/SS, TR and TSS values from
   the descriptor-validation lines.
2. Boot the `exception` entry. Record the IST probe stack pointers and the
   real `UD2` report: vector 6, error code, CS, RIP and RFLAGS. Confirm the
   probes report the expected IST stack regions. The test ends in its fatal
   halt path; do not expect normal liveness after the controlled `UD2`.
3. Boot the `page_fault` entry. Record vector 14, error code, CR2, RIP and
   RFLAGS for the controlled address. Confirm the error decode matches the
   kernel's report.
4. Do not deliberately inject NMI, double-fault or machine-check on an
   ordinary machine. If the owner approves a controlled test mode, record the
   exact injection method and result separately. Until then, P3 does not claim
   NMI, double-fault or machine-check delivery verification.

### P4. Memory map, frame allocator, MMIO and heap

1. Record the memory-map region count, usable-memory total, managed frames,
   available frames and the allocation/release self-test result.
2. Record the page-table store, mapping clone, CR3 switch and TLB self-test
   lines. Confirm the heap mapping, guard-page and heap self-test lines.
3. Confirm the APIC MMIO window reports supervisor-only and uncacheable
   mapping, and that no managed frame overlaps firmware-reserved, ACPI,
   ACPI-NVS, framebuffer or kernel regions.
4. If the memory map exceeds kernel capacity limits (more than 64 usable
   regions or more usable physical memory than the 64 GiB frame bitmap covers),
   record the explicit initialization failure. That is a known capacity
   boundary, not an unexplained hang.

### P5. Interrupt controllers and timer

1. Record local APIC ID/version, I/O APIC version and redirection-entry count,
   MADT override information and timer/PIT calibration values.
2. Confirm IRQ0 and IRQ1 routing, registered vectors, and the controlled
   interrupt test counts (timer, PIT, spurious, unhandled).
3. Verify the 8259 PIC is masked and watch for spurious or unhandled interrupts
   during an idle soak of at least five minutes.
4. Record any machine with active-low/level-triggered override flags or a
   local APIC ID above 255 as a documented QEMU-profile restriction or
   failure, not a pass. The current encoder uses fixed-delivery,
   physical-destination, edge-triggered, active-high entries and the low eight
   local-APIC-ID bits.

### P6. Physical PS/2 keyboard

1. On the normal entry, watch for `[INPUT] PS/2 keyboard ready.` and provide
   input within the first-byte window (about two seconds; total self-test
   window about five seconds from start).
2. Press the physical sequence `a`, then `b`, then hold `Shift` and press `x`.
   Record the serial `[INPUT] Key event:` lines and counts.
3. Expected evidence: eight ordered events for A, B, Shift and X make/break,
   `IRQ count: 8`, `Scancode bytes: 8`, `Unsupported bytes: 0`, `Queue
   overflows: 0`, modifiers released and `PS/2 keyboard test passed.`
4. If no input is captured, the kernel prints a clean skip marker after the
   window. A skipped test is **NOT RUN** for P6. If the machine has only USB
   HID input, record P6 as blocked by the current PS/2-only input boundary.

### P7. Pointer and other input boundaries

1. Record whether an i8042 auxiliary port or USB HID pointer exists. USB HID is
   not implemented; a USB-only pointer is a documented platform limitation.
2. The kernel now supports a PS/2 mouse on i8042 IRQ12 with movement, buttons
   and IntelliMouse wheel (QEMU/OVMF-tested, physical **NOT RUN**). Verify
   physical movement, buttons, wheel, missing-mouse keyboard-only boot and
   keyboard coexistence. Verify that auxiliary bytes do not corrupt keyboard
   events. Do not count the QEMU pass as physical validation.
3. Record the lack of hotplug/disconnect re-probe and USB HID as limitations;
   do not mark them as passed.

### P8. Physical ATA PIO read-only storage

1. Confirm the firmware exposes the disposable disk on the legacy primary ATA
   channel. AHCI-only or USB-only storage cannot satisfy P8 with this build.
2. Record disk model, firmware, interface, capacity, sector size and the
   image SHA-256 before boot. Use a disk the owner has approved for overwrite.
3. Boot the `block` entry and capture the complete serial log. Confirm
   IDENTIFY, capacity, first/middle/last sector checksums, out-of-range and
   invalid-request rejection, and `[ATA] Read-only test complete; no write
   command issued.`
4. Record any timeout, bus hang, BIOS translation, drive-select failure or
   controller quirk. Verify the media image is byte-for-byte unchanged after
   the run. If there is no legacy ATA-compatible path, mark P8 blocked.

The QEMU harness builds its 40 MiB disposable GPT fixture internally and
deletes it. There is no supported standalone fixture-export command yet.
Therefore P8/P9 preparation with the exact FAT fixture must be treated as an
owner/tooling prerequisite: either add a reviewed export path or record a
separately prepared disposable media image with its full geometry and hash.
Do not silently reuse the QEMU temporary file path or test an empty disk.

### P9. GPT, partitions and FAT media

1. Use the approved disposable GPT disk with `NOVA-DATA`, FAT12, FAT16 and
   FAT32 partitions and known fixture contents. Record the pre-test image hash
   and confirm write protection or explicit owner permission to overwrite.
2. Boot the `block` entry. Record protective MBR, primary and backup GPT
   headers, partition names/geometry, partition-view results, FAT12/FAT16/
   FAT32 validation, tables/chains, directories/long names, files and paths.
3. Confirm the mount results for `SMALL.BIN`, the empty long-name file,
   interleaved `DEEP.BIN`, `INNER.TXT`, six expected mount failures, the
   eight-handle table-full rejection, stale-handle rejection and zero live
   handles at end.
4. Run a second disposable image with one deliberate corruption (such as a
   bad backup GPT header or broken chain). Record the typed rejection; the
   kernel does not repair or write media.
5. Confirm the media hash is unchanged after both runs. Large disks above
   2 TB, non-512-byte logical sectors and MBR-only layouts remain untested or
   out of scope for this kernel version.

### P10. Framebuffer and display output

1. Record the firmware framebuffer physical address, resolution, pitch and
   bits per pixel for each available output (internal panel and external port
   where applicable).
2. Photograph or capture the boot screen. Record whether the NOVA boot screen
   is readable and whether the liveness marker appears in serial.
3. If firmware provides no linear framebuffer or only an unsupported format,
   record the exact `[GRAPHICS]` error and mark P10 failed/blocked. Do not claim
   GPU acceleration, modesetting or compositor support.

### P11. Halt, reset and power behavior

1. Leave the normal entry at `[BOOT] CPU entering halt state.` for at least five
   minutes and watch for unexpected resets, interrupt storms or watchdog
   reboots.
2. Record the final serial lines and whether a manual power cycle is needed.
   Do not claim ACPI shutdown or reboot support; the current path is a
   controlled halt.
3. Record any firmware watchdog, wake timer or reset behavior that interrupts
   the soak.

### P12. Stress and soak

1. Run at least 50 consecutive normal boots from the same recorded ISO on the
   primary physical machine, unless firmware or owner constraints require a
   smaller count; record the exact count and reason.
2. For every run record: boot result, minimum of six timer preemptions,
   process exit codes, kernel-root restoration, frame-reclamation result,
   keyboard result (or explicit skip), logging markers, free-frame counts,
   spurious/unhandled interrupt counts and any failure stage.
3. Run one deliberate keyboard burst and record whether the bounded queue
   reports overflow. A bounded-queue drop is a documented policy result if
   reported explicitly; an unlogged hang is a failure.
4. Record the maximum and minimum preemption counts and preserve every failing
   serial log. A soak does not replace the targeted tests above.

## 5. Evidence record template

Copy this header into a report for each machine and boot run. Keep raw logs
outside tracked paths and include their names, sizes and SHA-256 hashes.

| Field | Value |
| --- | --- |
| Test ID and date/time | `HW-YYYYMMDD-NN`, local time and UTC offset |
| Tester and owner approval | Name, role and recorded approval reference |
| Machine | Vendor, model, board revision, serial/label |
| CPU | Vendor, family/model/stepping, logical CPUs, feature notes |
| Firmware | Vendor, version, date, UEFI/CSM, Secure Boot, TPM, fast boot |
| Firmware settings changed | Setting, old value, new value, approval |
| Memory | Installed size/channels and Limine usable total |
| Storage under test | Model, interface, firmware, capacity, mode (IDE/AHCI) |
| Input | PS/2 keyboard/controller and connector path |
| Display | Connector, monitor, resolution, GPU/firmware path |
| ISO path, size, SHA-256 | Exact candidate values and checksum match |
| Manifest source commit | `source_commit`, `source_dirty: false`, CI run |
| Boot media | USB device/optical/IPMI, write method and readback hash |
| Boot entry and loaded path | Menu label and Limine kernel path |
| Serial capture | Device/IPMI path, 38400 8N1, log filename, log SHA-256 |
| Result | PASS, FAIL, BLOCKED or NOT RUN, with exact failing stage |
| Evidence summary | Marker lines, counts, photos, before/after media hashes |

Per-test result table:

| Item | Result | Evidence location | Notes or failing stage |
| --- | --- | --- | --- |
| P1 UEFI/Limine/early boot | NOT RUN | | |
| P2 CPU/paging | NOT RUN | | |
| P3 descriptors/exceptions | NOT RUN | | |
| P4 memory/frames/heap | NOT RUN | | |
| P5 APIC/timer/IRQ | NOT RUN | | |
| P6 PS/2 keyboard | NOT RUN | | |
| P7 pointer/input boundary | NOT RUN | | |
| P8 ATA PIO | NOT RUN | | |
| P9 GPT/FAT media | NOT RUN | | |
| P10 framebuffer | NOT RUN | | |
| P11 halt/power | NOT RUN | | |
| P12 stress/soak | NOT RUN | | |

Use **PASS** only for a completed test with the required hardware, artifact
and log evidence. Use **FAIL** when the kernel or test behaved incorrectly.
Use **BLOCKED** when firmware, hardware capability, missing media, Secure Boot
or an unsupported controller prevents the test. Use **NOT RUN** when the test
was not attempted. Never turn a QEMU result into a physical PASS.

## 6. Failure triage and unsupported-hardware diagnostics

Record the last serial line and the stage name before diagnosing:

| Symptom | First checks | Classification |
| --- | --- | --- |
| No serial output | Cable, COM1 port, 38400 8N1, UEFI console redirection, power | Capture/firmware issue until verified |
| Firmware rejects the ISO | UEFI/CSM mode, Secure Boot, USB write mode, media integrity | Firmware/media blocked; recheck hash |
| Limine fails to auto-boot the single `NOVA OS` entry | Fast boot/logo, firmware media, `timeout: 0` config, serial setting | Bootloader/firmware issue |
| `[CPU] Long mode is required` | Firmware bitness/CPU mode | Unsupported platform |
| LA57 rejection or `CR4.PCIDE` without INVPCID refusal | CPUID/CR4 values, paging mode | Documented fail-closed boundary |
| Missing PAT, FXSR/SSE or required paging feature | Exact feature line | Unsupported CPU or feature-policy review |
| Memory-map or HHDM validation failure | Firmware map, region count, address width | Firmware/platform failure; preserve log |
| Frame bitmap capacity failure | Usable memory/regions against 64 GiB/64-region limits | Known capacity limit |
| APIC/timeout failure | MADT, local APIC ID, overrides, interrupt mode | Platform restriction or kernel defect; preserve log |
| PS/2 timeout or skip | i8042 presence, USB-only keyboard, key timing | NOT RUN if skipped; FAIL if wrong sequence |
| ATA probe/read failure | Legacy IDE channel, AHCI mode, drive select, media | BLOCKED for AHCI-only; FAIL for wrong data |
| FAT/GPT corruption rejection | Fixture hash, geometry, expected corruption | PASS only if rejection matches the intended test |
| Framebuffer error | Firmware linear framebuffer/format | Unsupported/failed platform |
| Unexpected reset/interrupt storm | Watchdog, firmware reset, IRQ registry counts | Kernel/platform defect; preserve log |

Do not change kernel expectations to make a failing physical result pass. Send
any defect back through code review, host tests, QEMU, CI and a new clean
candidate build. Never edit the known-good ISO or promote a candidate during
triage.

## 7. Owner participation and completion criteria

The owner must participate in these points:

1. Approve the machine, firmware changes, USB/disc write target and disposable
   ATA disk. Physical media handling is not an unattended agent action.
2. Provide the serial adapter or IPMI console and confirm the capture path.
3. Decide whether Secure Boot signing, keyboard/USB-HID support, AHCI support,
   an IOMMU policy or a physical-machine procurement is required before the
   next milestone.
4. Review failed or unsupported-hardware findings before any architecture
   change.
5. Approve any promotion separately after all software, QEMU, CI and physical
   evidence is complete.

Physical validation is complete for a declared scope only when the owner has
approved the test machine list, every required P1 to P12 result is recorded
with its artifact and log hash, and no critical or high kernel findings remain.
Until then, keep the status **Physical-hardware validation outstanding** and do
not claim physical-hardware support, release readiness or general-purpose OS
completion.

## References

- [Physical-hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
- [Kernel v1 readiness report](KERNEL-V1-READINESS.md)
- [ISO contents](../development/ISO-CONTENTS.md)
- [ISO artifact management](../development/ISO-ARTIFACT-MANAGEMENT.md)
- [Boot markers](../../core/boot_markers.json)

[Back to top](#nova-os-physical-hardware-validation-plan)
