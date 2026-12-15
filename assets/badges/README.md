# NOVA OS documentation badges

This folder holds the temporary SVG badges used by the root README and
documentation. They are documentation artwork, not the final NOVA OS logo.

## Contents

| File | Text | Used for |
| --- | --- | --- |
| `nova-x86-64.svg` | NOVA OS · x86-64 | Current CPU target |
| `nova-uefi-limine.svg` | UEFI + Limine | Current boot method |
| `nova-rust-no-std.svg` | Rust no_std | Kernel language and runtime policy |
| `nova-read-only-storage.svg` | Read-only storage | Current storage boundary |
| `nova-fat-directories.svg` | FAT12 · FAT16 · FAT32 | Current FAT family |
| `nova-qemu-tested.svg` | Tested in QEMU | Current validation platform |
| `nova-documentation.svg` | Documentation | Documentation index |

Dynamic facts such as CI status, stars, forks, issues and the last commit use
shields.io badges in the root README. They are not copied into this folder.

## Design

The badges use the temporary mark palette:

- dark navy background: `#101C3D`;
- blue accent: `#2F5BFF`;
- coral accent: `#F05A47`;
- gold accent: `#F2B84B`;
- white text: `#FFFFFF`.

Each badge has its own 250 x 40 rounded background, so it stays readable on
light and dark GitHub themes. Icons are simple geometric shapes: chip, power
symbol, gear, disk, folder, monitor and open book. No external images, fonts or
third-party icon sets are used. The text uses a system sans-serif fallback.

The badges do not duplicate the NOVA mark. The single mark file remains
[`assets/branding/nova-mark.svg`](../branding/nova-mark.svg).

## GitHub-native and Shields.io comparison

The badge options were compared before keeping these assets:

- **GitHub Actions status badges** are dynamic and maintainable, but their
  label, layout and colours are fixed by GitHub. They cannot reproduce the
  custom 250 x 40 artwork or the project-specific wording.
- **GitHub repository features** provide social previews and repository
  metadata, not arbitrary README badges. They are not a replacement for this
  folder.
- **Shields.io** provides dynamic CI, stars, forks, issues and last-commit
  badges, and static text/colour/logo badges. It cannot reproduce the custom
  vector shapes, palette and 250 x 40 composition used here.
- **Custom SVGs** are the only option that preserves the current appearance.
  They are tracked, small and render on GitHub without a build step.

Conclusion: retain all seven SVG badges and this folder. Dynamic repository
facts remain Shields.io badges in the root README; no asset was deleted.

## Status and provenance

These badges are temporary. They may be replaced when the final NOVA OS logo and
visual identity are approved. They were drawn for this repository from simple
vector shapes; no third-party artwork was copied or traced.

Copyright (C) 2026 Pandagamerteen08.

NOVA-authored badge artwork in this folder is licensed under the Creative
Commons Attribution 4.0 International licence (CC BY 4.0). The exact licence
text is in [`licenses/CC-BY-4.0.txt`](../../licenses/CC-BY-4.0.txt). The
project-level summary is in [`LICENSES.md`](../../LICENSES.md).

## ISO exclusion

These files are tracked so GitHub can render the root README. They are not OS
assets and must not enter the bootable ISO.

The ISO build copies only the Limine configuration, the Limine boot files and
the compiled kernels. It then checks the exact staging allowlist and the final
ISO file list. Any file outside that allowlist fails the build. No `.gitignore`
rule is involved. A future OS asset must be added to the build allowlist on
purpose; documentation badges stay out.

[Back to top](#nova-os-documentation-badges)
