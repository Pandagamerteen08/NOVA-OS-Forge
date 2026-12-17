"""Focused tests for toolchain-report resolution and exit status."""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project as p
import report_toolchains


class ToolResolutionTests(unittest.TestCase):
    def test_first_line_uses_first_nonempty_line(self):
        completed = SimpleNamespace(stdout="\n  tool 1.2.3  \nsecond line\n")
        with mock.patch.object(report_toolchains.p, "run", return_value=completed):
            self.assertEqual(
                report_toolchains._first_line(Path("tool"), ["--version"]),
                "tool 1.2.3",
            )

    def test_first_line_handles_empty_output_and_tool_errors(self):
        empty = SimpleNamespace(stdout="")
        with mock.patch.object(report_toolchains.p, "run", return_value=empty):
            self.assertEqual(
                report_toolchains._first_line(Path("tool"), []),
                "(no version output)",
            )

        with mock.patch.object(
            report_toolchains.p, "run", side_effect=p.ToolError("broken")
        ):
            self.assertEqual(
                report_toolchains._first_line(Path("tool"), []),
                "(no version output)",
            )

    def test_glob_paths_returns_matching_files_newest_order(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            older = root / "a" / "bin" / "rust-lld.exe"
            newer = root / "b" / "bin" / "rust-lld.exe"
            for path in (older, newer):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("x", encoding="utf-8")

            pattern = str(root / "*" / "bin" / "rust-lld.exe")
            matches = report_toolchains._glob_paths([pattern])
            self.assertEqual(len(matches), 2)
            self.assertIn("b", matches[0].parts)
            self.assertIn("a", matches[1].parts)

    def test_resolve_tool_prefers_path_then_glob(self):
        with mock.patch.object(
            report_toolchains.p, "find_tool", return_value=Path("path-tool")
        ):
            self.assertEqual(
                report_toolchains._resolve_tool("tool", globs=("missing/*",)),
                Path("path-tool"),
            )

        with tempfile.TemporaryDirectory() as directory:
            match = Path(directory) / "fallback-tool"
            match.write_text("x", encoding="utf-8")
            with mock.patch.object(
                report_toolchains.p, "find_tool", return_value=None
            ):
                self.assertEqual(
                    report_toolchains._resolve_tool(
                        "tool", globs=(str(Path(directory) / "*tool"),)
                    ),
                    match,
                )

    def test_rust_lld_globs_include_sysroot_locations(self):
        with tempfile.TemporaryDirectory() as directory:
            sysroot = Path(directory) / "sysroot"
            completed = SimpleNamespace(returncode=0, stdout=str(sysroot) + "\n")
            with mock.patch.object(
                report_toolchains.p,
                "find_tool",
                side_effect=lambda name, fallbacks=(): (
                    Path("rustc") if name == "rustc" else None
                ),
            ), mock.patch.object(
                report_toolchains.p, "run", return_value=completed
            ):
                patterns = report_toolchains._rust_lld_globs()

        normalized = [value.replace("\\", "/") for value in patterns]
        self.assertTrue(
            any("/sysroot/lib/rustlib/*/bin/rust-lld.exe" in value for value in normalized)
        )
        self.assertTrue(
            any("/sysroot/bin/rust-lld" in value for value in normalized)
        )


class MainBehaviorTests(unittest.TestCase):
    def _successful_rustup_run(self, *args, **kwargs):
        command = args[0] if args else kwargs.get("args", [])
        if "target" in command:
            return SimpleNamespace(
                returncode=0, stdout="x86_64-unknown-none\n"
            )
        return SimpleNamespace(
            returncode=0,
            stdout=(
                "rustfmt-x86_64-pc-windows-msvc\n"
                "clippy-x86_64-pc-windows-msvc\n"
                "llvm-tools-x86_64-pc-windows-msvc\n"
                "rust-src\n"
            ),
        )

    def test_main_reports_new_tools_and_succeeds_when_required_present(self):
        reports = []
        with mock.patch.object(
            report_toolchains, "_resolve_tool", return_value=Path("tool")
        ), mock.patch.object(
            report_toolchains, "_first_line", return_value="1.0"
        ), mock.patch.object(
            report_toolchains.p,
            "find_tool",
            side_effect=lambda name, fallbacks=(): (
                Path("rustup") if name == "rustup" else None
            ),
        ), mock.patch.object(
            report_toolchains.p, "run", side_effect=self._successful_rustup_run
        ), mock.patch.object(
            report_toolchains,
            "_report",
            side_effect=lambda name, *args, **kwargs: reports.append(name) or True,
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ):
            result = report_toolchains.main([])

        self.assertEqual(result, 0)
        self.assertIn("kotlinc", reports)
        self.assertIn("cl", reports)
        self.assertIn("rust-lld", reports)

    def test_main_fails_when_required_tools_are_missing(self):
        with mock.patch.object(
            report_toolchains.p, "find_tool", return_value=None
        ), mock.patch.object(
            report_toolchains, "_glob_paths", return_value=[]
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ) as stderr:
            result = report_toolchains.main([])

        self.assertEqual(result, 1)
        self.assertIn("cargo is missing and is required.", stderr.getvalue())

    def test_main_fails_when_rust_target_is_missing(self):
        def run(*args, **kwargs):
            command = args[0] if args else kwargs.get("args", [])
            if "target" in command:
                return SimpleNamespace(
                    returncode=0, stdout="x86_64-pc-windows-msvc\n"
                )
            return SimpleNamespace(returncode=0, stdout="rustfmt\n")

        with mock.patch.object(
            report_toolchains, "_resolve_tool", return_value=Path("tool")
        ), mock.patch.object(
            report_toolchains, "_first_line", return_value="1.0"
        ), mock.patch.object(
            report_toolchains.p,
            "find_tool",
            side_effect=lambda name, fallbacks=(): (
                Path("rustup") if name == "rustup" else None
            ),
        ), mock.patch.object(
            report_toolchains.p, "run", side_effect=run
        ), contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ) as stderr:
            result = report_toolchains.main([])

        self.assertEqual(result, 1)
        self.assertIn("x86_64-unknown-none is not installed", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
