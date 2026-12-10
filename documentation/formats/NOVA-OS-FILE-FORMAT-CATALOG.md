# NOVA OS File-Format Catalogue

**Status:** Planning inventory. No parser, codec, converter or compatibility
claim in this document is implemented.
**Written:** 2026-12-10. **Revised:** 2026-12-10 (expanded inventory and
licensing audit).
**Scope:** Established formats that NOVA should recognise, preserve, read,
write, import or export, the proposed native formats, extension collisions,
licensing and attribution duties, and implementation order.
**Related:** [`../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md),
[`../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md),
[`../applications/APPLICATION-ARCHITECTURE.md`](../applications/APPLICATION-ARCHITECTURE.md),
[`../storage/STORAGE-ARCHITECTURE.md`](../storage/STORAGE-ARCHITECTURE.md),
[`../../ROADMAP.md`](../../ROADMAP.md),
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md),
[`../../LICENSES.md`](../../LICENSES.md).

> **No implementation claim.** A class or target below says what NOVA might do.
> It does not say what NOVA does today. NOVA has no file system, no user space
> and no file parser. Every row is **catalogued only**. No row is planned,
> implemented or verified.
>
> **No approval claim.** The owner has not approved any format, parser, codec or
> target level in this document. The proposed native extensions are designs, not
> decisions.
>
> **Legal status.** This document records licensing and patent information for
> engineering planning. It is not legal advice. Items marked **legal review**
> must be checked by a qualified lawyer before distribution.

## 1. Purpose

This catalogue answers five questions:

1. Which formats should NOVA create itself?
2. Which established formats should it recognise, preserve, read, write or
   convert?
3. Which extensions and signatures are ambiguous, duplicated or risky?
4. What licence, attribution and patent duties apply to each family?
5. In what order should format support arrive?

