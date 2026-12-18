# NOVA OS Third-Party Inventory

**Status:** Living document. Created 2026-12-10.
**Scope:** Every tracked file in this repository that NOVA contributors did not
write.

This inventory records what is present, where it came from, what license
applies, and what a redistributor must carry. It is a record, not legal
advice. See [`../LICENSES.md`](../LICENSES.md) for the project's own license
position.

---

## 1. Summary

| Component | Files | Version | License | Redistribution duty |
| --- | --- | --- | --- | --- |
| Limine bootloader payloads and source | 15 | 12.11.3 | BSD-2-Clause, plus per-component notices | Keep copyright, conditions and disclaimer; keep `3RDPARTY.md` |
| Limine Windows host utility | 1 binary + 1 notice | 12.11.3 | MinGW-w64 runtime exception text | Keep the MinGW-w64 notice with the binary |
| OVMF / EDK II firmware | 3 | `edk2-stable202605-r1` (prebuilt) | BSD-2-Clause-Patent | Keep the licence text and notice with any image |
| Spleen 8x16 bitmap font | 4 | 2.3.0 | BSD-2-Clause | Keep copyright, licence text and attribution with any redistribution |
| GNU GPL version 3 text | 1 | 3, 29 June 2007 | Verbatim license text, not modifiable | Ship unmodified |
| Creative Commons BY 4.0 text | 1 | 4.0 | Verbatim license deed | Ship unmodified |
| Rust crates (root workspace) | 29 locked packages | Pinned in `Cargo.lock` | MIT / Apache-2.0 / BSD-3-Clause / Unicode-3.0 | Follow each crate's licence; no crate source is vendored in this repository |
| Rust crates (host `devtools`) | 36 locked packages (10 beyond root) | Pinned in `devtools/Cargo.lock` | MIT / Apache-2.0 / BSD-3-Clause / Unicode-3.0 / LLVM-exception | Follow each crate's licence; host-only, not shipped in the ISO or kernel |

Rust crate source is not vendored in Git. Cargo downloads the exact versions
pinned in `Cargo.lock` and `devtools/Cargo.lock` from crates.io. The current
locked dependencies are recorded in section 6 and the review decision is in
[`DEPENDENCY-REVIEW.md`](DEPENDENCY-REVIEW.md).

---

## 2. Limine bootloader

**Origin:** <https://github.com/limine-bootloader/limine/releases/tag/v12.11.3>
**Version:** 12.11.3 binary package
**License text in repository:** [`../tools/limine/LICENSE`](../tools/limine/LICENSE)
**Per-component notices:** [`../tools/limine/3RDPARTY.md`](../tools/limine/3RDPARTY.md)

| Path | SHA-256 |
| --- | --- |
| `tools/limine/BOOTX64.EFI` | `fd626947031dda41f0c2f972c17d0efa8d703a4ca8098dbf10b9af55da564c68` |
| `tools/limine/BOOTIA32.EFI` | `f140a4b605fced122a60cca2cd588daec21968a18d063455e4e45cc471af5026` |
| `tools/limine/BOOTAA64.EFI` | `daede28eb2d98b51855679860c75f87bcfce7b40374381900c0c30584619d591` |
| `tools/limine/BOOTRISCV64.EFI` | `cb209dc0bd226fbc40d2e0cdc2e37351e498d653a4b11335d6c1d3bdb4f46f1f` |
| `tools/limine/BOOTLOONGARCH64.EFI` | `40528b4a7a8cb1749b97bdcc00958c87a8fa0fc828ef07f96e53d8db17743879` |
| `tools/limine/limine-uefi-cd.bin` | `f0dbf2ecc6796650c387df85bd66acb9c6ac60393fff7b8ba8ca899b9ee1876e` |
| `tools/limine/limine-bios-cd.bin` | `785bc222d47afb9e5b0927d2bc33969926761f46cadd31a0a5119a4a25127c19` |
| `tools/limine/limine-bios-pxe.bin` | `a46136690c1178a2b8b57d0a21e82df590b6c7ebb42bc4755bb168d554472d6f` |
| `tools/limine/limine-bios.sys` | `8a7007618388d8a5330dbc456f880b16942d43f3b6704b3421004476b76bb58f` |
| `tools/limine/limine.exe` | `9d060101c179b93b60dc3a986e7ccc848c2f2f273ba7c9b548e287daa8f460ae` |

Limine source files kept in the same package:

