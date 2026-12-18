"""Focused tests for media asset and reference validation."""

from __future__ import annotations

import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import media


def _png(width=1, height=1):
    def chunk(kind, payload):
        body = kind + payload
        return (
            struct.pack(">I", len(payload))
            + body
            + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    pixels = zlib.compress(b"\x00" + b"\x00" * (width * height * 3))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", pixels)
        + chunk(b"IEND", b"")
    )


def _svg(conceptual=True):
    label = "conceptual diagram" if conceptual else "diagram"
    return (
        '<svg xmlns="http://www.w3.org/2000/svg">'
        "<title>Demo</title>"
        "<desc>" + label + "</desc>"
        '<rect width="1" height="1"/></svg>\n'
    )


class MediaValidationTests(unittest.TestCase):
    def _write(self, root, relative, content):
        path = Path(root) / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, bytes):
            path.write_bytes(content)
        else:
            path.write_text(content, encoding="utf-8")
        return path

    def test_valid_media_and_references(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(
                root,
                "media/screenshots/boot/demo.png",
                _png(),
            )
            self._write(
                root,
                "media/diagrams/kernel/demo.svg",
                _svg(),
            )
            self._write(
                root,
                "docs/page.md",
                "# Page\n\n"
                "![Demo screen](../media/screenshots/boot/demo.png)\n"
                "![Demo diagram](../media/diagrams/kernel/demo.svg)\n"
                '<img src="../media/screenshots/boot/demo.png" alt="Demo">\n',
            )
            self._write(
                root,
                "media/README.md",
                "demo.png\ndemo.svg\n",
            )
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "demo.png\ndemo.svg\n",
            )
            assets, issues = media.check_tree(root)
            self.assertEqual(issues, [])
            self.assertEqual(assets, 2)

    def test_reports_missing_alt_text_and_missing_target(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(
                root,
                "docs/page.md",
                "# Page\n\n"
                "![](../media/screenshots/boot/demo.png)\n"
                "![Missing](../media/screenshots/boot/missing.png)\n"
                '<img src="../media/screenshots/boot/demo.png">\n',
            )
            self._write(
                root, "media/screenshots/boot/demo.png", _png()
            )
            self._write(root, "media/README.md", "demo.png\n")
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "demo.png\n",
            )
            issues = media.check_tree(root)[1]
            self.assertTrue(
                any("image has no alt text" in issue for issue in issues)
            )
            self.assertTrue(
                any("image target does not exist" in issue for issue in issues)
            )
            self.assertTrue(
                any("HTML image has no alt text" in issue for issue in issues)
            )

    def test_reports_invalid_assets_loose_files_and_placeholders(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(
                root,
                "media/screenshots/boot/broken.png",
                b"not a png",
            )
            self._write(
                root,
                "media/diagrams/kernel/unlabelled.svg",
                _svg(conceptual=False),
            )
            self._write(root, "media/loose.png", _png(1, 1))
            self._write(
                root,
                "media/screenshots/terminal/real.png",
                _png(2, 2),
            )
            self._write(root, "media/screenshots/terminal/.gitkeep", "")
            self._write(root, "media/README.md", "broken.png\n")
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "broken.png\n",
            )
            issues = media.check_tree(root)[1]
            self.assertTrue(any("invalid PNG signature" in issue for issue in issues))
            self.assertTrue(
                any("labelled conceptual" in issue for issue in issues)
            )
            self.assertTrue(
                any("loose file directly in media/" in issue for issue in issues)
            )
            self.assertTrue(
                any("unnecessary placeholder" in issue for issue in issues)
            )
            self.assertTrue(any("does not mention media asset" in issue for issue in issues))

    def test_rejects_nonvisual_files_under_media(self):
        self.assertNotIn("media/evidence/", media.MEDIA_INDEXED_DIRS)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(root, "media/evidence/logs/demo.log", "log line\n")
            self._write(root, "media/screenshots/boot/notes.txt", "text\n")
            self._write(root, "media/README.md", "visual media only\n")
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "visual media only\n",
            )
            issues = media.check_tree(root)[1]
            self.assertTrue(
                any(
                    "media/evidence/logs/demo.log" in issue
                    and "only visual media" in issue
                    for issue in issues
                )
            )
            self.assertTrue(
                any(
                    "media/screenshots/boot/notes.txt" in issue
                    and "only visual media" in issue
                    for issue in issues
                )
            )

    def test_repository_check_falls_back_without_git(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(
                root, "media/screenshots/boot/demo.png", _png()
            )
            self._write(root, "media/README.md", "demo.png\n")
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "demo.png\n",
            )
            original = media.p.tracked_files

            def unavailable(base=None):
                raise media.p.ToolError("git unavailable")

            media.p.tracked_files = unavailable
            try:
                assets, issues = media.check_repository(root)
            finally:
                media.p.tracked_files = original
            self.assertEqual(issues, [])
            self.assertEqual(assets, 1)

    def test_git_checkout_reports_unavailable_tracked_files(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".git").mkdir()
            self._write(root, "README.md", "# Home\n")
            self._write(root, "media/screenshots/boot/demo.png", _png())
            self._write(root, "media/README.md", "demo.png\n")
            self._write(
                root,
                "documentation/reports/EVIDENCE-INDEX.md",
                "demo.png\n",
            )
            with mock.patch.object(
                media.p,
                "tracked_files",
                side_effect=media.p.ToolError("git ls-files failed"),
            ):
                assets, issues = media.check_repository(root)
            self.assertEqual(assets, 0)
            self.assertEqual(len(issues), 1)
            self.assertIn("cannot determine tracked media files", issues[0])

    def test_reports_duplicate_media_and_missing_indexes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Home\n")
            self._write(
                root,
                "media/screenshots/boot/one.png",
                _png(),
            )
            self._write(
                root,
                "media/screenshots/boot/two.png",
                _png(),
            )
            (root / "media" / "branding").mkdir(parents=True, exist_ok=True)
            issues = media.check_tree(root)[1]
            self.assertTrue(any("duplicate content" in issue for issue in issues))
            self.assertTrue(
                any("required media index is missing" in issue for issue in issues)
            )
            self.assertTrue(
                any("media/branding" in issue for issue in issues)
            )


if __name__ == "__main__":
    unittest.main()
