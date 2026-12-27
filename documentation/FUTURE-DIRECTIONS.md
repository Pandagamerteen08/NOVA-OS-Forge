# NOVA OS Future Directions

**Status:** Planning only. No file-format, application or device support on this
page is implemented today. This page states the version 1 compatibility target;
it is not a claim that any format already works.
**Last reviewed:** 2026-12-12

This page replaces the former application compatibility plan, file-format
compatibility plan, file-format catalogue and architecture-port notes. It keeps
the decisions and the order of work. Git history keeps the full inventories.

## 1. Rules that apply to everything here

1. Native NOVA software comes first. Foreign runtimes and formats come after
   the native platform is stable.
2. A format, device or application is never called "supported" without a
   stated level and a test.
3. Recognising a file extension or executable header is not compatibility.
4. Data that NOVA cannot interpret is preserved byte for byte.
5. Untrusted input is parsed out of process, with memory and time limits.
6. No parser, codec or driver is adopted without a licence and provenance
   entry in [`third-party/INVENTORY.md`](../third-party/INVENTORY.md).

## 2. Foreign application compatibility

Research candidates, in rough order of value:

- WebAssembly or another bounded runtime.
- ELF executable loading.
- Windows PE loading and selected user-mode APIs.
- Java, Python and other language runtimes.
- Windows DLL loading and its runtime dependencies.

Prerequisites for any of these: a process model, isolated address spaces, a
versioned system call interface, a loader, filesystems, graphics and input,
security controls and a large test corpus.

Windows applications can depend on undocumented behaviour, proprietary APIs,
specific DLL versions and kernel services. Compatibility is tested application
by application. Windows kernel drivers are not assumed to work on NOVA, and
driver compatibility is a separate, harder problem.

## 3. File formats

### 3.1 The version 1 commitment

NOVA version 1 targets broad file-format compatibility across the Windows,
Linux and macOS ecosystems, where a format can be implemented technically and
legally. This is a product commitment, not a small starter list. It does not
mean that every variant of every format will work, and it does not mean that
foreign applications will run.

Four different things are often confused:

- A **file format** defines how one document is stored, such as PNG, PDF or
  DOCX.
- A **container** holds streams inside one file, such as MP4, Matroska or ZIP.
  Office Open XML files are ZIP containers.
- A **codec** encodes and decodes one stream, such as H.264 video or FLAC audio.
  A video file normally needs a container, a video codec and an audio codec.
- An **application** is a program. Supporting DOCX does not make Microsoft Word
  run on NOVA.

Format compatibility, executable compatibility, application compatibility and
device-driver compatibility are separate goals with separate tests. Supporting
a format says nothing about whether a foreign program that uses it will run.

The target applies to the first stable version 1 release. Before that release,
each family moves through the capability levels below and is reported at the
level that its tests actually prove.

### 3.2 Capability levels

A format is supported at one level. Applications must state the level.

| Level | Name | Meaning |
| --- | --- | --- |
| F0 | Recognise | Identify the type and show an icon |
| F1 | Preview | Show a thumbnail or short summary |
| F2 | Read | Open content in a viewer with correct text and basic layout |
| F3 | Import | Convert into a NOVA document model and report known loss |
| F4 | Export | Write the format from the document model |
| F5 | Edit | Edit and save in NOVA |

Rules: a format is never "supported" without its level, and a lossy operation
must report what is lost. NOVA may reach F2 for PDF and never reach F5. F5 means
editing in a NOVA document model. It does not promise that NOVA rewrites a
complex foreign file without change.

The default version 1 target is: F2 read for every required format, F3/F4
import and export for text, office, images and data, and F5 only where a NOVA
document model exists. Complex media, PDF and legacy formats are read-only
unless a later, tested milestone says otherwise.

### 3.3 Images

Established formats only. NOVA will not invent an image format to appear
independent.

| Format | Required scope | V1 target |
| --- | --- | --- |
| PNG | 8- and 16-bit, alpha, interlace, sRGB and ICC profiles, metadata | F2, F3, F4 |
| JPEG | Baseline and progressive, EXIF, ICC, common chroma subsampling, restart markers | F2, F3, F4 |
| GIF | Single image and animation, transparency, frame timing | F2, F3, F4 |
| BMP | Common headers, 1/4/8/16/24/32-bit, RLE where defined | F2, F3, F4 |
| TIFF | Baseline, LZW, Deflate, JPEG-in-TIFF, tiled and striped, 8/16-bit, multiple pages | F2, F3 |
| WebP | Lossy, lossless, alpha, animation, metadata | F2, F3, F4 |
| AVIF | Still and animated, 8/10/12-bit, wide gamut and HDR, alpha | F2, F3 |
| JPEG XL | Lossless and lossy, animation, alpha, wide gamut and HDR | F2, F3 |
| SVG | Vector rendering of a safe subset; no scripts, external references or network | F2, F3 |
| ICO and CUR | Multiple sizes and bit depths, alpha | F2, F3 |
| DNG and vendor RAW | Read-only develop path; original bytes preserved | F1, F2 |
| OpenEXR | Read-only, HDR and multiple layers | F1, F2 |
| PSD | Read-only, layers and composite preserved | F1, F2 |

