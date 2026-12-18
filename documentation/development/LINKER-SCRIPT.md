# Kernel linker script

**Status:** Present, tracked and used by every kernel build.

## Location

`kernel/linker.ld` is a normal repository source file. It is not generated, not
supplied by Limine and not downloaded. Git tracks it with mode `100644` and LF
line endings.

The copy at `build/known good ISO/kernel/linker.ld` is an ignored local snapshot
from an older build. It is not the source of truth. `build/` is intentionally
in `.gitignore` and in the VS Code search exclusions because it holds generated
ISOs and reports.

## Why it was hard to see

The file was present the whole time. There was no ignore rule, no
`.git/info/exclude` entry, no workspace exclusion and no missing Cargo
reference.

The discoverability defect was in `.gitattributes`:

```text
*.ld text eol=lf linguist-language=Linker Script linguist-detectable=true
```

Git attribute values end at whitespace, and Git provides no escape for a
space inside the value. Git therefore read this as `linguist-language=Linker`
and a separate `Script` attribute set to true:

```text
$ git check-attr -a -- kernel/linker.ld
kernel/linker.ld: linguist-language: Linker
kernel/linker.ld: Script: set
```

That is not the language name that GitHub Linguist knows. Linguist's override
documentation says to replace whitespace in a language name with hyphens. The
correction is:

```text
*.ld text eol=lf linguist-language=Linker-Script linguist-detectable=true
```

`git check-attr` now reports one `Linker-Script` value. Linguist maps it back
to the `Linker Script` language, and GitHub can classify and highlight the
file. `nova verify` rejects the unquoted or space-separated form, so the
classification cannot silently regress.

This was a metadata and discoverability defect, not a build defect. The
physical file, its Git tracking and its Cargo reference were already correct.

## Build wiring

The host is a development environment, not the NOVA target. Both link paths
explicitly select `x86_64-unknown-none` and the GNU-compatible LLVM linker
`rust-lld`.

### Kernel image through Cargo

`.cargo/config.toml` passes the script to the freestanding kernel linker:

```toml
[target.x86_64-unknown-none]
rustflags = [
    "-C", "relocation-model=static",
    "-C", "code-model=kernel",
    "-C", "linker=rust-lld",
    "-C", "link-arg=-Tkernel/linker.ld",
]
```

These flags apply only when Cargo builds for `x86_64-unknown-none`. The target
configuration explicitly selects `rust-lld`, and the target specification
supplies the `gnu-lld` linker flavor. `.cargo/config.toml` does not set a
global `[build] target`, so host tooling and host tests stay native. The editor
settings and every freestanding Cargo command select the target explicitly.

The shared tooling runs Cargo from the repository root, so the relative script
path is stable. The direct kernel build is:

```sh
cargo build -p nova-kernel --target x86_64-unknown-none
```

### Userland ELFs through `kernel/build.rs`

`kernel/build.rs` invokes `rustc` directly for the embedded userland rlibs and
ELF images. Direct `rustc` calls do not receive Cargo's target rustflags or
Cargo's linker selection, so the build script:

- asserts that Cargo's `TARGET` is `x86_64-unknown-none`, which rejects an
  accidental host-target kernel build before MSVC `link.exe` or another host
  linker can be used;
- compiles every userland rlib and ELF with the fixed
  `x86_64-unknown-none` target;
- passes `-C linker=rust-lld` for each ELF link, with the GNU linker flavor
  supplied by the target specification;
- passes `-C link-arg=-T<absolute path to applications/terminal/linker.ld>` and
  `-C link-arg=-nostdlib` directly to that linker;
- validates that each linked image is a little-endian ELF64 x86-64 executable
  before compiling it into the kernel.

Stable Rust rejects `-C linker-flavor=gnu-lld` as an unstable option; the fix
uses the target default for the linker flavor and explicit `rust-lld` for the
linker. The build script is the boundary for the freestanding ELFs, so the host
Windows target and its MSVC linker cannot be selected for them.

The build scripts also require `kernel/linker.ld` before they invoke Cargo.
`nova env` and `nova verify` report it as a required source file.

## Contract with the kernel

| Symbol | Meaning |
| --- | --- |
| `__kernel_start` | First byte of the loaded kernel image |
| `__text_start` | Start of executable text |
| `__rodata_start` | Start of read-only data |
| `__data_start` | Start of writable data |
| `__bss_start` | Start of zero-initialized data |
| `__bss_end` | Page-aligned end of bss |
| `__kernel_end` | End of the image, equal to the aligned bss end |

The script starts the image at `0xffffffff80000000`, keeps Limine requests in a
writable load segment, and puts text, rodata, data and bss on separate
page-aligned boundaries. The `stack` program header marks a non-executable
stack; the bootloader owns the actual stack.

The kernel validates the same order and alignment in
`kernel/src/arch/x86_64/paging/layout.rs`. It rejects an empty region, an
unaligned boundary, a non-canonical address or a heap that overlaps the image.
K3.3 cloned the image with 4 KiB leaves, and K3.4 applies read/execute,
read-only and read/write policies at these boundaries. Changing the script
without updating that validation would stop boot instead of weakening
protection silently.

## Verification

```sh
sh scripts/unix/nova.sh env
sh scripts/unix/nova.sh check
sh scripts/unix/nova.sh build
readelf -lSW target/x86_64-unknown-none/debug/nova-kernel
```

For editor diagnostics, `.vscode/settings.json` runs Clippy for
`x86_64-unknown-none`, matching
`cargo clippy --workspace --target x86_64-unknown-none -- -D warnings`.

The boot test requires `[MEMORY] Kernel layout validated:` and the per-region
protection markers. A successful link alone is not proof that the layout is
correct.

## Limits

- The script is x86-64 specific. Other architectures need their own script.
- The kernel does not define a stack section. Limine supplies the boot stack.
- There is no init-array or constructor support.
- The relative kernel linker argument assumes Cargo is invoked from the
  repository root, as the documented commands do. The userland build script
  passes an absolute script path.

[Back to top](#kernel-linker-script)
