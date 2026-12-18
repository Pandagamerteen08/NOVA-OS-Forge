"""Validate tracked visual media assets and documentation references.

The check is offline and standard-library only. It verifies that ``media/``
contain only visual files (images, SVG and videos) plus ``README.md`` and
placeholder files, that media files are well formed, that Markdown image
references resolve with meaningful alt text, that diagrams are labelled
conceptual, that media files are indexed in ``media/README.md`` and
``documentation/reports/EVIDENCE-INDEX.md``, and that empty placeholders are
not left beside real content.
"""

from __future__ import annotations

import hashlib
import posixpath
import re
import struct
import xml.etree.ElementTree as ET
from pathlib import Path
from urllib.parse import unquote

import links
import project as p

IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"}
VIDEO_SUFFIXES = {".mp4", ".webm", ".mov"}
MAX_VIDEO_BYTES = 10 * 1024 * 1024
MEDIA_INDEXED_DIRS = (
    "media/screenshots/",
    "media/diagrams/",
    "media/videos/",
)
MEDIA_ROOT_ALLOWED = {"README.md", ".gitkeep"}
INDEX_FILES = ("media/README.md", "documentation/reports/EVIDENCE-INDEX.md")
MARKDOWN_IMAGE = re.compile(
    r"!\[([^\]]*)\]\(\s*(<[^>]+>|[^)\s]+)(?:\s+[\"'][^\"']*[\"'])?\s*\)"
)
HTML_IMAGE = re.compile(r"<img\b[^>]*>", re.IGNORECASE | re.DOTALL)
HTML_ATTRIBUTE = re.compile(
    r"([A-Za-z_:][-A-Za-z0-9_:.]*)\s*=\s*(?:\"([^\"]*)\"|'([^']*)')"
)
SCHEME = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
WALK_SKIP = {".git", ".freebuff", "build", "target", "__pycache__"}


def _walk_files(root):
    files = []
    for path in root.rglob("*"):
        if not path.is_file():
            continue
        relative = path.relative_to(root)
        if any(part in WALK_SKIP for part in relative.parts):
            continue
        files.append(relative.as_posix())
    return sorted(files)


def _sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def _is_local_target(target):
    return bool(target) and not target.startswith(("//", "#")) and not SCHEME.match(target)


def _resolve_target(source, target, root, tracked):
    raw = unquote(target.strip("<>").split("#", 1)[0])
    if not raw:
        return None, None
    if raw.startswith("/") or SCHEME.match(raw) or ":" in raw:
        return None, "image path must be repository-relative"
    normalized = raw.replace("\\", "/")
    resolved = posixpath.normpath(
        posixpath.join(posixpath.dirname(source), normalized)
    )
    if resolved == ".." or resolved.startswith("../"):
        return None, "image path escapes the repository root"
    path = root / resolved
    if not path.is_file():
        return None, "image target does not exist"
    if tracked is not None and resolved not in tracked:
        return None, "image target is not tracked by Git"
    return resolved, None


def _check_png(path):
    data = path.read_bytes()
    if len(data) < 24 or data[:8] != b"\x89PNG\r\n\x1a\n":
        return "invalid PNG signature"
    if data[12:16] != b"IHDR":
        return "PNG does not start with an IHDR chunk"
    width, height = struct.unpack(">II", data[16:24])
    if width == 0 or height == 0:
        return "PNG has zero width or height"
    if b"IEND" not in data[-16:]:
        return "PNG has no IEND chunk"
    return None


def _check_jpeg(path):
    data = path.read_bytes()
    if len(data) < 4 or data[:3] != b"\xff\xd8\xff":
        return "invalid JPEG signature"
    return None


def _check_svg(path, conceptual):
    try:
        root = ET.fromstring(path.read_text(encoding="utf-8"))
    except (ET.ParseError, UnicodeDecodeError) as error:
        return "invalid SVG XML: " + str(error)
    if root.tag.rsplit("}", 1)[-1] != "svg":
        return "root element is not svg"

    elements = list(root.iter())
    for element in elements:
        name = element.tag.rsplit("}", 1)[-1].lower()
        if name in {"script", "foreignobject"}:
            return "SVG contains a forbidden element: " + name
        for attribute, value in element.attrib.items():
            local = attribute.rsplit("}", 1)[-1].lower()
            if local.startswith("on"):
                return "SVG contains an event handler attribute: " + attribute
            if local == "href" or attribute.endswith("}href"):
                if value and not value.startswith("#"):
                    return "SVG contains an external href"
            if "javascript:" in value.lower():
                return "SVG contains an unsupported URL reference"
            for url_match in re.finditer(r"url\(([^)]*)\)", value, re.IGNORECASE):
                reference = url_match.group(1).strip().strip("\"'")
                if not reference.startswith("#"):
                    return "SVG contains an unsupported URL reference"

    titles = [
        (element.text or "").strip()
        for element in elements
        if element.tag.rsplit("}", 1)[-1] == "title"
    ]
    descriptions = [
        (element.text or "").strip()
        for element in elements
        if element.tag.rsplit("}", 1)[-1] == "desc"
    ]
    if conceptual:
        if not any(titles) or not any(descriptions):
            return "conceptual diagram needs non-empty title and desc elements"
        text = "".join(root.itertext()).lower()
        if "conceptual" not in text:
            return "conceptual diagram must be labelled conceptual"
    return None


