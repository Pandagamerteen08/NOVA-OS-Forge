# ISO Kernel Image Analysis

**Status:** Historical investigation (2026-12-15); packaging superseded by the 2026-12-17 stabilization. No kernel images were combined, removed or renamed.
**Date:** 2026-12-15; packaging note updated 2026-12-17.
**Baseline:** `fa12b844bcdda553900285c9b61815af9165beda`.
**Artifact examined (historical path, now migrated to `build/testing/`):**
`build/testing/nova-os-uefi-candidate.iso`, 21,137,408
bytes, SHA-256
`e579ee8a49656c909c547ba6f7f9f9140164e0b3d7285a0f27b4ac6bc07c38d8`.

> **Historical investigation note:** The baseline, sizes and hash above
> describe the 2026-12-15 investigation. The compile-time feature isolation
> rationale remains current, but the packaging changed on 2026-12-17: the
> production ISO contains one `NOVA OS` entry and one normal
> `/boot/limine/nova-kernel`, with the runtime-asset allowlist. The exception,
> page-fault, block and storage-probe diagnostic kernels are built as
> temporary single-entry images outside the repository and removed after each
> test. The 2026-12-17 clean candidate built from
> `606de54701898a11af4f5f0883afc753a04b5429` (migration baseline; later clean
> rebuilds are identified by the manifest beside the testing ISO) (10,110,976 bytes, SHA-256
> `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`,
> `source_dirty: false`) passed all seven sequential tests. Current candidate
> provenance is in [ISO-ARTIFACT-MANAGEMENT.md](ISO-ARTIFACT-MANAGEMENT.md),
> [ISO-CONTENTS.md](ISO-CONTENTS.md) and
> [EVIDENCE-INDEX.md](../reports/EVIDENCE-INDEX.md).

## Question

Can `nova-kernel-normal`, `nova-kernel-exception`,
`nova-kernel-page-fault` and `nova-kernel-block` be combined into one kernel
binary while preserving the normal, exception, page-fault and block test
capabilities?

## Historical ISO contents (2026-12-15)

At the 2026-12-15 baseline, the build staged four separately compiled kernels
under `boot/limine/`. The manifest recorded these sizes and source features:

| ISO path | Feature | Size (bytes) | Purpose |
| --- | --- | ---: | --- |
| `boot/limine/nova-kernel-normal` | none | 3,949,616 | Normal boot and the QEMU driver/DMA entries |
| `boot/limine/nova-kernel-exception` | `exception-test` | 3,969,216 | Controlled invalid-opcode and IST stack test |
| `boot/limine/nova-kernel-page-fault` | `page-fault-test` | 3,949,800 | Controlled page-fault, CR2 and error-code test |
| `boot/limine/nova-kernel-block` | `block-test` | 5,327,992 | Read-only ATA, GPT, partition and FAT mount test |

The four kernel images total 17,196,624 bytes. The other staged files are
`EFI/BOOT/BOOTX64.EFI` (405,504 bytes), `boot/limine-uefi-cd.bin` (3,145,728
bytes) and `boot/limine/limine.conf` (1,267 bytes). The generated ISO also
contains `boot.catalog`.

At that baseline there were **four Limine menu entries** and **six QEMU
tests**. The normal kernel was used by the `normal`, `driver` and `dma` tests;
driver and DMA add QEMU's `edu` device and are not separate kernel images. The
current production ISO has one `NOVA OS` entry and seven sequential tests.

## Evidence for the current separate-image design

1. **The test modes are compile-time Cargo features.**
   `kernel/Cargo.toml` defines `exception-test`, `page-fault-test` and
   `block-test`. `block-test` also enables the optional `nova-storage` and
   `nova-filesystem` dependencies. `kernel/src/main.rs` and the architecture
   and driver modules use `#[cfg(feature = "...")]` to include or exclude the
   test paths. There is no runtime mode switch.
2. **The boot configuration forbids merging the features.**
   `boot/limine/limine.conf` states: "Do not merge the test Cargo features into
   one kernel." Each menu entry names its own kernel path.
3. **The build enforces isolation between images.**
   `core/build.py` compiles each entry separately, rejects duplicate kernel
   hashes, and checks each binary for required and forbidden ASCII markers.
   The normal kernel must not contain `[ATA]`, `[GPT]`, `[PARTITION]`, `[FAT]`,
   the generic storage marker, the controlled exception marker, the controlled
   page-fault marker or the IST probe marker. The exception and page-fault
   kernels must not contain the block-test markers; the block kernel must not
   contain the exception or page-fault markers.
