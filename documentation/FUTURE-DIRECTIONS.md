# NOVA OS Future Directions

**Status:** Planning only. Nothing on this page is implemented, approved or a
compatibility claim.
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
   entry in `third-party/INVENTORY.md`.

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

### 3.1 Capability levels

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
must report what is lost. NOVA may reach F2 for PDF and never reach F5.

### 3.2 Design rules

- One format service, many parsers. Applications ask the service.
- A parser handles hostile input: memory cap, time cap, recursion cap, no
  network and no ambient file access.
- One document model per family, not one per format.
- Convert at the edge. Applications work on models.
- Content decides the type. The extension is a hint.
- Every parser has a test corpus: minimal, real, malformed, truncated and
  hostile samples.
- Do not invent a media or font format when an established one exists.

### 3.3 Format families

| Family | First formats | Difficulty |
| --- | --- | --- |
| Text and data | TXT, Markdown, CSV, TOML, JSON | Low |
| Images | PNG, JPEG, then GIF, BMP, TIFF, WebP | Low to moderate |
| Documents | HTML subset, RTF, XML, PDF read-only, DOCX, ODT | Medium to high |
| Spreadsheets | CSV, XLSX, ODS | Medium; legacy XLS is very high |
| Presentations | PPTX, ODP | High; legacy PPT is very high |
| Databases | SQLite file, SQL dump | High; a server is a service, not a format |
| Audio | WAV, FLAC, then Ogg Vorbis, Opus | Moderate; check patents |
| Video | MP4/WebM with one codec first | High |
| Fonts | TrueType, OpenType | Moderate; licence terms matter |

A container and a codec are separate. MKV is a container; VP9 is a codec. A
viewer is not an editor. A parser is not an application.

### 3.4 Staged plan

| Stage | Work | Needs |
| --- | --- | --- |
| FF0 | Type detection and plain text | Filesystem |
| FF1 | PNG and JPEG decode and preview | FF0, graphics |
| FF2 | HTML subset, RTF and XML read | FF0 |
| FF3 | PDF page rendering, read-only | FF2, graphics |
| FF4 | DOCX, XLSX and ODT import, read-only | FF2, ZIP reader |
| FF5 | Export Markdown, HTML, CSV and XLSX | FF4 |
| FF6 | WAV and FLAC playback | FF1, audio |
| FF7 | SQLite read-only, then read-write | FF0, filesystem |
| FF8 | One video container and codec | FF6, graphics |
| FF9 | Legacy DOC, XLS and PPT read | FF4, FF5 |

No format work can be validated before a filesystem exists.

### 3.5 Native formats

Native formats are proposals, not specifications. The names `.nexe`, `.nlib`
and `.npkg` are placeholders. Native documents use a family document model:
text, sheet, slides, media. No native audio, video or font format is planned.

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
