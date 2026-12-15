# Languages in this repository

This page is generated. Do not edit it by hand. Run:

```text
python core/cli.py languages
```

GitHub's language bar takes names from a fixed list, so a repository
cannot add a group such as "Configuration files". This page uses the
project's own groups and names instead.

## Languages

Only a language with tracked source files is listed. Markdown, README
and plain-text files are not counted, and neither are configuration,
data or vendored files marked `linguist-detectable=false` in
`.gitattributes`.

| Language                 | Files |     Bytes | Share of source bytes |
| ------------------------ | ----: | --------: | --------------------: |
| Rust                     |   109 | 1,861,593 |                 89.0% |
| PowerShell               |    11 |    39,577 |                  1.9% |
| Python                   |    13 |   182,539 |                  8.7% |
| Shell                    |    15 |     4,395 |                  0.2% |
| Linker Script            |     1 |     2,735 |                  0.1% |
| **All source languages** |   149 | 2,090,839 |                100.0% |

GitHub groups every language below 1% of counted bytes under
the name "Other". That covers Shell (0.2%), Linker Script (0.1%) here. GitHub
counts and classifies each one correctly; this page is the
accurate view.

## Summary

| Group                   | Files |      Bytes | Share of tracked bytes | Main types                       |
| ----------------------- | ----: | ---------: | ---------------------: | -------------------------------- |
| Kernel code             |   109 |  1,861,593 |                  13.2% | `.rs`                            |
| Host tooling            |    39 |    226,511 |                   1.6% | `.sh`, `.py`, `.ps1`             |
| Build and configuration |    42 |     62,485 |                   0.4% | `.toml`, `.json`, `no extension` |
| Third-party payloads    |    16 | 10,855,368 |                  77.0% | `.efi`, `.bin`, `.fd`            |
| Documentation           |   101 |  1,093,988 |                   7.8% | `.md`, `.svg`, `.txt`            |
| **All counted files**   |   307 | 14,099,945 |                 100.0% |                                  |

## Without binary payloads

Firmware and boot images are large. This table leaves out the
binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,
`.img`, `.elf`, `.svg`), so source and text are easier to compare.

| Group                   | Files |     Bytes | Share of tracked bytes |
| ----------------------- | ----: | --------: | ---------------------: |
| Kernel code             |   109 | 1,861,593 |                  53.6% |
| Host tooling            |    39 |   226,511 |                   6.5% |
| Build and configuration |    42 |    62,485 |                   1.8% |
| Third-party payloads    |    16 |   234,338 |                   6.7% |
| Documentation           |   101 | 1,087,327 |                  31.3% |
| **All text and source** |   307 | 3,472,254 |                 100.0% |

## What each group holds

- **Kernel code**: Rust and assembly that becomes NOVA. Paths: `kernel/`, `crates/`.
- **Host tooling**: Build, test and verification code that runs on the development host. Paths: `scripts/`, `core/`.
- **Build and configuration**: Cargo files, workflow files, linker scripts and repository settings.
- **Third-party payloads**: Upstream files that NOVA did not write. Paths: `tools/`, `third-party/`, `licenses/`.
- **Documentation**: Markdown, plain text, licence text and original artwork.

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
5. `scripts/` and `core/` are **Host tooling**.
6. `tools/`, `third-party/` and `licenses/` are
   **Third-party payloads**.
7. `assets/` is **Documentation**: NOVA-authored artwork such as
   `.svg` files is counted, but its image suffix is not source text.
8. An unknown file type or unmatched repository location causes
   generation to fail. There is no fallback `Other` group.

New file types and new repository locations must therefore be
added deliberately to the classification rules in
`core/languages.py`.

## Notes

- `.gitkeep` placeholders are not counted. There are 445 of them.
- Bytes are file sizes, not line counts.
- This page measures the repository. It does not describe how far
  each subsystem is implemented. See `PROJECT-STATUS.md` for that.

[Back to top](#languages-in-this-repository)
