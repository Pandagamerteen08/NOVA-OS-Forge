# Languages in this repository

This page is generated. Do not edit it by hand. Run:

```text
python scripts/core/cli.py languages
```

GitHub's language bar takes names from a fixed list, so a repository
cannot add a group such as "Configuration files". This page uses the
project's own groups and names instead. It counts every tracked file,
whatever GitHub decides to count.

## Languages

These rows are fixed. A language stays in the table at zero, and the
numbers update when a file of that type is added. Paths marked
`linguist-detectable=false` in `.gitattributes` are not counted, so the
vendored Limine C and Makefile files show zero.

| Language | Files | Bytes |
| --- | ---: | ---: |
| Rust | 54 | 525,968 |
| Assembly | 0 | 0 |
| PowerShell | 11 | 62,667 |
| Python | 13 | 71,095 |
| Shell | 1 | 514 |
| Makefile | 0 | 0 |
| Linker Script | 1 | 1,357 |
| C | 0 | 0 |
| C++ | 0 | 0 |

## Summary

| Group | Files | Bytes | Share of tracked bytes | Main types |
| --- | ---: | ---: | ---: | --- |
| Kernel code | 54 | 525,968 | 4.3% | `.rs` |
| Host tooling | 25 | 134,276 | 1.1% | `.py`, `.ps1`, `no extension` |
| Build and configuration | 32 | 35,300 | 0.3% | `.toml`, `.json`, `no extension` |
| Third-party payloads | 16 | 10,855,368 | 88.9% | `.efi`, `.bin`, `.fd` |
| Documentation | 79 | 652,618 | 5.3% | `.md`, `.txt`, `no extension` |
| Other | 2 | 1,006 | 0.0% | `.cff`, `no extension` |
| **All counted files** | 208 | 12,204,536 | 100.0% | |

## Without binary payloads

Firmware and boot images are large. This table leaves out the
binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,
`.img`, `.elf`), so source and text are easier to compare.

| Group | Files | Bytes | Share of tracked bytes |
| --- | ---: | ---: | ---: |
| Kernel code | 54 | 525,968 | 33.2% |
| Host tooling | 25 | 134,276 | 8.5% |
| Build and configuration | 32 | 35,300 | 2.2% |
| Third-party payloads | 16 | 234,338 | 14.8% |
| Documentation | 79 | 652,618 | 41.2% |
| Other | 2 | 1,006 | 0.1% |
| **All text and source** | 208 | 1,583,506 | 100.0% |

## What each group holds

- **Kernel code**: Rust and assembly that becomes NOVA. Paths: `kernel/`, `crates/`.
- **Host tooling**: Build, test and verification code that runs on the development host. Path: `scripts/`.
- **Build and configuration**: Cargo files, workflow files, linker scripts and repository settings.
- **Third-party payloads**: Upstream files that NOVA did not write. Paths: `tools/`, `third-party/`, `licenses/`.
- **Documentation**: Markdown, plain text and licence text.
- **Other**: Files that no rule above claims.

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

- `.gitkeep` placeholders are not counted. There are 431 of them.
- Bytes are file sizes, not line counts.
- This page measures the repository. It does not describe how far
  each subsystem is implemented. See `PROJECT-STATUS.md` for that.
