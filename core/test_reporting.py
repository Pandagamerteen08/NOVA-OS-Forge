"""Focused tests for log-free reporting, cleanup and validation evidence."""

from __future__ import annotations

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import build
import capture_evidence
import clean
import project as p
import test_boot
import vm


class ValidationRecordTests(unittest.TestCase):
    def test_validation_record_is_written_beside_the_candidate(self):
        self.assertEqual(
            p.VALIDATION_REPORT,
            p.CANDIDATE / "nova-os-uefi-candidate.validation.json",
        )
        self.assertNotEqual(p.VALIDATION_REPORT, p.LEGACY_VALIDATION_REPORT)

    def test_failed_messages_are_included_in_the_optional_report_log(self):
        p.clear_log()
        with contextlib.redirect_stderr(io.StringIO()):
            p.failed("controlled failure")
        self.assertIn("[FAIL] controlled failure", p.log_text())


class BuildReportTests(unittest.TestCase):
    def test_optional_report_writes_accumulated_log_with_lf(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "nested" / "build-report.txt"
            p.clear_log()
            with contextlib.redirect_stdout(io.StringIO()):
                p.info("line one")
                build._write_optional_report(path, "Build")
            self.assertEqual(path.read_bytes(), b"line one\n")

    def test_build_writes_report_only_when_requested_even_on_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "build-report.txt"
            with mock.patch.object(
                build, "_tools", side_effect=p.ToolError("controlled build failure")
            ):
                with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
                    io.StringIO()
                ):
                    code = build.main(["--report", str(path)])
            self.assertEqual(code, 1)
            text = path.read_text(encoding="utf-8")
            self.assertIn("BUILD FAILED", text)
            self.assertIn("controlled build failure", text)

    def test_promote_writes_optional_report_on_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            report = root / "promotion-report.txt"
            missing = root / "missing-candidate.iso"
            with mock.patch.object(p, "CANDIDATE_ISO", missing):
                with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
                    io.StringIO()
                ):
                    code = build.promote_main(["--report", str(report)])
            self.assertEqual(code, 1)
            text = report.read_text(encoding="utf-8")
            self.assertIn("[FAIL]", text)
            self.assertIn("candidate is missing", text)


class CleanTests(unittest.TestCase):
    def test_clean_removes_legacy_logs_and_preserves_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            build_root = root / "build"
            candidate = build_root / "candidate"
            iso_root = candidate / "iso-root"
            reports = build_root / "reports"
            history = reports / "history"
            qemu = reports / "qemu"
            validation = candidate / "nova-os-uefi-candidate.validation.json"
            legacy_validation = qemu / "consolidated-validation.json"

            for path in (
                iso_root / "stale.txt",
                history / "build-old.txt",
                qemu / "boot-old.log",
                legacy_validation,
                reports / "latest-build.txt",
                reports / "known-good-promotion.txt",
                validation,
            ):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("evidence\n", encoding="utf-8")

            values = {
                "ROOT": root,
                "BUILD": build_root,
                "CANDIDATE": candidate,
                "ISO_ROOT": iso_root,
                "LEGACY_ISO": build_root / "legacy.iso",
                "OVMF_VARS": root / "ovmf.fd",
                "KNOWN_GOOD_ISO": build_root / "known-good.iso",
                "CANDIDATE_ISO": candidate / "candidate.iso",
                "CANDIDATE_MANIFEST": candidate / "candidate.json",
                "CHECKSUM_FILE": candidate / "candidate.iso.sha256",
                "PREVIOUS_ISO": candidate / "previous.iso",
                "KNOWN_GOOD_PREVIOUS_ISO": build_root / "known-good-previous.iso",
                "KNOWN_GOOD_CHECKSUM_FILE": build_root / "known-good.sha256",
                "VALIDATION_REPORT": validation,
                "LEGACY_VALIDATION_REPORT": legacy_validation,
                "LEGACY_HISTORY": history,
                "LEGACY_QEMU_REPORTS": qemu,
                "LEGACY_LATEST_BUILD_REPORT": reports / "latest-build.txt",
                "LEGACY_PROMOTION_REPORT": reports / "known-good-promotion.txt",
            }
            with mock.patch.multiple(p, **values), mock.patch.object(
                clean, "PRESERVED", [validation, legacy_validation]
            ):
                with contextlib.redirect_stdout(io.StringIO()):
                    code = clean.main([])

            self.assertEqual(code, 0)
            self.assertFalse(iso_root.exists())
            self.assertFalse((history / "build-old.txt").exists())
            self.assertFalse((qemu / "boot-old.log").exists())
            self.assertFalse((reports / "latest-build.txt").exists())
            self.assertFalse((reports / "known-good-promotion.txt").exists())
            self.assertTrue(validation.is_file())
            self.assertTrue(legacy_validation.is_file())