Image requirements:

- Transparency and alpha must survive import and export where the format
  defines them.
- Color profiles and color spaces must be read: sRGB, Display P3, ICC profiles,
  grayscale and CMYK input. A viewer must not silently show wrong colors.
- Animation is part of GIF, WebP, AVIF and JPEG XL support, including frame
  timing and looping.
- Metadata must be preserved even when it is not displayed: EXIF, XMP, ICC,
  IPTC and format-specific chunks.
- Bit depth must not be silently reduced. A 16-bit PNG or 10-bit AVIF is read
  at its stored depth; conversion reports the reduction.
- JPEG support includes baseline and progressive files, common EXIF
  orientations, and the usual encoding variants. It is not limited to one
  encoder's output.
- ICO files may hold several sizes and bit depths. The reader selects a size for
  the requested display and preserves the rest.
- SVG is a vector document. Rendering it to a bitmap is a preview, not proof
  that the vector document survives. Save and export keep the original vector
  content where the model supports it.
- RAW, OpenEXR and PSD are read-only. The develop or composite result is a new
  image; the original is never modified.

NOVA does not plan JPEG 2000 or a native replacement image format.

### 3.4 Documents

| Format | Required scope | V1 target |
| --- | --- | --- |
| Plain text | UTF-8, UTF-16 with detection, line-ending variants, large files | F5 |
| Markdown | CommonMark, tables, task lists, links and images | F5 |
| HTML | Reading subset with safe layout, tables, images and links; no script execution | F2; F4 subset |
| RTF | Text, basic layout, tables and images | F2; F4 subset |
| PDF | Page rendering, text selection where possible, PDF/A, forms read-only | F2 only |
| EPUB | Reflowable and fixed-layout reading, embedded fonts and images | F2; F3 later |
| DOCX | Text, styles, tables, images, headers, footnotes, comments, tracked changes | F3, F4 |
| ODT | The same document scope as DOCX where ODF defines it | F3, F4 |
| Legacy DOC | Read-only | F2 |

Document rules:

- PDF is read-only at F2. NOVA does not promise PDF editing or PDF form filling
  at version 1.
- Office Open XML and ODF import uses one text or word-processor document model.
  Export reports features that the target format cannot hold.
- Macros are never executed. A document can be read with macros preserved but
  disabled. The same rule applies to embedded scripts, external data links and
  remote images.
- Tracked changes and comments are preserved on import where the model supports
  them. A viewer does not silently accept or discard them.
- PDF/A is supported as a read target for archival documents. Claiming PDF/A
  conformance for exported files needs a separate validation milestone.
- HTML reading never runs script and never fetches a remote resource.

### 3.5 Spreadsheets and presentations

| Format | Required scope | V1 target |
| --- | --- | --- |
| CSV | Delimited text, quoting, encodings, large files | F3, F4, F5 |
| XLSX | Sheets, cells, styles, number formats, images, charts read, cached formula values | F3, F4 |
| ODS | The same spreadsheet scope where ODF defines it | F3, F4 |
| PPTX | Slides, layouts, placeholders, images, notes, transitions read | F3, F4 |
| ODP | The same presentation scope where ODF defines it | F3, F4 |
| Legacy XLS and PPT | Read-only | F2 |

Spreadsheet rules:

- Reading a formula cell uses the stored result first. A formula engine is a
  separate milestone with its own tests; NOVA does not claim Excel-compatible
  calculation until then.
- Export from the spreadsheet model reports unsupported functions, pivot
  tables, macros and external links.
- Presentation export preserves slide order, text, images and notes. Animation
  and transition fidelity are reported, not assumed.
- Legacy binary XLS and PPT are read-only at F2. Editing them is not a version 1
  promise.

### 3.6 Archives and structured data

