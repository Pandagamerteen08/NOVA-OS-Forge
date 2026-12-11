# Media

This directory holds visual and reference material about NOVA OS: diagrams,
screenshots, photos of test hardware and short recordings.

Media is supplementary. You do not need to read or inspect these files to build,
run or evaluate NOVA OS. The instructions, user guide, architecture explanation
and technical reference live in `documentation/` or in the root-level project
guides. If a file here conflicts with a document, the document is correct.

## Categories

| Folder | Contents |
| --- | --- |
| `diagrams/` | Architecture, memory, boot and workflow diagrams |
| `screenshots/` | Captured output from QEMU or physical hardware |
| `architecture/` | Larger architecture figures that do not fit a single document |
| `boot/` | Boot sequence figures and firmware or Limine screens |
| `hardware/` | Photos and captures of test machines and devices |
| `graphics/` | Display output, rendering tests and GPU research images |
| `branding/` | Approved logos and visual identity material |

Create a new category only when a real group of files needs it. Do not add a
folder for one image that fits an existing category.

## Rules

- Use lowercase file names with hyphens, for example `boot-path-qemu.png`.
- Put a diagram next to the explanation that uses it when the diagram is small
  and document-specific. Use `media/diagrams/` for shared figures.
- Describe what a screenshot shows in the document that links it, including the
  host, the commit and the command when that matters.
- Do not publish host names, user names, serial numbers or private paths in a
  screenshot or log. Check before you add the file.
- Do not add fabricated screenshots, diagrams or recordings. Every file must
  come from a real run or a real design.
- Prefer PNG or SVG for diagrams and screenshots. Use MP4 or WebM for short
  recordings.

## What does not belong here

- Shipped icons, fonts, sounds, themes and wallpapers. Those are product assets
  and stay in `assets/`.
- Build output, ISO images, logs and reports. Those belong in `build/` or in a
  dated audit record under `documentation/audit/`.
- Long technical explanations. Write a document in `documentation/` and link the
  media file from it.

The directory currently contains placeholders only. It holds no screenshots,
diagrams or recordings yet.