class BootHarnessTests(unittest.TestCase):
    def test_custom_iso_suite_requires_an_explicit_evidence_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            custom_iso = root / "custom.iso"
            custom_iso.write_bytes(b"iso")
            candidate_iso = root / "candidate.iso"
            with mock.patch.object(p, "CANDIDATE_ISO", candidate_iso):
                with self.assertRaises(p.ToolError) as raised:
                    with contextlib.redirect_stdout(io.StringIO()):
                        test_boot._run_suite(["--iso", str(custom_iso)])
            self.assertIn("requires --evidence", str(raised.exception))

    def test_candidate_suite_writes_lf_evidence_at_the_candidate_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            candidate_iso = root / "candidate.iso"
            candidate_iso.write_bytes(b"candidate iso")
            validation = root / "candidate.validation.json"
            calls = []

            def record_run(child_argv):
                calls.append(list(child_argv))
                return 0

            with mock.patch.object(p, "CANDIDATE_ISO", candidate_iso), \
                    mock.patch.object(p, "VALIDATION_REPORT", validation), \
                    mock.patch.object(test_boot, "_run_one", side_effect=record_run), \
                    contextlib.redirect_stdout(io.StringIO()):
                code = test_boot._run_suite(["--iso", str(candidate_iso)])

            self.assertEqual(code, 0)
            self.assertEqual(len(calls), 6)
            self.assertTrue(validation.is_file())
            raw = validation.read_bytes()
            self.assertNotIn(b"\r\n", raw)
            evidence = json.loads(raw.decode("utf-8"))
            self.assertEqual(evidence["sha256"], p.sha256_file(candidate_iso))
            self.assertEqual(
                evidence["tests"],
                {
                    "normal": "passed",
                    "exception": "passed",
                    "page_fault": "passed",
                    "block": "passed",
                    "driver": "passed",
                    "dma": "passed",
                },
            )


class VirtualMachineTests(unittest.TestCase):
    def _patch_vm(self, root, command_capture):
        fake_iso = root / "candidate.iso"
        fake_iso.write_bytes(b"iso")
        fake_code = root / "code.fd"
        fake_code.write_bytes(b"code")
        fake_vars = root / "vars.fd"
        fake_vars.write_bytes(b"vars")
        fake_qemu = root / "qemu-test.exe"
        fake_qemu.write_bytes(b"qemu")
        return mock.patch.multiple(
            p,
            CANDIDATE_ISO=fake_iso,
            OVMF_CODE=fake_code,
            OVMF_VARS=fake_vars,
            find_qemu=lambda: fake_qemu,
            require_file=lambda path, label=None: None,
            run=lambda command, **kwargs: (
                command_capture.append(list(command))
                or SimpleNamespace(returncode=0)
            ),
        )

    def test_vm_streams_serial_without_creating_persistent_logs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            captured = []
            with self._patch_vm(root, captured):
                with contextlib.redirect_stdout(io.StringIO()):
                    code = vm.main([])
            self.assertEqual(code, 0)
            command = captured[0]
            serial_index = command.index("-serial")
            self.assertEqual(command[serial_index + 1], "stdio")
            self.assertTrue(
                all(not str(item).startswith("file:") for item in command)
            )
            # The disposable OVMF variable file is removed after use.
            for index, item in enumerate(command):
                if index > 0 and command[index - 1] == "-drive" and "file=" in item:
                    if "pflash" in item and "unit=1" in item:
                        variable_path = Path(item.rsplit("file=", 1)[1])
                        self.assertFalse(variable_path.exists())
            self.assertFalse((p.ROOT / "build" / "reports").exists() and any(
                (p.ROOT / "build" / "reports").glob("**/graphical-*")
            ))

    def test_vm_explicit_serial_log_is_opt_in(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            serial_log = root / "serial.log"
            captured = []
            with self._patch_vm(root, captured):
                with contextlib.redirect_stdout(io.StringIO()):
                    code = vm.main(["--serial-log", str(serial_log)])
            self.assertEqual(code, 0)
            command = captured[0]
            serial_index = command.index("-serial")
            self.assertEqual(
                command[serial_index + 1], "file:" + serial_log.as_posix()
            )


class CaptureEvidenceHelpTests(unittest.TestCase):
    def test_capture_help_documents_temporary_default_serial_log(self):
        self.assertFalse(hasattr(capture_evidence, "QEMU_REPORTS"))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            with self.assertRaises(SystemExit) as raised:
                capture_evidence.main(["--help"])
        self.assertEqual(raised.exception.code, 0)
        help_text = " ".join(output.getvalue().split())
        self.assertIn("temporary log in system temp", help_text)


if __name__ == "__main__":
    unittest.main()