| Format | Required scope | V1 target |
| --- | --- | --- |
| ZIP and ZIP64 | Stored and Deflate, common methods, ZIP64, encryption prompt without bypass | F2, F4 |
| 7z | Read and extract; creation later | F2, F3 |
| TAR | Read and write, including long names and links with policy | F2, F4 |
| gzip, xz, bzip2, zstd | Stream compression and decompression | F2, F4 |
| RAR | Read-only extraction where the licence permits an implementation | F2 |
| JSON | Parse, validate, stream large documents, preserve unknown members | F2, F4, F5 |
| XML | Parse with no external entity or network access, namespaces, large files | F2, F4, F5 |
| YAML | Safe subset with explicit limits; no arbitrary object construction | F2, F4, F5 |
| TOML | Parse and write | F2, F4, F5 |
| CSV | Parse and write with an explicit dialect | F2, F4, F5 |
| SQLite file | Read-only first, then read-write with backup and integrity checks | F2 to F5 |
| SQL dump | Read as text; import later | F2 |

Archive rules:

- An archive is a container. ZIP Deflate, xz and zstd are compression methods,
  not separate file formats in the user's sense.
- Extraction enforces path traversal limits, symbolic-link policy, entry-count
  and expanded-size limits, and recursion limits. A zip bomb is rejected
  without filling the disk.
- Links, permissions and timestamps are preserved where the host format and the
  destination filesystem support them. The policy is reported.
- Encrypted archives are never silently bypassed. A password prompt is shown,
  and a wrong password or unsupported method is reported.
- Existing files are not overwritten without an explicit choice.
- Unknown entries are preserved byte for byte on repack where the format allows
  it, and the limitation is reported when it does not.
- SQLite files are databases, not a server. A database server is a service and a
  separate product decision.

### 3.7 Audio

| Format | Required scope | V1 target |
| --- | --- | --- |
| WAV | PCM and float, 16/24-bit, multichannel, high sample rates, metadata | F2, F3, F4 |
| FLAC | 16/24-bit, multichannel, high sample rates, cuesheet and tags | F2, F3, F4 |
| MP3 | Common bitrates and sample rates, ID3 tags, seeking | F2, F3; F4 after licence review |
| AAC | M4A and ADTS, mono to multichannel, tags, seeking | F2, F3; F4 after licence review |
| Ogg Vorbis | Ogg container, tags, seeking | F2, F3, F4 |
| Opus | Ogg and WebM containers, seeking | F2, F3, F4 |
| ALAC | M4A container, lossless | F2, F3 |
| WMA | Read-only | F2 |

Audio rules:

- Playback is the version 1 target. Waveform editing is a native audio-model
  feature and is not promised for every foreign format.
- Export to WAV and FLAC is the safe path. Export to a lossy format needs an
  encoder whose licence and patent position is recorded.
- Metadata, gapless playback, accurate seeking and multichannel layout are part
  of the format support, not optional extras.
- Codec patents and licensing are reviewed before an encoder or decoder ships.
  A public specification does not imply a free implementation.

### 3.8 Video

| Format | Required scope | V1 target |
| --- | --- | --- |
| MP4 and MOV | Multiple tracks, chapters, subtitles, seeking, metadata | F2 |
| WebM | Video, audio, subtitles, seeking | F2 |
| Matroska (MKV) | Multiple tracks, chapters, subtitles, attachments, seeking | F2 |
| H.264/AVC | Decode, common profiles and levels | F2; encode later |
| H.265/HEVC | Decode where a licensed implementation is available | F2; encode later |
| VP9 | Decode | F2; F4 export later |
| AV1 | Decode | F2; F4 export later |
| AVI | Read-only | F2 |
| MPEG-2 video | Read-only | F2 |
| MPEG-4 Part 2 | Read-only | F2 |
| Theora | Read-only | F2 |

Video rules:

- A video file needs a container and codecs. "MP4 support" is not a claim until
  the required video and audio codecs decode.
- Playback includes seeking, audio/video synchronization, subtitles and
  alternate audio tracks where the container provides them.
- Hardware decode is a performance feature, not a precondition for format
  support. Software decode defines correctness first.
- Video editing and encoding are later milestones. Version 1 does not promise a
  video editor.
- DRM and copy protection are not circumvented. A protected stream is reported
  as unsupported unless the owner supplies a lawful playback path.

### 3.9 Fonts and additional media

