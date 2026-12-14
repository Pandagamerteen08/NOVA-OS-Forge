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
| Rust                     |   102 | 1,454,462 |                 88.2% |
| PowerShell               |    11 |    39,577 |                  2.4% |
| Python                   |    13 |   146,950 |                  8.9% |
| Shell                    |    15 |     4,395 |                  0.3% |
| Linker Script            |     1 |     2,735 |                  0.2% |
| **All source languages** |   142 | 1,648,119 |                100.0% |

GitHub groups every language below 1% of counted bytes under
the name "Other". That covers Shell (0.3%), Linker Script (0.2%) here. GitHub
counts and classifies each one correctly; this page is the
accurate view.

## Summary

| Group                   | Files |      Bytes | Share of tracked bytes | Main types                       |
| ----------------------- | ----: | ---------: | ---------------------: | -------------------------------- |
| Kernel code             |   102 |  1,454,462 |                  10.9% | `.rs`                            |
| Host tooling            |    39 |    190,922 |                   1.4% | `.sh`, `.py`, `.ps1`             |
| Build and configuration |    41 |     60,018 |                   0.4% | `.toml`, `.json`, `no extension` |
| Third-party payloads    |    16 | 10,855,368 |                  81.3% | `.efi`, `.bin`, `.fd`            |
| Documentation           |    86 |    791,404 |                   5.9% | `.md`, `.svg`, `.txt`            |
| **All counted files**   |   284 | 13,352,174 |                 100.0% |                                  |

## Without binary payloads

Firmware and boot images are large. This table leaves out the
binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,
`.img`, `.elf`, `.svg`), so source and text are easier to compare.

| Group                   | Files |     Bytes | Share of tracked bytes |
| ----------------------- | ----: | --------: | ---------------------: |
| Kernel code             |   102 | 1,454,462 |                  53.4% |
| Host tooling            |    39 |   190,922 |                   7.0% |
| Build and configuration |    41 |    60,018 |                   2.2% |
| Third-party payloads    |    16 |   234,338 |                   8.6% |
| Documentation           |    86 |   784,743 |                  28.8% |
| **All text and source** |   284 | 2,724,483 |                 100.0% |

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
