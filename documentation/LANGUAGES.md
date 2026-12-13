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
| Rust | 96 | 1,152,452 | 88.1% |
| PowerShell | 11 | 36,838 | 2.8% |
| Python | 13 | 113,567 | 8.7% |
| Shell | 3 | 1,838 | 0.1% |
| Linker Script | 1 | 2,735 | 0.2% |
| **All source languages** | 124 | 1,307,430 | 100.0% |

GitHub groups every language below 1% of counted bytes under
the name "Other". That covers Shell (0.1%), Linker Script (0.2%) here. GitHub
counts and classifies each one correctly; this page is the
accurate view.

## Summary

| Group | Files | Bytes | Share of tracked bytes | Main types |
| --- | ---: | ---: | ---: | --- |
| Kernel code | 96 | 1,152,452 | 9.0% | `.rs` |
| Host tooling | 27 | 152,243 | 1.2% | `.py`, `.ps1`, `.sh` |
| Build and configuration | 41 | 56,182 | 0.4% | `.toml`, `.json`, `no extension` |
| Third-party payloads | 16 | 10,855,368 | 84.3% | `.efi`, `.bin`, `.fd` |
| Documentation | 66 | 654,080 | 5.1% | `.md`, `.txt`, `no extension` |
| **All counted files** | 246 | 12,870,325 | 100.0% | |

## Without binary payloads

Firmware and boot images are large. This table leaves out the
binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,
`.img`, `.elf`), so source and text are easier to compare.

| Group | Files | Bytes | Share of tracked bytes |
| --- | ---: | ---: | ---: |
| Kernel code | 96 | 1,152,452 | 51.2% |
| Host tooling | 27 | 152,243 | 6.8% |
| Build and configuration | 41 | 56,182 | 2.5% |
| Third-party payloads | 16 | 234,338 | 10.4% |
| Documentation | 66 | 654,080 | 29.1% |
| **All text and source** | 246 | 2,249,295 | 100.0% |

## What each group holds

- **Kernel code**: Rust and assembly that becomes NOVA. Paths: `kernel/`, `crates/`.
- **Host tooling**: Build, test and verification code that runs on the development host. Path: `scripts/`.
- **Build and configuration**: Cargo files, workflow files, linker scripts and repository settings.
- **Third-party payloads**: Upstream files that NOVA did not write. Paths: `tools/`, `third-party/`, `licenses/`.
- **Documentation**: Markdown, plain text and licence text.

## How the groups are decided

Every tracked file must match an explicit classification rule.
The rules are applied in this order:

1. Documentation suffixes (`.md`, `.txt`, `.rst`) and known
   documentation filenames are **Documentation**.
2. Explicit build/configuration suffixes and filenames are
   **Build and configuration**.
3. Other files must use a recognized suffix or known extensionless
   filename before directory-based classification is considered.
4. `kernel/` and `crates/` are **Kernel code**.
5. `scripts/` is **Host tooling**.
6. `tools/`, `third-party/` and `licenses/` are
   **Third-party payloads**.
7. An unknown file type or unmatched repository location causes
   generation to fail. There is no fallback `Other` group.

New file types and new repository locations must therefore be
added deliberately to the classification rules in
`scripts/core/languages.py`.

## Notes

- `.gitkeep` placeholders are not counted. There are 443 of them.
- Bytes are file sizes, not line counts.
- This page measures the repository. It does not describe how far
  each subsystem is implemented. See `PROJECT-STATUS.md` for that.