| Path | SHA-256 |
| --- | --- |
| `tools/limine/limine.c` | `069ccb6d22f712cf522e6200d15727fdd4e0fb469857c3f0915f7635d62da785` |
| `tools/limine/limine-bios-hdd.h` | `bc9d83d53baf9d1021f2107c5b143e4e5d0b151a5db4a821568e501392ba4bea` |
| `tools/limine/Makefile` | `bf65c6e9e26c9ec7a0e07054ad3cf7206e394cc12871f438c8b8b0e088a57ae2` |
| `tools/limine/LICENSE` | `f174b8ff78f6f8982a1fc992668f8486eb8cf598f6938923c22e9bb50f8338a8` |
| `tools/limine/3RDPARTY.md` | `5e5417b2443825e455b64b1a14a88b41573d04bdb7b49e8ad412be936974e920` |

`tools/limine/limine.c` and `tools/limine/limine-bios-hdd.h` are the protected
C source named by the owner. They are upstream files, unmodified, and must not
be edited or reformatted.

**Duties:**

- Keep the copyright notice, the conditions and the disclaimer in source and
  binary redistribution.
- Keep the per-component notices in `3RDPARTY.md` with any redistributed
  image.
- Do not relicense Limine code under the project's GPL-3.0-or-later terms.

Only `BOOTX64.EFI`, `limine-uefi-cd.bin` and the Windows `limine.exe` are used
by the build. The other architecture payloads are kept because the extracted
package is kept together and because `tools/` is protected.

---

## 3. MinGW-w64 runtime

| Path | SHA-256 |
| --- | --- |
| `tools/limine/limine-tool-windows-x86/limine.exe` | `9d060101c179b93b60dc3a986e7ccc848c2f2f273ba7c9b548e287daa8f460ae` |
| `tools/limine/limine-tool-windows-x86/COPYING.MinGW-w64-runtime.txt` | `1db8da07b436c68833c0673ffee3d9fcb2526047f3820b81661865dfedc79a1f` |

The Windows Limine utility links the MinGW-w64 runtime. The notice text in
`COPYING.MinGW-w64-runtime.txt` must travel with the executable if it is
redistributed.

---

## 4. OVMF / EDK II firmware

**Origin:** prebuilt `edk2-stable202605-r1` release from
<https://github.com/rust-osdev/ovmf-prebuilt/releases/tag/edk2-stable202605-r1>
**Referenced from:** [`../tools/README.md`](../tools/README.md)

| Path | SHA-256 |
| --- | --- |
| `tools/ovmf/x64/code.fd` | `f891b100aecb131adff4c8504cd39cab07b709efeea9be415feb1864a408b2d5` |
| `tools/ovmf/x64/vars.fd` | `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` |
| `tools/ovmf/x64/shell.efi` | `045c497402920ae83c8f5f501b48debdeefe2c051c0b778c87b8168b9708f083` |

**License text:** [`../licenses/EDK-II-BSD-2-Clause-Patent.txt`](../licenses/EDK-II-BSD-2-Clause-Patent.txt)

**License status.** EDK II is released under BSD-2-Clause-Patent. The exact
text is kept at
[`../licenses/EDK-II-BSD-2-Clause-Patent.txt`](../licenses/EDK-II-BSD-2-Clause-Patent.txt).
On 2026-12-11 the owner decided to keep the prebuilt payloads and to cite this
licence for them. A redistributed image must carry the licence text and this
notice.

**Duty for a redistributed image:**

1. Ship the BSD-2-Clause-Patent text with the image.
2. Keep the copyright and patent notice intact.
3. Do not relicense the firmware under the project's GPL-3.0-or-later terms.

This record states the project's position. It is not legal advice, and a later
upstream change to the prebuilt package terms must be checked again.

`tools/ovmf/x64/vars.fd` is writable virtual-machine state. Every test copies
it to a temporary file; the tracked template is never modified.

---

## 5. Spleen 8x16 bitmap font

**Origin:** <https://github.com/fcambus/spleen>

**Version:** 2.3.0 (`spleen-8x16.bdf`, updated 2026-11-30)

**Author:** Frederic Cambus; copyright (c) 2018-2026, see
[`AUTHORS`](../assets/fonts/spleen/AUTHORS)

**License:** BSD-2-Clause; text in
[`assets/fonts/spleen/LICENSE`](../assets/fonts/spleen/LICENSE)