def _check_media_assets(root, tracked):
    issues = []
    media_files = [item for item in tracked if item.startswith("media/")]
    hashes = {}
    asset_count = 0

    for relative in media_files:
        path = root / relative
        if not path.is_file():
            issues.append(relative + ": tracked media file is missing")
            continue
        parts = relative.split("/")
        name = parts[-1]
        suffix = path.suffix.lower()

        if len(parts) == 2 and name not in MEDIA_ROOT_ALLOWED:
            issues.append(relative + ": loose file directly in media/")
        if name == ".gitkeep":
            directory = "/".join(parts[:-1]) + "/"
            siblings = [
                item
                for item in tracked
                if item.startswith(directory)
                and item not in {directory + ".gitkeep", directory + ".gitignore"}
            ]
            if siblings:
                issues.append(
                    relative + ": unnecessary placeholder beside tracked content"
                )
            continue
        if name == "README.md":
            continue
        if suffix not in IMAGE_SUFFIXES and suffix not in VIDEO_SUFFIXES:
            issues.append(
                relative
                + ": media/ may contain only visual media (images, SVG and videos), README.md and .gitkeep placeholders"
            )
            continue
        if not any(relative.startswith(prefix) for prefix in MEDIA_INDEXED_DIRS):
            issues.append(
                relative + ": visual media file is outside a media category directory"
            )
            continue

        asset_count += 1
        digest = _sha256(path)
        if digest in hashes:
            issues.append(relative + ": duplicate content matches " + hashes[digest])
        else:
            hashes[digest] = relative

        problem = None
        if suffix == ".png":
            problem = _check_png(path)
        elif suffix in {".jpg", ".jpeg"}:
            problem = _check_jpeg(path)
        elif suffix == ".svg":
            problem = _check_svg(path, relative.startswith("media/diagrams/"))
        elif suffix in VIDEO_SUFFIXES and path.stat().st_size > MAX_VIDEO_BYTES:
            problem = "video exceeds the 10 MB repository limit"
        if problem:
            issues.append(relative + ": " + problem)

    if (root / "media" / "branding").exists():
        issues.append("media/branding exists; branding belongs in assets/")
    return asset_count, issues


def _check_image_references(root, tracked):
    issues = []
    tracked_set = set(tracked)
    for source in tracked:
        if not source.endswith(".md"):
            continue
        path = root / source
        if not path.is_file():
            continue
        text = links.rendered_markdown(
            path.read_text(encoding="utf-8", errors="replace")
        )

        for match in MARKDOWN_IMAGE.finditer(text):
            alt = match.group(1).strip()
            target = match.group(2).strip()
            if not _is_local_target(target):
                continue
            line = text.count("\n", 0, match.start()) + 1
            if not alt:
                issues.append(
                    source + ":" + str(line) + ": image has no alt text"
                )
            resolved, problem = _resolve_target(
                source, target, root, tracked_set if tracked_set else None
            )
            if problem:
                issues.append(
                    source
                    + ":"
                    + str(line)
                    + ": "
                    + problem
                    + " (target '"
                    + target
                    + "')"
                )
            elif resolved and Path(resolved).suffix.lower() not in IMAGE_SUFFIXES:
                # Markdown badge links use SVG; raster previews use PNG/JPEG.
                issues.append(
                    source
                    + ":"
                    + str(line)
                    + ": image target is not a supported image format"
                )

        for match in HTML_IMAGE.finditer(text):
            attributes = {}
            for attribute in HTML_ATTRIBUTE.finditer(match.group(0)):
                key = attribute.group(1).lower()
                value = (
                    attribute.group(2)
                    if attribute.group(2) is not None
                    else attribute.group(3)
                )
                attributes[key] = value
            source_value = attributes.get("src", "").strip()
            if not _is_local_target(source_value):
                continue
            line = text.count("\n", 0, match.start()) + 1
            if not attributes.get("alt", "").strip():
                issues.append(
                    source + ":" + str(line) + ": HTML image has no alt text"
                )
            resolved, problem = _resolve_target(
                source, source_value, root, tracked_set if tracked_set else None
            )
            if problem:
                issues.append(
                    source
                    + ":"
                    + str(line)
                    + ": "
                    + problem
                    + " (target '"
                    + source_value
                    + "')"
                )
    return issues


def _check_indexes(root, tracked):
    issues = []
    for index in INDEX_FILES:
        path = root / index
        if not path.is_file():
            issues.append(index + ": required media index is missing")
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for relative in tracked:
            if not relative.startswith(MEDIA_INDEXED_DIRS):
                continue
            name = relative.rsplit("/", 1)[-1]
            if name in {".gitkeep", ".gitignore"}:
                continue
            if name not in text:
                issues.append(
                    index + ": does not mention media asset " + relative
                )
    return issues


def check_tree(root, tracked=None):
    """Return (asset_count, issues) for a repository tree."""
    root = Path(root)
    if tracked is None:
        tracked = _walk_files(root)
    tracked = sorted(tracked)
    asset_count, issues = _check_media_assets(root, tracked)
    issues.extend(_check_image_references(root, tracked))
    issues.extend(_check_indexes(root, tracked))
    return asset_count, issues


def check_repository(root=None):
    """Check a repository tree using Git's inventory or a filesystem walk.

    A Git checkout must provide its tracked-file list. A filesystem walk is
    used only outside Git so an unreadable Git inventory cannot silently make
    untracked files count as tracked media.
    """
    base = p.ROOT if root is None else Path(root)
    if (base / ".git").exists():
        try:
            tracked = p.tracked_files(base)
        except (OSError, p.ToolError) as error:
            return 0, [
                "cannot determine tracked media files in the Git checkout: "
                + str(error)
                + ". Check Git and the repository safe.directory setting."
            ]
    else:
        tracked = _walk_files(base)
    return check_tree(base, tracked)
