# NOVA OS File-Format Catalogue

**Status:** Planning reference. No parser, codec, format or compatibility claim
in this document is implemented.
**Written:** 2026-12-10.
**Scope:** Native NOVA formats, established formats that NOVA should recognise,
preserve or support, handling classes, collision risks and implementation
priorities.
**Related:** [`../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md),
[`../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md),
[`../applications/APPLICATION-ARCHITECTURE.md`](../applications/APPLICATION-ARCHITECTURE.md),
[`../storage/STORAGE-ARCHITECTURE.md`](../storage/STORAGE-ARCHITECTURE.md),
[`../../ROADMAP.md`](../../ROADMAP.md),
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

> **Placement.** The source notes suggested
> `documentation/architecture/NOVA-OS-FILE-FORMAT-CATALOG.md`. The repository
> already had an empty `documentation/formats/` directory for this subject, and
> `documentation/architecture/` holds design principles and hardware
> abstraction. The catalogue is placed in `documentation/formats/` so that
> format documents stay together. The directory is new content, not a new
> convention.
> **No implementation claim.** A handling class below says what NOVA plans to
> do. It does not say what NOVA does today. NOVA has no file system, no user
> space and no file parser.

## 1. Purpose

This catalogue answers four questions:

1. Which formats should NOVA create itself?
2. Which established formats should it open, convert, or only preserve?
3. Which extensions are risky, duplicated, or unverified?
4. In what order should format support arrive?

It is a reference for design and review. It is not a specification for any
format, and it does not approve any parser.