4. **The ISO validator requires four kernels and four paths.**
   `core/build.py` checks that the ISO contains every image named in
   `core/project.py`, that the extracted `limine.conf` has all four labels and
   paths, and that the staged file allowlist contains only the four kernels,
   the Limine files and the generated catalogue.
5. **The QEMU harness checks the loaded kernel path.**
   `core/test_boot.py` extracts `boot():/boot/limine/<name>` from the serial
   menu and requires the loaded name to match the entry selected by
   `BOOT_ENTRIES`. It also rejects block-test or test-build markers in the
   normal entry.
6. **The kernel has no command-line interface today.**
   The kernel requests Limine base revision, bootloader info, framebuffer,
   memory map, HHDM and RSDP. It does not request or parse a kernel command
   line. Limine 12 can pass `cmdline:` to `limine`-protocol entries and expose
   it through the kernel-file/executable command-line feature, but wiring that
   into NOVA would be new boot-protocol code.

## Options considered

### Option A: combine all four features into one binary

This is the simplest "one file" result, but it is not safe as a small build
change. The normal image would contain ATA, GPT, partition, FAT and
controlled-fault code and marker strings. The build's normal-kernel isolation
check would fail. The normal image would also grow and carry test-only attack
surface into ordinary boot. Runtime gating would reduce execution, but not
the compiled-in code, marker strings, dependency footprint or review burden.

### Option B: one binary with a runtime mode selected by Limine `cmdline`

Limine supports `cmdline:` for `limine` protocol entries. This is a viable
future design, but it needs all of the following together:

- a new Limine request and parser in `crates/boot-protocol` and the kernel;
- mode dispatch before any test-only code runs, with an explicit default and
  rejection of unknown modes;
- a new isolation rule: the build can no longer require test markers to be
  absent from the normal binary, so marker isolation must move to runtime
  checks and serial-log assertions;
- updated `BOOT_ENTRIES`, `limine.conf`, `core/build.py`, `core/test_boot.py`
  and the ISO allowlist;
- a full six-entry QEMU run (at the 2026-12-15 baseline) and a normal-entry check proving that no test-only
  code executes;
- a decision about whether shipping test code in the release kernel is
  acceptable. It is not recommended.

The size saving could be about 11 MB of uncompressed kernel bytes if one
all-features image replaces four, but that is an estimate. It has not been
measured, and it is not a reason to weaken isolation.

### Option C: keep separate development images and define a release image later

This preserves the current proven behavior. Development builds keep the four
diagnostic entries. A future release build can use one normal kernel and a
release-only Limine menu, without removing the development entries from the
development ISO.

## Recommendation

The owner subsequently approved the single-production-entry design on
2026-12-17: the production ISO packages only the normal kernel, while the four
diagnostic features remain compile-time isolated and are exercised through
temporary single-entry diagnostic images in the seven-test suite. The original
recommendation below is retained as historical rationale.

At the 2026-12-15 baseline, the recommendation was: **Keep the four separate kernel images for now.** Do not combine, remove,
rename or replace them. The current separation is enforced by compile-time
features, build-time marker checks, ISO validation and harness kernel-path
checks. At that time, all four capabilities were exercised by the six-entry
QEMU suite.

If the owner later wants a single image, treat it as a boot-architecture
change, not a cleanup. Start with a written design and a throwaway prototype
under Option B, then demonstrate on a clean build that all six then-defined
QEMU entries pass and that the normal entry executes no test-only code. Keep
the four-image development ISO until that evidence exists.

For eventual release media, use a separate release manifest that selects the
normal kernel only. Do not delete the diagnostic entries from the development
ISO to make it look cleaner.

## Limits and next step

This analysis is code and artifact inspection. No combined binary was built
and no new QEMU run was made for this document. The next decision is for the
owner: keep the four-image development layout as the supported design, or
approve a separate boot-protocol design task for a runtime-mode single image.

## References

- `boot/limine/limine.conf`
- `kernel/Cargo.toml`
- `kernel/src/main.rs`
- `core/project.py`
- `core/build.py`
- `core/test_boot.py`
- Limine 12 configuration reference:
  <https://github.com/Limine-Bootloader/Limine/blob/v12.x/CONFIG.md>

[Back to top](#iso-kernel-image-analysis)