It is a reference for design and review. It is not a specification for any
format, and it approves no parser. The architecture that uses this catalogue is
[`FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md).
That plan defines the format service, the F0 to F5 capability levels, the
security model and the staged FF0 to FF9 plan.

## 2. How to read this catalogue

### 2.1 Columns

The family tables use the same columns:

| Column | Meaning |
| --- | --- |
| **Ext** | Extension, file form or directory bundle. More than one alias can share a row. |
| **Format** | The established name. A container and its codecs are named separately. |
| **Kind** | Document, container, codec, archive, database, executable, bundle, and so on. |
| **Class** | Handling class from section 3.1: C, P, R or U. |
| **Target** | Intended F0 to F5 level **if the owner later approves the work**. `-` means no target yet. |
| **Cx** | Technical complexity: L low, M medium, H high, VH very high. |
| **Pri** | Priority for planning: P1 first, P2 next, P3 later, P4 far, P5 unlikely. |

Abbreviations for the class: **C** Compatible, **P** Preserve, **R** Recognise,
**U** Unsupported. Rows marked C or P are always also recognised, so they are
not marked R as well.

### 2.2 Status vocabulary

These four words are not interchangeable:

1. **Catalogued** — the format is in this inventory. That is all. Every row in
   this revision is catalogued only.
2. **Planned** — the owner has approved an intended support target. No row has
   this status.
3. **Implemented** — code exists in NOVA. No row has this status.
4. **Verified** — the implementation passed the agreed tests. No row has this
   status.

A target level is a proposal. It is not a plan until it is approved. A design
document is not an implementation. A test corpus is not verification.

### 2.3 Preservation rule

A format that NOVA cannot interpret is still stored, copied, moved and deleted
byte for byte. Preservation is the default. Interpretation is the exception.
The future file system must not rewrite a file it does not understand.

## 3. Classification

### 3.1 Handling classes

These classes describe the kind of support. They are separate from the F0 to F5
capability levels. A format can be recognised at F0 and still have no reader.

| Class | Meaning | Evidence needed before the claim |
| --- | --- | --- |
| **Native** | NOVA has its own implementation, usually because NOVA defined the format. | A published specification, a reference parser and conformance tests. |
| **Compatible** | NOVA reads or writes the format through a parser, library, codec, converter or compatibility layer. | A parser record with version and licence, plus a test corpus. |
| **Preserve** | NOVA can store, copy, move and delete the file without interpreting it. | A byte-for-byte round-trip test. |
| **Recognise** | NOVA can identify the type and report basic information or a warning. | A detection test with minimal, real and malformed samples. |
| **Unsupported** | NOVA does not handle the format. | A stated limitation. No silent failure. |

Rules:

- A category is never called supported because one format in it is supported.
- "Compatible" is not a promise of full fidelity. State the level and the known
  losses.
- A viewer is not an editor. A converter is not an editor.
- A file that cannot be interpreted is still preserved unless the user deletes
  it.

### 3.2 Capability levels F0 to F5

The definitions are owned by the compatibility plan and repeated here for
convenience. They must not drift apart.

| Level | Name | Meaning | Test |
| --- | --- | --- | --- |
| F0 | Recognise | NOVA identifies the type and shows an icon. | MIME sniffing test |
| F1 | Preview | A thumbnail or short summary is shown. | sample corpus |
| F2 | Read | Content opens in a viewer with correct text and layout basics. | visual and structural check |
| F3 | Import | Content converts into a NOVA document model, and known loss is reported. | round-trip report |
| F4 | Export | NOVA writes the format from its document model. | open the result in another tool |
| F5 | Edit | The format can be edited and saved without leaving NOVA. | save and reopen test |

A format is never called "supported" without its level. Lossy operations must
report what is lost. F5 is not promised for every format. Many formats will
never pass F2.

### 3.3 Detection rule

Content first, extension second, MIME type third. The extension is a hint. The
magic signature is evidence. The MIME type is a label that can be wrong. A file
is never executed or parsed merely because its extension says so.

## 4. Native NOVA formats

### 4.1 Policy

A native format is justified only when one of these is true:

- no established format can carry the required semantics;
- the data is security-sensitive and needs a NOVA-defined envelope;
- the format is a system object, not a document for exchange.

The family below is a design inventory. It is not approved, and no format in it
has a specification. Several entries need review before they earn a place. The
table separates the **handling class** (all are Native, proposed) from the
**review state** (essential, optional, experimental or review). This resolves
the earlier ambiguity where "Class" held values such as essential.

### 4.2 Proposed family

| Extension | Proposed purpose | Kind | Handling class | Review state | Notes |
| --- | --- | --- | --- | --- | --- |
| `.nxe` | Executable program | binary | Native (proposed) | essential | needs a loader and ABI; not before user space |
| `.nlb` | Shared or static library | binary | Native (proposed) | essential | link model not decided |
| `.nsl` | Script source | text | Native (proposed) | optional | language not chosen |
| `.nmd` | Loadable module | binary | Native (proposed) | optional | overlaps `.nob`; resolve before use |
| `.nsrv` | Service definition | text | Native (proposed) | optional | declarative service manifest |
| `.nsc` | Script or configuration? | text | Native (proposed) | review | overlaps `.nsl`; define or remove |
| `.nbc` | Bytecode | binary | Native (proposed) | optional | only if a VM is chosen |
| `.nxp` | Application package | container | Native (proposed) | essential | must define signing and dependencies |
| `.nman` | Package or component manifest | text | Native (proposed) | essential | versioned schema |
| `.nob` | Object file | binary | Native (proposed) | optional | ELF may be better; review |
| `.nsm` | Assembly module? | binary | Native (proposed) | review | purpose not defined |
| `.nrc` | Resource bundle | binary | Native (proposed) | optional | collision check needed |
| `.nlo` | Loader object? | binary | Native (proposed) | review | purpose not defined |
| `.nui` | User-interface definition | text | Native (proposed) | optional | declarative UI; toolkit not designed |
| `.nlc` | Licence text | text | Native (proposed) | essential | machine-readable licence record |
| `.nsig` | Detached signature | binary | Native (proposed) | essential | algorithm and envelope not chosen |
| `.ncf` | System configuration | text | Native (proposed) | essential | TOML may be enough; review first |
| `.nst` | Application or system state | binary | Native (proposed) | optional | must be crash-safe |
| `.nrx` | Registry or settings store | binary | Native (proposed) | review | a database may be a better fit |
| `.nenv` | Environment definition | text | Native (proposed) | optional | avoid secrets in plain text |
| `.nusr` | User profile | binary | Native (proposed) | essential | personal data; needs access control |
| `.nlg` | Log file | text | Native (proposed) | optional | rotation and privacy rules needed |
| `.njrn` | Journal | binary | Native (proposed) | essential | crash recovery and ordering |
| `.ncrd` | Credential record | binary | Native (proposed) | essential | encrypted and access-controlled |
| `.nbx` | Mailbox? | binary | Native (proposed) | review | purpose not defined |
| `.nfw` | Firewall rules | text | Native (proposed) | optional | policy language not designed |
| `.nup` | Update package | container | Native (proposed) | essential | signing, rollback and version rules |
| `.npl` | Policy file | text | Native (proposed) | optional | name overlaps `.nplst` |
| `.nky` | Key material | binary | Native (proposed) | essential | never log or export in clear text |
| `.ncrt` | Certificate | binary | Native (proposed) | essential | X.509 may be enough; review |
| `.ntask` | Scheduled task | text | Native (proposed) | optional | permission model needed |
| `.nidx` | Index file | binary | Native (proposed) | optional | format tied to its consumer |
| `.ncch` | Cache entry | binary | Native (proposed) | optional | disposable by definition |
| `.nlck` | Lock file | binary | Native (proposed) | optional | must be safe after a crash |
| `.ntmp` | Temporary file | binary | Native (proposed) | optional | never committed or backed up |
| `.nswp` | Swap file | binary | Native (proposed) | optional | meaningless without paging |
| `.nhib` | Hibernation image | binary | Native (proposed) | optional | meaningless without paging |
| `.nsdb` | Native database | binary | Native (proposed) | essential | only if SQLite is not chosen; review |
| `.ndat` | Generic data file | binary | Native (proposed) | review | weak purpose; prefer a defined format |
| `.ntx` | Text document | text | Native (proposed) | optional | Markdown or plain text may be enough |
| `.ngr` | Graphic? | binary | Native (proposed) | review | established images should win |
| `.npr` | Presentation or project? | container | Native (proposed) | review | name overlaps `.nprj` |
| `.nbook` | Book or notebook | container | Native (proposed) | optional | EPUB may be enough |
| `.nfm` | Form definition | text | Native (proposed) | optional | schema and renderer needed |
| `.ncon` | Contact record | text | Native (proposed) | optional | vCard may be enough |
| `.ncal` | Calendar record | text | Native (proposed) | optional | iCalendar may be enough |
| `.nmsg` | Message record | text | Native (proposed) | optional | email standards may be enough |
| `.nmg` | Image? | binary | Native (proposed) | review | established images should win |
| `.nic` | Icon | binary | Native (proposed) | review | ICO, PNG or SVG may be enough |
| `.nthm` | Theme | container | Native (proposed) | optional | manifest plus assets |
| `.nwp` | Wallpaper | binary | Native (proposed) | review | PNG or JPEG may be enough |
| `.ncu` | Cursor? | binary | Native (proposed) | review | purpose not defined |
| `.nsnd` | Sound pack? | container | Native (proposed) | review | must not become an audio codec |
| `.n3d` | 3D scene or asset | binary | Native (proposed) | optional | glTF may be enough; review |
| `.ntex` | Texture | binary | Native (proposed) | optional | PNG or KTX may be enough |
| `.nsub` | Subtitle | text | Native (proposed) | review | SRT and WebVTT already exist |
| `.nplst` | Playlist | text | Native (proposed) | optional | M3U may be enough |
| `.nva` | Archive | container | Native (proposed) | essential | only if ZIP and TAR are not enough |
| `.nzp` | Compressed archive | container | Native (proposed) | review | ZIP and 7Z already exist |
| `.nsfx` | Self-extracting package | binary | Native (proposed) | optional | executable plus archive; high risk |
| `.nbu` | Backup set | container | Native (proposed) | essential | versioning and integrity rules |
| `.ndi` | Disk image | binary | Native (proposed) | essential | must state sector size and layout |
| `.nvi` | Virtual-machine image | binary | Native (proposed) | optional | QCOW2 and VMDK already exist |
| `.nsn` | Snapshot | binary | Native (proposed) | optional | copy-on-write model not designed |
| `.nprj` | Project file | text | Native (proposed) | optional | build semantics stay outside it |
| `.nwsp` | Workspace file | text | Native (proposed) | optional | paths and trust rules needed |
| `.nbld` | Build definition | text | Native (proposed) | optional | Cargo is the build system |
| `.ntst` | Test definition | text | Native (proposed) | optional | test runner not designed |
| `.ndoc` | Documentation source | text | Native (proposed) | optional | Markdown may be enough |
| `.npat` | Pattern or patch? | binary | Native (proposed) | review | purpose not defined |
| `.nlk` | Shortcut | binary | Native (proposed) | optional | must not be executable |
| `.nmt` | Mount point definition? | text | Native (proposed) | review | purpose not defined |

### 4.3 Common design requirements

Every native format that survives review must define all of these before a
parser is written:

| Requirement | What must be decided |
| --- | --- |
| Purpose | The exact job, and why an established format cannot do it |
| Shape | One file or container; embedded files and their ordering |
| Encoding | Text (UTF-8 expected) or binary; byte order if binary |
| Signature | Whether a magic value is needed, and how false positives are avoided |
| Version | Major and minor rules, and how old readers reject new data safely |
| Header | Fixed fields, variable fields, alignment and size limits |
| Metadata | Required and optional fields, types and ownership |
| Compression | None, or a named established algorithm with limits |
| Encryption | None, or a named construction with key handling rules |
| Signing | None, or a named signature envelope and trust model |
| Compatibility | Forward and backward rules, and the downgrade behaviour |
| Recovery | Behaviour after truncation, corruption and interrupted writes |
| Security | Parser limits, secret handling, and what is never logged |
| Tests | Minimal, real, malformed, truncated and hostile samples |

No byte sequence is specified in this document. The words above are
requirements, not a format.

### 4.4 Native formats that need a decision

| Issue | Entries | Action |
| --- | --- | --- |
| Same job, two names | `.nsc`, `.nsl` | Define one script format or remove `.nsc`. |
| Same job, two names | `.nmd`, `.nob` | Decide whether a module and an object are different. |
| Name overlap | `.npr`, `.nprj` | Rename one before adoption. |
| Name overlap | `.npl`, `.nplst` | Rename one before adoption. |
| Established format exists | `.nmg`, `.nic`, `.nwp`, `.nsub` | Keep only if the native file carries extra semantics. |
| No custom media | `.nsnd`, `.n3d`, `.ntex` | Keep only as asset containers, never as codecs. |
| No custom formats | `.nzp`, `.nvi` | ZIP and QCOW2 already exist; remove unless a real gap is shown. |
| Weak purpose | `.ndat`, `.ncu`, `.nmt`, `.npat`, `.nsm`, `.nlo`, `.nrx`, `.ngr` | Define the job or remove the entry. |

### 4.5 Removed custom media extensions

These proposed extensions are removed. NOVA will not define custom audio,
video or font formats.

| Extension | Former proposal | Decision |
| --- | --- | --- |
| `.nav` | Native audio | Removed. Use WAV, FLAC, MP3, Ogg, Opus or AAC. |
| `.nvd` | Native video | Removed. Use MP4, WebM or MKV with established codecs. |
| `.nfn` | Native font | Removed. Use TrueType, OpenType, WOFF or WOFF2. |

## 5. Documents, text, ebooks and publishing

Editable documents, fixed-layout documents, templates, markup and ebooks are
different jobs. A format may be readable but not editable. A container is named
where it is a ZIP or XML package.

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.txt`, `.text` | Plain text | text | C | F2 | L | P1 |
| `.md`, `.markdown` | Markdown | markup | C | F3 | L | P1 |
| `.mdx` | MDX (Markdown with JSX) | markup | R | F0 | M | P4 |
| `.rst` | reStructuredText | markup | R | F0 | L | P3 |
| `.adoc`, `.asciidoc` | AsciiDoc | markup | R | F0 | M | P3 |
| `.org` | Org mode | markup | R | F0 | L | P4 |
| `.html`, `.htm` | HTML | markup | C | F2 (safe subset) | M | P2 |
| `.xhtml` | XHTML | markup | C | F2 | M | P3 |
| `.xml` | XML | markup | C | F2 | M | P2 |
| `.rtf` | Rich Text Format | editable text | C | F2 | M | P3 |
| `.docx` | Office Open XML document (ZIP + XML) | editable document | C | F3 read, F4 write | H | P3 |
| `.docm` | Macro-enabled DOCX | editable document | P | F0 | H | P3 |
| `.dotx`, `.dot` | Word template | template | P | F0 | M | P4 |
| `.odt` | OpenDocument text (ZIP + XML) | editable document | C | F3 read, F4 write | M | P2 |
| `.ott` | OpenDocument text template | template | P | F0 | M | P4 |
| `.fodt` | Flat OpenDocument text (XML) | editable document | C | F3 | M | P4 |
| `.doc` | Word binary (OLE CFB) | editable document | P | F0 | VH | P5 |
| `.abw` | AbiWord document (XML) | editable document | P | F0 | M | P4 |
| `.sxw` | OpenOffice.org 1.x text | editable document | P | F0 | H | P5 |
| `.wpd` | WordPerfect | editable document | P | F0 | H | P5 |
| `.hwp`, `.hwpx` | Hangul word processor | editable document | P | F0 | H | P5 |
| `.pages` | Apple Pages (ZIP bundle) | editable document | P | F0 | H | P4 |
| `.tex`, `.latex`, `.ltx` | LaTeX source | markup | R | F0 | M | P3 |
| `.bib` | BibTeX database | text data | R | F0 | L | P4 |
| `.epub` | EPUB 2/3 (ZIP + XHTML) | ebook | C | F2 read, F3 import | M | P2 |
| `.mobi` | Mobipocket ebook | ebook | P | F0 | H | P4 |
| `.azw3` | Amazon KF8 ebook | ebook | P | F0 | H | P4 |
| `.kfx` | Amazon KFX ebook | ebook | P | F0 | VH | P5 |
| `.fb2` | FictionBook XML | ebook | R | F0 | M | P4 |
| `.cbz` | Comic archive (ZIP) | ebook archive | C | F1 | L | P4 |
| `.cbr` | Comic archive (RAR) | ebook archive | P | F0 | M | P4 |
| `.chm` | Compiled HTML Help | help archive | P | F0 | H | P5 |
| `.hlp` | Windows Help | help archive | P | F0 | H | P5 |
| `.mht`, `.mhtml` | MIME HTML archive | document archive | P | F0 | M | P4 |
| `.xps`, `.oxps` | XML Paper Specification | fixed layout | P | F0 | M | P4 |

Notes:

- DOCX, DOCM, DOTX, ODT, OTT, EPUB, Pages, CBZ and MHT are ZIP or OLE
  containers with inner parts. Detection must look inside the container.
- Macros are never executed. Macro-enabled files are preserved and opened with
  macros disabled if a reader exists.
- MOBI, AZW3 and KFX have no public specification. They are preserve-only.
  Removing DRM is not a format-support feature.
- Legacy binary formats (DOC, WPD, SXW, HWP, CHM, HLP) are high-risk parsers and
  come after the open XML formats.
- PDF, PostScript and DjVu are in section 7.

## 6. Office documents: spreadsheets and presentations

### 6.1 Spreadsheets

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.csv` | Comma-separated values | data exchange | C | F3 | L | P1 |
| `.tsv`, `.tab` | Tab-separated values | data exchange | C | F3 | L | P1 |
| `.xlsx` | Office Open XML workbook (ZIP + XML) | workbook | C | F3 read, F4 write | H | P3 |
| `.xlsm` | Macro-enabled XLSX | workbook | P | F0 | H | P4 |
| `.xlsb` | Binary workbook in ZIP | workbook | P | F0 | VH | P5 |
| `.xls` | Excel binary (OLE CFB) | workbook | P | F0 | VH | P5 |
| `.xltx`, `.xlt` | Excel template | template | P | F0 | M | P4 |
| `.ods` | OpenDocument spreadsheet (ZIP + XML) | workbook | C | F3 read, F4 write | M | P2 |
| `.ots` | OpenDocument spreadsheet template | template | P | F0 | M | P4 |
| `.fods` | Flat OpenDocument spreadsheet (XML) | workbook | C | F3 | M | P4 |
| `.numbers` | Apple Numbers (ZIP bundle) | workbook | P | F0 | H | P4 |
| `.slk`, `.sylk` | SYLK | data exchange | R | F0 | L | P4 |
| `.dif` | Data Interchange Format | data exchange | R | F0 | L | P4 |
| `.wk1`, `.wks`, `.123` | Lotus 1-2-3 | workbook | P | F0 | H | P5 |
| `.gnumeric` | Gnumeric (XML) | workbook | R | F0 | M | P4 |

Formula evaluation is a separate project. A reader can show formulas and cached
values without a calculation engine.

### 6.2 Presentations

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.pptx` | Office Open XML presentation (ZIP + XML) | presentation | C | F2 read, F4 write | H | P4 |
| `.pptm` | Macro-enabled PPTX | presentation | P | F0 | H | P4 |
| `.ppsx`, `.pps` | Slide show | presentation | P | F0 | M | P4 |
| `.potx`, `.pot` | PowerPoint template | template | P | F0 | M | P4 |
| `.ppt` | PowerPoint binary (OLE CFB) | presentation | P | F0 | VH | P5 |
| `.odp` | OpenDocument presentation (ZIP + XML) | presentation | C | F2 read, F4 write | H | P4 |
| `.otp` | OpenDocument presentation template | template | P | F0 | M | P4 |
| `.fodp` | Flat OpenDocument presentation (XML) | presentation | C | F2 | M | P5 |
| `.key` | Apple Keynote (ZIP bundle) | presentation | P | F0 | H | P4 |

Presentations are the most layout-sensitive family. They reuse the document
model for text and the image decoders for media. Font substitution and layout
fidelity are the hard parts, not the ZIP container.

## 7. PDF and page-description formats

A PDF file is a page-description program, not a word-processing document. A
PDF/A, PDF/X or PDF/UA file is a profile of PDF, not a different container.

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.pdf` | Portable Document Format (ISO 32000) | page description | C | F2 read-only renderer | H | P4 |
| `.pdf` | PDF/A archival profile (ISO 19005) | page description | C | F1 verify profile | H | P4 |
| `.pdf` | PDF/X print profile (ISO 15930) | page description | C | F1 verify profile | H | P4 |
| `.pdf` | PDF/UA accessibility profile (ISO 14289) | page description | R | F0 report profile | H | P4 |
| `.ps` | PostScript | page description | P | F0 | H | P5 |
| `.eps`, `.epsf` | Encapsulated PostScript | page description | P | F0 | H | P5 |
| `.xps`, `.oxps` | XML Paper Specification | fixed layout | P | F0 | M | P4 |
| `.djvu`, `.djv` | DjVu | scanned document | P | F0 | H | P4 |
| `.cgm` | Computer Graphics Metafile | vector metafile | P | F0 | M | P5 |

Security: PDF JavaScript, embedded files, launch actions, external references
and malformed xref tables are hostile-input risks. A PDF viewer is a sandboxed
renderer, not an interpreter with network or file access. PostScript and EPS are
programs; NOVA does not run them.

## 8. Raster images

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.png` | PNG | lossless raster | C | F1 preview, F2 read | L | P1 |
| `.apng` | Animated PNG | animated raster | C | F1 | M | P3 |
| `.jpg`, `.jpeg`, `.jpe` | JPEG | lossy raster | C | F1 preview, F2 read | L | P1 |
| `.jfif` | JPEG File Interchange Format | lossy raster | C | F1 | L | P3 |
| `.jp2`, `.j2k`, `.jpx`, `.jpf`, `.jpm` | JPEG 2000 family | wavelet raster | P | F0 | H | P4 |
| `.jxl` | JPEG XL | lossless or lossy raster | P | F0 | H | P4 |
| `.gif` | GIF | indexed raster, animation | C | F1 | L | P2 |
| `.bmp`, `.dib` | Windows bitmap | uncompressed raster | C | F1 | L | P3 |
| `.tif`, `.tiff` | TIFF | raster container | C | F1, F2 with limits | M | P3 |
| `.webp` | WebP | lossy or lossless raster | C | F1 | M | P2 |
| `.avif` | AVIF (AV1 image in HEIF container) | raster container | P | F0 | H | P4 |
| `.heic`, `.heif` | HEIF (HEVC or AV1 image) | raster container | P | F0 | H | P4 |
| `.ico` | Windows icon | raster container | R | F1 | L | P3 |
| `.cur` | Windows cursor | raster container | R | F1 | L | P4 |
| `.ani` | Windows animated cursor | animated raster | P | F0 | M | P5 |
| `.tga` | Targa | raster | P | F0 | L | P4 |
| `.psd` | Photoshop document | layered raster | P | F0 | H | P4 |
| `.psb` | Photoshop large document | layered raster | P | F0 | H | P4 |
| `.xcf` | GIMP document | layered raster | P | F0 | H | P4 |
| `.exr` | OpenEXR | HDR raster | P | F0 | H | P4 |
| `.hdr`, `.pic` | Radiance HDR | HDR raster | P | F0 | M | P4 |
| `.ppm`, `.pgm`, `.pbm`, `.pnm` | Netpbm | uncompressed raster | C | F1 | L | P3 |
| `.pcx` | PC Paintbrush | indexed raster | P | F0 | L | P5 |
| `.dds` | DirectDraw Surface | GPU texture container | P | F0 | M | P4 |
| `.ktx`, `.ktx2` | Khronos Texture | GPU texture container | P | F0 | M | P3 |
| `.wdp`, `.jxr` | JPEG XR | HDR raster | P | F0 | H | P5 |
| `.qoi` | Quite OK Image | lossless raster | R | F0 | L | P5 |

Notes:

- PNG, JPEG and GIF are the first decoders because they are well documented and
  widely tested. TIFF has many variants and compression schemes, so the first
  target is a bounded subset, not every TIFF in existence.
- AVIF and HEIC are containers: the image codec (AV1 or HEVC) and the container
  are separate. A container reader without a codec gives thumbnails only.
- PSD, PSB and XCF are layered editors' documents. Preserve them; do not promise
  full layer fidelity.
- Image decoders are a common source of memory-safety bugs. They run sandboxed
  with output size caps.

## 9. Vector graphics

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.svg`, `.svgz` | SVG (XML, optional gzip) | vector | C | F1 preview | M | P3 |
| `.odg` | OpenDocument graphics (ZIP + XML) | vector drawing | C | F2 | M | P4 |
| `.otg` | OpenDocument graphics template | template | P | F0 | M | P4 |
| `.fodg` | Flat OpenDocument graphics (XML) | vector drawing | C | F2 | M | P5 |
| `.sxd` | OpenOffice.org 1.x drawing | legacy vector | P | F0 | H | P5 |
| `.ai` | Adobe Illustrator | vector document | P | F0 | H | P4 |
| `.cdr` | CorelDRAW | vector document | P | F0 | H | P4 |
| `.wmf`, `.emf` | Windows metafile | vector metafile | P | F0 | M | P4 |
| `.cgm` | Computer Graphics Metafile | vector metafile | P | F0 | M | P5 |
| `.eps` | Encapsulated PostScript | vector page | P | F0 | H | P5 |

SVG is not a safe image format by default: it can contain scripts, external
references, CSS and fonts. A renderer uses a restricted profile, blocks network
access and never runs script.

## 10. Camera RAW and professional image formats

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.dng` | Adobe Digital Negative | RAW container | P | F1 with limits | H | P4 |
| `.cr2` | Canon RAW 2 | RAW | P | F0 | H | P4 |
| `.cr3` | Canon RAW 3 | RAW container | P | F0 | H | P4 |
| `.crw` | Canon RAW (legacy) | RAW | P | F0 | H | P5 |
| `.nef`, `.nrw` | Nikon RAW | RAW | P | F0 | H | P4 |
| `.arw`, `.srf`, `.sr2` | Sony RAW | RAW | P | F0 | H | P4 |
| `.orf` | Olympus RAW | RAW | P | F0 | H | P4 |
| `.rw2` | Panasonic RAW | RAW | P | F0 | H | P4 |
| `.raf` | Fujifilm RAW | RAW | P | F0 | H | P4 |
| `.pef` | Pentax RAW | RAW | P | F0 | H | P4 |
| `.srw` | Samsung RAW | RAW | P | F0 | H | P4 |
| `.x3f` | Sigma Foveon RAW | RAW | P | F0 | VH | P5 |
| `.3fr`, `.fff` | Hasselblad RAW | RAW | P | F0 | H | P5 |
| `.rwl` | Leica RAW | RAW | P | F0 | H | P5 |
| `.mrw` | Minolta RAW | RAW | P | F0 | H | P5 |
| `.mos` | Leaf RAW | RAW | P | F0 | H | P5 |
| `.erf` | Epson RAW | RAW | P | F0 | H | P5 |
| `.kdc`, `.dcr` | Kodak RAW | RAW | P | F0 | H | P5 |
| `.iiq` | Phase One RAW | RAW | P | F0 | H | P5 |

RAW decoding is a specialised library concern. Demosaicing, colour matrices,
lens profiles and camera-specific metadata are not file-format problems alone.
The catalogue does not assume that a RAW file can be rendered correctly, and it
does not promise a camera support list.

## 11. Audio

No custom NOVA audio format exists or will be created. `.nav` is removed. A
container and a codec are different things.

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.wav`, `.wave` | RIFF WAVE | uncompressed container | C | F2 play | L | P1 |
| `.bwf` | Broadcast Wave | uncompressed container | R | F0 | L | P4 |
| `.rf64` | RF64 wave (over 4 GiB) | uncompressed container | R | F0 | M | P4 |
| `.aiff`, `.aif`, `.aifc` | AIFF / AIFF-C | uncompressed container | C | F2 play | L | P2 |
| `.au`, `.snd` | Sun/NeXT audio | uncompressed container | P | F0 | L | P4 |
| `.caf` | Core Audio Format | container | P | F0 | M | P4 |
| `.w64` | Sony Wave64 | container | P | F0 | L | P5 |
| `.flac` | FLAC | lossless codec | C | F2 play | L | P1 |
| `.alac` | Apple Lossless (usually in M4A) | lossless codec | P | F0 | M | P4 |
| `.ape` | Monkey's Audio | lossless codec | P | F0 | M | P5 |
| `.wv` | WavPack | lossless codec | P | F0 | M | P5 |
| `.tta` | True Audio | lossless codec | P | F0 | M | P5 |
| `.tak` | TAK | lossless codec | P | F0 | H | P5 |
| `.shn` | Shorten | lossless codec (legacy) | P | F0 | M | P5 |
| `.ofr` | OptimFROG | lossless codec | P | F0 | H | P5 |
| `.mp3` | MPEG audio layer III | lossy codec | C | F2 play | M | P2 |
| `.mp2` | MPEG audio layer II | lossy codec | P | F0 | M | P4 |
| `.aac` | AAC (raw stream) | lossy codec | P | F0 | H | P4 |
| `.m4a` | MPEG-4 audio (AAC or ALAC) | container | C | F2 play | M | P3 |
| `.m4b` | MPEG-4 audiobook | container | P | F0 | M | P4 |
| `.ogg`, `.oga` | Ogg (Vorbis, Opus, FLAC or Theora) | container | C | F2 play | M | P2 |
| `.opus` | Opus (Ogg or raw) | lossy codec | C | F2 play | L | P2 |
| `.spx` | Speex (Ogg) | speech codec | P | F0 | L | P5 |
| `.wma` | Windows Media Audio | lossy codec | P | F0 | H | P5 |
| `.amr`, `.awb` | Adaptive Multi-Rate | speech codec | P | F0 | M | P5 |
| `.ac3` | Dolby Digital (AC-3) | lossy codec | P | F0 | M | P4 |
| `.eac3`, `.ec3` | Dolby Digital Plus (E-AC-3) | lossy codec | P | F0 | M | P4 |
| `.dts` | DTS Coherent Acoustics | lossy codec | P | F0 | H | P5 |
| `.mka` | Matroska audio | container | P | F0 | M | P4 |
| `.mid`, `.midi` | Standard MIDI file | event data | R | F0 | L | P3 |
| `.rmi` | RIFF MIDI | event data | R | F0 | L | P4 |
| `.mod`, `.xm`, `.s3m`, `.it` | Tracker modules | sample + sequence | P | F0 | M | P4 |
| `.mptm` | OpenMPT module | sample + sequence | P | F0 | M | P5 |
| `.dsf`, `.dff` | DSD stream | high-resolution audio | P | F0 | H | P5 |
| `.gsm` | GSM speech | speech codec | P | F0 | M | P5 |
| `.voc` | Creative Voice | legacy audio | P | F0 | L | P5 |
| `.mpc` | Musepack | lossy codec | P | F0 | M | P5 |
| `.mp4` | MPEG-4 audio-only | container | C | F2 | M | P4 |

Notes:

- WAV, AIFF and CAF are containers; the sample encoding inside can vary (PCM,
  float, ADPCM, A-law, mu-law).
- Ogg is a container. Vorbis, Opus, FLAC and Theora are payloads. `.ogg` does
  not identify the codec.
- `.m4a` can hold AAC or ALAC. `.mp4` can hold audio only, video, or both.
- MIDI is not audio. It is event data that needs a synthesiser.
- Tracker modules are not a single format. Each has its own effects and pattern
  semantics.
- AC-3, E-AC-3 and DTS have patent and commercial licensing questions. See the
  licensing register.

## 12. Video, containers and streaming

No custom NOVA video format exists or will be created. `.nvd` is removed. A
container and a codec are different things.

| Ext | Container or form | Common codecs | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.mp4` | MPEG-4 Part 14 (ISO BMFF) | H.264, H.265, AV1, MPEG-4 | C | F2 play | H | P4 |
| `.m4v` | MPEG-4 video | H.264 | P | F0 | H | P4 |
| `.f4v` | Flash MP4 video | H.264 | P | F0 | H | P5 |
| `.mkv` | Matroska | almost any | C | F2 play | H | P4 |
| `.mk3d` | Matroska 3D | stereoscopic | P | F0 | H | P5 |
| `.webm` | WebM (Matroska subset) | VP8, VP9, AV1, Vorbis, Opus | C | F2 play | H | P3 |
| `.avi` | AVI (RIFF) | many legacy | P | F0 | M | P4 |
| `.mov`, `.qt` | QuickTime | H.264, ProRes, others | P | F0 | H | P4 |
| `.wmv` | ASF / Windows Media Video | WMV | P | F0 | H | P5 |
| `.asf` | Advanced Systems Format | WMA, WMV | P | F0 | H | P5 |
| `.flv` | Flash Video | H.264, Sorenson Spark | P | F0 | M | P5 |
| `.mpg`, `.mpeg`, `.mpe` | MPEG program stream | MPEG-1, MPEG-2 | P | F0 | M | P4 |
| `.ts`, `.m2ts`, `.mts` | MPEG transport stream | H.264, H.265, MPEG-2 | P | F0 | H | P4 |
| `.3gp`, `.3g2` | 3GPP / 3GPP2 | H.263, H.264, AAC | P | F0 | M | P5 |
| `.ogv` | Ogg video | Theora | P | F0 | M | P5 |
| `.ogm` | Ogg media | multiple | P | F0 | M | P5 |
| `.vob` | DVD video object | MPEG-2 | P | F0 | H | P5 |
| `.mxf` | Material Exchange Format | professional codecs | P | F0 | H | P5 |
| `.rm`, `.rmvb` | RealMedia | RealVideo | P | F0 | H | P5 |
| `.divx` | DivX (usually AVI or MP4) | MPEG-4 Part 2 | P | F0 | M | P5 |
| `.dv` | DV stream | DV | P | F0 | M | P5 |
| `.m3u8` | HLS playlist (UTF-8 M3U) | any HLS codec | R | F0 | M | P4 |
| `.mpd` | MPEG-DASH manifest (XML) | any DASH codec | R | F0 | M | P4 |
| `.ism`, `.ismc` | Smooth Streaming manifest | VC-1, H.264 | R | F0 | M | P5 |

Common codecs, named separately from containers:

| Codec | Kind | Notes |
| --- | --- | --- |
| H.264 / AVC | video codec | ITU-T H.264 and ISO/IEC 14496-10 |
| H.265 / HEVC | video codec | ITU-T H.265 and ISO/IEC 23008-2 |
| H.266 / VVC | video codec | ITU-T H.266 and ISO/IEC 23090-3 |
| AV1 | video codec | AOMedia; royalty-free patent licence |
| VP8, VP9 | video codecs | Google; royalty-free grant |
| MPEG-2 Video | video codec | ISO/IEC 13818-2 |
| MPEG-4 Part 2 | video codec | ISO/IEC 14496-2 |
| H.263 | video codec | ITU-T H.263 |
| Theora | video codec | Xiph; royalty-free |
| ProRes | video codec | Apple; proprietary |
| DNxHD / DNxHR | video codec | Avid; proprietary |
| RealVideo | video codec | RealNetworks; legacy |
| VC-1 | video codec | SMPTE 421M |

Decoding video needs a demuxer, a decoder, timing, synchronisation and a
renderer. It is a player project, not a file viewer. Shipping a decoder is a
patent question separate from shipping a container parser.

## 13. Subtitles, captions and playlists

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.srt` | SubRip | text subtitle | R | F1 | L | P2 |
| `.vtt` | WebVTT | text subtitle | R | F1 | L | P2 |
| `.ass`, `.ssa` | Advanced SubStation Alpha | styled subtitle | P | F0 | M | P4 |
| `.sub` | MicroDVD or other | subtitle | P | F0 | L | P5 |
| `.idx` | VobSub index | bitmap subtitle index | P | F0 | M | P5 |
| `.sup` | PGS subtitle | bitmap subtitle | P | F0 | M | P5 |
| `.ttml`, `.dfxp` | TTML | XML subtitle | P | F0 | M | P4 |
| `.smi`, `.sami` | SAMI | HTML-like subtitle | P | F0 | M | P5 |
| `.lrc` | Lyrics | timed text | R | F0 | L | P4 |
| `.m3u` | M3U playlist | playlist | R | F0 | L | P3 |
| `.m3u8` | M3U8 playlist or HLS manifest | playlist / manifest | R | F0 | M | P4 |
| `.pls` | PLS playlist | playlist | R | F0 | L | P3 |
| `.xspf` | XSPF playlist | XML playlist | R | F0 | L | P4 |
| `.wpl` | Windows Media playlist | XML playlist | P | F0 | L | P5 |
| `.asx` | ASX playlist | XML playlist | P | F0 | L | P5 |
| `.cue` | CUE sheet | disc index | R | F0 | L | P3 |

`.sub` is not one format. MicroDVD uses frame-numbered text; VobSub uses a
binary pair with `.idx`; other tools use their own text layouts. Content and
context decide. `.m3u8` is both a playlist extension and the HLS manifest
extension; the content decides.

## 14. Fonts and font collections

No custom NOVA font format exists or will be created. `.nfn` is removed.

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.ttf` | TrueType | outline font | C | F2 render | M | P3 |
| `.otf` | OpenType (CFF or TrueType outlines) | outline font | C | F2 render | M | P3 |
| `.ttc`, `.otc` | TrueType / OpenType collection | font collection | P | F1 list faces | M | P4 |
| `.woff` | WOFF | web font wrapper | C | F2 | L | P3 |
| `.woff2` | WOFF2 | web font wrapper | C | F2 | M | P3 |
| `.eot` | Embedded OpenType | web font wrapper (legacy) | P | F0 | M | P5 |
| `.pfb`, `.pfm` | Type 1 | outline font + metrics | P | F0 | M | P5 |
| `.afm` | Adobe Font Metrics | metrics | R | F0 | L | P5 |
| `.bdf` | Bitmap Distribution Format | bitmap font | C | F2 | L | P4 |
| `.pcf` | Portable Compiled Font | bitmap font | P | F0 | L | P5 |
| `.fnt`, `.fon` | Windows bitmap font | bitmap font | P | F0 | L | P5 |
| `.dfont` | macOS data-fork font | font container | P | F0 | M | P5 |

Variable fonts and colour fonts are OpenType features, not separate extensions.
A font file carries its own licence. Many fonts forbid redistribution, even
inside an operating-system image. The current 5x7 bitmap font is a boot-screen
font, not a font system.

## 15. Archives, compression and packages

Do not confuse a container, a compression algorithm, a package and an
installer. Extracting an installer does not mean NOVA can install or run the
program inside it.

### 15.1 Archive containers

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.zip` | ZIP | archive container | C | F2 list and extract | M | P3 |
| `.7z` | 7-Zip | archive container | C | F2 extract | M | P3 |
| `.rar` | RAR | archive container | P | F0 | M | P4 |
| `.tar` | TAR | archive container | C | F2 extract | L | P3 |
| `.tgz`, `.tbz2`, `.txz`, `.tzst` | Compressed TAR | archive container | C | F2 extract | L | P3 |
| `.cab` | Microsoft Cabinet | archive container | P | F0 | M | P4 |
| `.cpio` | CPIO | archive container | P | F0 | L | P4 |
| `.ar` | Unix ar | archive container | R | F0 | L | P3 |
| `.lha`, `.lzh` | LHA / LZH | archive container | P | F0 | M | P5 |
| `.arj` | ARJ | archive container | P | F0 | M | P5 |
| `.zoo` | Zoo | archive container | P | F0 | L | P5 |
| `.ace` | ACE | archive container | P | F0 | H | P5 |
| `.sit`, `.sitx` | StuffIt | archive container | P | F0 | H | P5 |
| `.xar` | XAR | archive container | P | F0 | M | P5 |
| `.pax` | POSIX pax archive | archive container | R | F0 | L | P4 |
| `.wim`, `.esd` | Windows Imaging | archive / imaging | P | F0 | H | P5 |
| `.squashfs` | SquashFS image | filesystem image | P | F0 | H | P4 |
| `.cramfs` | CramFS image | filesystem image | P | F0 | M | P5 |

### 15.2 Compression algorithms and streams

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.gz` | Gzip | compression stream | C | F2 decompress | L | P2 |
| `.bz2` | Bzip2 | compression stream | C | F2 decompress | L | P3 |
| `.xz` | XZ | compression stream | C | F2 decompress | M | P3 |
| `.lzma` | LZMA alone | compression stream | R | F0 | M | P4 |
| `.lz` | Lzip | compression stream | P | F0 | M | P5 |
| `.zst` | Zstandard | compression stream | C | F2 decompress | M | P2 |
| `.lz4` | LZ4 | compression stream | R | F0 | L | P4 |
| `.br` | Brotli | compression stream | R | F0 | M | P4 |
| `.z` | Unix compress | compression stream (legacy) | P | F0 | L | P5 |
| `.lzo` | LZO | compression stream | P | F0 | L | P5 |

Compression is not an archive. A `.gz` file holds one stream and usually one
file name. Use the container to find members; do not guess from the suffix.

### 15.3 Packages and installers

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.deb` | Debian package | package | P | F0 | M | P5 |
| `.rpm` | RPM package | package | P | F0 | M | P5 |
| `.apk` | Android package (ZIP) | package | P | F0 | M | P5 |
| `.aab` | Android App Bundle (ZIP) | package | P | F0 | H | P5 |
| `.ipa` | iOS app package (ZIP) | package | P | F0 | H | P5 |
| `.jar`, `.war`, `.ear` | Java archive (ZIP) | package | P | F0 | M | P4 |
| `.msi` | Windows Installer (OLE CFB) | package / installer | P | F0 | H | P5 |
| `.msp` | Windows Installer patch | patch | P | F0 | H | P5 |
| `.msix`, `.msixbundle` | MSIX package | package | P | F0 | H | P5 |
| `.appx`, `.appxbundle` | AppX package | package | P | F0 | H | P5 |
| `.pkg`, `.mpkg` | macOS installer (XAR) | installer | P | F0 | H | P5 |
| `.dmg` | Apple disk image | image / installer | P | F0 | H | P5 |
| `.flatpak`, `.flatpakref`, `.flatpakrepo` | Flatpak reference or bundle | package | P | F0 | M | P5 |
| `.snap` | Snap package (squashfs) | package | P | F0 | H | P5 |
| `.AppImage` | AppImage (filesystem image + runtime) | package | P | F0 | H | P5 |
| `.exe` | Windows executable, sometimes a self-extracting installer | executable / installer | P | F0 | H | P5 |
| `.run` | Shell-based installer | installer | P | F0 | H | P5 |

Installer logic is code. NOVA does not run it to learn what is inside. It may
list the payload; it does not install foreign packages.

## 16. Disk images and virtual-machine images

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.iso` | ISO 9660 / UDF optical image | disc image | C | F1 list | M | P4 |
| `.img` | Raw or tool-specific disk image | disk image | P | F0 | M | P4 |
| `.raw` | Raw disk image | disk image | P | F0 | L | P4 |
| `.dmg` | Apple UDIF disk image | disk image | P | F0 | H | P5 |
| `.vhd` | Virtual Hard Disk | virtual disk | P | F0 | M | P5 |
| `.vhdx` | Virtual Hard Disk v2 | virtual disk | P | F0 | H | P5 |
| `.vmdk` | VMware disk | virtual disk | P | F0 | H | P5 |
| `.vdi` | VirtualBox disk | virtual disk | P | F0 | H | P5 |
| `.qcow`, `.qcow2` | QEMU copy-on-write disk | virtual disk | P | F0 | H | P4 |
| `.ova` | Open Virtual Appliance (TAR) | appliance bundle | P | F0 | M | P5 |
| `.ovf` | Open Virtualization Format (XML) | appliance descriptor | R | F0 | M | P5 |
| `.wim`, `.esd` | Windows Imaging Format | imaging | P | F0 | H | P5 |
| `.ffu` | Full Flash Update | imaging | P | F0 | H | P5 |
| `.sparseimage`, `.sparsebundle` | Apple sparse image / bundle | disk image | P | F0 | M | P5 |
| `.vfd`, `.flp` | Floppy disk image | disk image | P | F0 | L | P5 |
| `.hdd` | Parallels disk | virtual disk | P | F0 | H | P5 |

Mounting or converting an image is a storage or virtualisation feature, not a
file parser. No image is mounted by the kernel as part of format support.

## 17. File-system and storage formats

These are storage formats, not documents. A reader must understand block
layout, metadata, journaling and repair rules. NOVA does not parse a foreign
file system in the kernel as a format feature.

| Form | File system or structure | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- |
| ext2, ext3, ext4 | Linux extended file systems | P | F0 | H | P5 |
| XFS | SGI / Linux file system | P | F0 | H | P5 |
| Btrfs | Copy-on-write Linux file system | P | F0 | VH | P5 |
| F2FS | Flash-friendly file system | P | F0 | H | P5 |
| JFS, ReiserFS | Legacy Linux file systems | P | F0 | H | P5 |
| EROFS | Read-only Linux file system | P | F0 | M | P5 |
| FAT12, FAT16, FAT32 | FAT file systems | C | F1 read | M | P4 |
| exFAT | Extended FAT | P | F0 | M | P4 |
| NTFS | Windows NT file system | P | F0 | VH | P5 |
| HFS, HFS+ | Classic Mac file systems | P | F0 | H | P5 |
| APFS | Apple File System | P | F0 | VH | P5 |
| ZFS | ZFS pool | P | F0 | VH | P5 |
| UFS | Unix File System | P | F0 | H | P5 |
| UDF | Universal Disk Format | P | F0 | H | P5 |
| ISO 9660 | Optical disc file system | C | F1 list | M | P4 |
| squashfs | Read-only compressed file system | P | F0 | M | P5 |
| cramfs | Read-only compressed file system | P | F0 | M | P5 |
| MBR, GPT | Partition tables | R | F0 | L | P5 |
| LUKS | Linux disk encryption header | P | F0 | H | P5 |
| LVM2 metadata | Logical Volume Manager metadata | P | F0 | H | P5 |

## 18. Databases, database files, backups and interchange

A database file, a database engine, a dump and a log are different things. Do
not call every `.db` file SQLite.

### 18.1 Database files and engine storage

| Form | Engine or family | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.sqlite`, `.sqlite3` | SQLite | single-file database | C | F2 read-only | H | P4 |
| `.db` | Ambiguous | any database | R | F0 | M | P3 |
| `.mdb`, `.accdb` | Microsoft Access | database file | P | F0 | H | P5 |
| `.dbf`, `.dbt`, `.fpt` | dBASE and derivatives | table file | P | F0 | M | P5 |
| `.duckdb` | DuckDB | analytical database | P | F0 | H | P5 |
| `.realm` | Realm | database file | P | F0 | H | P5 |
| `.ibd` | MySQL InnoDB | tablespace | P | F0 | H | P5 |
| `.myd`, `.myi`, `.frm` | MySQL (legacy) | table files | P | F0 | H | P5 |
| `.mdf`, `.ldf`, `.ndf` | Microsoft SQL Server | data and log files | P | F0 | VH | P5 |
| `base/` | PostgreSQL | data directory | P | F0 | VH | P5 |
| `.rdb`, `.aof` | Redis | snapshot and append log | P | F0 | M | P5 |
| `.ldb`, `.sst` | LevelDB and similar | sorted table | P | F0 | M | P5 |
| `.wt` | WiredTiger (MongoDB) | storage file | P | F0 | VH | P5 |
| `.mv.db`, `.h2.db` | H2 | database file | P | F0 | H | P5 |
| `.fdb`, `.gdb` | Firebird | database file | P | F0 | H | P5 |
| `.4dd`, `.4db` | 4D | database files | P | F0 | H | P5 |

### 18.2 Interchange, dumps and logs

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.sql` | SQL script or dump | text | R | F0 | L | P3 |
| `.dump` | Database dump | text or binary | R | F0 | M | P4 |
| `.bson` | BSON document stream | binary | R | F0 | M | P3 |
| `.csv` | CSV export | text | C | F3 | L | P1 |
| `.json` | JSON export | text | C | F3 | L | P1 |
| `.wal`, `-wal`, `.shm` | SQLite write-ahead log and shared memory | log | P | F0 | M | P4 |
| `.journal` | SQLite rollback journal or system journal | log | P | F0 | M | P4 |
| `.ib_logfile*` | MySQL InnoDB redo log | log | P | F0 | H | P5 |
| `.xlog`, `.pg_wal` | PostgreSQL write-ahead log | log | P | F0 | VH | P5 |

Supporting a database format may need a compatible engine or a specialised
parser. A file reader is not a database engine. A client-server engine is a
service, not a file format. The first embedded database recommendation is
SQLite, in the compatibility plan (F-6).

## 19. Configuration and structured data

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.toml` | TOML | configuration | C | F3 | L | P1 |
| `.json` | JSON | data interchange | C | F3 | L | P1 |
| `.jsonc` | JSON with comments | configuration | R | F0 | L | P3 |
| `.json5` | JSON5 | configuration | R | F0 | L | P4 |
| `.yaml`, `.yml` | YAML | configuration | R | F0 | M | P4 |
| `.xml` | XML | markup | C | F2 | M | P2 |
| `.ini` | INI | configuration | R | F0 | L | P3 |
| `.cfg`, `.conf` | Configuration text | configuration | R | F0 | L | P3 |
| `.env` | Environment variables | configuration | R | F0 | L | P3 |
| `.properties` | Java properties | configuration | R | F0 | L | P4 |
| `.plist` | Apple property list (XML or binary) | configuration | R | F0 | M | P4 |
| `.reg` | Windows registry export | configuration | P | F0 | M | P5 |
| `.ldif` | LDAP data interchange | directory data | R | F0 | L | P4 |
| `.cbor` | CBOR (RFC 8949) | binary data | R | F0 | M | P4 |
| `.msgpack` | MessagePack | binary data | R | F0 | M | P4 |
| `.bson` | BSON | binary data | R | F0 | M | P3 |
| `.proto` | Protocol Buffers schema | schema | R | F0 | L | P3 |
| `.avsc` | Avro schema | schema | R | F0 | L | P4 |
| `.fbs` | FlatBuffers schema | schema | R | F0 | L | P5 |
| `.parquet` | Apache Parquet | columnar data | P | F0 | H | P4 |
| `.arrow`, `.feather` | Apache Arrow IPC / Feather | columnar data | P | F0 | M | P4 |
| `.avro` | Apache Avro | row data | P | F0 | M | P4 |
| `.orc` | Apache ORC | columnar data | P | F0 | H | P5 |

NOVA policy: TOML for human-authored system configuration, JSON for
machine-generated data, YAML only on the host, XML only for format
compatibility. CBOR, MessagePack and BSON are binary data formats; they are not
configuration languages. Parquet, Arrow, Avro and ORC are data interchange for
analytics, not documents.

## 20. Programming languages and source files

Recognising a source extension does not mean NOVA can compile or run the
language. Host tools are not NOVA support. The language plan holds the
language-level decisions.

### 20.1 Source code

| Ext | Language or kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- |
| `.rs` | Rust | R | F0 | L | P2 |
| `.c`, `.h`, `.i` | C | R | F0 | L | P2 |
| `.cpp`, `.cc`, `.cxx`, `.c++`, `.hpp`, `.hxx`, `.hh` | C++ | R | F0 | L | P3 |
| `.m`, `.mm` | Objective-C / Objective-C++ | R | F0 | M | P4 |
| `.zig` | Zig | R | F0 | L | P4 |
| `.go` | Go | R | F0 | L | P4 |
| `.s`, `.S`, `.asm`, `.nasm` | Assembly | R | F0 | M | P2 |
| `.cs` | C# | R | F0 | L | P3 |
| `.fs`, `.fsi`, `.fsx` | F# | R | F0 | L | P4 |
| `.vb` | Visual Basic .NET | R | F0 | L | P4 |
| `.java` | Java | R | F0 | L | P3 |
| `.kt`, `.kts` | Kotlin | R | F0 | L | P4 |
| `.swift` | Swift | R | F0 | L | P3 |
| `.py`, `.pyi` | Python | R | F0 | L | P3 |
| `.pyx`, `.pxd` | Cython | R | F0 | M | P5 |
| `.lua` | Lua | R | F0 | L | P3 |
| `.js`, `.mjs`, `.cjs` | JavaScript | R | F0 | L | P3 |
| `.jsx` | React JavaScript | R | F0 | L | P4 |
| `.ts`, `.mts`, `.cts` | TypeScript | R | F0 | L | P3 |
| `.tsx` | React TypeScript | R | F0 | L | P4 |
| `.vue` | Vue component | R | F0 | L | P4 |
| `.svelte` | Svelte component | R | F0 | L | P4 |
| `.rb` | Ruby | R | F0 | L | P4 |
| `.php` | PHP | R | F0 | L | P4 |
| `.pl`, `.pm` | Perl | R | F0 | L | P5 |
| `.r` | R | R | F0 | L | P4 |
| `.jl` | Julia | R | F0 | L | P4 |
| `.dart` | Dart | R | F0 | L | P5 |
| `.ex`, `.exs` | Elixir | R | F0 | L | P5 |
| `.erl`, `.hrl` | Erlang | R | F0 | L | P5 |
| `.hs`, `.lhs` | Haskell | R | F0 | L | P5 |
| `.ml`, `.mli` | OCaml | R | F0 | L | P5 |
| `.clj`, `.cljs` | Clojure | R | F0 | L | P5 |
| `.scala`, `.sc` | Scala | R | F0 | L | P5 |
| `.groovy` | Groovy | R | F0 | L | P5 |
| `.ps1`, `.psm1`, `.psd1` | PowerShell | R | F0 | L | P3 |
| `.sh`, `.bash`, `.zsh`, `.fish` | Shell | R | F0 | L | P3 |
| `.bat`, `.cmd` | Windows batch | R | F0 | L | P3 |
| `.awk`, `.sed` | Awk / Sed | R | F0 | L | P4 |
| `.glsl`, `.vert`, `.frag`, `.geom` | GLSL shader | R | F0 | M | P4 |
| `.hlsl` | HLSL shader | R | F0 | M | P4 |
| `.wgsl` | WGSL shader | R | F0 | M | P4 |
| `.metal` | Metal shader | R | F0 | M | P4 |
| `.spv` | SPIR-V (compiled shader) | P | F0 | M | P4 |
| `.ll` | LLVM IR | R | F0 | M | P4 |
| `.wat` | WebAssembly text | R | F0 | L | P4 |

### 20.2 Build, project and workspace files

| Form | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- |
| `Cargo.toml`, `Cargo.lock` | Rust build | R | F0 | L | P2 |
| `Makefile`, `GNUmakefile` | Make build | R | F0 | L | P3 |
| `CMakeLists.txt` | CMake build | R | F0 | L | P3 |
| `meson.build` | Meson build | R | F0 | L | P4 |
| `build.ninja` | Ninja build | R | F0 | L | P4 |
| `.sln`, `.csproj`, `.vcxproj` | Visual Studio project | R | F0 | M | P4 |
| `.gradle`, `.gradle.kts` | Gradle build | R | F0 | L | P4 |
| `package.json` | Node project | R | F0 | L | P4 |
| `pyproject.toml` | Python project | R | F0 | L | P4 |
| `go.mod`, `go.sum` | Go module | R | F0 | L | P4 |
| `Gemfile` | Ruby dependencies | R | F0 | L | P5 |
| `composer.json` | PHP dependencies | R | F0 | L | P5 |
| `.nprj`, `.nwsp`, `.nbld` | Proposed native project files | Native (proposed) | - | M | P4 |

## 21. Compiled executables, object files, libraries and debug symbols

| Ext or form | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- |
| `.o`, `.obj` | Object file (ELF, COFF, Mach-O) | P | F0 | M | P3 |
| `.a`, `.lib` | Static library | P | F0 | M | P3 |
| `.so`, `.so.*` | Shared library (ELF) | P | F0 | M | P3 |
| `.dylib`, `.framework` | Shared library / bundle (Mach-O) | P | F0 | M | P4 |
| `.dll` | Shared library (PE) | P | F0 | M | P3 |
| `.exe` | Windows executable (PE) | R | F0 | M | P3 |
| No extension, `.elf` | ELF executable | R | F0 | M | P3 |
| `.efi` | UEFI application (PE) | R | F0 | M | P4 |
| `.sys`, `.drv` | Kernel driver | P | F0 | H | P5 |
| `.com` | DOS executable | P | F0 | L | P5 |
| `.wasm` | WebAssembly module | R | F0 | M | P3 |
| `.class` | Java class | P | F0 | M | P4 |
| `.jar` | Java archive | P | F0 | M | P4 |
| `.pyc`, `.pyo` | Python bytecode | P | F0 | L | P5 |
| `.pdb` | Windows program database (debug) | P | F0 | H | P5 |
| `.dSYM` | macOS debug symbols (bundle) | P | F0 | H | P5 |
| `.map` | Linker map | R | F0 | L | P4 |
| `.ko` | Linux kernel module | P | F0 | H | P5 |
| `.dex`, `.odex`, `.vdex` | Android bytecode | P | F0 | H | P5 |
| `.oat`, `.art` | Android ahead-of-time / runtime image | P | F0 | VH | P5 |
| `.hex`, `.ihx` | Intel HEX | R | F0 | L | P4 |
| `.srec`, `.s19`, `.s28`, `.s37` | Motorola S-record | R | F0 | L | P4 |
| `.uf2` | USB Flashing Format | P | F0 | L | P4 |
| `.bin` | Generic binary, firmware or disk | P | F0 | M | P3 |
| `.dmp` | Crash dump or minidump | P | F0 | M | P4 |

Debug formats: DWARF is usually embedded in ELF or Mach-O and is not a separate
file. PDB and dSYM are separate debug stores. A debugger needs these; a text
editor does not. `.bin` is not a format; its content decides.

## 22. CAD, 3D modelling, animation and engineering

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.obj` | Wavefront OBJ mesh | 3D mesh | R | F1 | L | P3 |
| `.fbx` | Autodesk FBX | 3D scene | P | F0 | H | P4 |
| `.gltf`, `.glb` | glTF (JSON or binary) | 3D scene | C | F1 | M | P3 |
| `.stl` | STL mesh | 3D mesh | R | F1 | L | P3 |
| `.ply` | Polygon File Format | 3D scan | R | F0 | L | P4 |
| `.dae` | COLLADA (XML) | 3D scene | P | F0 | M | P4 |
| `.3ds` | 3ds Max (legacy) | 3D scene | P | F0 | M | P5 |
| `.max` | 3ds Max | 3D scene | P | F0 | VH | P5 |
| `.blend` | Blender | 3D project | P | F0 | VH | P5 |
| `.usd`, `.usda`, `.usdc`, `.usdz` | Universal Scene Description | 3D scene / package | P | F0 | H | P4 |
| `.abc` | Alembic | animation cache | P | F0 | H | P5 |
| `.bvh` | Biovision motion capture | animation | R | F0 | L | P5 |
| `.vrm` | VRM avatar (glTF profile) | 3D avatar | P | F0 | M | P5 |
| `.x3d`, `.x3dv` | X3D | 3D scene | P | F0 | M | P5 |
| `.wrl` | VRML (legacy) | 3D scene | P | F0 | M | P5 |
| `.ma`, `.mb` | Autodesk Maya | 3D project | P | F0 | VH | P5 |
| `.c4d` | Cinema 4D | 3D project | P | F0 | VH | P5 |
| `.lwo`, `.lws` | LightWave | 3D scene | P | F0 | H | P5 |
| `.3mf` | 3D Manufacturing Format | 3D print package | P | F0 | M | P5 |
| `.amf` | Additive Manufacturing Format | 3D print | P | F0 | M | P5 |
| `.dwg` | AutoCAD drawing | CAD | P | F0 | VH | P5 |
| `.dxf` | Drawing Exchange Format | CAD | P | F0 | H | P4 |
| `.step`, `.stp` | STEP (ISO 10303) | CAD | P | F0 | VH | P5 |
| `.iges`, `.igs` | IGES | CAD | P | F0 | H | P5 |
| `.sldprt`, `.sldasm`, `.slddrw` | SolidWorks | CAD | P | F0 | VH | P5 |
| `.ipt`, `.iam`, `.idw` | Autodesk Inventor | CAD | P | F0 | VH | P5 |
| `.skp` | SketchUp | CAD | P | F0 | H | P5 |
| `.3dm` | Rhino | CAD | P | F0 | H | P5 |
| `.ifc` | Industry Foundation Classes (BIM) | building model | P | F0 | VH | P5 |
| `.rvt` | Revit | building model | P | F0 | VH | P5 |

These formats are specialised. They belong in optional user-space libraries,
not in a base image. A 3D viewer that reads a mesh is not a CAD editor. A STEP
file is not a replacement for the native CAD history tree.

## 23. Game assets, game archives and development formats

| Ext | Format or engine | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.pak` | Quake, Unreal and many others | game archive | P | F0 | M | P5 |
| `.wad` | Doom WAD, Quake WAD, WAD2 | game archive | P | F0 | M | P5 |
| `.bsp` | Quake-family level | game level | P | F0 | H | P5 |
| `.vpk` | Valve package | game archive | P | F0 | M | P5 |
| `.uasset`, `.umap` | Unreal asset / map | game asset | P | F0 | VH | P5 |
| `.unity`, `.unitypackage` | Unity scene / package | game asset | P | F0 | H | P5 |
| `.assetbundle` | Unity asset bundle | game archive | P | F0 | H | P5 |
| `.pck` | Godot package | game archive | P | F0 | M | P5 |
| `.love` | LÖVE package (ZIP) | game package | P | F0 | L | P5 |
| `.md2`, `.md3` | Quake 2 / Quake 3 model | game model | P | F0 | M | P5 |
| `.mdl`, `.vvd`, `.vtx` | Source engine model parts | game model | P | F0 | H | P5 |
| `.psk`, `.psa` | Unreal skeletal mesh / animation | game asset | P | F0 | H | P5 |
| `.fsb` | FMOD sound bank | game audio | P | F0 | H | P5 |
| `.bnk`, `.wem` | Wwise sound bank / audio | game audio | P | F0 | H | P5 |
| `.pvr`, `.astc` | PowerVR / ASTC texture | game texture | P | F0 | M | P5 |

Game archives have many incompatible variants. The extension alone identifies
nothing. NOVA preserves them; it does not promise to read a game's assets,
and it never runs a game's scripts or loaders.

## 24. Scientific and research formats

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.fits`, `.fit`, `.fts` | FITS (astronomy) | scientific image / table | P | F0 | H | P5 |
| `.dcm` | DICOM (medical imaging) | image + metadata | P | F0 | H | P5 |
| `.nii`, `.nii.gz` | NIfTI (neuroimaging) | volumetric image | P | F0 | M | P5 |
| `.mnc` | MINC (neuroimaging) | volumetric image | P | F0 | H | P5 |
| `.h5`, `.hdf5`, `.hdf` | HDF5 / HDF4 | scientific container | P | F0 | H | P5 |
| `.nc`, `.nc4`, `.cdf` | NetCDF | array data | P | F0 | H | P5 |
| `.mat` | MATLAB data | array data | P | F0 | H | P5 |
| `.sav` | SPSS data | table data | P | F0 | H | P5 |
| `.dta` | Stata data | table data | P | F0 | H | P5 |
| `.rdata`, `.rds`, `.rda` | R data | object data | P | F0 | M | P5 |
| `.sas7bdat` | SAS data | table data | P | F0 | H | P5 |
| `.root` | CERN ROOT | scientific container | P | F0 | VH | P5 |
| `.cif`, `.mmcif` | Crystallographic Information File | structure data | R | F0 | M | P5 |
| `.pdb`, `.ent` | Protein Data Bank | structure data | R | F0 | M | P5 |
| `.fasta`, `.fa`, `.fna`, `.faa` | FASTA | sequence data | R | F0 | L | P4 |
| `.fastq`, `.fq` | FASTQ | sequence + quality | R | F0 | L | P4 |
| `.sam`, `.bam`, `.cram` | Sequence alignment | sequence data | P | F0 | H | P5 |
| `.vcf`, `.bcf` | Variant call format | genomic data | P | F0 | H | P5 |
| `.bed` | BED | genomic interval | R | F0 | L | P4 |
| `.gff`, `.gtf` | GFF / GTF | genomic annotation | R | F0 | L | P4 |
| `.wig`, `.bigwig`, `.bw` | Wiggle / BigWig | genomic signal | P | F0 | M | P5 |
| `.sdf`, `.mol`, `.mol2` | Chemical structure | chemistry | R | F0 | M | P5 |
| `.xyz` | XYZ coordinates | chemistry / geometry | R | F0 | L | P5 |
| `.cdx` | ChemDraw | chemistry | P | F0 | H | P5 |

DICOM carries patient data. It is the highest-sensitivity format family here:
access control, de-identification and audit rules apply before parsing. The
columnar and row data formats are recorded in section 19, not repeated here.

## 25. Geographic information systems and mapping

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.shp` | ESRI Shapefile (with `.shx`, `.dbf`, `.prj`, `.cpg`) | vector data set | P | F0 | H | P5 |
| `.geojson` | GeoJSON (RFC 7946) | vector data | C | F2 | L | P4 |
| `.gpkg` | GeoPackage (SQLite container) | vector / raster data | P | F0 | H | P5 |
| `.gpx` | GPS Exchange Format (XML) | track data | R | F0 | L | P4 |
| `.kml` | Keyhole Markup Language (XML) | map data | R | F0 | L | P4 |
| `.kmz` | Compressed KML (ZIP) | map package | R | F0 | L | P4 |
| `.gml` | Geography Markup Language (XML) | vector data | P | F0 | H | P5 |
| `.geotiff`, `.tif` | GeoTIFF | raster data | P | F0 | H | P5 |
| `.jp2` | GeoJP2 | raster data | P | F0 | H | P5 |
| `.mbtiles` | MBTiles (SQLite tile store) | tile data | P | F0 | M | P5 |
| `.pbf`, `.osm.pbf` | OSM Protocolbuffer Binary Format | vector data | P | F0 | H | P5 |
| `.osm` | OpenStreetMap XML | vector data | R | F0 | M | P5 |
| `.wkt` | Well-Known Text | geometry text | R | F0 | L | P4 |
| `.wkb`, `.ewkb` | Well-Known Binary | geometry binary | R | F0 | L | P4 |
| `.las`, `.laz` | ASPRS LiDAR | point cloud | P | F0 | H | P5 |
| `.e57` | ASTM E57 point cloud | point cloud | P | F0 | H | P5 |
| `.dem`, `.hgt` | Digital elevation model | raster terrain | P | F0 | M | P5 |
| `.img` | ERDAS IMG | raster data | P | F0 | H | P5 |
| `.ecw`, `.sid` | Wavelet-compressed imagery | raster data | P | F0 | H | P5 |
| `.tab`, `.mif`, `.mid` | MapInfo | vector data | P | F0 | H | P5 |

A shapefile is not one file. It is a set of sidecars with fixed base names. A
GeoPackage and an MBTiles file are SQLite databases with a schema, not generic
`.db` files. Coordinate systems and projections are separate from the file
format and need a projection library.

## 26. Email, contacts, calendars and messaging

| Ext or form | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.eml`, `.emlx` | MIME message (RFC 5322, RFC 2045) | message | R | F2 text and headers | M | P3 |
| `.msg` | Outlook message (OLE CFB) | message | P | F0 | H | P5 |
| `.mbox`, `.mbx` | Mbox mailbox | mailbox | R | F1 | M | P4 |
| `.pst`, `.ost` | Outlook store | mailbox | P | F0 | VH | P5 |
| `.olm` | Outlook for Mac archive | mailbox | P | F0 | VH | P5 |
| `.nsf` | Lotus Notes | mailbox / application | P | F0 | VH | P5 |
| `.dbx` | Outlook Express mailbox | mailbox (legacy) | P | F0 | H | P5 |
| `.ics`, `.ifb` | iCalendar (RFC 5545) | calendar | R | F1 | L | P3 |
| `.vcf`, `.vcard` | vCard (RFC 6350) | contacts | R | F1 | L | P3 |
| `.ldif` | LDAP Data Interchange (RFC 2849) | directory | R | F0 | L | P4 |

An email message, a mailbox store and a calendar event are different objects.
`.pst` and `.ost` are stores, not messages. Attachments are bounded parts with
their own types and the same hostile-input rules.

## 27. Certificates, cryptographic containers and security formats

| Ext or form | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.pem` | PEM (RFC 7468) | text container | R | F1 inspect | L | P4 |
| `.crt`, `.cer` | X.509 certificate (DER or PEM) | certificate | R | F1 inspect | L | P4 |
| `.der` | ASN.1 DER | binary encoding | R | F0 | M | P4 |
| `.csr`, `.req` | PKCS#10 request | request | R | F0 | L | P4 |
| `.p7b`, `.p7c`, `.p7s` | PKCS#7 / CMS bundle or signature | signature container | R | F0 | M | P4 |
| `.p12`, `.pfx` | PKCS#12 key and certificate bundle | encrypted bundle | P | F0 | H | P5 |
| `.jks`, `.keystore` | Java KeyStore | key store | P | F0 | M | P5 |
| `.bks` | Bouncy Castle KeyStore | key store | P | F0 | M | P5 |
| `.key` | Private key (PEM or DER) | key | P | F0 | L | P4 |
| `.gpg`, `.pgp`, `.asc` | OpenPGP (RFC 9580) | encrypted / signed data | P | F0 | H | P5 |
| `.kdbx` | KeePass database | encrypted database | P | F0 | H | P5 |
| `id_rsa`, `id_ed25519`, `id_ecdsa` | OpenSSH private key | key | P | F0 | M | P4 |
| `.pub` | OpenSSH public key | key | R | F0 | L | P4 |
| `.crl` | Certificate revocation list (X.509) | revocation data | R | F0 | L | P5 |
| `.jwt`, `.jws`, `.jwe` | JSON Web Token / Signature / Encryption | token | P | F0 | M | P5 |
| `.sig`, `.signature` | Detached signature (tool-specific) | signature | P | F0 | M | P5 |

Security rules: secret values are never written to logs, crash reports or this
catalogue. A certificate viewer is not a certificate authority. A key store is
opened only with an explicit user action and a memory cap. `.key` is also a
Keynote presentation extension; content decides.

## 28. Operating-system application and system files

NOVA must store and transfer files from other systems without changing their
extensions or damaging their contents. It must not promise native execution of
foreign binaries.

### 28.1 Windows

| Form | Purpose | Class | Target | Limitations |
| --- | --- | --- | --- | --- |
| `.exe` | Executable (PE) | R | F0 | no native execution |
| `.dll`, `.ocx`, `.cpl`, `.scr` | Shared library or extension | P | F0 | no loading |
| `.sys`, `.drv` | Kernel driver | P | F0 | no loading |
| `.msi`, `.msp` | Installer and patch | P | F0 | no install |
| `.msix`, `.appx`, `.msixbundle`, `.appxbundle` | Package | P | F0 | no install |
| `.reg` | Registry export | P | F0 | no automatic apply |
| `.lnk`, `.url` | Shortcut | P | F0 | unsafe target resolution |
| `.bat`, `.cmd`, `.ps1`, `.vbs` | Scripts | P | F0 | no execution |
| `.wim`, `.esd` | Imaging | P | F0 | |
| `.cab` | Archive | P | F0 | |
| `.ico`, `.cur`, `.ani` | Icon and cursor | R | F1 | |
| `.pdb` | Debug symbols | P | F0 | not a Palm database, not a protein structure |
| `.mui`, `.inf`, `.cat` | Resources, driver information, catalogue | P | F0 | catalogue signatures are not parsed here |
| `.pf` | Prefetch | P | F0 | system artefact; privacy sensitive |

### 28.2 Linux

| Form | Purpose | Class | Target | Limitations |
| --- | --- | --- | --- | --- |
| ELF executable | Program | R | F0 | no native execution yet |
| `.so`, `.so.*` | Shared library | P | F0 | no loading |
| `.a`, `.o` | Static library, object | P | F0 | |
| `.ko` | Kernel module | P | F0 | no loading |
| `.deb`, `.rpm` | Package | P | F0 | no install |
| `.AppImage`, `.snap`, `.flatpak` | Package | P | F0 | runtime needed |
| `.desktop` | Launcher | R | F0 | do not execute blindly |
| `.service`, `.socket`, `.timer`, `.target`, `.mount` | systemd unit | R | F0 | no systemd |
| `.conf`, `.cfg` | Configuration | R | F0 | grammar varies |
| `.sh`, `.bash` | Shell script | P | F0 | no shell |
| `.repo`, `.list` | Package repository configuration | R | F0 | text |
| `.img`, `.iso` | Image | P | F0 | see disk images |

### 28.3 macOS

| Form | Purpose | Class | Target | Limitations |
| --- | --- | --- | --- | --- |
| `.app` | Application bundle (directory) | P | F0 | no execution |
| `.framework` | Framework bundle (directory) | P | F0 | no loading |
| `.dmg` | Disk image | P | F0 | |
| `.pkg`, `.mpkg` | Installer | P | F0 | no install |
| `.dylib` | Shared library (Mach-O) | P | F0 | no loading |
| `.plist` | Property list | R | F0 | XML or binary |
| `.icns` | Icon | P | F0 | |
| `.kext` | Kernel extension | P | F0 | no loading |
| `.command` | Script | P | F0 | no execution |
| `.scpt` | AppleScript | P | F0 | no execution |
| `.pages`, `.numbers`, `.key` | iWork documents | P | F0 | no full compatibility |
| `.sparsebundle` | Sparse disk image bundle | P | F0 | |
| `.dSYM` | Debug symbols (bundle) | P | F0 | |
| `.xcodeproj`, `.xcworkspace` | Project bundle (directory) | P | F0 | needs Xcode |
| `.storyboard`, `.xib` | Interface definition (XML) | P | F0 | needs Xcode |
| `.entitlements` | Code-signing entitlements (plist) | R | F0 | |
| `.mobileprovision` | Provisioning profile (CMS) | P | F0 | |
| `.car` | Asset catalogue | P | F0 | proprietary |

### 28.4 Android and iOS

| Form | Origin | Purpose | Class | Target | Limitations |
| --- | --- | --- | --- | --- | --- |
| `.apk` | Android | Application package (ZIP) | P | F0 | no execution |
| `.aab` | Android | App bundle (ZIP) | P | F0 | no install |
| `.dex`, `.odex`, `.vdex` | Android | Bytecode | P | F0 | no runtime |
| `.art`, `.oat` | Android | Runtime image | P | F0 | no runtime |
| `.so` | Android | Native library (ELF) | P | F0 | no loading |
| `.ipa` | iOS | Application package (ZIP) | P | F0 | no execution |
| `.mobileprovision` | iOS | Provisioning profile | P | F0 | |
| `.car` | iOS | Asset catalogue | P | F0 | proprietary |
| `.storyboard`, `.xib` | iOS | Interface | P | F0 | needs Xcode |
| `.swift` | iOS and macOS | Source | R | F0 | no compiler on NOVA |

An application bundle is a directory, not a file. Preservation must keep the
whole bundle, including extended attributes where the storage layer supports
them. Signature validation is a separate security feature, not a format reader.

## 29. Backup, synchronisation and recovery formats

| Ext or form | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.bak`, `.backup`, `.old` | Generic backup copy | backup file | P | F0 | L | P3 |
| `.tmp`, `.swp`, `.swo`, `~` suffix | Temporary or editor swap | temporary | P | F0 | L | P3 |
| `.autosave`, `.save` | Application autosave | temporary | P | F0 | L | P4 |
| Borg repository | BorgBackup (directory) | backup repository | P | F0 | H | P5 |
| Restic repository | Restic (directory) | backup repository | P | F0 | H | P5 |
| Duplicity archive | Duplicity (GnuPG-encrypted TAR) | backup set | P | F0 | H | P5 |
| `.partial` | rsync partial file | temporary | P | F0 | L | P4 |
| `.sparsebundle`, `.backupbundle` | Time Machine backup bundle | backup set | P | F0 | H | P5 |
| `.bkf` | Windows NTBackup (legacy) | backup set | P | F0 | H | P5 |
| `.wbadmin` | Windows Server Backup catalogue | backup metadata | P | F0 | H | P5 |
| `.snapshot` directory | Snapshot mount point | snapshot | P | F0 | M | P5 |
| `.vhd`, `.vhdx` | Virtual disk used as a backup target | image | P | F0 | H | P5 |

A backup repository is not a file. It is a directory with an index, chunks and
metadata. Restoring it needs the application that wrote it. Generic `.bak`
files carry no format information; preserve them and do not guess.

## 30. Professional and industry-specific formats

### 30.1 Film, television and broadcast

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.dpx` | Digital Picture Exchange (SMPTE 268M) | film frame | P | F0 | H | P5 |
| `.cin` | Cineon | film frame | P | F0 | H | P5 |
| `.exr` | OpenEXR | HDR frame | P | F0 | H | P4 |
| `.mov` | QuickTime with ProRes or other codecs | video container | P | F0 | H | P4 |
| `.mxf` | Material Exchange Format | broadcast container | P | F0 | H | P5 |
| `.aaf` | Advanced Authoring Format | edit project | P | F0 | VH | P5 |
| `.omf` | Open Media Framework (legacy) | edit project | P | F0 | VH | P5 |
| `.edl` | Edit Decision List | text edit list | R | F0 | L | P5 |
| `.otio` | OpenTimelineIO | edit timeline | R | F0 | M | P5 |
| `.aep` | After Effects project | motion project | P | F0 | VH | P5 |
| `.prproj` | Premiere Pro project | edit project | P | F0 | VH | P5 |
| `.drp` | DaVinci Resolve project | edit project | P | F0 | VH | P5 |
| `.fcpxml` | Final Cut Pro XML | edit timeline | R | F0 | M | P5 |
| `.cdl` | Color Decision List (XML) | colour metadata | R | F0 | L | P5 |
| `.cube`, `.3dl` | LUT | colour transform | R | F0 | L | P4 |
| `.scc`, `.cap` | Closed caption exchange | captions | P | F0 | M | P5 |

### 30.2 Print and publishing

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.pdf` | PDF/X print profile | print document | C | F1 verify | H | P4 |
| `.ps`, `.eps` | PostScript / EPS | page description | P | F0 | H | P5 |
| `.ai` | Illustrator | vector document | P | F0 | H | P4 |
| `.indd` | InDesign | layout project | P | F0 | VH | P5 |
| `.idml` | InDesign Markup (ZIP + XML) | layout project | P | F0 | H | P5 |
| `.qxd`, `.qxp` | QuarkXPress | layout project | P | F0 | VH | P5 |
| `.afdesign`, `.afpub` | Affinity Designer / Publisher | design project | P | F0 | VH | P5 |
| `.sla` | Scribus | layout project | P | F0 | H | P5 |
| `.icml` | InCopy | text story | P | F0 | H | P5 |

### 30.3 Electronics, PCB and semiconductors

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.gbr`, `.ger` | Gerber (X1/X2) | PCB artwork | P | F0 | M | P5 |
| `.drl`, `.xln` | Excellon drill | PCB drill | P | F0 | M | P5 |
| `.ipc2581`, `.xml` | IPC-2581 | PCB data | P | F0 | H | P5 |
| `.odb` | ODB++ | PCB data | P | F0 | H | P5 |
| `.gds`, `.gdsii` | GDSII | IC layout | P | F0 | H | P5 |
| `.oas` | OASIS | IC layout | P | F0 | H | P5 |
| `.sp`, `.cir`, `.net` | SPICE netlist | circuit netlist | R | F0 | L | P5 |
| `.v`, `.sv` | Verilog / SystemVerilog | HDL source | R | F0 | M | P5 |
| `.vhd`, `.vhdl` | VHDL | HDL source | R | F0 | M | P5 |
| `.ucf`, `.xdc` | FPGA constraints | constraints | R | F0 | M | P5 |
| `.bit` | FPGA bitstream | bitstream | P | F0 | H | P5 |

### 30.4 Building, survey and geophysics

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.ifc` | IFC (BIM) | building model | P | F0 | VH | P5 |
| `.rvt` | Revit | building model | P | F0 | VH | P5 |
| `.dwg`, `.dxf` | AutoCAD | CAD | P | F0 | H | P5 |
| `.skp` | SketchUp | CAD | P | F0 | H | P5 |
| `.gbxml` | Green Building XML | building data | R | F0 | M | P5 |
| `.idf` | EnergyPlus model | simulation | R | F0 | M | P5 |
| `.epw` | EnergyPlus weather | weather data | R | F0 | L | P5 |
| `.las`, `.laz` | LiDAR point cloud | survey | P | F0 | H | P5 |
| `.e57` | ASTM E57 point cloud | survey | P | F0 | H | P5 |
| `.sgy`, `.segy` | SEG-Y | seismic data | P | F0 | H | P5 |

### 30.5 Music notation

| Ext | Format | Kind | Class | Target | Cx | Pri |
| --- | --- | --- | --- | --- | --- | --- |
| `.musicxml`, `.mxl` | MusicXML (XML or ZIP) | score | R | F0 | M | P5 |
| `.mid`, `.midi` | Standard MIDI file | performance data | R | F0 | L | P3 |
| `.abc` | ABC notation | score text | R | F0 | L | P5 |
| `.ly` | LilyPond source | score source | R | F0 | M | P5 |
| `.mscz`, `.mscx` | MuseScore | score project | P | F0 | H | P5 |
| `.sib` | Sibelius | score project | P | F0 | VH | P5 |

## 31. Extension collisions and ambiguous forms

No extension in this catalogue is claimed to be collision-free. No registry,
vendor list or package database was queried for this revision. The table below
records the collisions that matter for detection and preservation. Content
sniffing, parent-container context and user confirmation come before any
parser choice.

| Extension or form | Competing meanings | Decision rule |
| --- | --- | --- |
| `.ts` | TypeScript source; MPEG transport stream | Text with TypeScript syntax vs 188-byte transport packets and `0x47` sync bytes. |
| `.key` | Apple Keynote; private key; licence key | ZIP bundle with `index.apxl` vs PEM/DER key structure. |
| `.sub` | MicroDVD text; VobSub binary pair; other subtitle variants | Text with frame numbers vs binary paired with `.idx`. |
| `.db` | SQLite; Access; generic database; Thumbs.db | Never assume SQLite. Check the header; a missing signature is not SQLite. |
| `.m4a` | AAC audio; ALAC audio; audiobook | Inspect the sample entry (`mp4a` or `alac`), not the suffix. |
| `.ogg` | Vorbis; Opus; FLAC-in-Ogg; Theora | Inspect the first Ogg packet and the codec mapping header. |
| `.mp4` | Video; audio-only; HEIF-like still image | Inspect `ftyp` brand and tracks. |
| `.bin` | Firmware; disk image; generic binary; game data | No default parser. Preserve and report unknown. |
| `.dat` | Generic data; game data; mail attachment | No default parser. Preserve. |
| `.img` | Raw disk image; ERDAS IMG; firmware image | Size, partition table or ERDAS header. |
| `.raw` | Raw disk image; camera RAW; audio raw | Context and signature. No default parser. |
| `.pak` | Quake PAK; Unreal PAK; many game archives | Only the game context identifies the variant. Preserve. |
| `.wad` | Doom WAD; Quake WAD; WAD2; add-on packs | Magic and lump table; variants differ. |
| `.bsp` | Quake-family level; other engines | Engine context. Preserve. |
| `.obj` | 3D mesh; COFF object file | Text `v`/`f` lines vs binary COFF header. |
| `.class` | Java class; other languages' class files | `0xCAFEBABE` plus version and constant pool. |
| `.crt`, `.cer` | X.509 certificate; other tool data | DER SEQUENCE or PEM header. |
| `.asc` | OpenPGP ASCII armour; ASCII text; other exports | `-----BEGIN PGP` header. |
| `.pdb` | Windows debug symbols; Palm database; Protein Data Bank | Signature and context. Never assume one. |
| `.map` | Linker map; game map; image map | Text and context. Recognise only. |
| `.sav` | SPSS data; game save; generic save | Header and context. |
| `.rdata`, `.rds`, `.rda` | R data; generic data | R serialization header and context. |
| `.nc` | NetCDF; other tool data | `CDF` magic. |
| `.h5` | HDF5; other tool data | HDF5 signature. |
| `.3ds` | 3ds Max scene; Nintendo 3DS data | Context. |
| `.ai` | Illustrator; other tool data | PDF-compatible or PostScript header. |
| `.ps` | PostScript; other tool data | `%!PS` header. |
| `.pl` | Perl; Prolog; other | Text and context. |
| `.m` | Objective-C; MATLAB; other | Text and context. |
| `.s` | Assembly; other | Text and context. |
| `.v` | Verilog; Coq; other | Text and context. |
| `.h` | C; C++; other | Text and context. |
| `.for`, `.f`, `.f90` | Fortran; other | Text and context. |
| `.d` | D language; dependency file; other | Text and context. |
| `.p` | Pascal; other | Text and context. |
| `.r` | R; other | Text and context. |
| `.js` | JavaScript; Windows Script Host; other | Text and context. |
| `.py` | Python; other | Text and context. |
| `.sh` | Shell; other | Text and context. |
| `.ps1` | PowerShell; other | Text and context. |
| `.bat`, `.cmd` | Windows batch; other | Text and context. |
| `.xml` | Configuration; office part; SVG; metadata | Root element and namespace decide. |
| `.json` | Configuration; data; package manifest | Schema and context decide. |
| `.env` | Environment file; other | Text and context. Secret-bearing. |
| `.properties` | Java properties; other | Text and context. |
| `.plist` | Apple property list; other | XML plist or `bplist00`. |
| `.cfg`, `.conf`, `.ini` | Many unrelated grammars | Text and context. Recognise only. |
| `.db` in a directory | Thumbs.db, desktop.ini and cache files | System artefacts, not user documents. |

Rules:

1. Every proposed `.n*` extension needs a check against existing applications,
   languages, system files and vendor formats before adoption.
2. If a collision cannot be checked, the entry stays "requires verification".
3. Do not silently replace an extension. Record the change and the reason.
4. Established extensions are not changed. NOVA adapts to them.
5. A collision is resolved by content and context, not by renaming the user's
   file.

### 31.1 Native extension checks

| Extension group | Check needed | Status |
| --- | --- | --- |
| `.nxe`, `.nlb`, `.nsl`, `.nmd`, `.nsrv`, `.nsc`, `.nbc`, `.nxp`, `.nman`, `.nob`, `.nsm`, `.nrc`, `.nlo`, `.nui`, `.nlc`, `.nsig` | existing programs, runtimes and package formats | requires verification |
| `.ncf`, `.nst`, `.nrx`, `.nenv`, `.nusr`, `.nlg`, `.njrn`, `.ncrd`, `.nbx`, `.nfw`, `.nup`, `.npl`, `.nky`, `.ncrt`, `.ntask`, `.nidx`, `.ncch`, `.nlck`, `.ntmp`, `.nswp`, `.nhib` | system files, security tools, vendor formats | requires verification |
| `.nsdb`, `.ndat`, `.ntx`, `.ngr`, `.npr`, `.nbook`, `.nfm`, `.ncon`, `.ncal`, `.nmsg` | document, database and office formats | requires verification |
| `.nmg`, `.nic`, `.nthm`, `.nwp`, `.ncu`, `.nsnd`, `.n3d`, `.ntex`, `.nsub`, `.nplst` | media, icon, theme and asset formats | requires verification |
| `.nva`, `.nzp`, `.nsfx`, `.nbu`, `.ndi`, `.nvi`, `.nsn` | archive, backup and image formats | requires verification |
| `.nprj`, `.nwsp`, `.nbld`, `.ntst`, `.ndoc`, `.npat` | build tools and documentation formats | requires verification |
| `.nlk`, `.nmt` | shortcut and mount formats | requires verification |

### 31.2 Internal overlaps

| Pair or group | Problem | Action |
| --- | --- | --- |
| `.nsc`, `.nsl` | both look like script formats | define one |
| `.nmd`, `.nob` | module and object roles overlap | define the boundary |
| `.npr`, `.nprj` | presentation or project? | rename one |
| `.npl`, `.nplst` | policy or playlist? | rename one |
| `.nmg`, `.nic`, `.nwp` | image roles already covered by PNG, ICO and JPEG | justify or remove |
| `.nsnd` | sound pack versus audio codec | keep only as a manifest, never a codec |
| `.nsub` | subtitle role already covered by SRT and WebVTT | justify or remove |
| `.nzp`, `.nvi` | compression and VM roles already covered | justify or remove |
| `.ndat` | no defined purpose | define or remove |
| `.ncu`, `.nmt`, `.npat`, `.nsm`, `.nlo`, `.nrx`, `.ngr` | purpose not defined | define or remove |

## 32. Content detection and magic signatures

These signatures are examples for the detection design. They are not a
complete table and they are not a parser. A signature can be spoofed, and a
valid signature does not make a file safe.

| Family | Example signature or rule |
| --- | --- |
| ZIP container | `PK\x03\x04` at offset 0; then inspect `[Content_Types].xml`, `mimetype`, `META-INF/`, `AndroidManifest.xml` |
| OLE compound file | `D0 CF 11 E0 A1 B1 1A E1`; then inspect directory entries for `WordDocument`, `Workbook`, `PowerPoint Document` |
| PDF | `%PDF-` within the first 1024 bytes; `startxref` and xref table or stream |
| PostScript / EPS | `%!PS-Adobe` |
| DjVu | `AT&TFORM` and `DJVU` or `DJVM` |
| PNG | `89 50 4E 47 0D 0A 1A 0A` |
| JPEG | `FF D8 FF`; end marker `FF D9` |
| GIF | `GIF87a` or `GIF89a` |
| TIFF | `49 49 2A 00` (little endian) or `4D 4D 00 2A` (big endian) |
| BMP | `BM` plus a plausible header size |
| ICO / CUR | `00 00 01 00` / `00 00 02 00` |
| WebP | `RIFF` then `WEBP` at offset 8 |
| WAV / AVI | `RIFF` then `WAVE` / `AVI ` at offset 8 |
| JPEG XL | `FF 0A` codestream or `JXL ` box signature |
| JPEG 2000 | `00 00 00 0C 6A 50 20 20` (JP2 box) or `FF 4F FF 51` codestream |
| OpenEXR | `76 2F 31 01` |
| AVIF / HEIC | ISO BMFF `ftyp` with `avif`, `avis`, `heic`, `heix`, `mif1` |
| MP4 / MOV | ISO BMFF `ftyp` with a known brand |
| Matroska / WebM | EBML `1A 45 DF A3`; then the `DocType` string |
| Ogg | `OggS`; then the codec identification header |
| FLAC | `fLaC` |
| MP3 | `ID3` or an MPEG audio frame sync `FF Ex` |
| AAC (ADTS) | `FF F1` or `FF F9` frame sync |
| AMR | `#!AMR` |
| ASF | `30 26 B2 75 8E 66 CF 11` |
| FLV | `FLV` |
| MPEG transport stream | `0x47` every 188 bytes |
| ELF | `7F 45 4C 46` |
| PE | `MZ` and a valid `PE\0\0` header |
| Mach-O | `FE ED FA CE`, `FE ED FA CF`, `CE FA ED FE`, `CF FA ED FE`, or a fat header |
| Java class | `CA FE BA BE` plus a class file version |
| WebAssembly | `00 61 73 6D` |
| SQLite | `SQLite format 3\0` |
| TAR | `ustar` at offset 257 |
| 7-Zip | `37 7A BC AF 27 1C` |
| RAR | `52 61 72 21 1A 07` |
| Gzip | `1F 8B` |
| Bzip2 | `BZh` |
| XZ | `FD 37 7A 58 5A 00` |
| Zstandard | `28 B5 2F FD` |
| Brotli | no magic; stream format only |
| Parquet | `PAR1` at the start and end |
| Arrow IPC | `ARROW1` magic |
| Avro | `Obj\x01` |
| ORC | `ORC` |
| HDF5 | `89 48 44 46 0D 0A 1A 0A` |
| NetCDF | `CDF\x01`, `CDF\x02` or `CDF\x05` |
| FITS | `SIMPLE  =` in the first 80-byte card |
| DICOM | `DICM` at offset 128 |
| OpenPGP | `-----BEGIN PGP` or a binary packet header |
| PEM | `-----BEGIN ` |
| CBOR | major type in the first byte; weak without a schema |
| MessagePack | first byte types; weak without a schema |
| BSON | little-endian document length; weak without a schema |

Rules:

1. Sniff a bounded prefix; never read a whole file to identify it.
2. Prefer a container signature, then an inner signature. A ZIP file is not
   "a DOCX" until the inner parts say so.
3. Treat a signature match as a hint with a confidence level, not a proof of
   safety or of a correct parser.
4. Record the MIME type separately. A MIME type can be missing or wrong.
5. Use the extension when content is inconclusive, and show the uncertainty to
   the user.

## 33. Architecture and security rules

These rules are inherited from the compatibility plan and are not optional.

| Rule | Control |
| --- | --- |
| One format service | Applications ask the service. They do not link a parser directly. |
| Shared registry | One table maps type to parser, level, version and licence. |
| Reusable parsers | One parser per format or family, not one per application. |
| Family document models | Text, sheet, slide, image, audio, video, database and font models. |
| Sandboxed parsers | One process per job once processes exist; no ambient authority. |
| Resource limits | Memory, time, recursion, output size and expansion ratio caps. |
| Hostile-input testing | Minimal, real, malformed, truncated and hostile samples. |
| No kernel parsing | The kernel never parses a file. Format work is user space. |
| No silent network | A parser never opens a network connection. |
| No macros or scripts | Embedded code is never executed. |
| No silent data loss | Every lossy import or export reports what is lost. |
| Secret handling | Keys and credentials are never logged or included in crash reports. |

Known hostile-input classes:

- decompression bombs and nested archives (ZIP, 7z, RAR, gzip);
- path traversal, absolute paths and symlinks in archives;
- XML external entities and entity expansion (OOXML, ODF, SVG, XPS);
- PDF JavaScript, launch actions, embedded files and malformed xref tables;
- SVG scripts, external references and remote fonts;
- font hinting and OpenType table bugs;
- image decoder memory bugs (PNG, JPEG, TIFF, WebP, HEIF);
- office macros and OLE compound-file parsing;
- subtitle and playlist files that reference remote resources;
- disk images and file-system metadata that claim impossible sizes;
- databases with corrupt pages and huge row counts.

Until NOVA has processes, parsing untrusted files on NOVA is not safe. Test
corpora only. A parser in the kernel is a defect, not a shortcut.

## 34. Implementation priorities

The engineering order is in the compatibility plan (FF0 to FF9). This table
groups the work by subject and states the dependency. No date is promised.

| Order | Subject | Depends on | Plan stages |
| --- | --- | --- | --- |
| 1 | Type detection, metadata and plain text | file system (M7) | FF0 |
| 2 | Images (PNG, JPEG, GIF) and simple audio (WAV, FLAC) | FF0, display (M8), audio (M10) | FF1, FF6 |
| 3 | Archives and compression (ZIP, TAR, gzip, zstd) | FF0 | FF4 prerequisite |
| 4 | Structured documents, read-only (HTML subset, RTF, XML) | FF0 | FF2 |
| 5 | PDF read-only rendering | FF2, M8 | FF3 |
| 6 | Office import (DOCX, XLSX, ODP, ODT) | FF2, ZIP reader | FF4 |
| 7 | Embedded database (SQLite read-only) | FF0, M7 | FF7 |
| 8 | Media playback (MP4/WebM with one codec) | FF6, M8 | FF8 |
| 9 | Export and write (Markdown, HTML, CSV, XLSX) | FF4 | FF5 |
| 10 | Legacy binary office formats (DOC, XLS, PPT) | FF4, FF5 | FF9 |
| 11 | Professional, scientific, CAD and industry formats | earlier stages | no dedicated stage |

Two rules:

- Most format support belongs in user-space libraries and applications. The
  kernel does not parse files.
- A parser is adopted only with a test corpus, a licence record and a sandbox.

## 35. Licensing, patent and attribution register

### 35.1 Rules for using this register

1. A format specification and an implementation library have separate terms.
   Reading a specification does not grant a patent licence. A permissive
   library licence does not cover codec patents.
2. A project's top-level licence is not proof for every file. Check the licence
   files, the per-directory notices and the source headers before adoption.
3. NOVA-authored code is GPL-3.0-or-later. A library is usable only if its
   licence is compatible with that licence, or if it is used as a separate
   process or a relinkable library where the licence allows it.
4. "Compatible" below means that the FSF considers the licence compatible with
   GPLv3. It is not a legal opinion about a specific version or file.
5. Patent positions change. A pool can be acquired, a patent can expire, and a
   licensor can stay outside a pool. Check the date of every entry before you
   rely on it.
6. Items marked **legal review** are unresolved. Do not ship them on the basis
   of this document.

### 35.2 Patent and commercial licence summary

| Technology | Known licensing route | Status and action |
| --- | --- | --- |
| H.264 / AVC | Via LA AVC/H.264 patent portfolio licence (<https://www.via-la.com/licensing-programs/avc-h-264>); individual licensors may also hold rights | **Legal review.** A pool licence may be needed to make, use, sell or distribute a decoder or encoder. Reading a file does not remove the question. |
| H.265 / HEVC | Access Advance HEVC Advance pool (<https://accessadvance.com/licensing-programs/hevc-advance>); VCL Advance, the former Via LA HEVC/VVC programme, acquired 2025-12-15 (<https://accessadvance.com/licensing-programs/vcl-advance>) | **Legal review.** More than one pool and unpooled licensors exist. No royalty-free conclusion. |
| H.266 / VVC | VCL Advance HEVC/VVC programme | **Legal review.** Newer pool, same caution. |
| AAC | Via LA AAC programme (<https://www.via-la.com/licensing-programs/aac>) | **Legal review.** The pool covers AAC-LC, HE-AAC, HE-AAC v2 and xHE-AAC. |
| MP3 | Fraunhofer and others; the last MP3 patents were widely reported as expired in 2017 | **Requires verification.** Do not repeat the expiry claim in a product statement without a current source. |
| AC-3 / E-AC-3 | Dolby commercial licensing; ETSI TS 102 366 publishes the bitstream format | **Legal review.** A free specification is not a patent licence. |
| DTS | DTS (Xperi) commercial licensing; ETSI TS 102 114 publishes the format | **Legal review.** |
| MPEG-2 Video | Via LA MPEG-2 programme | **Legal review.** |
| VC-1 | Via LA VC-1 programme | **Legal review.** |
| AV1 | AOMedia Patent License 1.0, royalty-free (<https://aomedia.org/license/patent>) | **Conditional.** The licence has reciprocal conditions and a notice duty. Reproduce the licence with the implementation. |
| VP8 / VP9 | Google royalty-free grant; WebM licence page (<https://www.webmproject.org/license/>) | **Conditional.** The grant covers Google-owned patents; it is not a general patent clearance. |
| Theora | Xiph royalty-free position | **Verify.** No known royalty demand; keep the notice. |
| Opus | Royalty-free patent licences and BSD reference code (<https://opus-codec.org/license>) | **Verified.** Keep the copyright and licence notice. |
| Vorbis / FLAC | Xiph; BSD-style reference code | **Verified.** No known royalty demand. |
| JPEG | ISO/IEC 10918; no known royalty programme | **Verify.** Widely treated as royalty-free; confirm before a commercial claim. |
| JPEG 2000 | ISO/IEC 15444; patent holders exist | **Legal review.** Do not assume royalty-free. |
| JPEG XL | ISO/IEC 18181; libjxl includes an Additional IP Rights Grant | **Requires verification.** Read the grant before distribution. |
| HEIF / AVIF | ISO/IEC 23008-12 container; codec patents apply | **Legal review** for HEVC payloads; AVIF depends on the AV1 licence and container rights. |
| GIF | LZW patents expired (2003–2004) | **Verified historical position.** The format itself is free to implement. |
| PDF | ISO 32000; Adobe published the reference and patent statements | **Requires verification.** No known royalty for a reader, but confirm before a commercial claim. |
| OOXML | ECMA-376 and ISO/IEC 29500; Microsoft Open Specifications | **Requires verification.** The specification is free to read; patent grants must be checked per part. |
| ODF | OASIS OpenDocument; OASIS royalty-free policy | **Verified specification position.** Implementations still carry their own copyright licences. |
| EPUB | W3C EPUB 3; W3C royalty-free patent policy | **Verified specification position.** |
| Fonts (OpenType) | Microsoft/ISO specification; font files carry separate licences | **Requires per-font review.** The format is free to implement; the font data is not. |
| DICOM | NEMA standard, free to download | **Verified specification position.** Patient-data rules are separate. |

A pool page is not a statement that NOVA needs a licence. It is a statement
that the question exists and must be answered before distribution. The same
applies to an encoder and a decoder: making a file, using a file, and shipping
the tool are different acts.

### 35.3 Attribution duties in plain language

| Duty | When it applies | What NOVA must keep |
| --- | --- | --- |
| Copyright notice | Any redistributed library or file under MIT, BSD, ISC, zlib, Apache-2.0, LGPL or GPL | The notice, the licence text and the list of conditions |
| Licence text | Any redistribution of the covered work | The full licence, in the image or in an accessible notices file |
| Modification notice | A modified LGPL, GPL, MPL or Apache file | A statement that the file changed and the date |
| Corresponding source | GPL, LGPL and AGPL object-code distribution | The source needed to build and relink the covered work |
| Patent notice | AV1, VP8/VP9, Opus and any pool-licensed codec | The patent licence text or notice required by that licence |
| Trademark restriction | Product names such as Dolby, DTS, Adobe, Microsoft, Apple | No implied endorsement; follow the owner's trademark policy |
| No relicensing | Limine and every third-party component | Keep their terms; do not apply GPL-3.0-or-later to their code |

Attribution is not a credit to the company that invented an extension. It is a
legal duty created by a licence. A format name in a compatibility table creates
no duty. A copied library creates duties.

### 35.4 GPL-3.0-or-later compatibility shorthand

| Licence family | Position for NOVA | Note |
| --- | --- | --- |
| MIT, BSD-2-Clause, BSD-3-Clause, ISC, zlib, FTL | Compatible | Keep the notice. |
| Apache-2.0 | Compatible with GPLv3 | Keep the licence and any NOTICE file; state changes. |
| MPL-2.0 | Compatible through the secondary-licence clause | Not compatible if the file says "Incompatible With Secondary Licenses". |
| LGPL-2.1-or-later, LGPL-3.0 | Compatible as a separate, relinkable library | Keep the source and relink rights. |
| GPL-2.0-or-later, GPL-3.0-or-later | Compatible | The combined work stays GPL. |
| GPL-2.0-only, LGPL-2.0-only | Not compatible with GPLv3 without review | There is no automatic upgrade path. |
| CDDL-1.0, EPL-2.0 | Not GPL-compatible | Avoid in the same binary. |
| AGPL-3.0 | Allowed only with AGPL network-source duties | GPLv3 section 13 permits the combination; the AGPL obligations follow. |
| unRAR restriction, proprietary codec licences | Not free or not GPL-compatible | Legal review; prefer a separate optional component. |
| Public domain (SQLite) | Compatible | Keep the provenance record. |

### 35.5 Family records

Each record separates the specification from the libraries. A record with an
open question is not approved for adoption.

#### 35.5.1 Text, markup, ebooks and publishing

| Item | Detail |
| --- | --- |
| Specification | WHATWG HTML (<https://html.spec.whatwg.org/>), W3C XML (<https://www.w3.org/TR/xml/>), CommonMark (<https://spec.commonmark.org/>), OASIS OpenDocument 1.3 (<https://docs.oasis-open.org/office/OpenDocument/v1.3/>), W3C EPUB 3.3 (<https://www.w3.org/TR/epub-33/>), ECMA-376 (<https://ecma-international.org/publications-and-standards/standards/ecma-376/>) |
| Access | Open and free for the HTML, XML, CommonMark and EPUB documents; ODF is free from OASIS; ECMA-376 is free to download, ISO/IEC 29500 is sold by ISO. |
| Patent / commercial | No known royalty for HTML, XML, Markdown or EPUB. OOXML patent grants need a part-by-part check. RTF and legacy Word formats are Microsoft specifications; confirm the Open Specifications terms. |
| Candidate libraries | libxml2 (MIT), Expat (MIT), cmark / cmark-gfm (BSD-2-Clause), tidy-html5 (BSD-like), LibreOffice (MPL-2.0 and LGPL-3.0-or-later) for ODF/OOXML conversion, Apache POI (Apache-2.0) for office parts |
| Duties | Keep the copyright and licence text; state modifications to MPL or LGPL files; publish corresponding source for LGPL binaries. |
| Open question | Whether NOVA imports OOXML itself or through a large office library. A large library brings a large dependency tree and its own CVE surface. |

#### 35.5.2 PDF, PostScript, XPS and DjVu

| Item | Detail |
| --- | --- |
| Specification | ISO 32000-2 (<https://www.iso.org/standard/75839.html>); PDF Association profiles (<https://pdfa.org/>); ECMA-388 for XPS (<https://ecma-international.org/publications-and-standards/standards/ecma-388/>); PostScript Language Reference (Adobe); DjVu format notes (<https://djvu.sourceforge.net/>) |
| Access | ISO standards are sold, though Adobe's PDF 1.7 reference is freely available. ECMA-388 is free. DjVu has no formal ISO standard. |
| Patent / commercial | No known royalty for a PDF reader; verify before a commercial statement. PostScript and DjVu implementations carry their own licences. |
| Candidate libraries | PDFium (BSD-3-Clause; includes third-party parts), pdf.js (Apache-2.0), Poppler (GPL-2.0-or-later), MuPDF (AGPL-3.0 or commercial), Ghostscript (AGPL-3.0 or commercial), DjVuLibre (GPL-2.0-or-later) |
| Duties | GPL and AGPL choices change the distribution model. MuPDF and Ghostscript under AGPL add the network-source duty; a commercial licence removes it. PDFium has per-component notices. |
| Open question | Read-only PDF rendering is the target. Whether NOVA uses a permissive library (PDFium) or a GPL/AGPL one is a legal and architectural decision. |

#### 35.5.3 Raster images

| Item | Detail |
| --- | --- |
| Specification | PNG 3rd edition (<https://www.w3.org/TR/png-3/>), ITU-T T.81 JPEG (<https://www.w3.org/Graphics/JPEG/itu-t81.pdf>), GIF89a (<https://www.w3.org/Graphics/GIF/spec-gif89a.txt>), TIFF 6.0 (Adobe), WebP container (<https://developers.google.com/speed/webp/docs/riff_container>), JPEG 2000 (<https://jpeg.org/jpeg2000/>), JPEG XL (<https://jpeg.org/jpegxl/>), OpenEXR (<https://openexr.com/en/latest/>) |
| Access | PNG, JPEG and GIF specifications are free. TIFF 6.0 is published by Adobe; use a stable archived copy and record it. WebP and EXR are free. JPEG 2000 and JPEG XL specifications are sold as ISO standards; the JPEG committee pages are free summaries. |
| Patent / commercial | PNG and GIF: no known royalty. JPEG: widely treated as royalty-free; verify. JPEG 2000: patent holders exist, legal review. JPEG XL: the libjxl Additional IP Rights Grant must be read. |
| Candidate libraries | libpng (libpng licence), libjpeg-turbo (BSD-3-Clause and IJG), giflib (MIT), libtiff (libtiff licence), libwebp (BSD-3-Clause), OpenJPEG (BSD-2-Clause), libjxl (BSD-3-Clause plus IP grant), OpenEXR (BSD-3-Clause) |
| Duties | Keep the copyright and licence text for every library. libjxl adds its IP grant. libtiff and libpng have their own notice wording; keep the files. |
| Open question | Whether JPEG XL and JPEG 2000 are worth the decoder cost. Both are preserve-first formats in this catalogue. |

#### 35.5.4 AVIF and HEIF

| Item | Detail |
| --- | --- |
| Specification | AV1 Image File Format (<https://aomediacodec.github.io/av1-avif/>); ISO/IEC 23008-12 for HEIF; Nokia HEIF documentation (<https://nokiatech.github.io/heif/>) |
| Access | AVIF is free. ISO/IEC 23008-12 is sold; the Nokia material is free. |
| Patent / commercial | AVIF depends on AV1 (AOMedia Patent License 1.0) and on the HEIF container. HEIC depends on HEVC and the same container. **Legal review** for HEIC. |
| Candidate libraries | libavif (BSD-2-Clause), libheif (LGPL; confirm the version in COPYING), libaom (BSD-2-Clause plus AOM patent licence), dav1d (BSD-2-Clause), libde265 (LGPL-3.0), x265 (GPL-2.0 or commercial) |
| Duties | Reproduce the AOM patent licence with an AV1 implementation. Keep the LGPL source and relink rights for libheif and libde265. Do not assume x265's GPL-2.0 terms combine with GPLv3; legal review. |
| Open question | Whether HEIC decoding is ever enabled by default. A patent-encumbered codec in a base image is a distribution decision, not a parser choice. |

#### 35.5.5 Camera RAW

| Item | Detail |
| --- | --- |
| Specification | Adobe DNG specification (Digital Negative); camera makers publish no complete public specification for CR2, CR3, NEF, ARW and similar formats |
| Access | DNG is free to download. Most vendor RAW formats are documented only by reverse engineering. |
| Patent / commercial | Adobe's DNG SDK has its own licence. Vendor RAW formats may involve patents and confidential metadata. **Legal review** before a decoder ships. |
| Candidate libraries | LibRaw (LGPL-2.1 or CDDL-1.0, choose LGPL for GPL compatibility), rawspeed (LGPL-2.1), Adobe DNG SDK (Adobe licence, not GPL-compatible), dcraw (legacy; check its licence) |
| Duties | LibRaw's CDDL option is not GPL-compatible; the LGPL option is. Keep the copyright and licence. Do not redistribute camera profiles that carry their own terms. |
| Open question | Whether NOVA supports RAW at all, or only preserves the files. A camera support list is a maintenance promise. |

#### 35.5.6 Vector and layered documents

| Item | Detail |
| --- | --- |
| Specification | W3C SVG 2 (<https://www.w3.org/TR/SVG2/>); Adobe Illustrator and Photoshop formats are proprietary but documented by Adobe; CorelDRAW is proprietary; GIMP XCF is documented in the GIMP source |
| Access | SVG is free. Adobe and Corel documentation is free to read but not a patent or implementation licence. XCF has no formal standard. |
| Patent / commercial | SVG has no known royalty. PSD, AI and CDR implementations may need Adobe or Corel terms for full fidelity. **Requires verification** for PSD readers. |
| Candidate libraries | librsvg (LGPL-2.1-or-later), Cairo (LGPL-2.1 or MPL-1.1), libcdr (MPL-2.0), libwmf (LGPL-2.1-or-later), psd-tools (MIT), GIMP (GPL-3.0-or-later) for XCF |
| Duties | MPL-2.0 files require notice and source for modified files. LGPL libraries require relink rights. SVG rendering must block scripts and external references. |
| Open question | Whether layered formats get a reader or only preservation and a flattened preview. Full layer fidelity is a large editor project. |

#### 35.5.7 Lossless and uncompressed audio

| Item | Detail |
| --- | --- |
| Specification | FLAC (RFC 9639, <https://www.rfc-editor.org/rfc/rfc9639.html>), Ogg (RFC 3533, <https://www.rfc-editor.org/rfc/rfc3533>), WAVE/RIFF (Microsoft), AIFF (Apple), CAF (Apple), ALAC (Apple open source) |
| Access | FLAC and Ogg RFCs are free. RIFF, AIFF and CAF documentation is published by Microsoft and Apple; record the exact document. ALAC source is open. |
| Patent / commercial | FLAC, Vorbis, Opus and ALAC have no known royalty demand in the reference material. ALAC's patent position should be confirmed before a commercial claim. |
| Candidate libraries | libFLAC (BSD-3-Clause), libsndfile (LGPL-2.1-or-later), libogg (BSD-3-Clause), Apple ALAC (Apache-2.0), WavPack (BSD-3-Clause) |
| Duties | Keep notices. libsndfile is LGPL: keep the relink rights and source for the library. |
| Open question | Whether DSD playback is ever in scope. It needs a separate decoder and hardware path. |

#### 35.5.8 MP3, AAC, AC-3, DTS and other patent-bearing audio

| Item | Detail |
| --- | --- |
| Specification | ISO/IEC 11172-3 and 13818-3 for MP3; ISO/IEC 13818-7 and 14496-3 for AAC; ETSI TS 102 366 for AC-3/E-AC-3 (<https://www.etsi.org/deliver/etsi_ts/102300_102399/102366/>); ETSI TS 102 114 for DTS (<https://www.etsi.org/deliver/etsi_ts/102100_102199/102114/>) |
| Access | ETSI documents are free. ISO documents are sold. |
| Patent / commercial | AAC: Via LA pool. AC-3/E-AC-3: Dolby licensing. DTS: Xperi licensing. MP3: widely reported expired patents; verify. **Legal review.** |
| Candidate libraries | mpg123 (LGPL-2.1-or-later), libmad (GPL-2.0-or-later), faad2 (GPL-2.0-or-later), fdk-aac (Fraunhofer licence, not GPL-compatible), liba52 (GPL-2.0-or-later), libdca (GPL-2.0-or-later), FFmpeg (LGPL-2.1-or-later by default) |
| Duties | GPL audio decoders keep the combined work GPL. fdk-aac has a custom licence with field-of-use terms. LAME is LGPL-2.0 with GPL decoding parts; its compatibility with GPLv3 needs review. |
| Open question | Whether any patent-bearing decoder is shipped by default or installed as an optional component. This is a distribution-policy decision. |

#### 35.5.9 Opus, Vorbis, Theora, VP8/VP9 and AV1

| Item | Detail |
| --- | --- |
| Specification | Opus (RFC 6716, <https://www.rfc-editor.org/rfc/rfc6716>), Vorbis (<https://xiph.org/vorbis/doc/Vorbis_I_spec.html>), Theora (Xiph), VP8/VP9 (Google WebM, <https://www.webmproject.org/>), AV1 (<https://aomedia.org/specifications/av1/>) |
| Access | All specifications are free. The AV1 specification is free from AOMedia. |
| Patent / commercial | Opus: royalty-free patent licences, BSD reference code. Vorbis and Theora: royalty-free position. VP8/VP9: Google royalty-free grant for Google-owned patents. AV1: AOMedia Patent License 1.0, royalty-free with reciprocal conditions. |
| Candidate libraries | libopus (BSD-3-Clause), libvorbis (BSD-3-Clause), libtheora (BSD-3-Clause), libvpx (BSD-3-Clause), libaom (BSD-2-Clause), dav1d (BSD-2-Clause), SVT-AV1 (BSD-2-Clause-Patent) |
| Duties | Reproduce the Opus and AOM patent licences with the implementation. Keep the copyright notice. The AOM licence requires the licensee to make its necessary claims available on the same terms. |
| Open question | Whether the AOM reciprocal terms are acceptable for NOVA's distribution model. Legal review of the patent licence, not the BSD code licence. |

#### 35.5.10 H.264 / AVC

| Item | Detail |
| --- | --- |
| Specification | ITU-T H.264 and ISO/IEC 14496-10; ITU recommendation page (<https://www.itu.int/rec/T-REC-H.264>) |
| Access | The ITU recommendation is free to download. The ISO edition is sold. |
| Patent / commercial | Via LA AVC/H.264 pool (<https://www.via-la.com/licensing-programs/avc-h-264>); individual licensors may also hold essential claims. **Legal review.** |
| Candidate libraries | OpenH264 (BSD-2-Clause), x264 (GPL-2.0 or commercial), FFmpeg (LGPL-2.1-or-later by default) |
| Duties | Cisco's royalty coverage applies only to the binary that Cisco distributes; a source build puts the royalty question back on the distributor (<https://www.openh264.org/faq.html>). x264's GPL-2.0 terms need review before combining with GPLv3. |
| Open question | Whether NOVA decodes H.264 at all, and if so through the Cisco binary, a pool licence, or not at all. |

#### 35.5.11 H.265 / HEVC and H.266 / VVC

| Item | Detail |
| --- | --- |
| Specification | ITU-T H.265 and ISO/IEC 23008-2; ITU-T H.266 and ISO/IEC 23090-3 |
| Access | ITU recommendations are free to download; ISO editions are sold. |
| Patent / commercial | Access Advance HEVC Advance (<https://accessadvance.com/licensing-programs/hevc-advance>); VCL Advance, former Via LA HEVC/VVC programme (<https://accessadvance.com/licensing-programs/vcl-advance>); unpooled licensors may exist. **Legal review.** |
| Candidate libraries | libde265 (LGPL-3.0), x265 (GPL-2.0 or commercial), kvazaar (LGPL-2.1-or-later), FFmpeg (LGPL-2.1-or-later by default) |
| Duties | Keep the LGPL source and relink rights. x265's GPL-2.0 terms are not automatically GPLv3-compatible. |
| Open question | Whether HEVC is ever enabled by default. The answer may be "never in the base image". |

#### 35.5.12 Containers and streaming

| Item | Detail |
| --- | --- |
| Specification | ISO/IEC 14496-12 (ISO BMFF); RFC 9559 (Matroska, <https://www.rfc-editor.org/rfc/rfc9559>); WebM (<https://www.webmproject.org/>); Microsoft AVI/RIFF documentation; Apple QuickTime File Format; ITU-T H.222.0 for MPEG-2 systems; SMPTE ST 377-1 for MXF; RFC 8216 for HLS (<https://www.rfc-editor.org/rfc/rfc8216>); ISO/IEC 23009-1 for DASH |
| Access | Matroska, WebM, HLS and ITU H.222.0 are free. ISO BMFF, DASH and SMPTE MXF are sold. Apple and Microsoft publish their container documentation. |
| Patent / commercial | Container specifications generally carry no royalty; the codecs inside them do. HLS and DASH are manifest formats and add no codec licence. |
| Candidate libraries | FFmpeg/libavformat (LGPL-2.1-or-later), libebml and libmatroska (LGPL-2.1-or-later), GPAC (LGPL-2.1-or-later), Bento4 (GPL-2.0 or commercial) |
| Duties | LGPL libraries need source and relink rights. Keep the copyright notices. A demuxer does not grant a codec licence. |
| Open question | Whether the first player is built on FFmpeg or on a smaller per-container stack. The licence and CVE surface differ. |

#### 35.5.13 Subtitles and playlists

| Item | Detail |
| --- | --- |
| Specification | WebVTT (<https://www.w3.org/TR/webvtt1/>), TTML (<https://www.w3.org/TR/ttml2/>), HLS playlist (RFC 8216). SubRip, ASS/SSA, M3U and PLS have no formal standard. |
| Access | WebVTT, TTML and RFC 8216 are free. The others are de facto formats documented by their tools. |
| Patent / commercial | No known royalty. |
| Candidate libraries | libass (ISC), FFmpeg (LGPL-2.1-or-later) for demuxing and subtitle streams |
| Duties | Keep the ISC notice. No attribution is owed to a format inventor. |
| Open question | Whether NOVA ever renders ASS styling. It is a small renderer with a large effect set. |

#### 35.5.14 Fonts and font collections

| Item | Detail |
| --- | --- |
| Specification | OpenType (<https://learn.microsoft.com/en-us/typography/opentype/spec/>), TrueType reference (Apple), WOFF (<https://www.w3.org/TR/WOFF/>), WOFF2 (<https://www.w3.org/TR/WOFF2/>), ISO/IEC 14496-22 |
| Access | Microsoft and W3C documents are free. ISO/IEC 14496-22 is sold. Apple's TrueType reference is free. |
| Patent / commercial | No known royalty for implementing the font formats. Font files themselves carry separate licences, and many forbid redistribution or embedding. |
| Candidate libraries | FreeType (FTL or GPL-2.0-or-later), HarfBuzz (MIT-style "Old MIT"), FriBidi (LGPL-2.1-or-later), fontconfig (MIT-like) |
| Duties | FreeType's FTL requires a credit line in the product documentation; its licence text says FTL is GPLv3-compatible and GPLv2-incompatible. Keep the font's own licence with the font. |
| Open question | Which fonts may be shipped in the NOVA image. This is a per-font review, not a format decision. |

#### 35.5.15 Archives and compression

| Item | Detail |
| --- | --- |
| Specification | ZIP APPNOTE (<https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT>), 7z format (<https://www.7-zip.org/7z.html>), RAR (<https://www.rarlab.com/rar_add.htm>), POSIX pax, GNU tar, gzip (RFC 1952), bzip2, XZ, Zstandard (RFC 8878), LZ4, Brotli (RFC 7932) |
| Access | All are free to read. ZIP APPNOTE is a vendor document; the ISO edition is sold. |
| Patent / commercial | No known royalty for ZIP, TAR, gzip, bzip2, XZ, Zstandard, LZ4 or Brotli. RAR compression is proprietary; RAR extraction is allowed under the unRAR terms. |
| Candidate libraries | libarchive (BSD-2-Clause), zlib (zlib licence), minizip-ng (zlib licence), libzip (BSD-3-Clause), 7-Zip (LGPL-2.1-or-later with unRAR restriction), unrar (custom freeware), liblzma (public domain and LGPL-2.1-or-later), zstd (BSD-3-Clause or GPL-2.0) |
| Duties | 7-Zip redistributions must reproduce its licence information, including the unRAR restriction. unRAR forbids building a RAR-compatible archiver and is not GPL-compatible (<https://www.7-zip.org/license.txt>). |
| Open question | Whether RAR extraction is worth a non-GPL optional component. The unRAR licence cannot be folded into GPL code. |

#### 35.5.16 Packages and installers

| Item | Detail |
| --- | --- |
| Specification | Debian Policy, RPM format documentation, MSIX and MSI documentation (Microsoft), AppImage specification, Flatpak documentation, Snapcraft documentation, JAR specification |
| Access | Free vendor documentation for most; some package-manager policies are free software project documents. |
| Patent / commercial | No known royalty for the package formats themselves. Installer logic and bundled code keep their own licences. |
| Candidate libraries | libarchive (BSD-2-Clause), dpkg (GPL-2.0-or-later), rpm (LGPL-2.1-or-later and GPL-2.0-or-later), msitools (LGPL-3.0-or-later), libflatpak (LGPL-2.1-or-later) |
| Duties | Keep the notices. A package reader must not execute maintainer scripts or installer actions. |
| Open question | Whether NOVA ever installs foreign packages. The catalogue assumes preservation and listing only. |

#### 35.5.17 Disk images, virtual disks and file systems

| Item | Detail |
| --- | --- |
| Specification | ECMA-119 for ISO 9660 (<https://ecma-international.org/publications-and-standards/standards/ecma-119/>), ECMA-167 for UDF, Microsoft VHDX and WIM Open Specifications, QEMU QCOW2 documentation (<https://www.qemu.org/docs/master/interop/qcow2.html>), DMTF OVF (<https://www.dmtf.org/standards/ovf>), VMware VMDK documentation |
| Access | ECMA documents are free. Microsoft Open Specifications are free to download. QEMU documentation is free. VMware documentation is free to read. |
| Patent / commercial | No known royalty for the image containers. File-system implementations carry their own licences and patents; NTFS and APFS are proprietary. |
| Candidate libraries | libguestfs (LGPL-2.1-or-later), QEMU tools (GPL-2.0), libvmdk / libvhdi / libqcow (LGPL-2.1-or-later), The Sleuth Kit (IBM Public License and CPL) |
| Duties | Keep the LGPL source and relink rights. Do not mount a foreign image with write access by default. |
| Open question | Whether image mounting is a storage feature or a format feature. The catalogue treats it as storage, outside the format service. |

#### 35.5.18 Databases

| Item | Detail |
| --- | --- |
| Specification | SQLite file format (<https://www.sqlite.org/fileformat2.html>), DuckDB storage documentation, MySQL InnoDB file-space documentation, PostgreSQL storage documentation, Redis RDB notes, LevelDB table format |
| Access | SQLite documentation is public domain. DuckDB, MySQL, PostgreSQL and LevelDB documents are free. Access, SQL Server and Oracle formats are proprietary. |
| Patent / commercial | SQLite is public domain. Other engines use their own licences; the file format does not grant a right to use the engine. Access and SQL Server need Microsoft terms. |
| Candidate libraries | SQLite (public domain), mdbtools (GPL-2.0-or-later) for Access, DuckDB (MIT), LevelDB (BSD-3-Clause), RocksDB (Apache-2.0 or GPL-2.0) |
| Duties | SQLite has no copyright notice requirement, but its provenance record stays in the inventory. Keep the licences of every engine library. |
| Open question | Whether NOVA reads Access or SQL Server files at all. Preserve-only is a valid answer. |

#### 35.5.19 Columnar and binary data interchange

| Item | Detail |
| --- | --- |
| Specification | Apache Parquet (<https://parquet.apache.org/docs/file-format/>), Apache Arrow (<https://arrow.apache.org/docs/format/Columnar.html>), Apache Avro (<https://avro.apache.org/docs/1.12.0/specification/>), Apache ORC (<https://orc.apache.org/specification/>), CBOR (RFC 8949, <https://www.rfc-editor.org/rfc/rfc8949>), MessagePack (<https://github.com/msgpack/msgpack/blob/master/spec.md>), BSON (<https://bsonspec.org/>), Protocol Buffers (<https://protobuf.dev/programming-guides/encoding/>) |
| Access | All are open specifications. BSON's specification page states its own licence; read it before copying text. |
| Patent / commercial | No known royalty for the formats. Implementations are permissively licensed. |
| Candidate libraries | Arrow and Parquet (Apache-2.0), Avro (Apache-2.0), ORC (Apache-2.0), libcbor (MIT), msgpack-c (Apache-2.0), libbson (Apache-2.0), protobuf (BSD-3-Clause) |
| Duties | Keep the Apache NOTICE files and state modifications. Apache-2.0 is compatible with GPLv3. |
| Open question | Whether analytics formats belong in a desktop OS image or in an optional data tool. The catalogue assumes optional. |

#### 35.5.20 Programming, executables and debug data

| Item | Detail |
| --- | --- |
| Specification | ELF System V gABI (<https://refspecs.linuxfoundation.org/elf/elf.pdf>), PE/COFF (<https://learn.microsoft.com/en-us/windows/win32/debug/pe-format>), Mach-O (Apple), WebAssembly (<https://webassembly.github.io/spec/core/>), Java class file (JVM specification), DWARF (<https://dwarfstd.org/>), PDB (Microsoft Open Specifications) |
| Access | ELF, PE, WebAssembly, Java and DWARF documents are free. Apple's Mach-O documentation is free. Microsoft Open Specifications are free to download. |
| Patent / commercial | No known royalty for the container formats. Some instruction-set or runtime patents may apply to execution, not to parsing. |
| Candidate libraries | LIEF (Apache-2.0), Capstone (BSD-3-Clause), Zydis (MIT), libelf (LGPL-2.1-or-later; check the elfutils variant), LLVM (Apache-2.0 with LLVM exception), wasmtime (Apache-2.0 with LLVM exception) |
| Duties | Keep the notices. An executable reader is not a loader and does not run code. The Linux kernel module format is GPL-2.0-only in practice; parsing it does not change that. |
| Open question | Whether NOVA ships a disassembler or only a header and symbol viewer. |

#### 35.5.21 CAD, 3D and engineering

| Item | Detail |
| --- | --- |
| Specification | glTF (<https://registry.khronos.org/glTF/>), USD (<https://openusd.org/>), COLLADA (<https://www.khronos.org/collada/>), 3MF (<https://3mf.io/specification/>), STEP (ISO 10303), IGES 5.3, DWG/DXF (Autodesk and ODA), IFC (<https://www.buildingsmart.org/standards/bsi-standards/industry-foundation-classes/>) |
| Access | glTF, USD and IFC documents are free. STEP and IGES standards are sold or archived. Autodesk and ODA publish DXF/DWG documentation under their own terms. |
| Patent / commercial | No known royalty for glTF, USD, COLLADA or 3MF. Proprietary CAD formats need vendor terms for full fidelity. **Requires verification** per format. |
| Candidate libraries | Assimp (BSD-3-Clause), Open CASCADE (LGPL-2.1-or-later with exception), OpenUSD (Apache-2.0 modified), Draco (Apache-2.0), tinygltf (MIT), libdxfrw (GPL-2.0-or-later) |
| Duties | Open CASCADE's exception and OpenUSD's modified Apache terms must be read in full. Assimp has per-importer licences; check each importer added to a build. |
| Open question | Whether any CAD format reaches more than F0. The catalogue recommends preserve-only except glTF, OBJ and STL previews. |

#### 35.5.22 Game assets and archives

| Item | Detail |
| --- | --- |
| Specification | No general specification. Formats are defined by engines (id Software, Valve, Epic, Unity, Godot) and are version-specific. |
| Access | Some older formats are documented by the community; newer ones are proprietary. |
| Patent / commercial | No known royalty for the archives themselves. Game content and engine code keep their own licences and EULAs. |
| Candidate libraries | Engine-specific tools; Kaitai Struct definitions for research; no general library is recommended |
| Duties | Do not redistribute extracted game content. Preserve the archive; do not bypass DRM or anti-cheat. |
| Open question | Whether NOVA reads any game archive. The catalogue recommends preservation and a clear unsupported message. |

#### 35.5.23 Scientific and medical data

| Item | Detail |
| --- | --- |
| Specification | DICOM (<https://www.dicomstandard.org/>), FITS (<https://fits.gsfc.nasa.gov/fits_standard.html>), HDF5 (<https://docs.hdfgroup.org/hdf5/develop/_f_m_t3.html>), NetCDF (<https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html>), NIfTI (<https://nifti.nimh.nih.gov/>), hts-specs for SAM/BAM/CRAM/VCF (<https://samtools.github.io/hts-specs/>) |
| Access | DICOM, FITS, HDF5, NetCDF and hts-specs are free. Some medical and genomic standards have registration steps. |
| Patent / commercial | No known royalty for the containers. DICOM is a NEMA standard with a free specification. |
| Candidate libraries | DCMTK (BSD-3-Clause), GDCM (BSD-3-Clause), ITK (Apache-2.0), cfitsio (BSD-like), HDF5 (BSD-3-Clause), netCDF (BSD-3-Clause), libmatio (BSD-2-Clause) |
| Duties | Keep the notices. DICOM patient data needs access control, de-identification and audit rules before any parser runs. |
| Open question | Whether NOVA handles medical data at all. This is a privacy decision before it is a format decision. |

#### 35.5.24 GIS and mapping

| Item | Detail |
| --- | --- |
| Specification | GeoJSON (RFC 7946, <https://www.rfc-editor.org/rfc/rfc7946>), GeoPackage (<https://www.geopackage.org/spec/>), GPX (<https://www.topografix.com/gpx.asp>), KML (<https://developers.google.com/kml/documentation/kmlreference>), OGC Simple Features, Esri Shapefile whitepaper, LAS (<https://www.asprs.org/divisions-committees/lidar-division/laser-las-file-format-exchange-activities>) |
| Access | RFC 7946, GeoPackage, GPX and KML are free. OGC standards are free to download. Esri and ASPRS documents are free. |
| Patent / commercial | No known royalty for the formats. Coordinate-system data may carry its own terms. |
| Candidate libraries | GDAL (MIT), PROJ (MIT), GEOS (LGPL-2.1-or-later), SpatiaLite (MPL-1.1, GPL-2.0 or GPL-3.0), libgeotiff (MIT), PDAL (BSD-3-Clause) |
| Duties | GDAL and PROJ keep their notices. GEOS is LGPL: keep source and relink rights. |
| Open question | Whether GIS is a base feature or an optional application. The catalogue assumes optional. |

#### 35.5.25 Email, contacts and calendars

| Item | Detail |
| --- | --- |
| Specification | RFC 5322 (<https://www.rfc-editor.org/rfc/rfc5322>), MIME RFC 2045 to 2049, iCalendar RFC 5545 (<https://www.rfc-editor.org/rfc/rfc5545>), vCard RFC 6350 (<https://www.rfc-editor.org/rfc/rfc6350>), LDIF RFC 2849 (<https://www.rfc-editor.org/rfc/rfc2849>), Microsoft [MS-OXMSG] and [MS-PST] |
| Access | RFCs are free. Microsoft Open Specifications are free to download. Apple Mail and Outlook for Mac stores are proprietary. |
| Patent / commercial | No known royalty for the RFC formats. Microsoft and Apple store formats need vendor terms for full fidelity. |
| Candidate libraries | libical (MPL-2.0 or LGPL-2.1), libetpan (BSD-3-Clause), libpst (GPL-2.0-or-later), libmsg? (check the project licence) |
| Duties | Keep the notices. Email attachments are untrusted parts; the same sandbox and type limits apply. |
| Open question | Whether NOVA reads a mailbox store or only single messages. A store reader is a database project. |

#### 35.5.26 Certificates, keys and cryptographic containers

| Item | Detail |
| --- | --- |
| Specification | RFC 5280 (X.509, <https://www.rfc-editor.org/rfc/rfc5280>), RFC 7468 (PEM, <https://www.rfc-editor.org/rfc/rfc7468>), RFC 5652 (CMS, <https://www.rfc-editor.org/rfc/rfc5652>), RFC 7292 (PKCS#12, <https://www.rfc-editor.org/rfc/rfc7292>), RFC 9580 (OpenPGP, <https://www.rfc-editor.org/rfc/rfc9580>), KeePass KDBX documentation (<https://keepass.info/help/kb/kdbx_4.html>) |
| Access | All RFCs and KeePass documents are free. Java KeyStore is documented in OpenJDK source. |
| Patent / commercial | No known royalty for the container formats. Algorithms may carry patents; the container does not grant algorithm rights. |
| Candidate libraries | OpenSSL (Apache-2.0 since 3.0), libsodium (ISC), GnuTLS (LGPL-2.1-or-later), RNP (BSD-2-Clause), Sequoia (LGPL-2.0-or-later) |
| Duties | Keep the notices. OpenSSL 1.x's licence is GPL-incompatible; version 3.0 moved to Apache-2.0. Check the exact version and any exception. |
| Open question | Whether NOVA validates certificate chains or only displays them. Validation is a security feature with its own test burden. |

#### 35.5.27 Operating-system application and system files

| Item | Detail |
| --- | --- |
| Specification | PE/COFF and MSIX/AppX (Microsoft), ELF gABI, Mach-O (Apple), Debian Policy, RPM documentation, Android DEX format (<https://source.android.com/docs/core/runtime/dex-format>), Apple bundle documentation |
| Access | Free vendor and project documentation for most formats. Some Apple bundle details are documented only in Xcode documentation. |
| Patent / commercial | No known royalty for the file containers. Running or loading foreign binaries is outside the format scope. |
| Candidate libraries | LIEF (Apache-2.0), libelf (LGPL-2.1-or-later), file(1) magic database (BSD-2-Clause) |
| Duties | Keep the notices. Do not load a foreign driver or execute a foreign binary as a format feature. |
| Open question | Whether NOVA ever offers a compatibility layer. The catalogue assumes preservation and inspection only. |

#### 35.5.28 Backup and synchronisation

| Item | Detail |
| --- | --- |
| Specification | No general standard. Borg, Restic and Duplicity document their own repository formats; generic `.bak` files have none. |
| Access | Project documentation is free. |
| Patent / commercial | No known royalty for the repository formats. Encryption inside a backup uses the same algorithm questions as any crypto format. |
| Candidate libraries | restic (BSD-2-Clause), BorgBackup (BSD-3-Clause), Duplicity (GPL-2.0-or-later), rsync (GPL-3.0-or-later) |
| Duties | Keep the notices. A backup repository reader must verify integrity before restore and must not write to a repository it does not own. |
| Open question | Whether NOVA reads foreign backup repositories at all. This is a recovery-tool decision. |

#### 35.5.29 Film, broadcast, print, PCB and music notation

| Item | Detail |
| --- | --- |
| Specification | SMPTE ST 268 (DPX, sold), SMPTE ST 377-1 (MXF, sold), AAF documentation, OpenTimelineIO (<https://opentimelineio.readthedocs.io/>), Ucamco Gerber specification (<https://www.ucamco.com/en/gerber>), IPC-2581 (sold), GDSII (no free standard), MusicXML (<https://www.w3.org/2021/06/musicxml40/>) |
| Access | Some standards are sold by SMPTE, IPC and ISO. Gerber, OpenTimelineIO and MusicXML are free. |
| Patent / commercial | Proprietary project formats (AEP, PRPROJ, INDD, RVT) need vendor terms. Gerber and MusicXML are free to implement. **Requires verification** per format. |
| Candidate libraries | OpenColorIO (Apache-2.0), OpenEXR (BSD-3-Clause), OpenTimelineIO (Apache-2.0), Open CASCADE (LGPL-2.1-or-later with exception) |
| Duties | Keep the notices. A LUT or colour transform may carry its own licence from the colour house. |
| Open question | Whether any of these formats is more than preserve-only. The catalogue recommends F0 only, except OpenEXR preview. |

### 35.6 Formats with unresolved licensing information

These entries remain **unverified**. No reliable public licensing statement was
found in this review. Do not adopt them without a written answer.

| Format or family | What remains unknown |
| --- | --- |
| MOBI, AZW3, KFX | No public specification; reverse-engineering and DRM rules are unclear. Preserve only. |
| Adobe Illustrator (`.ai`), Photoshop (`.psd`) | Format documentation exists, but the terms for a third-party reader or writer need review. |
| CorelDRAW (`.cdr`) | Proprietary format and no public specification. |
| Apple iWork (`.pages`, `.numbers`, `.key`) | Undocumented package layout; format changes between releases. |
| Autodesk DWG, Revit, 3ds Max, Maya | Vendor SDK and developer terms apply; public format descriptions are partial. |
| Microsoft Access (`.accdb`) | Proprietary database format; no public file-format specification found. |
| Outlook `.ost` | Proprietary store; the `.pst` specification does not cover every `.ost` variant. |
| RAR compression | Proprietary algorithm; unRAR covers extraction only and is not GPL-compatible. |
| MP3 patent expiry | Widely reported, not confirmed from a current authoritative statement in this review. |
| JPEG and PDF royalty position | Commonly treated as royalty-free, but no current statement was verified for this revision. |
| HEIF container patents | The container is an ISO standard; the patent position depends on the codec and on unpooled holders. |
| Game archives | Engine-specific and often undocumented; EULAs may restrict extraction. |
| Font files in general | The format is free, but each font has its own licence and embedding rules. |
| Proprietary codec binaries | Any vendor binary carries its own EULA, which may forbid redistribution or reverse engineering. |

## 36. Outstanding decisions

| ID | Decision | Why it is open |
| --- | --- | --- |
| C-1 | Which native formats survive review | Many entries have no defined job. |
| C-2 | Native format specifications and magic values | None exist; none are invented here. |
| C-3 | Native extension collisions | No registry check was done. |
| C-4 | `.nsc` vs `.nsl`, `.npr` vs `.nprj`, `.npl` vs `.nplst` | Names overlap. |
| C-5 | Whether `.nmg`, `.nic`, `.nwp`, `.nsub` carry semantics beyond established formats | Established formats may be enough. |
| C-6 | Whether `.nsnd`, `.n3d`, `.ntex` are asset containers or hidden media formats | The no-custom-media rule must hold. |
| C-7 | The first office import format | DOCX, ODT and XLSX have different costs. |
| C-8 | PDF rendering scope | Read-only page rendering is not editing. |
| C-9 | Database scope | SQLite first; a server is a service. |
| C-10 | Codec and patent review | No codec ships before legal review. |
| C-11 | Whether H.264, H.265, AAC, AC-3 or DTS are enabled by default | Each has a pool or commercial licensing question. |
| C-12 | Whether RAR extraction is worth a non-GPL optional component | The unRAR licence is not GPL-compatible. |
| C-13 | Whether HEIC/HEIF decoding is enabled by default | HEVC patent exposure. |
| C-14 | Which fonts may ship in the image | Per-font redistribution terms. |
| C-15 | Whether medical or genomic formats are in scope | Privacy and specialist parsing. |
| C-16 | Whether foreign packages are ever installed | Preservation and listing are the current assumption. |
| C-17 | Whether analytics formats ship in the base image | Optional data tools may be a better home. |

## 37. Sources, verification and limits

### 37.1 Source policy

This revision used official sources where they exist: standards bodies, RFC
Editor, project repositories, licence files and patent-pool administrators.
Community summaries and blogs were not used as authority. Where no reliable
source was found, the entry is marked unverified and the unknown is stated.

### 37.2 Verification status of this document

| Check | Result |
| --- | --- |
| Internal Markdown links | Checked with a script; no broken relative link in this revision. |
| External links | Present for the main specification, licence and pool pages. Some reach vendor pages that can move; the link text names the owner. |
| Table shape | Every family table has a header, a separator and consistent column counts. |
| Duplicate format entries | Cross-family repeats were removed; shared formats are recorded once and referenced. |
| Extension collisions | Recorded in section 31; unresolved ones stay marked. |
| Licensing claims | Checked against the official pages listed in section 35 where possible; unresolved items are marked. |
| Implementation claims | None. No parser, codec, converter or format service exists. |
| Verification claims | None. No format was tested on NOVA OS. |
| Files outside the documentation scope | See the milestone report. |

### 37.3 Limits

- No parser, codec, converter or format service was written or tested.
- No extension collision was checked against an external registry.
- No native format specification exists.
- No licensing entry is legal advice.
- No patent search was performed. Pool pages and official statements were read;
  a freedom-to-operate analysis was not.
- No claim in this catalogue was tested on NOVA OS, because NOVA has no file
  system or user space yet.
- Format popularity changes. A low priority is not a permanent judgement.

## 38. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created from the owner's file-format catalogue notes. Added the native format inventory, standard format families, handling classes, collision checks, implementation priorities and open decisions. No code change. |
| 2026-12-10 | Expanded to a full established-format inventory across documents, office, PDF, images, RAW, audio, video, subtitles, fonts, archives, packages, disk and VM images, file systems, databases, structured data, programming, executables, CAD, games, science, GIS, email, security, OS files, backup and industry formats. Added the licensing, patent and attribution register, expanded collisions and content signatures, and separated the native review state from the handling class. Documentation only; no code change. |


