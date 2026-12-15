# NOVA OS Project Line Counts

This report is generated from the Git-tracked files. Do not edit it by
hand. Run:

```text
python core/cli.py line-counts
```

Use `python core/cli.py line-counts --check` to fail when the committed
report is stale.

- **Inventory:** Git-tracked files from `git ls-files`
- **Counting mode:** physical lines after CRLF and CR normalization

No source commit or working-tree dirty flag is embedded. A commit cannot
contain the hash of the commit that adds it without changing that hash,
so those fields would describe an older state. The report is generated
from the current tracked files and `--check` verifies the complete
measured content, independent of the current commit or tree status.

## Totals

| Metric                                      |  Value |
| ------------------------------------------- | -----: |
| Total tracked text files (included)         |    752 |
| Total physical lines                        | 97,715 |
| Total source-code lines                     | 70,877 |
| Total configuration and build-tooling lines |  1,300 |
| Total documentation lines                   | 19,860 |
| Total third-party text lines                |  5,678 |
| Total other tracked text lines              |      0 |
| Tracked binary files excluded               |     13 |
| Placeholder files included (0 lines)        |    445 |

## Categories

| Category                                         | Files |  Lines |
| ------------------------------------------------ | ----: | -----: |
| Kernel source                                    |    45 | 21,139 |
| Shared Rust crates                               |    91 | 40,881 |
| Host-side development and build tools            |    42 |  8,857 |
| Build configuration and repository configuration |    25 |  1,300 |
| Third-party and vendored material                |    11 |  5,678 |
| Documentation                                    |    93 | 19,860 |
| Other tracked text files                         |   445 |      0 |
| **All included text files**                      |   752 | 97,715 |

## Per-extension totals

| Extension      | Files |  Lines |
| -------------- | ----: | -----: |
| `.c`           |     1 |  2,096 |
| `.cff`         |     1 |     16 |
| `.conf`        |     1 |     41 |
| `.h`           |     1 |  1,652 |
| `.json`        |     4 |  1,080 |
| `.jsonc`       |     1 |      8 |
| `.ld`          |     1 |    110 |
| `.lock`        |     1 |    123 |
| `.md`          |    95 | 21,196 |
| `.ps1`         |    11 |  1,208 |
| `.py`          |    15 |  6,657 |
| `.rs`          |   112 | 61,609 |
| `.sh`          |    15 |    171 |
| `.svg`         |     8 |     87 |
| `.toml`        |    27 |    356 |
| `.txt`         |     3 |    472 |
| `.yml`         |     2 |    225 |
| `no extension` |   453 |    608 |

## Binary files excluded

| Path                                              |     Bytes |
| ------------------------------------------------- | --------: |
| `tools/limine/BOOTAA64.EFI`                       |   348,160 |
| `tools/limine/BOOTIA32.EFI`                       |   417,792 |
| `tools/limine/BOOTLOONGARCH64.EFI`                |   380,928 |
| `tools/limine/BOOTRISCV64.EFI`                    |   315,392 |
| `tools/limine/BOOTX64.EFI`                        |   405,504 |
| `tools/limine/limine-bios-cd.bin`                 |    28,672 |
| `tools/limine/limine-bios-pxe.bin`                |    25,989 |
| `tools/limine/limine-bios.sys`                    |   355,628 |
| `tools/limine/limine-tool-windows-x86/limine.exe` |    97,792 |
| `tools/limine/limine-uefi-cd.bin`                 | 3,145,728 |
| `tools/ovmf/x64/code.fd`                          | 3,653,632 |
| `tools/ovmf/x64/shell.efi`                        |   905,216 |
| `tools/ovmf/x64/vars.fd`                          |   540,672 |

## Placeholder files

There are 445 tracked `.gitkeep` placeholder files. They are empty text files,
counted as zero-line entries in the `Other tracked text files` category.

## Counting methodology

- The inventory is `git ls-files`; ignored and untracked files are
  not counted.
- CRLF and lone CR are normalized to LF before counting.
- Physical lines include blank lines.
- A final line without a trailing newline counts as one line.
- Source-code lines are kernel source, shared crates and host-side
  tools. Configuration, documentation, third-party and other text
  are reported separately.
- An empty text file counts as zero lines.
- Binary files are detected by a NUL byte or a high ratio of
  non-text control bytes. They are listed above and excluded from
  line totals.
- `.gitkeep` placeholders are tracked empty text files and are
  included with zero lines in the other-text category.
- This generated report includes itself. Its own line count is found
  by a fixed-point rendering loop.

## Git attributes and tracked files

Git attributes are not used as an exclusion filter. A tracked file
is excluded only by the binary-file rule above; `.gitkeep`
placeholders and this report are included. Files marked
`linguist-detectable=false` are still counted
when their content is text; for example, vendored Limine source
remains visible in the third-party total. This report measures the
repository, not GitHub's language bar.

## Individual file inventory