| Path | SHA-256 |
| --- | --- |
| `assets/fonts/spleen/spleen-8x16.bdf` | `f74bbf03d508791629f3b0ba37926851a7c5cd78f4fc069e7a270447d82c48dd` |
| `assets/fonts/spleen/README.md` | `f84fe5674a920b89ad0372dc9ebfba53f4a45d098ce66a53c3a576cdcb4dce93` |
| `assets/fonts/spleen/LICENSE` | `0b1249652fddc84004f06eb8376e27e0178c0f552cd001fe15cb7bb5af4a8963` |
| `assets/fonts/spleen/AUTHORS` | `be3bbf507efb0befa8d464289467f081238adf9e25dd4a7e7b959fdea9a006f8` |

NOVA uses the printable ASCII glyphs (U+0020 to U+007E) in the Terminal;
the full BDF and conversion notes are kept under `assets/fonts/spleen/`.

**Duties:** Keep the copyright notice, BSD-2-Clause conditions and disclaimer,
and the author attribution with any redistribution of the font or derived
glyph table. Do not imply endorsement by the author. The font is not governed
by the project's GPL-3.0-or-later terms.

---

## 6. Rust crate dependencies

Direct dependencies approved for the current pre-desktop work:

| Crate | Version | License | Used by | Purpose |
| --- | --- | --- | --- | --- |
| `argon2` | 0.5.3 | MIT OR Apache-2.0 | `crates/accounts` (root) | Argon2id password and recovery-secret hashing with `alloc`, `password-hash` and `zeroize`; no custom password hashing |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | `crates/formats` (root), `devtools` | SHA-256 container, payload, manifest and repository digests |
| `ed25519-dalek` | 2.2.0 | BSD-3-Clause | `crates/formats` (root), `devtools` | Ed25519 signature verification (root, `zeroize` feature) and host test-key signing (`devtools`) |
| `getrandom` | 0.2.17 | MIT OR Apache-2.0 | `devtools` only | Host random source for development key generation; never part of the freestanding runtime |

Root `Cargo.lock` (29 external packages): `argon2`, `base64ct`, `blake2`,
`block-buffer`, `cfg-if`, `cpufeatures`, `crypto-common`,
`curve25519-dalek`, `curve25519-dalek-derive`, `digest`, `ed25519`, `ed25519-dalek`,
`fiat-crypto`, `generic-array`, `libc`, `password-hash`, `proc-macro2`, `quote`,
`rand_core`, `rustc_version`, `semver`, `sha2`, `signature`, `subtle`, `syn`
(2.0.119), `typenum`, `unicode-ident`, `version_check`, `zeroize`.

`devtools/Cargo.lock` (separate host workspace, 36 external packages) uses the
same crypto crates with `ed25519-dalek` default features and adds ten host-only
packages: `const-oid`, `der`, `getrandom`, `pkcs8`, `serde`, `serde_core`,
`serde_derive`, `spki`, `syn` (3.0.10) and `wasi`. It does not use `argon2`,
`blake2` or `password-hash`.

Licences in `Cargo.lock` metadata are permissive and compatible with the
project's GPL-3.0-or-later terms: MIT, Apache-2.0, BSD-3-Clause, BSD-1-Clause
(option in `fiat-crypto`), Unicode-3.0 (option in `unicode-ident`) and the
LLVM exception (option in `wasi`). No licence texts are copied into the
repository by Cargo. A redistributor of a built binary should collect the
required notices from the locked crate versions. See
[`DEPENDENCY-REVIEW.md`](DEPENDENCY-REVIEW.md) for the review record and
limitations.

---

## 7. License texts kept for the project's own terms

These are not third-party software. They are verbatim license documents that
the project relies on and must not modify.

| Path | Document | Note |
| --- | --- | --- |
| `LICENSE` | GNU General Public License version 3, 29 June 2007 | Verbatim text. The leading markdownlint comment was removed on 2026-12-11 with owner approval, so GitHub now detects GPL-3.0. Do not edit the legal text. |
| `licenses/CC-BY-4.0.txt` | Creative Commons Attribution 4.0 International | Verbatim license deed |

---

## 8. What is not third-party

For clarity, these NOVA-authored paths are not in this inventory:

- `kernel/`, `crates/`, `scripts/`, `boot/limine/limine.conf`.
- `README.md`, `PROJECT-STATUS.md`, `LICENSES.md`, `documentation/`.
- `tools/README.md` is a NOVA-written note that describes third-party
  payloads.

---

## 9. Adding a new third-party item

Add a row to section 1 and a section for the component. Record:

1. Exact origin URL and version or release tag.
2. Path in the repository and SHA-256 for every binary.
3. License name and the file that proves it.
4. Redistribution duties in plain language.
5. Any required notice text, and where it is kept.

If the license cannot be verified, do not add the file. Record it as an open
question instead.

[Back to top](#nova-os-third-party-inventory)
