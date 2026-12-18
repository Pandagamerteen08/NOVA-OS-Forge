"""Focused tests for Markdown relative-link and anchor validation."""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import links


class HeadingAnchorTests(unittest.TestCase):
    def test_heading_slug_matches_github_style(self):
        cases = {
            "Current Languages & Tooling": "current-languages--tooling",
            "Option B: one binary with a runtime mode selected by Limine `cmdline`": (
                "option-b-one-binary-with-a-runtime-mode-selected-by-limine-cmdline"
            ),
            "ACPI Table Foundation (FADT, MCFG and the DSDT boundary, D3.1)": (
                "acpi-table-foundation-fadt-mcfg-and-the-dsdt-boundary-d31"
            ),
            "`SYS_GETPPID` validation (invalid, exited, reused)": (
                "sys_getppid-validation-invalid-exited-reused"
            ),
            "**Bold** and _italic_ with snake_case": (
                "bold-and-italic-with-snake_case"
            ),
        }
        for heading, expected in cases.items():
            with self.subTest(heading=heading):
                self.assertEqual(links.heading_slug(heading), expected)

    def test_collect_anchors_handles_duplicates_and_explicit_ids(self):
        text = (
            "---\n"
            "title: Demo\n"
            "---\n"
            "# Title\n\n"
            "## Repeat\n\n"
            "## Repeat\n\n"
            "### Repeat\n\n"
            '<a id="custom-anchor"></a>\n'
            '<h2 id="explicit-heading">Explicit</h2>\n'
            "<!-- # Hidden heading -->\n"
            "```markdown\n"
            "# Fenced heading\n"
            "```\n"
        )
        anchors = links.collect_anchors(text)
        self.assertEqual(
            anchors,
            {
                "title",
                "repeat",
                "repeat-1",
                "repeat-2",
                "custom-anchor",
                "explicit-heading",
            },
        )

    def test_collect_anchors_includes_setext_headings(self):
        text = "Setext Title\n============\n\nSubtitle\n--------\n"
        self.assertEqual(
            links.collect_anchors(text),
            {"setext-title", "subtitle"},
        )


class LinkExtractionTests(unittest.TestCase):
    def test_extracts_nested_badge_image_and_outer_link(self):
        text = "[![NOVA badge](assets/badge.svg)](documentation/guide.md)\n"
        extracted = links.extract_links(text)
        self.assertEqual(
            [item.destination for item in extracted],
            ["assets/badge.svg", "documentation/guide.md"],
        )

    def test_extracts_angle_brackets_titles_and_reference_definitions(self):
        text = (
            '[plain](docs/a.md "A title")\n'
            "[angle](<docs/my file.md#section one>)\n"
            "[paren](docs/name_(v2).md)\n"
            "[id]: docs/reference.md\n"
        )
        destinations = [item.destination for item in links.extract_links(text)]
        self.assertEqual(
            destinations,
            [
                "docs/a.md",
                "docs/my file.md#section one",
                "docs/name_(v2).md",
                "docs/reference.md",
            ],
        )

    def test_ignores_fenced_code_inline_code_and_html_comments(self):
        text = (
            "```markdown\n"
            "[fenced](missing.md)\n"
            "```\n"
            "Inline `[code](missing-inline.md)` link.\n"
            "<!-- [comment](missing-comment.md) -->\n"
            "[real](real.md)\n"
        )
        self.assertEqual(
            [item.destination for item in links.extract_links(text)],
            ["real.md"],
        )

    def test_reports_line_numbers_after_masked_regions(self):
        text = (
            "# Title\n\n"
            "```\n"
            "[ignored](missing.md)\n"
            "```\n\n"
            "Text with [broken](missing.md).\n"
        )
        extracted = links.extract_links(text)
        self.assertEqual(len(extracted), 1)
        self.assertEqual(extracted[0].line, 7)