| Format | Required scope | V1 target |
| --- | --- | --- |
| TrueType (TTF) | Glyphs, hinting, collections, variable fonts, shaping and fallback | Consumed by the text stack |
| OpenType (OTF) | CFF and TrueType outlines, features, collections | Consumed by the text stack |
| WOFF and WOFF2 | Web-font containers decompressed into the same font engine | Consumed by the text stack |
| SRT and WebVTT | Subtitles, timing, styling where defined | F2; F5 as text |
| M3U and M3U8 | Local playlists with relative paths; no remote fetch without consent | F2 |
| OpenEXR, PSD, RAW | Read-only image inputs as listed in 3.3 | F1, F2 |

Font rules:

- A font is a resource, not a document at F2. It is loaded by the text stack and
  used for shaping, fallback and rendering.
- Licence terms decide whether a font can be embedded, installed or
  redistributed. The record belongs in the third-party inventory.
- Variable fonts, font collections and shaping features are considered part of
  correct font support, not a later cosmetic improvement.
- A document that embeds a font must not silently substitute a different font
  without reporting the substitution.

Subtitles and playlists are containers of text or references. They do not imply
video or audio codec support by themselves.

### 3.10 Legacy formats

Legacy formats are inside the version 1 target as read-only compatibility
modules:

- DOC, XLS and PPT.
- AVI, WMA, MPEG-2 and MPEG-4 Part 2.
- Older TIFF and JPEG variants.
- Older ZIP methods and archive layouts.
- Legacy font and subtitle encodings where a reliable parser exists.

Legacy modules are loaded only when needed. They are held to the same safety
and licence rules as modern parsers. Version 1 does not promise creation or
editing of a legacy format. A legacy module that cannot be made safe is
withdrawn rather than shipped with a known exploit.

### 3.11 Capability summary

| Family | Read target | Write target | Edit target |
| --- | --- | --- | --- |
| Text and data | F2 | F4 | F5 in the text model |
| Images | F2 | F4 where listed | F5 in the raster or vector model |
| Documents | F2 | F4 where listed | F5 in the text model |
| Spreadsheets | F2 | F4 | F5 in the sheet model |
| Presentations | F2 | F4 | F5 in the slides model |
| Archives | F2 | F4 | Not applicable |
| Audio | F2 | F4 where listed | F5 in a future audio model |
| Video | F2 | Not at version 1 | Not at version 1 |
| Fonts | Text stack | Installation only | Not applicable |
| RAW, EXR, PSD | F2 | Not at version 1 | Not at version 1 |
| Legacy formats | F2 | Not at version 1 | Not at version 1 |

A level in this table is a target, not a result. The project status records what
has actually passed tests.

### 3.12 One shared format service

The format service is one user-space component with many parsers and codecs.
Applications request a format service; they do not each implement a private
decoder.

- Content decides the type. The extension is a hint. Detection uses magic
  bytes, structural checks and, where needed, a bounded probe.
- One document model exists per family, not one per format. Conversion happens
  at the edge, and applications work on models.
- A parser handles hostile input: memory cap, time cap, recursion cap, output
  size cap, no network and no ambient file access.
- Parsers and codecs run out of process or in a restricted process. A parser
  crash must not take down the desktop.
- Unknown or unsupported content is preserved. A conversion never destroys the
  original.
- Every parser has a corpus: minimal, real, malformed, truncated and hostile
  samples.
- A viewer is not an editor. A parser is not an application. A container is not
  a codec.
- NOVA does not invent a media, image or font format when an established one
  exists. Native document models are allowed; native media formats are not a
  goal.

### 3.13 Extensible handlers and codecs

Built-in handlers cover the version 1 target. Users may install additional
format handlers and codecs later:

- A module declares the formats, codecs and capability levels it provides.
- It carries a licence and provenance record. Installation shows both.
- It is signed or verified before it is enabled. Unsigned modules are disabled
  by default.
- It runs under the same resource limits as a built-in parser.
- It can be disabled or removed without affecting saved documents.
- Updates are explicit. NOVA does not silently download a codec or handler.
- A module cannot raise its declared level or claim a format it has not passed.

The built-in set remains the trusted default. A missing codec is reported as
missing, not as a corrupt file.

### 3.14 Licensing and provenance

Every adopted parser, codec, font and third-party component needs an entry in
[`third-party/INVENTORY.md`](../third-party/INVENTORY.md) with its licence,
version, source and modifications.

A publicly documented format does not make every implementation unrestricted.
Patent-bearing codecs need a licence review before distribution. Font licences
can restrict embedding, modification and redistribution. Archive methods can
have licence terms separate from the container. Review happens before a
component is adopted, not after it ships.

### 3.15 Staged implementation plan

The version 1 commitment is broad, but implementation still starts with the
platform. No format work can be validated before a filesystem, a process model
and a display path exist.