| Category                                         | Path                                                                  | Lines | Extension      |
| ------------------------------------------------ | --------------------------------------------------------------------- | ----: | -------------- |
| Kernel source                                    | `kernel/Cargo.toml`                                                   |    50 | `.toml`        |
| Kernel source                                    | `kernel/linker.ld`                                                    |   110 | `.ld`          |
| Kernel source                                    | `kernel/src/arch/mod.rs`                                              |     3 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/acpi.rs`                                      |   943 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/apic.rs`                                      |   275 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/context.rs`                                   |   119 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/cpuid.rs`                                     |   134 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/ecam.rs`                                      |   610 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/fpu.rs`                                       |   244 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/gdt.rs`                                       |   242 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/idt.rs`                                       | 1,125 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/interrupts.rs`                                |   974 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/loader.rs`                                    |   200 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/mod.rs`                                       |    20 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/apic_mmio.rs`                          |   179 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/capabilities.rs`                       |   220 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/clone.rs`                              |   240 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/layout.rs`                             |   300 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/mod.rs`                                |    22 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/reader.rs`                             |   315 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/store.rs`                              |   607 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/switch.rs`                             |   825 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/tlb.rs`                                |   302 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/paging/translate.rs`                          |   358 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/pat.rs`                                       |   140 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/pci.rs`                                       |   107 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/process.rs`                                   |   984 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/syscall.rs`                                   |   357 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/tss.rs`                                       |   169 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/user.rs`                                      |   162 | `.rs`          |
| Kernel source                                    | `kernel/src/arch/x86_64/validation.rs`                                |   435 | `.rs`          |
| Kernel source                                    | `kernel/src/drivers/ata.rs`                                           | 2,344 | `.rs`          |
| Kernel source                                    | `kernel/src/drivers/edu.rs`                                           |   793 | `.rs`          |
| Kernel source                                    | `kernel/src/drivers/keyboard.rs`                                      |   622 | `.rs`          |
| Kernel source                                    | `kernel/src/drivers/mod.rs`                                           |     7 | `.rs`          |
| Kernel source                                    | `kernel/src/drivers/pci.rs`                                           |    10 | `.rs`          |
| Kernel source                                    | `kernel/src/heap.rs`                                                  |   260 | `.rs`          |
| Kernel source                                    | `kernel/src/lib.rs`                                                   |    18 | `.rs`          |
| Kernel source                                    | `kernel/src/logging.rs`                                               |    76 | `.rs`          |
| Kernel source                                    | `kernel/src/main.rs`                                                  | 1,485 | `.rs`          |
| Kernel source                                    | `kernel/src/process.rs`                                               |   309 | `.rs`          |
| Kernel source                                    | `kernel/src/sched.rs`                                                 | 2,068 | `.rs`          |
| Kernel source                                    | `kernel/src/serial.rs`                                                |   120 | `.rs`          |
| Kernel source                                    | `kernel/src/user_images.rs`                                           |   843 | `.rs`          |
| Kernel source                                    | `kernel/src/user_sched.rs`                                            | 1,413 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/Cargo.toml`                                              |    11 | `.toml`        |
| Shared Rust crates                               | `crates/acpi/src/dsdt.rs`                                             |    83 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/fadt.rs`                                             |   111 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/lib.rs`                                              |    94 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/madt.rs`                                             |   355 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/mcfg.rs`                                             |   283 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/rsdp.rs`                                             |   102 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/sdt.rs`                                              |   138 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/table.rs`                                            |   121 | `.rs`          |
| Shared Rust crates                               | `crates/acpi/src/tests.rs`                                            |   681 | `.rs`          |
| Shared Rust crates                               | `crates/apic/Cargo.toml`                                              |    11 | `.toml`        |
| Shared Rust crates                               | `crates/apic/src/lib.rs`                                              |   517 | `.rs`          |
| Shared Rust crates                               | `crates/audio/Cargo.toml`                                             |    11 | `.toml`        |
| Shared Rust crates                               | `crates/audio/src/lib.rs`                                             |     4 | `.rs`          |
| Shared Rust crates                               | `crates/boot-protocol/Cargo.toml`                                     |    11 | `.toml`        |
| Shared Rust crates                               | `crates/boot-protocol/src/lib.rs`                                     |   347 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/Cargo.toml`                                               |    11 | `.toml`        |
| Shared Rust crates                               | `crates/cpu/src/cpuid.rs`                                             |   354 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/descriptor.rs`                                        |   251 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/fpu.rs`                                               |   252 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/lib.rs`                                               |    15 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/page_fault.rs`                                        |   128 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/pat.rs`                                               |   187 | `.rs`          |
| Shared Rust crates                               | `crates/cpu/src/stack.rs`                                             |    50 | `.rs`          |
| Shared Rust crates                               | `crates/device-manager/Cargo.toml`                                    |    11 | `.toml`        |
| Shared Rust crates                               | `crates/device-manager/src/lib.rs`                                    |     4 | `.rs`          |
| Shared Rust crates                               | `crates/drivers/Cargo.toml`                                           |    11 | `.toml`        |
| Shared Rust crates                               | `crates/drivers/src/ata.rs`                                           |   248 | `.rs`          |
| Shared Rust crates                               | `crates/drivers/src/dma.rs`                                           |   308 | `.rs`          |
| Shared Rust crates                               | `crates/drivers/src/framework.rs`                                     |   246 | `.rs`          |
| Shared Rust crates                               | `crates/drivers/src/lib.rs`                                           |    17 | `.rs`          |
| Shared Rust crates                               | `crates/drivers/src/pci.rs`                                           | 1,794 | `.rs`          |
| Shared Rust crates                               | `crates/elf/Cargo.toml`                                               |    11 | `.toml`        |
| Shared Rust crates                               | `crates/elf/src/lib.rs`                                               | 1,286 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/Cargo.toml`                                        |    14 | `.toml`        |
| Shared Rust crates                               | `crates/filesystem/src/fat.rs`                                        |   873 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/fat/directory.rs`                              | 1,561 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/fat/file.rs`                                   |   402 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/fat/mount.rs`                                  |   371 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/fat/path.rs`                                   |   686 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/fat/tests.rs`                                  | 4,655 | `.rs`          |
| Shared Rust crates                               | `crates/filesystem/src/lib.rs`                                        |    18 | `.rs`          |
| Shared Rust crates                               | `crates/graphics/Cargo.toml`                                          |    14 | `.toml`        |
| Shared Rust crates                               | `crates/graphics/src/lib.rs`                                          | 1,124 | `.rs`          |
| Shared Rust crates                               | `crates/graphics/src/tests.rs`                                        | 1,402 | `.rs`          |
| Shared Rust crates                               | `crates/hal/Cargo.toml`                                               |    11 | `.toml`        |
| Shared Rust crates                               | `crates/hal/src/lib.rs`                                               |     4 | `.rs`          |
| Shared Rust crates                               | `crates/input/Cargo.toml`                                             |    11 | `.toml`        |
| Shared Rust crates                               | `crates/input/src/lib.rs`                                             | 1,208 | `.rs`          |
| Shared Rust crates                               | `crates/irq/Cargo.toml`                                               |    11 | `.toml`        |
| Shared Rust crates                               | `crates/irq/src/lib.rs`                                               |   364 | `.rs`          |
| Shared Rust crates                               | `crates/logging/Cargo.toml`                                           |    11 | `.toml`        |
| Shared Rust crates                               | `crates/logging/src/lib.rs`                                           |   593 | `.rs`          |
| Shared Rust crates                               | `crates/memory/Cargo.toml`                                            |    14 | `.toml`        |
| Shared Rust crates                               | `crates/memory/src/address.rs`                                        |   243 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/failure_tests.rs`                                  |   692 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/frame.rs`                                          |   845 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/heap.rs`                                           |   402 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/lib.rs`                                            |   430 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/page.rs`                                           |    54 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/capabilities.rs`                            |   668 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/entry.rs`                                   | 1,341 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/flags.rs`                                   |   312 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/layout.rs`                                  |   470 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/levels.rs`                                  |   155 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/mod.rs`                                     |    20 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/ownership.rs`                               |   193 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/reader.rs`                                  |   274 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/table.rs`                                   | 2,284 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/tlb.rs`                                     |   150 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/paging/walker.rs`                                  |   903 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/range.rs`                                          |   201 | `.rs`          |
| Shared Rust crates                               | `crates/memory/src/tests.rs`                                          |   670 | `.rs`          |
| Shared Rust crates                               | `crates/networking/Cargo.toml`                                        |    11 | `.toml`        |
| Shared Rust crates                               | `crates/networking/src/lib.rs`                                        |     4 | `.rs`          |
| Shared Rust crates                               | `crates/process/Cargo.toml`                                           |    11 | `.toml`        |
| Shared Rust crates                               | `crates/process/src/lib.rs`                                           |   634 | `.rs`          |
| Shared Rust crates                               | `crates/sched/Cargo.toml`                                             |    11 | `.toml`        |
| Shared Rust crates                               | `crates/sched/src/lib.rs`                                             |   665 | `.rs`          |
| Shared Rust crates                               | `crates/security/Cargo.toml`                                          |    11 | `.toml`        |
| Shared Rust crates                               | `crates/security/src/lib.rs`                                          |     4 | `.rs`          |
| Shared Rust crates                               | `crates/storage/Cargo.toml`                                           |    11 | `.toml`        |
| Shared Rust crates                               | `crates/storage/src/fat.rs`                                           | 2,882 | `.rs`          |
| Shared Rust crates                               | `crates/storage/src/gpt.rs`                                           | 2,613 | `.rs`          |
| Shared Rust crates                               | `crates/storage/src/lib.rs`                                           |   638 | `.rs`          |
| Shared Rust crates                               | `crates/storage/src/partition.rs`                                     |   632 | `.rs`          |
| Shared Rust crates                               | `crates/storage/src/range.rs`                                         |   545 | `.rs`          |
| Shared Rust crates                               | `crates/syscall/Cargo.toml`                                           |    11 | `.toml`        |
| Shared Rust crates                               | `crates/syscall/src/lib.rs`                                           |   229 | `.rs`          |
| Shared Rust crates                               | `crates/time/Cargo.toml`                                              |    11 | `.toml`        |
| Shared Rust crates                               | `crates/time/src/lib.rs`                                              |   240 | `.rs`          |
| Host-side development and build tools            | `core/boot_markers.json`                                              |   821 | `.json`        |
| Host-side development and build tools            | `core/build.py`                                                       |   944 | `.py`          |
| Host-side development and build tools            | `core/check.py`                                                       |    35 | `.py`          |
| Host-side development and build tools            | `core/clean.py`                                                       |   128 | `.py`          |
| Host-side development and build tools            | `core/cli.py`                                                         |   106 | `.py`          |
| Host-side development and build tools            | `core/environment.py`                                                 |   249 | `.py`          |
| Host-side development and build tools            | `core/format.py`                                                      |    48 | `.py`          |
| Host-side development and build tools            | `core/languages.py`                                                   |   911 | `.py`          |
| Host-side development and build tools            | `core/line_counts.py`                                                 |   563 | `.py`          |
| Host-side development and build tools            | `core/project.py`                                                     |   304 | `.py`          |
| Host-side development and build tools            | `core/report_toolchains.py`                                           |   123 | `.py`          |
| Host-side development and build tools            | `core/test.py`                                                        |    34 | `.py`          |
| Host-side development and build tools            | `core/test_boot.py`                                                   | 2,506 | `.py`          |
| Host-side development and build tools            | `core/test_line_counts.py`                                            |   253 | `.py`          |
| Host-side development and build tools            | `core/verify.py`                                                      |   353 | `.py`          |
| Host-side development and build tools            | `core/vm.py`                                                          |   100 | `.py`          |
| Host-side development and build tools            | `scripts/unix/boot-test.sh`                                           |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/build.sh`                                               |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/check-all.sh`                                           |     8 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/check.sh`                                               |     9 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/clean.sh`                                               |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/env.sh`                                                 |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/format.sh`                                              |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/languages.sh`                                           |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/nova.sh`                                                |    35 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/promote.sh`                                             |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/report.sh`                                              |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/run-host-checks.sh`                                     |    42 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/test.sh`                                                |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/verify.sh`                                              |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/unix/vm.sh`                                                  |     7 | `.sh`          |
| Host-side development and build tools            | `scripts/windows/Build-NOVA.ps1`                                      |    24 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Check-Environment.ps1`                               |   245 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Check-Workspace.ps1`                                 |    44 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Clean.ps1`                                           |   134 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Format.ps1`                                          |    45 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Report-Toolchains.ps1`                               |   238 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Run-NOVA-VM.ps1`                                     |   134 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Test-NOVA.ps1`                                       |    65 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Test.ps1`                                            |    37 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/Verify-Project.ps1`                                  |   189 | `.ps1`         |
| Host-side development and build tools            | `scripts/windows/nova.ps1`                                            |    53 | `.ps1`         |
| Build configuration and repository configuration | `.cargo/config.toml`                                                  |     7 | `.toml`        |
| Build configuration and repository configuration | `.editorconfig`                                                       |    21 | `no extension` |
| Build configuration and repository configuration | `.gitattributes`                                                      |   216 | `no extension` |
| Build configuration and repository configuration | `.github/CODEOWNERS`                                                  |    13 | `no extension` |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/architecture_proposal.md`                     |    27 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/bug_report.md`                                |    46 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/config.yml`                                   |    11 | `.yml`         |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/documentation.md`                             |    24 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/feature_request.md`                           |    29 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/hardware_report.md`                           |    36 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/idea_or_question.md`                          |    17 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/performance_problem.md`                       |    40 | `.md`          |
| Build configuration and repository configuration | `.github/ISSUE_TEMPLATE/tooling_problem.md`                           |    34 | `.md`          |
| Build configuration and repository configuration | `.github/pull_request_template.md`                                    |    33 | `.md`          |
| Build configuration and repository configuration | `.github/workflows/rust-check.yml`                                    |   214 | `.yml`         |
| Build configuration and repository configuration | `.gitignore`                                                          |    53 | `no extension` |
| Build configuration and repository configuration | `.markdownlint-cli2.jsonc`                                            |     8 | `.jsonc`       |
| Build configuration and repository configuration | `.vscode/extensions.json`                                             |    21 | `.json`        |
| Build configuration and repository configuration | `.vscode/settings.json`                                               |    15 | `.json`        |
| Build configuration and repository configuration | `.vscode/tasks.json`                                                  |   223 | `.json`        |
| Build configuration and repository configuration | `Cargo.lock`                                                          |   123 | `.lock`        |
| Build configuration and repository configuration | `Cargo.toml`                                                          |    40 | `.toml`        |
| Build configuration and repository configuration | `boot/limine/limine.conf`                                             |    41 | `.conf`        |
| Build configuration and repository configuration | `rust-toolchain.toml`                                                 |     5 | `.toml`        |
| Build configuration and repository configuration | `rustfmt.toml`                                                        |     3 | `.toml`        |
| Third-party and vendored material                | `licenses/CC-BY-4.0.txt`                                              |   156 | `.txt`         |
| Third-party and vendored material                | `licenses/EDK-II-BSD-2-Clause-Patent.txt`                             |    51 | `.txt`         |
| Third-party and vendored material                | `licenses/README.md`                                                  |    33 | `.md`          |
| Third-party and vendored material                | `third-party/INVENTORY.md`                                            |   161 | `.md`          |
| Third-party and vendored material                | `tools/README.md`                                                     |    53 | `.md`          |
| Third-party and vendored material                | `tools/limine/3RDPARTY.md`                                            | 1,170 | `.md`          |
| Third-party and vendored material                | `tools/limine/LICENSE`                                                |    22 | `no extension` |
| Third-party and vendored material                | `tools/limine/Makefile`                                               |    19 | `no extension` |
| Third-party and vendored material                | `tools/limine/limine-bios-hdd.h`                                      | 1,652 | `.h`           |
| Third-party and vendored material                | `tools/limine/limine-tool-windows-x86/COPYING.MinGW-w64-runtime.txt`  |   265 | `.txt`         |
| Third-party and vendored material                | `tools/limine/limine.c`                                               | 2,096 | `.c`           |
| Documentation                                    | `AGENTS.md`                                                           |   236 | `.md`          |
| Documentation                                    | `CHANGELOG.md`                                                        |   126 | `.md`          |
| Documentation                                    | `CITATION.cff`                                                        |    16 | `.cff`         |
| Documentation                                    | `CODE_OF_CONDUCT.md`                                                  |    74 | `.md`          |
| Documentation                                    | `CONTRIBUTING.md`                                                     |   195 | `.md`          |
| Documentation                                    | `LICENSE`                                                             |   233 | `no extension` |
| Documentation                                    | `LICENSES.md`                                                         |    28 | `.md`          |
| Documentation                                    | `NOTICE`                                                              |    31 | `no extension` |
| Documentation                                    | `PROJECT-STATUS.md`                                                   | 1,847 | `.md`          |
| Documentation                                    | `README.md`                                                           |   394 | `.md`          |
| Documentation                                    | `ROADMAP.md`                                                          | 1,483 | `.md`          |
| Documentation                                    | `SECURITY.md`                                                         |    58 | `.md`          |
| Documentation                                    | `assets/badges/README.md`                                             |    82 | `.md`          |
| Documentation                                    | `assets/badges/nova-documentation.svg`                                |    11 | `.svg`         |
| Documentation                                    | `assets/badges/nova-fat-directories.svg`                              |    11 | `.svg`         |
| Documentation                                    | `assets/badges/nova-qemu-tested.svg`                                  |    11 | `.svg`         |
| Documentation                                    | `assets/badges/nova-read-only-storage.svg`                            |    12 | `.svg`         |
| Documentation                                    | `assets/badges/nova-rust-no-std.svg`                                  |    11 | `.svg`         |
| Documentation                                    | `assets/badges/nova-uefi-limine.svg`                                  |    11 | `.svg`         |
| Documentation                                    | `assets/badges/nova-x86-64.svg`                                       |    11 | `.svg`         |
| Documentation                                    | `assets/branding/README.md`                                           |    37 | `.md`          |
| Documentation                                    | `assets/branding/nova-mark.svg`                                       |     9 | `.svg`         |
| Documentation                                    | `core/README.md`                                                      |    12 | `.md`          |
| Documentation                                    | `documentation/ARCHITECTURE-DIAGRAM.md`                               |   159 | `.md`          |
| Documentation                                    | `documentation/FUTURE-DIRECTIONS.md`                                  |   487 | `.md`          |
| Documentation                                    | `documentation/LANGUAGES.md`                                          |    99 | `.md`          |
| Documentation                                    | `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`                    |   226 | `.md`          |
| Documentation                                    | `documentation/README.md`                                             |   159 | `.md`          |
| Documentation                                    | `documentation/acpi/ACPI-TABLES.md`                                   |   140 | `.md`          |
| Documentation                                    | `documentation/architecture/DESIGN-PRINCIPLES.md`                     |    87 | `.md`          |
| Documentation                                    | `documentation/architecture/REPOSITORY-STRUCTURE.md`                  |   213 | `.md`          |
| Documentation                                    | `documentation/boot/BOOT-PLAN.md`                                     |   158 | `.md`          |
| Documentation                                    | `documentation/desktop/DESKTOP.md`                                    |   168 | `.md`          |
| Documentation                                    | `documentation/development/AI-ASSISTED-ENGINEERING.md`                |   282 | `.md`          |
| Documentation                                    | `documentation/development/CROSS-PLATFORM-TOOLING.md`                 |   161 | `.md`          |
| Documentation                                    | `documentation/development/DEV-CONTAINER-EVALUATION.md`               |   186 | `.md`          |
| Documentation                                    | `documentation/development/DEVELOPMENT-WORKFLOW.md`                   |   103 | `.md`          |
| Documentation                                    | `documentation/development/EVIDENCE-LABELS.md`                        |    47 | `.md`          |
| Documentation                                    | `documentation/development/ISO-ARTIFACT-MANAGEMENT.md`                |   287 | `.md`          |
| Documentation                                    | `documentation/development/ISO-CONTENTS.md`                           |   112 | `.md`          |
| Documentation                                    | `documentation/development/ISO-KERNEL-IMAGE-ANALYSIS.md`              |   149 | `.md`          |
| Documentation                                    | `documentation/development/ISO-REPRODUCIBILITY.md`                    |   166 | `.md`          |
| Documentation                                    | `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`            |   297 | `.md`          |
| Documentation                                    | `documentation/development/LINKER-SCRIPT.md`                          |   123 | `.md`          |
| Documentation                                    | `documentation/development/NOVA-OS-PROJECT-DECISIONS.md`              |   219 | `.md`          |
| Documentation                                    | `documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`   |   319 | `.md`          |
| Documentation                                    | `documentation/filesystems/FAT-DIRECTORIES.md`                        |   398 | `.md`          |
| Documentation                                    | `documentation/filesystems/FAT-FILE-READING.md`                       |   276 | `.md`          |
| Documentation                                    | `documentation/filesystems/FAT-MOUNT.md`                              |   111 | `.md`          |
| Documentation                                    | `documentation/filesystems/FAT-PATH-RESOLUTION.md`                    |   354 | `.md`          |
| Documentation                                    | `documentation/filesystems/FAT-TABLE-AND-CHAINS.md`                   |   240 | `.md`          |
| Documentation                                    | `documentation/graphics/GRAPHICS-ARCHITECTURE.md`                     |    88 | `.md`          |
| Documentation                                    | `documentation/hardware/DEVICE-DRIVERS.md`                            |   349 | `.md`          |
| Documentation                                    | `documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md`             |   237 | `.md`          |
| Documentation                                    | `documentation/hardware/HARDWARE.md`                                  |   154 | `.md`          |
| Documentation                                    | `documentation/hardware/PCI-ECAM.md`                                  |   172 | `.md`          |
| Documentation                                    | `documentation/hardware/PCI-RESOURCES.md`                             |   169 | `.md`          |
| Documentation                                    | `documentation/input/PS2-KEYBOARD.md`                                 |   134 | `.md`          |
| Documentation                                    | `documentation/interrupts/ACPI-MADT.md`                               |   108 | `.md`          |
| Documentation                                    | `documentation/interrupts/APIC-GROUNDWORK.md`                         |    90 | `.md`          |
| Documentation                                    | `documentation/interrupts/APIC-TIMER-IRQ.md`                          |   162 | `.md`          |
| Documentation                                    | `documentation/interrupts/IRQ-FRAMEWORK.md`                           |   138 | `.md`          |
| Documentation                                    | `documentation/interrupts/PAT-APIC-MMIO.md`                           |   175 | `.md`          |
| Documentation                                    | `documentation/logging/KERNEL-LOGGING.md`                             |    76 | `.md`          |
| Documentation                                    | `documentation/memory/KERNEL-HEAP.md`                                 |    91 | `.md`          |
| Documentation                                    | `documentation/memory/KERNEL-VIRTUAL-LAYOUT.md`                       |   176 | `.md`          |
| Documentation                                    | `documentation/processes/PROCESS-MODEL.md`                            |   298 | `.md`          |
| Documentation                                    | `documentation/reports/ASSET-MEDIA-ORGANIZATION-REPORT.md`            |   312 | `.md`          |
| Documentation                                    | `documentation/reports/CI-REPAIR-REPORT.md`                           |   183 | `.md`          |
| Documentation                                    | `documentation/reports/K4-COMPLETION-REPORT.md`                       |   351 | `.md`          |
| Documentation                                    | `documentation/reports/KERNEL-COMPLETION-CRITERIA.md`                 |   257 | `.md`          |
| Documentation                                    | `documentation/reports/KERNEL-COMPLETION-REPORT.md`                   |   136 | `.md`          |
| Documentation                                    | `documentation/reports/KERNEL-HARDWARE-VALIDATION-PLAN.md`            |   430 | `.md`          |
| Documentation                                    | `documentation/reports/KERNEL-V1-READINESS.md`                        |   306 | `.md`          |
| Documentation                                    | `documentation/reports/LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` |   474 | `.md`          |
| Documentation                                    | `documentation/reports/PHASE-3-CLOSEOUT.md`                           |   117 | `.md`          |
| Documentation                                    | `documentation/reports/PROJECT-LINE-COUNTS.md`                        |   881 | `.md`          |
| Documentation                                    | `documentation/scheduling/CONCURRENT-USER-PREEMPTION.md`              |   162 | `.md`          |
| Documentation                                    | `documentation/scheduling/CONTEXT-SWITCH.md`                          |   118 | `.md`          |
| Documentation                                    | `documentation/scheduling/PREEMPTION.md`                              |   116 | `.md`          |
| Documentation                                    | `documentation/scheduling/SCHEDULER.md`                               |   133 | `.md`          |
| Documentation                                    | `documentation/security/SECURITY-BASELINE.md`                         |   153 | `.md`          |
| Documentation                                    | `documentation/storage/BLOCK-DEVICE.md`                               |   208 | `.md`          |
| Documentation                                    | `documentation/storage/FAT-VALIDATION.md`                             |   490 | `.md`          |
| Documentation                                    | `documentation/storage/GPT.md`                                        |   373 | `.md`          |
| Documentation                                    | `documentation/storage/PARTITION-VIEW.md`                             |   319 | `.md`          |
| Documentation                                    | `documentation/storage/STORAGE-ARCHITECTURE.md`                       |   271 | `.md`          |
| Documentation                                    | `documentation/syscalls/SYSCALL-ENTRY.md`                             |   197 | `.md`          |
| Documentation                                    | `documentation/testing/TESTING-STRATEGY.md`                           |   348 | `.md`          |
| Documentation                                    | `documentation/usermode/USER-MODE.md`                                 |   131 | `.md`          |
| Documentation                                    | `scripts/README.md`                                                   |    30 | `.md`          |
| Documentation                                    | `scripts/unix/README.md`                                              |    44 | `.md`          |
| Documentation                                    | `scripts/windows/README.md`                                           |    38 | `.md`          |
| Other tracked text files                         | `.cargo/.gitkeep`                                                     |     0 | `no extension` |
| Other tracked text files                         | `.github/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `.github/ISSUE_TEMPLATE/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `.github/workflows/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `.vscode/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `applications/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `applications/development/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `applications/disk-management/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `applications/file-viewer/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `applications/games/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `applications/internet/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `applications/multimedia/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `applications/productivity/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `applications/settings/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `applications/system-information/.gitkeep`                            |     0 | `no extension` |
| Other tracked text files                         | `applications/system/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `applications/terminal/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `applications/text-editor/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `applications/utilities/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `architecture/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/assembly/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/cpu/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/interrupts/.gitkeep`                            |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/memory/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `architecture/aarch64/src/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `architecture/armv7/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `architecture/armv7/assembly/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `architecture/armv7/src/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `architecture/common/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `architecture/common/src/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `architecture/future-ports/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv32/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv32/assembly/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv32/src/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv64/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv64/assembly/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `architecture/riscv64/src/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/assembly/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/cpu/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/interrupts/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/memory/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86/src/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/assembly/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/cpu/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/interrupts/.gitkeep`                             |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/memory/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `architecture/x86_64/src/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `assets/.gitkeep`                                                     |     0 | `no extension` |
| Other tracked text files                         | `assets/branding/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `assets/cursors/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `assets/fonts/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `assets/icons/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `assets/sounds/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `assets/themes/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `assets/wallpapers/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `audio/.gitkeep`                                                      |     0 | `no extension` |
| Other tracked text files                         | `audio/codecs/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `audio/core/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `audio/devices/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `audio/effects/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `audio/mixing/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `audio/spatial/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `audio/streaming/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `benchmarks/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `benchmarks/graphics/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `benchmarks/kernel/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `benchmarks/networking/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `benchmarks/storage/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `boot/.gitkeep`                                                       |     0 | `no extension` |
| Other tracked text files                         | `boot/configuration/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `boot/firmware/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `boot/limine/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `boot/uefi/.gitkeep`                                                  |     0 | `no extension` |
| Other tracked text files                         | `compatibility/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `compatibility/api/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `compatibility/binary/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `compatibility/documentation/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `compatibility/elf/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `compatibility/file-formats/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `compatibility/java/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `compatibility/launchers/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `compatibility/linux/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `compatibility/posix/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `compatibility/python/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `compatibility/translation/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `compatibility/wasm/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `compatibility/windows/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `compatibility/windows/dll/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `compatibility/windows/pe/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `compatibility/windows/runtimes/.gitkeep`                             |     0 | `no extension` |
| Other tracked text files                         | `configuration/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `configuration/architectures/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `configuration/defaults/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `configuration/hardware/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `configuration/profiles/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `core/.gitkeep`                                                       |     0 | `no extension` |
| Other tracked text files                         | `crates/.gitkeep`                                                     |     0 | `no extension` |
| Other tracked text files                         | `crates/audio/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `crates/audio/src/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `crates/boot-protocol/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `crates/boot-protocol/src/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `crates/device-manager/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `crates/device-manager/src/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `crates/drivers/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `crates/drivers/src/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `crates/filesystem/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `crates/filesystem/src/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `crates/graphics/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `crates/graphics/src/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `crates/hal/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `crates/hal/src/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `crates/input/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `crates/input/src/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `crates/logging/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `crates/logging/src/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `crates/memory/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `crates/memory/src/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `crates/networking/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `crates/networking/src/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `crates/process/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `crates/process/src/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `crates/security/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `crates/security/src/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `crates/storage/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `crates/storage/src/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `crates/time/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `crates/time/src/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `desktop/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `desktop/accessibility/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `desktop/compositor/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `desktop/notifications/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/file-operations/.gitkeep`                      |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/previews/.gitkeep`                             |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/search/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/src/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-explorer/storage-view/.gitkeep`                         |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-task-monitor/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-task-monitor/src/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-taskbar/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `desktop/nova-taskbar/src/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `desktop/settings/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `desktop/shell/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `desktop/themes/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `desktop/widgets/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `desktop/window-manager/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `documentation/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `documentation/applications/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `documentation/architecture/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `documentation/architectures/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `documentation/audit/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `documentation/boot/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `documentation/compatibility/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `documentation/desktop/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/development/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `documentation/drivers/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/engines/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/formats/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/graphics/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `documentation/hardware/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `documentation/performance/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `documentation/roadmap/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/sdk/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `documentation/security/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `documentation/storage/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `documentation/testing/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `drivers/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `drivers/audio/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `drivers/bus/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `drivers/bus/pci/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `drivers/bus/usb/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `drivers/display/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `drivers/firmware/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `drivers/framework/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `drivers/graphics/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `drivers/graphics/amd/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `drivers/graphics/intel/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `drivers/graphics/nvidia/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `drivers/input/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `drivers/network/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `drivers/power/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `drivers/storage/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `drivers/storage/nvme/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `drivers/storage/sata/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `drivers/storage/usb/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `drivers/usb/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `drivers/virtual/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `engines/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/accessibility/.gitkeep`                           |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/api/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/core/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/events/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/input/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/lifecycle/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/rendering/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/resources/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/security/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/ui/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `engines/app-engine/windowing/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/animation/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/assets/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/audio/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/core/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/editor/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/export/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/input/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/materials/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/networking/.gitkeep`                             |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/particles/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/physics/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/renderer/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/scenes/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/scripting/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/shaders/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `engines/game-engine/tools/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `examples/.gitkeep`                                                   |     0 | `no extension` |
| Other tracked text files                         | `formats/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `formats/application/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `formats/archive/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `formats/asset/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `formats/backup/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `formats/binary/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `formats/configuration/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `formats/conversion/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `formats/document/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `formats/driver/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `formats/dynamic-library/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `formats/executable/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `formats/font/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `formats/game/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `formats/metadata/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `formats/package/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `formats/plugin/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `formats/project/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `formats/protocol/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `formats/resource/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `formats/script/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `formats/serialization/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `formats/specifications/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `formats/theme/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `formats/tools/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `formats/validation/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `graphics/.gitkeep`                                                   |     0 | `no extension` |
| Other tracked text files                         | `graphics/backends/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `graphics/backends/opengl/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `graphics/backends/opengles/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `graphics/backends/software/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `graphics/backends/vulkan/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `graphics/color/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `graphics/compositor/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `graphics/compute/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `graphics/display/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `graphics/fonts/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `graphics/framebuffer/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/discovery/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/memory/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/opengl/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/opengles/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/shaders/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/spirv/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `graphics/gpu/vulkan/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `graphics/images/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `graphics/renderer/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `graphics/shaders/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `graphics/window-manager/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `input/.gitkeep`                                                      |     0 | `no extension` |
| Other tracked text files                         | `input/controllers/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `input/keyboard/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `input/mouse/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `input/touch/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `installer/.gitkeep`                                                  |     0 | `no extension` |
| Other tracked text files                         | `installer/accessibility/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `installer/boot/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `installer/configuration/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `installer/deployment/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `installer/filesystem/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `installer/hardware-detection/.gitkeep`                               |     0 | `no extension` |
| Other tracked text files                         | `installer/partitioning/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `installer/storage/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `kernel/.gitkeep`                                                     |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/arch/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/arch/x86_64/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/core/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/drivers/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/interrupts/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/memory/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/power/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/scheduling/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/security/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/syscalls/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `kernel/src/time/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `licenses/.gitkeep`                                                   |     0 | `no extension` |
| Other tracked text files                         | `media/.gitkeep`                                                      |     0 | `no extension` |
| Other tracked text files                         | `media/architecture/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `media/branding/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `media/diagrams/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `media/hardware/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/applications/.gitkeep`                             |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/boot/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/desktop/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/hardware/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/installer/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `media/screenshots/settings/.gitkeep`                                 |     0 | `no extension` |
| Other tracked text files                         | `media/videos/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `media/videos/boot/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `media/videos/demonstrations/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `media/videos/desktop/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `media/videos/development/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `media/videos/installer/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `networking/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `networking/authentication/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `networking/configuration/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `networking/dhcp/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `networking/discovery/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `networking/dns/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `networking/drivers/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `networking/ethernet/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `networking/network-hub/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `networking/protocols/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `networking/remote-access/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `networking/services/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `networking/sharing/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `networking/tcp-ip/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `networking/tls/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `networking/wireless/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `recovery/.gitkeep`                                                   |     0 | `no extension` |
| Other tracked text files                         | `recovery/backup/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `recovery/boot/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `recovery/diagnostics/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `recovery/repair/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `recovery/restore/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `recovery/tools/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `runtime/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `runtime/application-runtime/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `runtime/compatibility-runtime/.gitkeep`                              |     0 | `no extension` |
| Other tracked text files                         | `runtime/dynamic-linker/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `runtime/executable-loader/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `runtime/game-runtime/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `runtime/memory/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `runtime/plugin-runtime/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `runtime/process/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `runtime/runtime-services/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `runtime/security/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `runtime/syscalls/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `runtime/threading/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `scripts/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `scripts/unix/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `scripts/windows/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `sdk/.gitkeep`                                                        |     0 | `no extension` |
| Other tracked text files                         | `sdk/applications/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `sdk/debugging/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `sdk/documentation/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `sdk/drivers/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `sdk/examples/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `sdk/games/.gitkeep`                                                  |     0 | `no extension` |
| Other tracked text files                         | `sdk/headers/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `sdk/libraries/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `sdk/plugins/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `sdk/templates/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `sdk/testing/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `sdk/toolchains/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `sdk/tools/.gitkeep`                                                  |     0 | `no extension` |
| Other tracked text files                         | `storage/.gitkeep`                                                    |     0 | `no extension` |
| Other tracked text files                         | `storage/block/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `storage/cache/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `storage/capacity/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `storage/compression/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `storage/discovery/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `storage/drivers/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `storage/encryption/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `storage/filesystems/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `storage/filesystems/exfat/.gitkeep`                                  |     0 | `no extension` |
| Other tracked text files                         | `storage/filesystems/fat/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `storage/filesystems/nova-fs/.gitkeep`                                |     0 | `no extension` |
| Other tracked text files                         | `storage/filesystems/ntfs/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `storage/management/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `storage/mounting/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `storage/partitioning/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `storage/recovery/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `storage/testing/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `storage/volume/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `system/.gitkeep`                                                     |     0 | `no extension` |
| Other tracked text files                         | `system/audio/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `system/authentication/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `system/configuration/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `system/device-management/.gitkeep`                                   |     0 | `no extension` |
| Other tracked text files                         | `system/input/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `system/logging/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `system/monitoring/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `system/networking/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `system/package-manager/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `system/permissions/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `system/power-management/.gitkeep`                                    |     0 | `no extension` |
| Other tracked text files                         | `system/power/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `system/processes/.gitkeep`                                           |     0 | `no extension` |
| Other tracked text files                         | `system/security/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `system/services/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `system/updates/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tests/.gitkeep`                                                      |     0 | `no extension` |
| Other tracked text files                         | `tests/architecture/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `tests/boot/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `tests/compatibility/.gitkeep`                                        |     0 | `no extension` |
| Other tracked text files                         | `tests/drivers/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `tests/graphics/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tests/hardware/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tests/integration/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `tests/kernel/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `tests/memory/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `tests/performance/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `tests/security/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tests/storage/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `tests/system/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `tests/unit/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `third-party/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `third-party/licenses/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `tools/.gitkeep`                                                      |     0 | `no extension` |
| Other tracked text files                         | `tools/assembler/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `tools/asset-pipeline/.gitkeep`                                       |     0 | `no extension` |
| Other tracked text files                         | `tools/build-system/.gitkeep`                                         |     0 | `no extension` |
| Other tracked text files                         | `tools/build/.gitkeep`                                                |     0 | `no extension` |
| Other tracked text files                         | `tools/code-generation/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `tools/compiler/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tools/debugger/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tools/diagnostics/.gitkeep`                                          |     0 | `no extension` |
| Other tracked text files                         | `tools/format-converter/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `tools/format-inspector/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `tools/image-generation/.gitkeep`                                     |     0 | `no extension` |
| Other tracked text files                         | `tools/limine/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `tools/limine/limine-tool-windows-x86/.gitkeep`                       |     0 | `no extension` |
| Other tracked text files                         | `tools/linker/.gitkeep`                                               |     0 | `no extension` |
| Other tracked text files                         | `tools/ovmf/.gitkeep`                                                 |     0 | `no extension` |
| Other tracked text files                         | `tools/ovmf/x64/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tools/packaging/.gitkeep`                                            |     0 | `no extension` |
| Other tracked text files                         | `tools/profiler/.gitkeep`                                             |     0 | `no extension` |
| Other tracked text files                         | `tools/shader-compiler/.gitkeep`                                      |     0 | `no extension` |
| Other tracked text files                         | `tools/testing/.gitkeep`                                              |     0 | `no extension` |
| Other tracked text files                         | `tools/validation/.gitkeep`                                           |     0 | `no extension` |

[Back to top](#nova-os-project-line-counts)