class ValidationTests(unittest.TestCase):
    def _write(self, root, relative, text):
        path = Path(root) / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def test_valid_links_and_anchors(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(
                root,
                "README.md",
                "# Overview\n\n"
                "[guide](docs/guide.md)\n"
                "[usage](docs/guide.md#usage)\n"
                "[duplicate](docs/guide.md#usage-1)\n"
                "[encoded](docs/my%20file.md)\n"
                "[angle](<docs/my file.md#my-file>)\n"
                "[backslash](docs\\guide.md)\n"
                "[directory](docs)\n"
                "[self](#overview)\n"
                "[image](assets/logo.svg)\n"
                "[external](https://example.com/missing.md)\n"
                "[protocol](//example.com/missing.md)\n",
            )
            self._write(
                root,
                "docs/guide.md",
                "# Guide\n\n"
                "## Usage\n\n"
                "## Usage\n\n"
                "## Section One\n\n"
                "[home](../README.md#overview)\n",
            )
            self._write(root, "docs/my file.md", "# My file\n")
            self._write(root, "assets/logo.svg", "<svg></svg>\n")

            count, issues = links.check_tree(root)
            self.assertEqual(count, 3)
            self.assertEqual(issues, [])

    def test_reports_missing_files_and_anchors_with_lines(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(
                root,
                "README.md",
                "# Home\n\n"
                "[missing](docs/missing.md)\n"
                "[anchor](docs/other.md#missing-anchor)\n"
                "[self](#missing-self)\n"
                "[dir-anchor](docs#somewhere)\n",
            )
            self._write(root, "docs/other.md", "# Other\n\n## Present\n")
            issues = links.check_tree(root)[1]
            self.assertEqual(
                [(issue.source, issue.line, issue.target, issue.message) for issue in issues],
                [
                    ("README.md", 3, "docs/missing.md", "relative link target does not exist"),
                    (
                        "README.md",
                        4,
                        "docs/other.md#missing-anchor",
                        "heading anchor not found in docs/other.md",
                    ),
                    (
                        "README.md",
                        5,
                        "#missing-self",
                        "heading anchor not found in README.md",
                    ),
                    (
                        "README.md",
                        6,
                        "docs#somewhere",
                        "fragment anchor targets a directory",
                    ),
                ],
            )

    def test_rejects_paths_that_escape_root_and_absolute_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(
                root,
                "docs/page.md",
                "[escape](../../outside.md)\n"
                "[posix](/README.md)\n"
                "[drive](C:/Windows/win.ini)\n"
                "[unc](\\\\server\\share\\file.md)\n",
            )
            self._write(root, "README.md", "# Root\n")
            issues = links.check_tree(root)[1]
            messages = [(issue.line, issue.message) for issue in issues]
            self.assertEqual(
                messages,
                [
                    (1, "link target escapes the repository root"),
                    (3, "absolute paths are not portable repository links"),
                    (4, "absolute paths are not portable repository links"),
                ],
            )
            self.assertTrue(all(issue.source == "docs/page.md" for issue in issues))

    def test_root_relative_links_are_resolved_from_repository_root(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(root, "README.md", "# Root\n")
            self._write(root, "docs/page.md", "[home](/README.md#root)\n")
            self.assertEqual(links.check_tree(root)[1], [])

    def test_reference_definition_targets_are_checked(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write(
                root,
                "README.md",
                "# Home\n\n"
                "[good][ok]\n"
                "[bad][missing]\n"
                "[ok]: docs/ok.md\n"
                "[missing]: docs/missing.md\n"
                "[external]: https://example.com/\n",
            )
            self._write(root, "docs/ok.md", "# OK\n")
            issues = links.check_tree(root)[1]
            self.assertEqual(len(issues), 1)
            self.assertEqual(issues[0].target, "docs/missing.md")
            self.assertEqual(issues[0].line, 6)

    def test_windows_crlf_and_posix_paths(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / "README.md"
            path.write_bytes(
                b"# Home\r\n\r\n[child](docs\\child.md#child)\r\n"
            )
            child = root / "docs" / "child.md"
            child.parent.mkdir(parents=True)
            child.write_bytes(b"# Child\r\n")
            self.assertEqual(links.check_tree(root)[1], [])


class TrackedFileTests(unittest.TestCase):
    def test_non_git_directory_falls_back_to_walk(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "README.md").write_text("# Home\n", encoding="utf-8")
            (root / "docs").mkdir()
            (root / "docs" / "guide.md").write_text("# Guide\n", encoding="utf-8")
            with mock.patch.object(links.p, "ROOT", root), mock.patch.object(
                links.p, "tracked_files", side_effect=FileNotFoundError("git")
            ):
                files = links.tracked_markdown_files(root)
            self.assertEqual(files, ["README.md", "docs/guide.md"])

    def test_git_checkout_does_not_fall_back_when_git_is_missing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".git").mkdir()
            (root / "README.md").write_text("# Home\n", encoding="utf-8")
            with mock.patch.object(
                links.subprocess, "run", side_effect=FileNotFoundError("git")
            ):
                with self.assertRaises(links.p.ToolError) as raised:
                    links.tracked_markdown_files(root)
            self.assertIn("Cannot run git ls-files", str(raised.exception))

    def test_git_checkout_does_not_fall_back_when_tracked_listing_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".git").mkdir()
            (root / "README.md").write_text("# Home\n", encoding="utf-8")
            with mock.patch.object(links.p, "ROOT", root), mock.patch.object(
                links.p,
                "tracked_files",
                side_effect=links.p.ToolError("git ls-files failed"),
            ):
                with self.assertRaises(links.p.ToolError):
                    links.tracked_markdown_files(root)
                count, issues = links.check_repository(root)
            self.assertEqual(count, 0)
            self.assertEqual(len(issues), 1)
            self.assertIn("cannot determine tracked Markdown files", issues[0].message)

    def test_git_checkout_reports_git_failure_detail(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".git").mkdir()
            (root / "README.md").write_text("# Home\n", encoding="utf-8")
            completed = mock.Mock(
                returncode=128,
                stdout=b"",
                stderr=b"fatal: detected dubious ownership in repository",
            )
            with mock.patch.object(links.subprocess, "run", return_value=completed):
                with self.assertRaises(links.p.ToolError) as raised:
                    links.tracked_markdown_files(root)
            self.assertIn("dubious ownership", str(raised.exception))
            self.assertIn("exit code 128", str(raised.exception))


class CommandTests(unittest.TestCase):
    def test_main_reports_success_and_failure(self):
        with mock.patch.object(links, "check_repository", return_value=(3, [])):
            self.assertEqual(links.main([]), 0)

        issue = links.LinkIssue(
            source="README.md",
            line=4,
            target="missing.md",
            message="relative link target does not exist",
        )
        with mock.patch.object(
            links, "check_repository", return_value=(3, [issue])
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ):
            self.assertEqual(links.main([]), 1)

    def test_format_issue_contains_location_and_target(self):
        issue = links.LinkIssue(
            source="documentation/page.md",
            line=12,
            target="other.md#missing",
            message="heading anchor not found in other.md",
        )
        self.assertEqual(
            links.format_issue(issue),
            "documentation/page.md:12: heading anchor not found in "
            "other.md (target 'other.md#missing')",
        )


if __name__ == "__main__":
    unittest.main()
