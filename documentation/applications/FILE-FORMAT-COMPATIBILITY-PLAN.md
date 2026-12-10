# NOVA OS File-Format Compatibility Plan

**Status:** Architecture proposal. Nothing here is implemented or approved.
**Written:** 2026-12-10.
**Scope:** A modular way for NOVA OS applications to read, write, import,
export, preview and edit established file formats, without every application
carrying its own parsers.
**Related:** [`../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md),
[`../formats/NOVA-OS-FILE-FORMAT-CATALOG.md`](../formats/NOVA-OS-FILE-FORMAT-CATALOG.md),
[`APPLICATION-ARCHITECTURE.md`](APPLICATION-ARCHITECTURE.md),
[`../../ROADMAP.md`](../../ROADMAP.md),
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

> The complete planning inventory is in
> [`../formats/NOVA-OS-FILE-FORMAT-CATALOG.md`](../formats/NOVA-OS-FILE-FORMAT-CATALOG.md).
> Section 5 keeps the difficulty summary for the families in this plan.

## 1. Purpose

NOVA OS aims to open the files that people already have. That is a larger
promise than "we have an editor". This document sets out:

- what "support" means for a format, in measurable levels;
- which format families matter and how hard each one is;
- one shared architecture so applications do not each write a parser;
- where untrusted input is handled and how it is contained;
- what is realistic now, later, and far away.

It does not implement anything, and it does not promise a dedicated editor for
any format.

## 2. Non-goals

- No NOVA-exclusive audio, video or font format. Established formats win unless
  there is a compelling technical reason.
- No claim that format support equals an application. A viewer is not an editor.
- No promise of pixel-perfect output for closed formats.
- No bundled proprietary codec.
- No format work before a file system exists.

## 3. Capability levels

A file format is supported at one of six levels. Applications advertise the
level they reach. Marketing language is not allowed to blur it.

| Level | Name | Meaning | Test |
| --- | --- | --- | --- |
| F0 | Recognise | NOVA identifies the type and shows an icon. | MIME sniffing test |
| F1 | Preview | A thumbnail or short summary is shown. | sample corpus |
| F2 | Read | Content opens in a viewer with correct text and layout basics. | visual and structural check |
| F3 | Import | Content converts into a NOVA document model, and known loss is reported. | round-trip report |
| F4 | Export | NOVA writes the format from its document model. | open the result in another tool |
| F5 | Edit | The format can be edited and saved without leaving NOVA. | save and reopen test |

Example: NOVA may reach F2 for PDF and never reach F5. That is a legitimate
result if it is stated clearly.

Two rules:

1. A format is never called "supported" without the level.
2. Lossy operations must report what is lost. Silent data loss is a defect.

### 3.1 Handling classes

The catalogue uses a second classification that is separate from F0 to F5:
Native, Compatible, Preserve, Recognise and Unsupported. The level says how far
support goes. The class says what kind of support it is. A format can be
recognised at F0 and have no reader. See section 3 of the catalogue.

## 4. Design rules

1. **One format service, many parsers.** Applications ask a service. The service
   picks a parser. No application links a parser directly unless it is a
   specialised tool.
2. **Parsers are untrusted code.** A parser handles hostile input. It runs with
   a memory cap, a time cap, a recursion cap and no ambient authority.
3. **Out of process by default.** A parser runs in its own process once NOVA has
   processes. Before that, only trusted test inputs are used.
4. **One document model per family.** Text, sheet, slide, image, audio, video,
   database and font each get a model. Formats convert to and from the model.
5. **Convert at the edge.** Applications work on models, not on file formats.
6. **No silent network access.** A parser never opens a network connection. This
   is a real risk in office formats and PDF.
7. **Versioned parsers.** Each parser reports its version, the formats and
   levels it supports, and its licence.
8. **A test corpus per format.** No parser ships without samples: minimal, real,
   malformed, truncated, and hostile.
9. **Licence first.** A parser with unclear terms is not adopted.
10. **Do not invent a format** when an established one exists.

## 5. Format families and difficulty

Difficulty is engineering judgement for a first working version, not a promise.
"Container" means the file is an archive with XML or binary parts inside. The
full inventory, including formats not covered here, is in the catalogue.

### 5.1 Documents and text

| Format | Kind | Read | Write | Difficulty | Notes |
| --- | --- | --- | --- | --- | --- |
| TXT | plain text | easy | easy | low | encoding detection is the hard part |
| Markdown | plain text with rules | easy | easy | low | best first rich format |
| HTML | text plus structure | moderate | moderate | medium | subset first, no scripts |
| XML | structured text | moderate | moderate | medium | needed by office formats anyway |
| RTF | text with control words | moderate | moderate | medium | legacy but common |
| PDF | page description | hard | hard | high | read-only first; a known attack surface |
| DOCX | ZIP plus XML | moderate | moderate | medium to high | layout fidelity is the hard part |
| ODT | ZIP plus XML | moderate | moderate | medium | open specification |
| DOC | binary | hard | hard | very high | legacy; last |

### 5.2 Spreadsheets

| Format | Kind | Difficulty | Notes |
| --- | --- | --- | --- |
| CSV | delimited text | low | quoting, encoding, locale decimal marks |
| TSV | delimited text | low | same rules as CSV |
| XLSX | ZIP plus XML | medium | formulas, shared strings, styles |
| ODS | ZIP plus XML | medium | open specification |
| XLS | binary | very high | legacy; last |
| XLSB | binary within ZIP | very high | undocumented in detail |

Formula evaluation is a separate project from file parsing. A reader can show
formulas and cached values without an engine.

### 5.3 Presentations

| Format | Kind | Difficulty | Notes |
| --- | --- | --- | --- |
| PPTX | ZIP plus XML | high | layout, shapes, text flow, fonts |
| ODP | ZIP plus XML | high | similar model |
| PPT | binary | very high | legacy; last |

Presentations reuse the document model for text and the image decoders for
media. They are the most layout-sensitive family.

### 5.4 Databases

Three different things, often confused:

| Kind | Example | Meaning | Difficulty |
| --- | --- | --- | --- |
| Database file | SQLite file | an engine reads and writes it directly | high, but well documented |
| Database engine | SQLite, PostgreSQL protocol | a running service with SQL and transactions | high |
| Interchange | SQL dump, CSV export | text data with schema statements | moderate |

Recommendation: treat the SQLite file format as the first embedded database.
Treat a full SQL server as a system service, not a file format. A SQL dump
reader is a text parser and can come earlier than either.

### 5.5 Programming and development files

| Kind | Examples | Difficulty | Notes |
| --- | --- | --- | --- |
| Source text | `.rs`, `.c`, `.py`, `.md` | low | syntax highlighting, encodings, line endings |
| Project and build files | Cargo.toml, CMakeLists.txt, Makefile, `.csproj` | low to moderate | read and edit as text; no build semantics |
| Libraries and objects | ELF `.o`, `.a`, COFF, PE | moderate | needs a binary reader, `llvm-objdump`-class tooling |
| Executables | ELF, PE | moderate | loader is a kernel concern, not a file viewer |
| Debug symbols | DWARF, PDB | high | needed by a debugger, not by a text editor |
| Packages | ZIP-based, TAR, custom | moderate | define NOVA package format separately |

### 5.6 Configuration and structured data

| Format | Read | Write | Notes |
| --- | --- | --- | --- |
| TOML | easy | easy | preferred system configuration |
| JSON | easy | easy | machine interchange |
| YAML | moderate | moderate | do not use for system configuration |
| XML | moderate | moderate | required by office formats |
| INI / CFG | easy | easy | define one strict grammar |

### 5.7 Images, audio, video and fonts

| Family | Formats | Difficulty | Notes |
| --- | --- | --- | --- |
| Raster images | PNG, JPEG, GIF, BMP, TIFF, WebP | low to moderate | PNG and JPEG first; decoders are well understood |
| Vector images | SVG | moderate | needs a 2D renderer; script and external reference risk |
| Audio | WAV, FLAC, MP3, Ogg Vorbis, Opus, AAC | moderate | WAV and FLAC first; patent questions for some codecs |
| Video | MP4 (H.264, AV1), WebM (VP9, AV1), MKV container | high | needs demux, decode, timing, synchronisation |
| Fonts | TrueType, OpenType, WOFF2, bitmap fonts | moderate | the graphics stack already has a 5x7 bitmap font only |

Rules:

- Container and codec are separate. MKV is a container; VP9 is a codec.
- Prefer formats with clear licensing. Check patents separately from copyright.
- A media player is an application. The codec interface is system software.

## 6. Modular architecture

The goal: an application asks for "open this file as a document", and does not
know which parser runs.

### 6.1 Layers

```text
Application (editor, viewer, player, IDE, tool)
        |
Application format API   (open, save, import, export, preview)
        |
Format service           (MIME detection, routing, policy, limits)
        |
Parser or codec hosts    (one process per job once processes exist)
        |
Parser libraries         (first-party, ported, or third-party)
```

| Component | Responsibility | Must not do |
| --- | --- | --- |
| MIME and type detection | identify the type from content first, extension second | trust the extension |
| Format registry | map type to parser, level, version, licence | load every parser at boot |
| Format service | route a request, apply limits, report loss | parse content itself |
| Parser host | run one parser with caps and no ambient authority | reach the file system directly |
| Document model | hold content independent of the file format | contain format-specific hacks |
| Application API | open, save, import, export, preview | expose raw parser structures |

### 6.2 Interfaces to define

These are interface sketches, not code.

- `detect(bytes) -> mime, confidence`
- `open(stream, limits) -> model` and `save(model, format) -> stream`
- `preview(stream, size) -> image` for thumbnails
- `import(stream) -> model, loss_report`
- `export(model, format) -> stream, loss_report`
- `capabilities() -> formats, levels, versions, licences`

### 6.3 Document model boundary

A document model is the important design decision. It must be rich enough for
the family, and small enough to be stable:

- text: blocks, runs, styles, lists, tables, images, sections, metadata;
- sheet: sheets, cells, values, formulas as text, number formats;
- slides: slides, shapes, text frames, images, notes;
- media: samples, frames, timestamps, channels.

An application that edits text should not know whether the file was DOCX or ODT.

### 6.4 Database connectors and engines

Keep three interfaces separate:

1. **File reader** for one embedded engine (SQLite first).
2. **Connector** for a client-server engine over a socket.
3. **Dump reader** for text exports.

A connector is a system service concern. It must not be built into a viewer.

### 6.5 Image, audio and video codec interfaces

One interface per family, with the same rules:

- the decoder receives a bounded input buffer and writes to a bounded output;
- the caller supplies memory and time budgets;
- the decoder reports the format and level it reached;
- the container layer stays separate from the codec layer.

### 6.6 Fonts

- One font manager owns loading, caching, fallback and metrics.
- The renderer asks for glyphs, not for files.
- The current 5x7 bitmap font is a boot-screen font, not a font system.
- Licensing matters: many fonts cannot be redistributed.

### 6.7 File associations and MIME

- One system MIME database, one default-application map per user.
- Extensions are hints. Content wins.
- A double-click resolves through the association map, then the format service.
- Store associations as declarative data, not code.

### 6.8 Sandboxing and security

| Threat | Control |
| --- | --- |
| Malformed file crashes the parser | parser runs out of process once processes exist |
| Parser reads files it should not | no ambient file access; input buffer only |
| Parser uses too much memory | hard memory cap per job |
| Parser hangs | time cap and cancellation |
| Deep nesting or zip bombs | depth and expansion-ratio limits |
| Embedded scripts | never executed; stripped or ignored |
| Network fetch inside a document | blocked by policy |
| Malicious fonts and images | same caps; decoders are attack surface |
| Supply chain in a parser | pinned version, checksum, licence entry |

Until NOVA has processes, parsing untrusted files on NOVA is not safe. Test
corpora only.

### 6.9 Licensing and redistribution

Each parser record must list: name, version, licence, source, checksum, whether
it is modified, and whether it may be redistributed inside an image.

Special cases:

- PDF and office formats may involve patented or licensed components.
- Some codecs (for example certain audio and video codecs) carry patent
  licensing separate from copyright.
- Fonts frequently forbid redistribution.
- Proprietary file formats may be readable but not licensable for writing.

No parser is adopted without an entry in
[`third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

## 7. Staged plan

Each stage lists what must exist first. Stages are not dates.

| ID | Stage | Needs | Exit criteria |
| --- | --- | --- | --- |
| FF0 | Type detection and plain text | file system (M7) | TXT, Markdown, CSV, TOML and JSON open as text; MIME detection tested |
| FF1 | Images | FF0, graphics (M8) | PNG and JPEG decode and preview correctly on a test corpus |
| FF2 | Structured documents, read-only | FF0 | HTML subset, RTF and XML read with correct text |
| FF3 | PDF read and render | FF2, M8 | a set of PDFs render page images without crashes |
| FF4 | Office import, read-only | FF2, ZIP reader | DOCX, XLSX and ODT open in a model with a loss report |
| FF5 | Export and write | FF4 | Markdown, HTML, CSV and XLSX export open in another tool |
| FF6 | Audio playback | FF1, M10 | WAV and FLAC play |
| FF7 | Embedded database | FF0, M7 | a SQLite file opens read-only, then read-write |
| FF8 | Video playback | FF6, M8 | one container and one codec play in sync |
| FF9 | Legacy binary office formats | FF4, FF5 | DOC, XLS and PPT read, with a stated loss report |

Ordering reasons:

- FF0 is the cheapest useful step and proves the service design.
- Images come before documents because the decoders are simple and well tested.
- Office import comes before office export. Reading is easier and more valuable.
- Legacy binary formats come last. They are the largest risk for the least
  benefit.
- Databases come after a file system, not before.

## 8. What NOVA should not do

- Do not write a new image, audio or font format.
- Do not promise DOC or XLS editing as an early feature.
- Do not let every application link its own PDF library.
- Do not parse untrusted files in the kernel or in a privileged service.
- Do not claim "supports PDF" when only page images render.
- Do not adopt a codec whose patent position is unknown.

## 9. Dependencies on the rest of NOVA

| Need | Milestone | Why |
| --- | --- | --- |
| File system | M7 | a format needs a file to open |
| Processes and address spaces | M4, M14 | safe parsing of untrusted input |
| Memory limits and accounting | M3, M4 | caps per parser job |
| Display and compositor | M8 | previews, viewers, rendering |
| Audio | M10 | audio playback |
| Input | M9 | editing |
| Capability security | M12 | parser permissions |

No format work can be validated before M7. Only design and test corpora can
happen earlier.

## 10. Recommendations, not decisions

| ID | Recommendation | Status |
| --- | --- | --- |
| F-1 | One format service with out-of-process parsers | recommendation |
| F-2 | Six-level capability model (F0 to F5) | recommendation |
| F-3 | Family document models, not per-format models | recommendation |
| F-4 | Read before write, import before export | recommendation |
| F-5 | PNG, JPEG, TXT, Markdown, CSV first | recommendation |
| F-6 | SQLite as the first embedded database | recommendation |
| F-7 | No NOVA-exclusive media or font format | recommendation |
| F-8 | Test corpus and hostile-input tests per parser | recommendation |
| F-9 | Patent review before any codec ships | needs investigation |
| F-10 | Dedicated editors are application decisions, not format decisions | recommendation |

None of these is approved by this document.

## 11. Limits of this assessment

- The catalogue is a planning inventory. It has no verified collision check and
  no parser test.
- No parser was written or benchmarked.
- Difficulty ratings are engineering judgement.
- Nothing here was tested on NOVA OS, because NOVA has no file system yet.

## 12. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created. Capability levels, format families, modular architecture, staged plan FF0 to FF9, security and licence rules. |
| 2026-12-10 | Linked the full catalogue and added the handling classes. No code change. |