| Stage | Work | Needs |
| --- | --- | --- |
| FF0 | Type detection and plain text | Filesystem |
| FF1 | PNG, JPEG, GIF, BMP and ICO decode and preview | FF0, graphics |
| FF2 | TIFF, WebP, AVIF, JPEG XL and SVG | FF1 |
| FF3 | HTML subset, RTF and XML read | FF0 |
| FF4 | PDF page rendering, read-only | FF3, graphics |
| FF5 | DOCX, XLSX, PPTX, ODT, ODS and ODP import | FF3, ZIP reader |
| FF6 | Export Markdown, HTML, CSV, XLSX, DOCX, ODT and PDF | FF5 |
| FF7 | WAV and FLAC, then MP3, AAC, Vorbis and Opus playback | FF1, audio |
| FF8 | MP4, WebM and MKV with H.264, VP9 and AV1 decode | FF7, graphics |
| FF9 | SQLite read-only, then read-write | FF0, filesystem |
| FF10 | Fonts, shaping and fallback | FF0, graphics |
| FF11 | Legacy DOC, XLS, PPT, AVI and codecs, read-only | FF5, FF8 |
| FF12 | RAW, OpenEXR and PSD read-only | FF2 |
| FF13 | Verified handler and codec modules | FF0 to FF12 |

Stages may run in a different order when a platform dependency allows it. A
stage is complete only when its format levels are recorded, its tests pass and
its licence entries exist.

### 3.16 Native formats

The native container formats `.nexe`, `.nlib`, `.ndrv` and `.npkg` are adopted
versioned NOVA formats (D-100/Q-003): `.nexe` and `.npkg` have implemented
paths, `.nlib` is static-only and `.ndrv` is defined for the trusted driver
manager. Native document formats are still proposals; native documents use a
family document model: text, sheet, slides, media. No native audio, video or
font format is planned.

### 3.17 What version 1 does not claim

- It does not run Windows, Linux or macOS applications.
- It does not load foreign executables or drivers merely because a file format
  is understood.
- It does not support every variant, encoder or malformed file in the wild.
- It does not edit PDF, video, RAW or legacy office files.
- It does not execute macros, scripts or external links from a document.
- It does not bypass DRM, passwords or archive encryption.
- It does not ship a codec before its licence and patent position is recorded.

## 4. CPU architecture ports

x86-64 is the only target. Every other architecture is a future port with no
implementation and no compatibility claim. A folder or compiler target is not
support.

A port is accepted only when it boots, manages memory, handles exceptions and
timers, schedules, discovers devices, passes its tests and has a recovery path.

Known tooling work for a future ARM64 port:

| Area | Current assumption | Future need |
| --- | --- | --- |
| Rust target | `x86_64-unknown-none` | Add `aarch64-unknown-none` |
| Linker script | x86-64 kernel script | A separate ARM64 script |
| Boot payload | Limine x86-64 files | The Limine ARM64 package and the correct CD image |
| Firmware | OVMF | AAVMF or an equivalent EDK II build |
| Serial | COM1 at `0x3F8` | PL011 UART or the platform console |
| QEMU | `qemu-system-x86_64` | `qemu-system-aarch64` with the `virt` machine |
| CI | x86-64 runners | Cross-build first; a boot job needs ARM64 firmware |

Suggested order: add the target and linker script, make the tooling take a
target name, build in CI, then boot on QEMU. Hardware work comes last.

ARM laptops, desktops and Apple hardware need their own firmware and device
research. Do not claim support from a QEMU result. Apple hardware may have
legal and technical limits that are not researched.

## 5. Hardware and driver direction

PCI enumeration comes before any GPU code. A driver needs the host bridge from
ACPI, bus enumeration, identity, BAR sizing and mapping, interrupt routing,
DMA and an IOMMU, and a device manager before it can bind. The full order and
the development machine record are in
[`hardware/HARDWARE.md`](hardware/HARDWARE.md).

NVIDIA is the first research target because the development laptop has an RTX
4060. Its open kernel modules, GSP firmware and licence terms need review
before any reuse. No vendor driver is loaded today. The firmware framebuffer
stays the display fallback.

## 6. What NOVA will not do

- No new image, audio or font format without a technical reason.
- No claim that a viewer is an editor.
- No early promise of DOC, XLS or PPT editing.
- No parser inside the kernel or a privileged service.
- No Windows driver reuse.
- No GPU reset or firmware load without a tested recovery path.

[Back to top](#nova-os-future-directions)
