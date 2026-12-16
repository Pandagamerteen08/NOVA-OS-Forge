"""Focused tests for the project line-count report."""

from __future__ import annotations

import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import line_counts


class LineCountingTests(unittest.TestCase):
    def test_lf_lines(self):
        self.assertEqual(line_counts._count_lines(b"a\nb\n"), 2)

    def test_final_unterminated_line(self):
        self.assertEqual(line_counts._count_lines(b"a\nb"), 2)

    def test_crlf_and_lone_cr(self):
        self.assertEqual(line_counts._count_lines(b"a\r\nb\rc\n"), 3)

    def test_empty_file(self):
        self.assertEqual(line_counts._count_lines(b""), 0)

    def test_blank_lines_are_counted(self):
        self.assertEqual(line_counts._count_lines(b"a\n\nb\n"), 3)

    def test_nul_is_binary(self):
        self.assertTrue(line_counts._is_binary(b"a\x00b"))

    def test_utf8_text_is_not_binary(self):
        self.assertFalse(line_counts._is_binary("NOVA \u2014 caf\u00e9\n".encode("utf-8")))

    def test_known_binary_and_text_files(self):
        root = Path(__file__).resolve().parents[1]
        self.assertTrue(
            line_counts._is_binary((root / "tools/ovmf/x64/code.fd").read_bytes())
        )
        self.assertFalse(
            line_counts._is_binary((root / "tools/limine/limine.c").read_bytes())
        )

    def test_placeholder_detection(self):
        self.assertTrue(line_counts._is_placeholder(".gitkeep"))
        self.assertTrue(line_counts._is_placeholder("kernel/.gitkeep"))
        self.assertFalse(line_counts._is_placeholder("kernel/src/main.rs"))


class ClassificationTests(unittest.TestCase):
    def test_categories(self):
        cases = {
            "kernel/src/main.rs": line_counts.CATEGORY_KERNEL,
            "crates/memory/src/lib.rs": line_counts.CATEGORY_CRATES,
            "userland/terminal/src/main.rs": line_counts.CATEGORY_USERLAND,
            "core/cli.py": line_counts.CATEGORY_HOST,
            "scripts/unix/nova.sh": line_counts.CATEGORY_HOST,
            "Cargo.toml": line_counts.CATEGORY_CONFIG,
            ".github/workflows/rust-check.yml": line_counts.CATEGORY_CONFIG,
            ".vscode/tasks.json": line_counts.CATEGORY_CONFIG,
            "boot/limine/limine.conf": line_counts.CATEGORY_CONFIG,
            "tools/limine/limine.c": line_counts.CATEGORY_THIRD_PARTY,
            "licenses/CC-BY-4.0.txt": line_counts.CATEGORY_THIRD_PARTY,
            "documentation/README.md": line_counts.CATEGORY_DOCS,
            "README.md": line_counts.CATEGORY_DOCS,
            "CITATION.cff": line_counts.CATEGORY_DOCS,
            "CODE_OF_CONDUCT.md": line_counts.CATEGORY_DOCS,
            "NOTICE": line_counts.CATEGORY_DOCS,
            "assets/badges/static/terminal-native.svg": line_counts.CATEGORY_DOCS,
            "some-new-file.xyz": line_counts.CATEGORY_OTHER,
        }
        for path, expected in cases.items():
            with self.subTest(path=path):
                self.assertEqual(line_counts._category(path), expected)

    def test_host_readmes_are_documentation(self):
        self.assertEqual(line_counts._category("core/README.md"), line_counts.CATEGORY_DOCS)
        self.assertEqual(line_counts._category("scripts/windows/README.md"), line_counts.CATEGORY_DOCS)

    def test_placeholders_are_other_text(self):
        self.assertEqual(line_counts._category("kernel/.gitkeep"), line_counts.CATEGORY_OTHER)

    def test_comparable_normalizes_line_endings(self):
        first = "# Report\n| Total | 2 |\n"
        second = "# Report\r\n| Total | 2 |\r\n"
        self.assertEqual(
            line_counts._comparable(first), line_counts._comparable(second)
        )
        self.assertNotEqual(
            line_counts._comparable(first), line_counts._comparable("# Report\n| Total | 3 |\n")
        )

    def test_extension(self):
        self.assertEqual(line_counts._extension("kernel/src/main.rs"), ".rs")
        self.assertEqual(line_counts._extension("README.md"), ".md")
        self.assertEqual(line_counts._extension("scripts/nova"), "no extension")