The architecture that uses this catalogue is in
[`FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md).
That plan defines the format service, the F0 to F5 capability levels, the
security model and the staged FF0 to FF9 plan.

## 2. Design principles

1. **Established formats win.** A custom format needs a clear technical or
   architectural benefit. Popularity of a new extension is not a benefit.
2. **No custom audio, video or font formats.** NOVA uses established codecs and
   font standards. It may have its own players, codec interfaces and metadata
   systems.
3. **The kernel does not parse files.** Format work belongs in user-space
   libraries, services and applications.
4. **Content first, extension second.** Type detection uses bytes and structure.
   The extension is a hint.
5. **Preserve before interpret.** NOVA must be able to store and copy a file
   without changing it, even when it cannot read the content.
6. **No silent data loss.** Every lossy import or export reports what is lost.
7. **Parsers are untrusted.** Hostile input is the normal case, not the
   exception. A parser gets a memory cap, a time cap and no ambient authority.
8. **Licence first.** A parser or codec with unclear terms is not adopted.
9. **No invented specifications.** A proposed format has requirements, not magic
   numbers. This catalogue does not define byte sequences.
10. **One format service.** Applications ask the service. They do not each link
    a different PDF library.

## 3. Handling classes

These classes describe the kind of support. They are separate from the F0 to F5
capability levels in the compatibility plan. A format can be recognised at F0
and still have no reader.

| Class | Meaning | Evidence needed before the claim |
| --- | --- | --- |
| **Native** | NOVA has its own implementation of the format, usually because NOVA defined it. | A published specification, a reference parser, and conformance tests. |
| **Compatible** | NOVA reads or writes the format through a parser, library, codec, converter or compatibility layer. | A parser record with version and licence, plus a test corpus. |
| **Preserve** | NOVA can store, copy, move and delete the file without interpreting it. | A byte-for-byte round-trip test. |
| **Recognise** | NOVA can identify the type and report basic information or a warning. | A detection test with minimal, real and malformed samples. |
| **Unsupported** | NOVA does not handle the format. | A stated limitation. No silent failure. |

Rules:

- A category is never called supported because one format in it is supported.
- "Compatible" is not a promise of full fidelity. State the level (F0 to F5)
  and the known losses.
- A viewer is not an editor. A converter is not an editor.
- A file that cannot be interpreted is still preserved unless the user deletes
  it.

## 4. Native NOVA formats

### 4.1 Policy

A native format is justified only when one of these is true:

- no established format can carry the required semantics;
- the data is security-sensitive and needs a NOVA-defined envelope;
- the format is a system object, not a document for exchange.

The proposed family below is a design inventory. It is not approved, and no
format in it has a specification. Several entries need review before they earn
a place. The table marks the class as essential, optional, experimental or
review.

### 4.2 Proposed family

All entries are proposals. No magic number, header layout or versioning scheme
is defined here.

| Extension | Proposed purpose | Kind | Class | Notes |
| --- | --- | --- | --- | --- |
| `.nxe` | Executable program | binary | essential | needs a loader and ABI, not before user space |
| `.nlb` | Shared or static library | binary | essential | link model not decided |
| `.nsl` | Script source | text | optional | language not chosen |
| `.nmd` | Loadable module | binary | optional | overlaps `.nob`; resolve before use |
| `.nsrv` | Service definition | text | optional | declarative service manifest |
| `.nsc` | Script or configuration? | text | review | purpose overlaps `.nsl`; define or remove |
| `.nbc` | Bytecode | binary | optional | only if a VM is chosen |
| `.nxp` | Application package | container | essential | must define signing and dependencies |
| `.nman` | Package or component manifest | text | essential | versioned schema |
| `.nob` | Object file | binary | optional | could use ELF instead; review |
| `.nsm` | Assembly module? | binary | review | purpose not defined |
| `.nrc` | Resource bundle | binary | optional | collision check needed |
| `.nlo` | Loader object? | binary | review | purpose not defined |
| `.nui` | User-interface definition | text | optional | declarative UI, toolkit not designed |
| `.nlc` | Licence text | text | essential | machine-readable licence record |
| `.nsig` | Detached signature | binary | essential | algorithm and envelope not chosen |
| `.ncf` | System configuration | text | essential | TOML may be enough; review first |
| `.nst` | Application or system state | binary | optional | must be crash-safe |
| `.nrx` | Registry or settings store | binary | review | a database may be a better fit |
| `.nenv` | Environment definition | text | optional | avoid secrets in plain text |
| `.nusr` | User profile | binary | essential | personal data; needs access control |
| `.nlg` | Log file | text | optional | rotation and privacy rules needed |
| `.njrn` | Journal | binary | essential | crash recovery and ordering |
| `.ncrd` | Credential record | binary | essential | must be encrypted and access-controlled |
| `.nbx` | Mailbox? | binary | review | purpose not defined |
| `.nfw` | Firewall rules | text | optional | policy language not designed |
| `.nup` | Update package | container | essential | signing, rollback and version rules |
| `.npl` | Policy file | text | optional | overlaps `.nplst` only by name |
| `.nky` | Key material | binary | essential | never log or export in clear text |
| `.ncrt` | Certificate | binary | essential | standard X.509 may be enough; review |
| `.ntask` | Scheduled task | text | optional | permission model needed |
| `.nidx` | Index file | binary | optional | format tied to its consumer |
| `.ncch` | Cache entry | binary | optional | disposable by definition |
| `.nlck` | Lock file | binary | optional | must be safe after a crash |
| `.ntmp` | Temporary file | binary | optional | never committed or backed up |
| `.nswp` | Swap file | binary | optional | meaningless without paging |
| `.nhib` | Hibernation image | binary | optional | meaningless without paging |
| `.nsdb` | Native database | binary | essential | only if SQLite is not chosen; review |
| `.ndat` | Generic data file | binary | optional | weak purpose; prefer a defined format |
| `.ntx` | Text document | text | optional | Markdown or plain text may be enough |
| `.ngr` | Graphic? | binary | review | established image formats should win |
| `.npr` | Presentation or project? | container | review | name overlaps `.nprj`; define or remove |
| `.nbook` | Book or notebook | container | optional | EPUB may be enough |
| `.nfm` | Form definition | text | optional | schema and renderer needed |
| `.ncon` | Contact record | text | optional | vCard may be enough |
| `.ncal` | Calendar record | text | optional | iCalendar may be enough |
| `.nmsg` | Message record | text | optional | email standards may be enough |
| `.nmg` | Image? | binary | review | established image formats should win |
| `.nic` | Icon | binary | review | ICO, PNG or SVG may be enough |
| `.nthm` | Theme | container | optional | manifest plus assets |
| `.nwp` | Wallpaper | binary | review | PNG or JPEG may be enough |
| `.ncu` | Cursor? | binary | review | purpose not defined |
| `.nsnd` | Sound pack or sound event? | container | review | must not become an audio codec |
| `.n3d` | 3D scene or asset | binary | optional | glTF may be enough; review |
| `.ntex` | Texture | binary | optional | PNG or KTX may be enough |
| `.nsub` | Subtitle | text | review | SRT and WebVTT already exist |
| `.nplst` | Playlist | text | optional | M3U may be enough |
| `.nva` | Archive | container | essential | only if ZIP and TAR are not enough |
| `.nzp` | Compressed archive | container | review | ZIP and 7Z already exist |
| `.nsfx` | Self-extracting package | binary | optional | executable plus archive; high risk |
| `.nbu` | Backup set | container | essential | versioning and integrity rules needed |
| `.ndi` | Disk image | binary | essential | must state sector size and layout |
| `.nvi` | Virtual-machine image | binary | optional | QCOW2 and VMDK already exist |
| `.nsn` | Snapshot | binary | optional | copy-on-write model not designed |
| `.nprj` | Project file | text | optional | build semantics stay outside it |
| `.nwsp` | Workspace file | text | optional | paths and trust rules needed |
| `.nbld` | Build definition | text | optional | Cargo is the build system |
| `.ntst` | Test definition | text | optional | test runner is not designed |
| `.ndoc` | Documentation source | text | optional | Markdown may be enough |
| `.npat` | Pattern or patch? | binary | review | purpose not defined |
| `.nlk` | Shortcut | binary | optional | must not be executable |
| `.nmt` | Mount point definition? | text | review | purpose not defined |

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

### 4.4 Native formats to resolve

| Issue | Entries | Action |
| --- | --- | --- |
| Same job, two names | `.nsc` and `.nsl` | Define one script format or remove `.nsc`. |
| Same job, two names | `.nmd` and `.nob` | Decide whether a module and an object are different. |
| Name overlap | `.npr` and `.nprj` | Rename one before adoption. |
| Name overlap | `.npl` and `.nplst` | Rename one before adoption. |
| Established format exists | `.nmg`, `.nic`, `.nwp`, `.nsub` | Keep only if the native file carries extra semantics. |
| No custom media | `.nsnd`, `.n3d`, `.ntex` | Keep only as asset containers, never as codecs. |
| No custom formats | `.nzp`, `.nvi` | ZIP and QCOW2 already exist; remove unless a real gap is shown. |
| Weak purpose | `.ndat`, `.ncu`, `.nmt`, `.npat`, `.nsm`, `.nlo`, `.nrx` | Define the job or remove the entry. |

### 4.5 Removed custom media extensions

These proposed extensions are removed. NOVA will not define custom audio,
video or font formats.

| Extension | Former proposal | Decision |
| --- | --- | --- |
| `.nav` | Native audio | Removed. Use WAV, FLAC, MP3, Ogg, Opus or AAC. |
| `.nvd` | Native video | Removed. Use MP4, WebM or MKV with established codecs. |
| `.nfn` | Native font | Removed. Use TrueType, OpenType, WOFF or WOFF2. |

## 5. Documents and text

Editable documents, fixed-layout documents, templates, markup and ebooks are
different jobs. A format may be readable but not editable.

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.txt` | Plain text | editable | Compatible (planned) | encoding detection is the hard part |
| `.md`, `.markdown` | Markdown | markup | Compatible (planned) | best first rich format |
| `.html`, `.htm` | HTML | markup | Recognise + preserve | read a safe subset later; no scripts |
| `.xml` | XML | markup | Recognise + preserve | needed by office formats |
| `.rtf` | Rich Text Format | editable | Recognise + preserve | legacy but common |
| `.pdf` | Portable Document Format | fixed layout | Recognise + preserve | read-only renderer first; high-risk parser |
| `.docx` | Office Open XML document | editable | Recognise + preserve | ZIP plus XML; layout fidelity is hard |
| `.docm` | Macro-enabled DOCX | editable | Preserve | never run macros |
| `.dot`, `.dotx` | Word templates | template | Preserve | template semantics are not document content |
| `.odt` | OpenDocument text | editable | Recognise + preserve | open specification |
| `.ott` | OpenDocument text template | template | Preserve | |
| `.fodt` | Flat OpenDocument text | editable | Recognise | XML, no ZIP container |
| `.doc` | Word binary | editable | Preserve | legacy; last |
| `.tex`, `.latex` | LaTeX source | markup | Recognise | source text; compilation is separate |
| `.epub` | EPUB ebook | ebook container | Recognise + preserve | ZIP plus XHTML; reflowable |
| `.xps` | XML Paper Specification | fixed layout | Preserve | |
| `.ps` | PostScript | page description | Preserve | interpreter is a security risk |
| `.wpd` | WordPerfect | editable | Preserve | legacy |
| `.pages` | Apple Pages | editable | Preserve | no full compatibility promise |

## 6. Spreadsheets

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.csv` | Comma-separated values | data exchange | Compatible (planned) | quoting, encoding and locale rules |
| `.tsv` | Tab-separated values | data exchange | Compatible (planned) | same rules as CSV |
| `.xlsx` | Office Open XML workbook | workbook | Recognise + preserve | formulas, shared strings, styles |
| `.xlsm` | Macro-enabled XLSX | workbook | Preserve | never run macros |
| `.xlsb` | Binary workbook in ZIP | workbook | Preserve | binary parts are poorly documented |
| `.xls` | Excel binary | workbook | Preserve | legacy; last |
| `.xlt`, `.xltx` | Excel templates | template | Preserve | |
| `.ods` | OpenDocument spreadsheet | workbook | Recognise + preserve | open specification |
| `.ots` | OpenDocument spreadsheet template | template | Preserve | |
| `.fods` | Flat OpenDocument spreadsheet | workbook | Recognise | XML, no ZIP container |
| `.numbers` | Apple Numbers | workbook | Preserve | no full compatibility promise |

Formula evaluation is a separate project. A reader can show formulas and cached
values without a calculation engine.

## 7. Presentations

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.pptx` | Office Open XML presentation | presentation | Recognise + preserve | layout, shapes, text flow and fonts |
| `.pptm` | Macro-enabled PPTX | presentation | Preserve | never run macros |
| `.pps`, `.ppsx` | Slide show | slide show | Preserve | starts in show mode |
| `.pot`, `.potx` | PowerPoint templates | template | Preserve | |
| `.ppt` | PowerPoint binary | presentation | Preserve | legacy; last |
| `.odp` | OpenDocument presentation | presentation | Recognise + preserve | similar model to PPTX |
| `.otp` | OpenDocument presentation template | template | Preserve | |
| `.fodp` | Flat OpenDocument presentation | presentation | Recognise | XML, no ZIP container |
| `.key` | Apple Keynote | presentation | Preserve | no full compatibility promise |

Presentations are the most layout-sensitive family. They reuse the document
model for text and the image decoders for media.

## 8. Databases

A database file, a database engine, a dump and a log are different things. Do
not call every `.db` file SQLite.

### 8.1 Database files and engine storage

| Form | Engine or family | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.sqlite`, `.sqlite3` | SQLite | single-file database | Recognise + preserve; reader later | well documented; first embedded candidate |
| `.db` | ambiguous | any database | Recognise only | never assume SQLite |
| `.mdb`, `.accdb` | Microsoft Access | database file | Preserve | needs a specialist parser |
| `.dbf` | dBASE and derivatives | table file | Preserve | legacy |
| `.duckdb` | DuckDB | analytical database | Preserve | engine version matters |
| `.realm` | Realm | database file | Preserve | |
| `.ibd` | MySQL InnoDB | tablespace | Preserve | not a standalone database |
| `base/`, `.mdf`, `.ldf` | PostgreSQL, SQL Server | data and log files | Preserve | engine-specific layout |
| `.rdb`, `.aof` | Redis | snapshot and append log | Preserve | not a relational file |
| `.ldb`, `.sst` | LevelDB and similar | sorted table | Preserve | engine-specific |
| WiredTiger files | MongoDB | storage files | Preserve | not a single-file format |

### 8.2 Interchange and dumps

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.sql` | SQL script or dump | text | Recognise | schema and data statements |
| `.dump` | Database dump | text or binary | Recognise | engine-specific |
| `.bson` | BSON | binary document stream | Recognise | MongoDB-related |
| `.csv` | CSV export | text | Compatible (planned) | see spreadsheets |
| `.json` | JSON export | text | Compatible (planned) | see configuration |

### 8.3 Logs, journals and configuration

| Form | Family | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.wal`, `-wal` | SQLite and others | Preserve | needed for crash recovery |
| `.journal` | SQLite or system journal | Preserve | do not edit while the engine runs |
| `.ib_logfile*` | MySQL InnoDB | Preserve | engine-specific |
| `.xlog` | PostgreSQL | Preserve | engine-specific |
| `my.cnf`, `postgresql.conf`, `redis.conf` | configuration | Recognise | text configuration |

Supporting a database format may need a compatible engine or a specialised
parser. A file reader is not a database engine. A client-server engine is a
service, not a file format. The first embedded database recommendation is
SQLite, in the compatibility plan (F-6).

## 9. Configuration and structured data

| Extension | Format | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.toml` | TOML | Compatible (planned) | preferred system configuration |
| `.json` | JSON | Compatible (planned) | machine interchange |
| `.yaml`, `.yml` | YAML | Recognise | host-only; do not use for system configuration |
| `.xml` | XML | Recognise + preserve | required by office formats, not for config |
| `.ini` | INI | Recognise | define one strict grammar first |
| `.cfg`, `.conf` | Configuration text | Recognise | grammar varies by program |
| `.env` | Environment variables | Recognise | may contain secrets; never log |
| `.properties` | Java properties | Recognise | text key-value |
| `.plist` | Apple property list | Recognise | XML or binary variants |
| `.reg` | Windows registry export | Preserve | do not apply automatically |
| `.ldif` | LDAP data interchange | Recognise | directory data |

NOVA policy: TOML for human-authored system configuration, JSON for
machine-generated data, YAML only on the host, XML only for format
compatibility.

## 10. Archives, compression, packages and installers

Do not confuse a container, a compression algorithm, a package and an
installer. Extracting an installer does not mean NOVA can install or run the
program inside it.

| Extension | Kind | Examples | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.zip` | archive container | ZIP | Recognise + preserve | deflate; ZIP64; path traversal checks |
| `.7z` | archive container | 7-Zip | Recognise + preserve | LGPL components; check terms |
| `.rar` | archive container | RAR | Preserve | extraction licence terms apply |
| `.tar` | archive container | TAR | Recognise + preserve | no compression by itself |
| `.cab` | archive container | Microsoft Cabinet | Preserve | |
| `.cpio` | archive container | CPIO | Preserve | |
| `.ar` | archive container | Unix ar | Recognise | static libraries use it |
| `.jar`, `.war` | package | Java archive | Preserve | ZIP plus metadata |
| `.apk` | package | Android application | Preserve | ZIP plus DEX; not native execution |
| `.ipa` | package | iOS application | Preserve | ZIP plus app bundle |
| `.deb` | package | Debian | Preserve | ar plus control data |
| `.rpm` | package | RPM | Preserve | package database semantics |
| `.msi`, `.msix`, `.appx` | package and installer | Windows | Preserve | installer logic is not file parsing |
| `.flatpak`, `.flatpakref` | package reference | Flatpak | Preserve | sandbox runtime required |
| `.snap` | package | Snap | Preserve | squashfs image inside |
| `.AppImage` | package | AppImage | Preserve | executable filesystem image |
| `.dmg`, `.pkg` | disk image and installer | macOS | Preserve | |
| `.exe` | executable, sometimes self-extracting | Windows | Preserve | never run automatically |
| `.gz` | compression | Gzip | Recognise | single stream, not an archive |
| `.bz2` | compression | Bzip2 | Recognise | |
| `.xz` | compression | XZ | Recognise | |
| `.zst` | compression | Zstandard | Recognise | |
| `.lz4` | compression | LZ4 | Recognise | |
| `.br` | compression | Brotli | Recognise | web use |
| `.lz`, `.lzma` | compression | Lzip, LZMA | Preserve | legacy |
| `.z` | compression | Unix compress | Preserve | legacy |
| `.wim`, `.esd` | disk image archive | Windows imaging | Preserve | see disk images |

Licence and patent checks are required before a codec or extractor ships.

## 11. Disk images and virtual machines

| Extension | Kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.iso` | optical disc image | Recognise + preserve | ISO 9660, UDF; mount is a storage feature |
| `.img` | raw disk image | Preserve | layout is not self-describing |
| `.dmg` | Apple disk image | Preserve | |
| `.vhd`, `.vhdx` | virtual hard disk | Preserve | |
| `.vmdk` | VMware disk | Preserve | |
| `.vdi` | VirtualBox disk | Preserve | |
| `.qcow2` | QEMU copy-on-write disk | Preserve | |
| `.raw` | raw disk | Preserve | no metadata |
| `.ova`, `.ovf` | virtual appliance | Preserve | OVF is XML; OVA is TAR |
| `.wim`, `.esd` | Windows imaging | Preserve | |
| `.ffu` | full flash update | Preserve | |

Mounting or converting an image is a storage or virtualisation feature, not a
file parser. No image is mounted by the kernel as part of format support.

## 12. Images and camera RAW

### 12.1 Raster images

| Extension | Format | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.png` | PNG | Compatible (planned) | first decoder target |
| `.jpg`, `.jpeg` | JPEG | Compatible (planned) | first decoder target |
| `.gif` | GIF | Recognise + preserve | animation and patent history |
| `.bmp` | Windows bitmap | Recognise | simple, legacy |
| `.tif`, `.tiff` | TIFF | Recognise + preserve | many variants |
| `.webp` | WebP | Recognise + preserve | lossy and lossless |
| `.avif` | AVIF | Preserve | AV1 image container |
| `.heic`, `.heif` | HEIF | Preserve | HEIF container plus HEVC codec |
| `.ico` | Windows icon | Recognise | multiple sizes in one file |
| `.tga` | Targa | Preserve | legacy |
| `.psd` | Photoshop document | Preserve | layered; proprietary |
| `.xcf` | GIMP document | Preserve | layered |
| `.exr` | OpenEXR | Preserve | high dynamic range |
| `.hdr` | Radiance HDR | Preserve | |

### 12.2 Vector images

| Extension | Format | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.svg` | SVG | Recognise + preserve | script and external-reference risk |
| `.eps` | Encapsulated PostScript | Preserve | interpreter risk |
| `.ai` | Adobe Illustrator | Preserve | proprietary |
| `.cdr` | CorelDRAW | Preserve | proprietary |
| `.wmf`, `.emf` | Windows metafile | Preserve | legacy |

### 12.3 Camera RAW

| Extension | Format | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.cr2`, `.cr3` | Canon RAW | Preserve | camera-specific decoding |
| `.nef` | Nikon RAW | Preserve | |
| `.arw` | Sony RAW | Preserve | |
| `.dng` | Digital Negative | Preserve | documented container |
| `.orf` | Olympus RAW | Preserve | |
| `.rw2` | Panasonic RAW | Preserve | |
| `.raf` | Fujifilm RAW | Preserve | |
| `.pef` | Pentax RAW | Preserve | |
| `.srw` | Samsung RAW | Preserve | |

RAW decoding is a specialised library concern. The catalogue does not assume
that a RAW file can be rendered correctly.

## 13. Audio

No custom NOVA audio format exists or will be created. `.nav` is removed.

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.wav` | Waveform audio | uncompressed | Compatible (planned) | first playback target |
| `.flac` | FLAC | lossless | Compatible (planned) | first playback target |
| `.mp3` | MPEG audio layer III | lossy | Recognise + preserve | patents expired, check other rights |
| `.ogg`, `.oga` | Ogg Vorbis | lossy | Recognise + preserve | |
| `.opus` | Opus | lossy | Recognise + preserve | modern, low latency |
| `.aac` | AAC | lossy | Preserve | patent review needed |
| `.m4a` | MPEG-4 audio | lossy or lossless | Preserve | container; codec varies |
| `.wma` | Windows Media Audio | lossy | Preserve | proprietary |
| `.aiff` | Audio Interchange File Format | uncompressed | Preserve | |
| `.mid`, `.midi` | MIDI | event data | Recognise | not audio samples; needs a synthesiser |
| `.mod`, `.xm`, `.s3m`, `.it` | Tracker modules | sample plus sequence | Preserve | needs a module renderer |
| `.amr` | Adaptive Multi-Rate | speech | Preserve | |
| `.ape` | Monkey's Audio | lossless | Preserve | |
| `.wv` | WavPack | lossless | Preserve | |
| `.dsf`, `.dff` | DSD | high-resolution | Preserve | |

## 14. Video

No custom NOVA video format exists or will be created. `.nvd` is removed. A
container and a codec are different things.

| Extension | Container | Common codecs | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.mp4`, `.m4v` | MPEG-4 Part 14 | H.264, H.265, AV1 | Recognise + preserve | common target |
| `.mkv` | Matroska | almost any | Recognise + preserve | flexible container |
| `.webm` | WebM | VP8, VP9, AV1 | Recognise + preserve | web target |
| `.avi` | AVI | many legacy | Preserve | legacy |
| `.mov` | QuickTime | H.264 and others | Preserve | |
| `.wmv` | ASF | Windows Media Video | Preserve | proprietary |
| `.flv` | Flash Video | H.264, Sorenson | Preserve | legacy |
| `.mpg`, `.mpeg` | MPEG program stream | MPEG-1, MPEG-2 | Preserve | legacy |
| `.ts`, `.m2ts` | MPEG transport stream | H.264, MPEG-2 | Preserve | broadcast use |
| `.3gp` | 3GPP | H.263, H.264 | Preserve | mobile legacy |
| `.ogv` | Ogg | Theora | Preserve | |
| `.vob` | DVD video object | MPEG-2 | Preserve | disc structure |
| `.mxf` | Material Exchange Format | professional codecs | Preserve | broadcast |
| `.rm`, `.rmvb` | RealMedia | RealVideo | Preserve | legacy |

Decoding video needs a demuxer, a decoder, timing and synchronisation. It is a
player project, not a file viewer.

## 15. Subtitles and playlists

| Extension | Format | Kind | NOVA handling | Notes |
| --- | --- | --- | --- | --- |
| `.srt` | SubRip | subtitle | Recognise | simple text |
| `.vtt` | WebVTT | subtitle | Recognise | web standard |
| `.ass`, `.ssa` | Advanced SubStation Alpha | subtitle | Preserve | styling and effects |
| `.sub` | MicroDVD or other | subtitle | Preserve | format varies |
| `.idx` | VobSub index | subtitle | Preserve | pairs with `.sub` |
| `.sup` | PGS subtitle | subtitle | Preserve | bitmap subtitles |
| `.ttml`, `.dfxp` | TTML | subtitle | Preserve | XML |
| `.m3u`, `.m3u8` | M3U playlist | playlist | Recognise | `.m3u8` is also HLS |
| `.pls` | PLS playlist | playlist | Recognise | INI-like |
| `.xspf` | XSPF playlist | playlist | Recognise | XML |
| `.wpl` | Windows playlist | playlist | Preserve | |
| `.cue` | CUE sheet | disc index | Recognise | pairs with an image or tracks |

The proposed `.nsub` and `.nplst` need a reason to exist beyond these
established formats.

## 16. Fonts

No custom NOVA font format exists or will be created. `.nfn` is removed.

| Extension | Format | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.ttf` | TrueType | Recognise + preserve | first font target |
| `.otf` | OpenType | Recognise + preserve | CFF or TrueType outlines |
| `.woff` | WOFF | Recognise + preserve | web wrapper |
| `.woff2` | WOFF2 | Recognise + preserve | better compression |
| `.ttc`, `.otc` | Font collection | Preserve | several faces in one file |
| `.pfb`, `.pfm` | Type 1 | Preserve | legacy |
| `.bdf` | Bitmap Distribution Format | Recognise | text bitmap font |
| `.pcf` | Portable Compiled Font | Preserve | X11 legacy |
| `.fnt` | Windows bitmap font | Preserve | legacy |
| `.eot` | Embedded OpenType | Preserve | legacy web |

Font licensing matters. Many fonts forbid redistribution, even inside an
operating-system image. The current 5x7 bitmap font is a boot-screen font, not
a font system.

## 17. Programming and development formats

Recognising a source extension does not mean NOVA can compile or run the
language. Host tools are not NOVA support. The language plan holds the
language-level decisions.

### 17.1 Source code

| Extension | Language or kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.rs` | Rust | Recognise | kernel language |
| `.c`, `.h` | C | Recognise | C front end not installed |
| `.cpp`, `.cc`, `.cxx`, `.hpp` | C++ | Recognise | restricted subset only, if adopted |
| `.zig` | Zig | Recognise | not installed |
| `.go` | Go | Recognise | no bare-metal target |
| `.s`, `.S`, `.asm` | Assembly | Recognise | syntax varies |
| `.cs` | C# | Recognise | no bare-metal target |
| `.java` | Java | Recognise | needs a JVM |
| `.kt` | Kotlin | Recognise | needs a JVM or native runtime |
| `.swift` | Swift | Recognise | embedded support is experimental |
| `.py` | Python | Recognise | no NOVA runtime |
| `.lua` | Lua | Recognise | candidate after the allocator |
| `.js`, `.mjs`, `.cjs` | JavaScript | Recognise | engine port needed |
| `.ts` | TypeScript | Recognise | compiles to JavaScript |
| `.ps1` | PowerShell | Recognise | host-only |
| `.sh` | Shell | Recognise | no shell yet |
| `.bat`, `.cmd` | Windows batch | Recognise | host-only |
| `.html`, `.htm` | HTML | Recognise | markup, not a program |
| `.css`, `.scss`, `.less` | Style sheets | Recognise | text |
| `.jsx`, `.tsx` | React source | Recognise | text |
| `.vue`, `.svelte` | Component source | Recognise | text |
| `.glsl`, `.hlsl`, `.wgsl`, `.metal` | Shader source | Recognise | no GPU backend |
| `.spv` | SPIR-V | Preserve | compiled shader |

### 17.2 Build, project and workspace files

| Form | Kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `Cargo.toml`, `Cargo.lock` | Rust build | Recognise | NOVA build system |
| `Makefile` | build | Recognise | not used by NOVA |
| `CMakeLists.txt` | build | Recognise | not used by NOVA |
| `.sln`, `.csproj`, `.vcxproj` | Visual Studio project | Recognise | host-only |
| `.gradle` | Gradle build | Recognise | host-only |
| `package.json` | Node project | Recognise | host-only |
| `.nprj`, `.nwsp`, `.nbld` | proposed native project files | Native (proposed) | need specifications |

### 17.3 Compiled artifacts and symbols

| Extension | Kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.o`, `.obj` | object file | Preserve | needs a binary reader |
| `.a`, `.lib` | static library | Preserve | archive plus objects |
| `.so`, `.dylib`, `.dll` | shared library | Preserve | loaders differ by platform |
| `.exe` | Windows executable | Preserve | no native execution promise |
| `.elf` | ELF executable | Recognise | no extension in normal use |
| `.wasm` | WebAssembly | Recognise | candidate sandbox format |
| `.class`, `.jar` | Java | Preserve | needs a JVM |
| `.pyc` | Python bytecode | Preserve | version-locked |
| `.pdb` | Program database | Preserve | Windows debug symbols |
| `.dSYM` | macOS debug symbols | Preserve | bundle |
| `.map` | Linker map | Recognise | text |
| `.nob` | proposed native object | Native (proposed) | review; ELF may be better |

### 17.4 Documentation and schema

| Extension | Kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.md`, `.rst`, `.adoc` | documentation source | Recognise | text |
| `.json`, `.toml` | data | Recognise | see configuration |
| `.xsd` | XML schema | Recognise | XML |
| `.proto` | Protocol Buffers schema | Recognise | text |
| `.graphql` | GraphQL schema | Recognise | text |

## 18. 3D, CAD, game and scientific formats

| Extension | Family | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.obj` | 3D mesh | Recognise + preserve | simple text geometry |
| `.fbx` | 3D scene | Preserve | proprietary |
| `.gltf`, `.glb` | 3D scene | Recognise + preserve | open; good long-term target |
| `.stl` | 3D mesh | Recognise | printing and CAD |
| `.ply` | 3D scan | Recognise | |
| `.dae` | COLLADA | Preserve | XML |
| `.3ds` | 3DS Max | Preserve | legacy |
| `.blend` | Blender | Preserve | version-specific |
| `.usd`, `.usdz` | Universal Scene Description | Preserve | complex |
| `.abc` | Alembic | Preserve | animation cache |
| `.dwg` | AutoCAD drawing | Preserve | proprietary |
| `.dxf` | Drawing Exchange Format | Preserve | documented variants |
| `.step`, `.stp` | STEP CAD | Preserve | complex |
| `.iges`, `.igs` | IGES CAD | Preserve | legacy |
| `.sldprt`, `.sldasm` | SolidWorks | Preserve | proprietary |
| `.ipt`, `.iam` | Inventor | Preserve | proprietary |
| `.skp` | SketchUp | Preserve | proprietary |
| `.unity` | Unity scene | Preserve | editor-specific |
| `.uasset` | Unreal asset | Preserve | engine-specific |
| `.pak` | Game archive | Preserve | many incompatible variants |
| `.wad` | Game archive | Preserve | many variants |
| `.bsp` | Game level | Preserve | engine-specific |
| `.vpk` | Valve package | Preserve | |
| `.fits` | Astronomy | Preserve | scientific data |
| `.dcm` | DICOM medical image | Preserve | patient data; high sensitivity |
| `.nii` | NIfTI neuroimaging | Preserve | |
| `.h5`, `.hdf5` | HDF5 | Preserve | scientific container |
| `.nc` | NetCDF | Preserve | climate data |
| `.mat` | MATLAB data | Preserve | version-specific |
| `.sav` | SPSS data | Preserve | |
| `.rdata`, `.rds` | R data | Preserve | |

These formats are specialised. They belong in optional user-space libraries,
not in a base image.

## 19. Operating-system files

NOVA must store and transfer files from other systems without changing their
extensions or damaging their contents. It must not promise native execution of
foreign binaries.

### 19.1 Windows

| Form | Purpose | NOVA handling | Limitations |
| --- | --- | --- | --- |
| `.exe` | executable | Preserve | no native execution |
| `.dll` | shared library | Preserve | no loading |
| `.sys` | driver | Preserve | no loading |
| `.msi`, `.msix`, `.appx` | installer and package | Preserve | no install |
| `.reg` | registry export | Preserve | no automatic apply |
| `.lnk` | shortcut | Preserve | unsafe target resolution |
| `.bat`, `.cmd`, `.ps1`, `.vbs` | scripts | Preserve | no execution |
| `.wim`, `.esd` | imaging | Preserve | |
| `.cab` | archive | Preserve | |
| `.ico` | icon | Recognise | |
| `.pdb` | debug symbols | Preserve | |

### 19.2 Linux

| Form | Purpose | NOVA handling | Limitations |
| --- | --- | --- | --- |
| ELF executable | program | Recognise | no native execution yet |
| `.so` | shared library | Preserve | no loading |
| `.a` | static library | Preserve | |
| `.deb`, `.rpm` | package | Preserve | no install |
| `.AppImage`, `.snap`, `.flatpak` | package | Preserve | runtime needed |
| `.desktop` | launcher | Recognise | do not execute blindly |
| `.service` | systemd unit | Recognise | no systemd |
| `.conf` | configuration | Recognise | grammar varies |
| `.sh` | shell script | Preserve | no shell |
| `.ko` | kernel module | Preserve | no loading |
| `.img`, `.iso` | image | Preserve | see disk images |

### 19.3 macOS

| Form | Purpose | NOVA handling | Limitations |
| --- | --- | --- | --- |
| `.app` | application bundle | Preserve | no execution |
| `.dmg` | disk image | Preserve | |
| `.pkg` | installer | Preserve | no install |
| `.dylib` | shared library | Preserve | no loading |
| `.plist` | property list | Recognise | XML or binary |
| `.icns` | icon | Preserve | |
| `.kext` | kernel extension | Preserve | no loading |
| `.command` | script | Preserve | no execution |
| `.pages`, `.numbers`, `.key` | iWork documents | Preserve | no full compatibility |

### 19.4 Android and iOS

| Form | Origin | Purpose | NOVA handling | Limitations |
| --- | --- | --- | --- | --- |
| `.apk` | Android | application package | Preserve | no execution |
| `.aab` | Android | app bundle | Preserve | no install |
| `.dex` | Android | bytecode | Preserve | no runtime |
| `.ipa` | iOS | application package | Preserve | no execution |
| `.car` | iOS | asset catalogue | Preserve | proprietary |
| `.storyboard`, `.xib` | iOS | interface | Preserve | needs Xcode |
| `.swift` | iOS and macOS | source | Recognise | no compiler on NOVA |

## 20. Security, certificates, email, contacts and calendars

| Extension or form | Kind | NOVA handling | Notes |
| --- | --- | --- | --- |
| `.pem` | certificate or key container | Recognise | text with base64 blocks |
| `.crt`, `.cer` | certificate | Recognise | DER or PEM |
| `.der` | binary certificate | Recognise | |
| `.csr` | certificate request | Recognise | |
| `.p7b`, `.p7s` | PKCS#7 bundle or signature | Recognise | |
| `.p12`, `.pfx` | key and certificate bundle | Preserve | encrypted; handle with care |
| `.jks` | Java keystore | Preserve | |
| `.key` | private key | Preserve | never log or copy in clear text |
| `.gpg`, `.asc` | OpenPGP data | Preserve | |
| `.kdbx` | KeePass database | Preserve | encrypted |
| `id_rsa`, `id_ed25519` | SSH keys | Preserve | no default permissions guarantee |
| `.eml` | email message | Recognise | MIME structure; attachments |
| `.msg` | Outlook message | Preserve | proprietary |
| `.mbox` | mailbox | Recognise | several variants |
| `.pst`, `.ost` | Outlook store | Preserve | proprietary |
| `.olm` | Outlook for Mac | Preserve | |
| `.ics` | iCalendar | Recognise | text |
| `.vcf` | vCard | Recognise | text |
| `.ldif` | LDAP interchange | Recognise | text |

Security rules: parsers for these formats run with the same sandbox as other
parsers. Secret values are never written to logs, crash reports or the
catalogue.

## 21. Extension collisions and verification

No extension in this catalogue is claimed to be collision-free. No registry,
vendor list or package database was queried for this revision.

Rules:

1. Every proposed `.n*` extension needs a check against existing applications,
   languages, system files and vendor formats before adoption.
2. If a collision cannot be checked, the entry stays "requires verification".
3. Do not silently replace an extension. Record the change and the reason.
4. Established extensions are not changed. NOVA adapts to them, not the reverse.

### 21.1 Native extension checks

| Extension | Check needed | Status |
| --- | --- | --- |
| `.nxe`, `.nlb`, `.nsl`, `.nmd`, `.nsrv`, `.nsc`, `.nbc`, `.nxp`, `.nman`, `.nob`, `.nsm`, `.nrc`, `.nlo`, `.nui`, `.nlc`, `.nsig` | existing programs, runtimes and package formats | requires verification |
| `.ncf`, `.nst`, `.nrx`, `.nenv`, `.nusr`, `.nlg`, `.njrn`, `.ncrd`, `.nbx`, `.nfw`, `.nup`, `.npl`, `.nky`, `.ncrt`, `.ntask`, `.nidx`, `.ncch`, `.nlck`, `.ntmp`, `.nswp`, `.nhib` | system files, security tools, vendor formats | requires verification |
| `.nsdb`, `.ndat`, `.ntx`, `.ngr`, `.npr`, `.nbook`, `.nfm`, `.ncon`, `.ncal`, `.nmsg` | document, database and office formats | requires verification |
| `.nmg`, `.nic`, `.nthm`, `.nwp`, `.ncu`, `.nsnd`, `.n3d`, `.ntex`, `.nsub`, `.nplst` | media, icon, theme and asset formats | requires verification |
| `.nva`, `.nzp`, `.nsfx`, `.nbu`, `.ndi`, `.nvi`, `.nsn` | archive, backup and image formats | requires verification |
| `.nprj`, `.nwsp`, `.nbld`, `.ntst`, `.ndoc`, `.npat` | build tools and documentation formats | requires verification |
| `.nlk`, `.nmt` | shortcut and mount formats | requires verification |

### 21.2 Internal overlaps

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
| `.ncu`, `.nmt`, `.npat`, `.nsm`, `.nlo` | purpose not defined | define or remove |

### 21.3 Standard-format collisions

Established extensions can also collide. For example, `.sub` is used by more
than one subtitle format, `.ts` is both a TypeScript source and an MPEG
transport stream, and `.key` is both a Keynote presentation and a private key.
Content detection and a clear context rule are required. The extension alone is
never enough.

## 22. Implementation priorities

The engineering order is in the compatibility plan (FF0 to FF9). This table
groups the work by subject and states the dependency. No date is promised.

| Order | Subject | Depends on | Plan stages |
| --- | --- | --- | --- |
| 1 | Type detection and metadata | file system (M7) | FF0 |
| 2 | Text and configuration | FF0 | FF0 |
| 3 | Archives and compression | FF0 | FF4 prerequisite |
| 4 | File-system and storage formats | M7, M3 | not a parser stage |
| 5 | Documents and PDF | FF0, display (M8) | FF2, FF3 |
| 6 | Spreadsheets and presentations | FF2, ZIP reader | FF4, FF5 |
| 7 | Databases | FF0, M7 | FF7 |
| 8 | Images, audio and video | M8, M10 | FF1, FF6, FF8 |
| 9 | Development formats | FF0 | no dedicated stage |
| 10 | Scientific, professional and legacy formats | earlier stages | FF9 |

Two rules:

- Most format support belongs in user-space libraries and applications. The
  kernel does not parse files.
- A parser is adopted only with a test corpus, a licence record and a sandbox.

## 23. Outstanding decisions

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
| C-10 | Codec and patent review | No codec ships before review. |

## 24. References and verification notes

- [`FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md):
  capability levels, format service, security model and FF0 to FF9.
- [`LANGUAGE-AND-TOOLCHAIN-PLAN.md`](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md):
  language and toolchain decisions.
- [`STORAGE-ARCHITECTURE.md`](../storage/STORAGE-ARCHITECTURE.md): file-system
  and storage plans.
- [`APPLICATION-ARCHITECTURE.md`](../applications/APPLICATION-ARCHITECTURE.md):
  application model.
- [`ROADMAP.md`](../../ROADMAP.md): milestones and dependencies.
- [`third-party/INVENTORY.md`](../../third-party/INVENTORY.md): licence and
  component records.

Verification status:

- No parser, codec or converter was written or tested.
- No extension collision was checked against an external registry.
- No native format specification exists.
- No claim in this catalogue was tested on NOVA OS, because NOVA has no file
  system or user space yet.

## 25. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created from the owner's file-format catalogue notes. Added native format inventory, standard format families, handling classes, collision checks, implementation priorities and open decisions. No code change. |
