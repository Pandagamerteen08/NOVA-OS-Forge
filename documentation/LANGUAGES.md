# Languages in this repository

This page is generated. Do not edit it by hand. Run:

```text
python scripts/core/cli.py languages
```

GitHub's language bar takes names from a fixed list, so a repository
cannot add a group such as "Configuration files". This page uses the
project's own groups and names instead.

## Languages

Only a language with tracked source files is listed. Markdown, README
and plain-text files are not counted, and neither are configuration,
data or vendored files marked `linguist-detectable=false` in
`.gitattributes`.

| Language | Files | Bytes | Share of source bytes |
| --- | ---: | ---: | ---: |
| Rust | 85 | 927,065 | 86.2% |
| PowerShell | 11 | 63,742 | 5.9% |
| Python | 13 | 79,917 | 7.4% |
| Shell | 3 | 1,838 | 0.2% |
| Linker Script | 1 | 2,735 | 0.3% |
| **All source languages** | 113 | 1,075,297 | 100.0% |

GitHub groups every language below 1% of counted bytes under
the name "Other". That covers Shell (0.2%), Linker Script (0.3%) here. GitHub
counts and classifies each one correctly; this page is the
accurate view.

## Summary

| Group | Files | Bytes | Share of tracked bytes | Main types |
| --- | ---: | ---: | ---: | --- |
| Kernel code | 85 | 927,065 | 7.4% | `.rs` |
| Host tooling | 27 | 145,497 | 1.2% | `.py`, `.ps1`, `.sh` |
| Build and configuration | 40 | 42,607 | 0.3% | `.toml`, `no extension`, `.json` |
| Third-party payloads | 16 | 10,855,368 | 86.6% | `.efi`, `.bin`, `.fd` |
| Documentation | 59 | 557,472 | 4.4% | `.md`, `.txt`, `no extension` |
| **All counted files** | 227 | 12,528,009 | 100.0% | |

## Without binary payloads

Firmware and boot images are large. This table leaves out the
binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,
`.img`, `.elf`), so source and text are easier to compare.

| Group | Files | Bytes | Share of tracked bytes |
| --- | ---: | ---: | ---: |
| Kernel code | 85 | 927,065 | 48.6% |
| Host tooling | 27 | 145,497 | 7.6% |
| Build and configuration | 40 | 42,607 | 2.2% |
| Third-party payloads | 16 | 234,338 | 12.3% |
| Documentation | 59 | 557,472 | 29.2% |
| **All text and source** | 227 | 1,906,979 | 100.0% |

## What each group holds

- **Kernel code**: Rust and assembly that becomes NOVA. Paths: `kernel/`, `crates/`.
- **Host tooling**: Build, test and verification code that runs on the development host. Path: `scripts/`.
- **Build and configuration**: Cargo files, workflow files, linker scripts and repository settings.
- **Third-party payloads**: Upstream files that NOVA did not write. Paths: `tools/`, `third-party/`, `licenses/`.
- **Documentation**: Markdown, plain text and licence text.

## How the groups are decided

The rule reads the name first, then the path:

1. A documentation suffix (`.md`, `.txt`, `.rst`) or name
   (`LICENSE`, `NOTICE`, `COPYING`, `AUTHORS`, `CHANGELOG`) is
   **Documentation**.
2. A build suffix (`.toml`, `.json`, `.yml`, `.yaml`, `.cfg`,
   `.conf`, `.ini`, `.ld`, `.lds`, `.lock`), a known build file
   name, or a name that starts with a dot is **Build and
   configuration**.
3. `kernel/` and `crates/` are **Kernel code**.
4. `scripts/` is **Host tooling**.
5. `tools/`, `third-party/` and `licenses/` are **Third-party
   payloads**.
6. Anything else is **Other**.

## Notes

- `.gitkeep` placeholders are not counted. There are 443 of them.
- Bytes are file sizes, not line counts.
- This page measures the repository. It does not describe how far
  each subsystem is implemented. See `PROJECT-STATUS.md` for that.