class ReportTests(unittest.TestCase):
    def _entries(self):
        return [
            line_counts.Entry(
                "kernel/src/main.rs",
                line_counts.CATEGORY_KERNEL,
                ".rs",
                10,
            ),
            line_counts.Entry(
                "crates/memory/src/lib.rs",
                line_counts.CATEGORY_CRATES,
                ".rs",
                20,
            ),
            line_counts.Entry(
                "core/cli.py",
                line_counts.CATEGORY_HOST,
                ".py",
                30,
            ),
            line_counts.Entry(
                "Cargo.toml",
                line_counts.CATEGORY_CONFIG,
                ".toml",
                4,
            ),
            line_counts.Entry(
                "tools/limine/limine.c",
                line_counts.CATEGORY_THIRD_PARTY,
                ".c",
                5,
            ),
            line_counts.Entry(
                "README.md",
                line_counts.CATEGORY_DOCS,
                ".md",
                6,
            ),
            line_counts.Entry(
                "unknown.xyz",
                line_counts.CATEGORY_OTHER,
                ".xyz",
                7,
            ),
        ]

    def test_totals_and_categories(self):
        text = line_counts.render_report(
            self._entries(),
            [line_counts.BinaryEntry("tools/ovmf/x64/code.fd", 123)],
            ["kernel/.gitkeep"],
        )
        self.assertRegex(text, r"\| Total tracked text files \(included\)\s+\|\s+7 \|")
        self.assertRegex(text, r"\| Total physical lines\s+\|\s+82 \|")
        self.assertRegex(text, r"\| Total source-code lines\s+\|\s+60 \|")
        self.assertRegex(text, r"\| Total configuration and build-tooling lines\s+\|\s+4 \|")
        self.assertRegex(text, r"\| Total documentation lines\s+\|\s+6 \|")
        self.assertRegex(text, r"\| Total third-party text lines\s+\|\s+5 \|")
        self.assertRegex(text, r"\| Total other tracked text lines\s+\|\s+7 \|")
        self.assertRegex(text, r"\| Kernel source\s+\|\s+1 \|\s+10 \|")
        self.assertRegex(text, r"\| Shared Rust crates\s+\|\s+1 \|\s+20 \|")
        self.assertRegex(text, r"\| Host-side development and build tools\s+\|\s+1 \|\s+30 \|")
        self.assertIn("| Kernel source", text)
        self.assertIn("| Shared Rust crates", text)
        self.assertIn("| Host-side development and build tools", text)
        self.assertIn("| Build configuration and repository configuration", text)
        self.assertIn("| Third-party and vendored material", text)
        self.assertIn("| Documentation", text)
        self.assertIn("| Other tracked text files", text)
        self.assertIn("`tools/ovmf/x64/code.fd`", text)
        self.assertIn("There are 1 tracked", text)
        self.assertIn("**Inventory:** Git-tracked files from `git ls-files`", text)
        self.assertIn("**Counting mode:** physical lines", text)
        self.assertNotIn("Source commit", text)
        self.assertNotIn("Generation date", text)
        self.assertNotIn("Working tree dirty", text)

    def test_deterministic(self):
        first = line_counts.render_report(self._entries(), [], [])
        second = line_counts.render_report(self._entries(), [], [])
        self.assertEqual(first, second)

    def test_check_compares_measured_content(self):
        first = line_counts.render_report(self._entries(), [], [])
        changed_entries = list(self._entries())
        changed_entries[0] = line_counts.Entry(
            "kernel/src/main.rs",
            line_counts.CATEGORY_KERNEL,
            ".rs",
            11,
        )
        second = line_counts.render_report(changed_entries, [], [])
        self.assertNotEqual(
            line_counts._comparable(first),
            line_counts._comparable(second),
        )

    def test_main_generation_and_check_round_trip(self):
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / "PROJECT-LINE-COUNTS.md"
            with mock.patch.object(line_counts, "REPORT_PATH", report):
                self.assertEqual(line_counts.main([]), 0)
                self.assertTrue(report.is_file())
                content = report.read_text(encoding="utf-8")
                self.assertNotIn("Source commit", content)
                self.assertNotIn("Working tree dirty", content)
                self.assertEqual(line_counts.main(["--check"]), 0)

                # A different HEAD or dirty state cannot invalidate a report
                # that contains no commit or dirty-state metadata.
                with mock.patch.object(
                    line_counts.p,
                    "source_revision",
                    return_value=("deadbeef", True),
                ):
                    self.assertEqual(line_counts.main(["--check"]), 0)

                # CRLF checkout conversion must not be treated as stale.
                report.write_bytes(content.replace("\n", "\r\n").encode("utf-8"))
                self.assertEqual(line_counts.main(["--check"]), 0)

                report.write_text("stale\n", encoding="utf-8")
                with contextlib.redirect_stdout(
                    io.StringIO()
                ), contextlib.redirect_stderr(io.StringIO()):
                    self.assertEqual(line_counts.main(["--check"]), 1)

    def test_collect_real_repository(self):
        entries, binaries, placeholders = line_counts.collect()
        tracked = line_counts._tracked_files()
        expected_inventory = set(tracked)
        if line_counts.REPORT_RELATIVE not in expected_inventory:
            expected_inventory.add(line_counts.REPORT_RELATIVE)
        self.assertEqual(
            {entry.path for entry in entries} | {item.path for item in binaries},
            expected_inventory,
        )
        self.assertEqual(len(entries) + len(binaries), len(expected_inventory))
        self.assertTrue(
            any(entry.category == line_counts.CATEGORY_KERNEL for entry in entries)
        )
        self.assertTrue(
            any(entry.category == line_counts.CATEGORY_CRATES for entry in entries)
        )
        self.assertTrue(
            any(entry.category == line_counts.CATEGORY_HOST for entry in entries)
        )
        self.assertTrue(
            any(entry.category == line_counts.CATEGORY_DOCS for entry in entries)
        )
        self.assertTrue(binaries)
        self.assertTrue(
            any(entry.path == line_counts.REPORT_RELATIVE for entry in entries)
        )
        self.assertTrue(placeholders)

        # The owner's placeholder rule: a .gitkeep is retained only when its
        # tracked subtree contains no meaningful file other than .gitkeep and
        # .gitignore. This asserts the rule instead of a hard-coded file count.
        tracked_placeholders = sorted(
            path for path in tracked if line_counts._is_placeholder(path)
        )
        self.assertEqual(placeholders, tracked_placeholders)

        for placeholder in placeholders:
            directory = placeholder.rsplit("/", 1)[0] if "/" in placeholder else ""
            prefix = directory + "/" if directory else ""
            meaningful = [
                path
                for path in tracked
                if path.startswith(prefix)
                and Path(path).name not in (".gitkeep", ".gitignore")
            ]
            self.assertEqual(
                meaningful,
                [],
                "placeholder should have been removed because its tracked "
                "subtree contains real content: " + placeholder,
            )


if __name__ == "__main__":
    unittest.main()
