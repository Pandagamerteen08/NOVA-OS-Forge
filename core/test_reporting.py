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
            p.TESTING / "nova-os-uefi-candidate.validation.json",
        )
        self.assertEqual(
            p.CANDIDATE_ISO,
            p.TESTING / "nova-os-uefi-candidate.iso",
        )
        self.assertEqual(
            p.PREVIOUS_VALIDATION_REPORT,
            p.TESTING / "nova-os-uefi-previous.validation.json",
        )
        self.assertEqual(capture_evidence.DEFAULT_ISO, p.CANDIDATE_ISO)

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
    def _path_values(self, root, build_root, testing, iso_root, reports):
        qemu = reports / "qemu"
        validation = testing / "nova-os-uefi-candidate.validation.json"
        known_good = build_root / "known good ISO"
        return {
            "ROOT": root,
            "BUILD": build_root,
            "PRODUCTION": build_root / "production",
            "TESTING": testing,
            "CANDIDATE": testing,
            "ISO_ROOT": iso_root,
            "LEGACY_ISO": build_root / "legacy.iso",
            "OVMF_VARS": root / "ovmf.fd",
            "KNOWN_GOOD_DIR": known_good,
            "KNOWN_GOOD_ISO": known_good / "working.iso",
            "KNOWN_GOOD_PREVIOUS_ISO": known_good / "previous.iso",
            "KNOWN_GOOD_CHECKSUM_FILE": known_good / "working.iso.sha256",
            "KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE": known_good / "previous.iso.sha256",
            "KNOWN_GOOD_MANIFEST": known_good / "working.json",
            "KNOWN_GOOD_PREVIOUS_MANIFEST": known_good / "previous.json",
            "CANDIDATE_ISO": testing / "candidate.iso",
            "CANDIDATE_MANIFEST": testing / "candidate.json",
            "CHECKSUM_FILE": testing / "candidate.iso.sha256",
            "PREVIOUS_ISO": testing / "previous.iso",
            "PREVIOUS_MANIFEST": testing / "previous.json",
            "PREVIOUS_CHECKSUM_FILE": testing / "previous.iso.sha256",
            "PREVIOUS_VALIDATION_REPORT": testing / "previous.validation.json",
            "VALIDATION_REPORT": validation,
            "LEGACY_VALIDATION_REPORT": qemu / "consolidated-validation.json",
            "LEGACY_HISTORY": reports / "history",
            "LEGACY_QEMU_REPORTS": qemu,
            "LEGACY_LATEST_BUILD_REPORT": reports / "latest-build.txt",
            "LEGACY_PROMOTION_REPORT": reports / "known-good-promotion.txt",
        }

    def _run_clean(self, root, argv):
        build_root = root / "build"
        testing = build_root / "testing"
        iso_root = testing / "iso-root"
        reports = build_root / "reports"
        values = self._path_values(root, build_root, testing, iso_root, reports)
        output = io.StringIO()
        with mock.patch.multiple(p, **values), mock.patch.object(
            clean, "PRESERVED", []
        ), contextlib.redirect_stdout(output):
            code = clean.main(list(argv))
        return code, output.getvalue()

    def test_clean_removes_legacy_logs_and_preserves_validation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            build_root = root / "build"
            testing = build_root / "testing"
            iso_root = testing / "iso-root"
            reports = build_root / "reports"
            history = reports / "history"
            qemu = reports / "qemu"
            validation = testing / "nova-os-uefi-candidate.validation.json"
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

            values = self._path_values(root, build_root, testing, iso_root, reports)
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

    def test_clean_removes_python_bytecode_cache_by_default(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            cache = root / "core" / "__pycache__"
            cache.mkdir(parents=True)
            (cache / "cached.cpython-314.pyc").write_bytes(b"cache")
            source = root / "core" / "clean.py"
            source.write_text("# source\n", encoding="utf-8")

            code, output = self._run_clean(root, [])

            self.assertEqual(code, 0)
            self.assertFalse(cache.exists())
            self.assertTrue(source.is_file())
            self.assertIn("[REMOVED] core/__pycache__", output)

    def test_clean_keeps_cargo_targets_by_default(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "target" / "debug" / "nova-kernel"
            devtools_target = root / "devtools" / "target" / "debug" / "tool"
            for path in (target, devtools_target):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"cargo output")

            code, output = self._run_clean(root, [])

            self.assertEqual(code, 0)
            self.assertTrue(target.is_file())
            self.assertTrue(devtools_target.is_file())
            self.assertIn("[KEPT] target and devtools/target", output)

    def test_clean_include_target_removes_both_cargo_targets(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "target" / "debug" / "nova-kernel"
            devtools_target = root / "devtools" / "target" / "debug" / "tool"
            devtools_source = root / "devtools" / "src" / "tool.rs"
            build_sentinel = root / "build" / "known good ISO" / "keep.iso"
            for path in (target, devtools_target, devtools_source, build_sentinel):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"kept or removed")

            code, output = self._run_clean(root, ["--include-target"])

            self.assertEqual(code, 0)
            self.assertFalse((root / "target").exists())
            self.assertFalse((root / "devtools" / "target").exists())
            self.assertTrue(devtools_source.is_file())
            self.assertTrue(build_sentinel.is_file())
            self.assertIn("[REMOVED] target", output)
            self.assertIn("[REMOVED] devtools/target", output)

    def test_clean_include_target_accepts_missing_devtools_target(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            target = root / "target" / "debug" / "nova-kernel"
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(b"cargo output")

            code, output = self._run_clean(root, ["--include-target"])

            self.assertEqual(code, 0)
            self.assertFalse((root / "target").exists())
            self.assertIn("[REMOVED] target", output)
            self.assertNotIn("devtools/target", output.replace(
                "devtools/target/", ""
            ))

    def test_clean_preview_removes_nothing(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            iso_root = root / "build" / "testing" / "iso-root"
            cache = root / "core" / "__pycache__"
            target = root / "target" / "debug" / "nova-kernel"
            devtools_target = root / "devtools" / "target" / "debug" / "tool"
            legacy = root / "build" / "reports" / "latest-build.txt"
            for path in (iso_root / "file", cache / "cache.pyc", target, devtools_target, legacy):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"disposable")

            code, output = self._run_clean(root, ["--preview", "--include-target"])

            self.assertEqual(code, 0)
            self.assertTrue((iso_root / "file").is_file())
            self.assertTrue((cache / "cache.pyc").is_file())
            self.assertTrue(target.is_file())
            self.assertTrue(devtools_target.is_file())
            self.assertTrue(legacy.is_file())
            self.assertIn("[PREVIEW] Would remove core/__pycache__", output)
            self.assertIn("[PREVIEW] Would remove target", output)
            self.assertIn("[PREVIEW] Would remove devtools/target", output)
            self.assertNotIn("[REMOVED]", output)


    def test_clean_preserves_testing_and_known_good_metadata_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            build_root = root / "build"
            testing = build_root / "testing"
            iso_root = testing / "iso-root"
            reports = build_root / "reports"
            values = self._path_values(root, build_root, testing, iso_root, reports)
            metadata_keys = (
                "CANDIDATE_ISO",
                "CANDIDATE_MANIFEST",
                "CHECKSUM_FILE",
                "PREVIOUS_ISO",
                "PREVIOUS_MANIFEST",
                "PREVIOUS_CHECKSUM_FILE",
                "PREVIOUS_VALIDATION_REPORT",
                "VALIDATION_REPORT",
                "KNOWN_GOOD_ISO",
                "KNOWN_GOOD_PREVIOUS_ISO",
                "KNOWN_GOOD_CHECKSUM_FILE",
                "KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE",
                "KNOWN_GOOD_MANIFEST",
                "KNOWN_GOOD_PREVIOUS_MANIFEST",
            )
            preserved = [values[key] for key in metadata_keys]
            for path in preserved:
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text("evidence\n", encoding="utf-8")
            (iso_root / "stale.txt").parent.mkdir(parents=True, exist_ok=True)
            (iso_root / "stale.txt").write_text("stale\n", encoding="utf-8")
            (testing / "nova-os-uefi-building.iso").write_bytes(b"building")
            (testing / "candidate.iso.sha256.building").write_text(
                "building\n", encoding="utf-8"
            )

            values["ROOT"] = root
            values["BUILD"] = build_root
            values["PRODUCTION"] = build_root / "production"
            values["TESTING"] = testing
            with mock.patch.multiple(p, **values), mock.patch.object(
                clean, "PRESERVED", preserved
            ), contextlib.redirect_stdout(io.StringIO()):
                code = clean.main([])

            self.assertEqual(code, 0)
            self.assertFalse(iso_root.exists())
            self.assertFalse((testing / "nova-os-uefi-building.iso").exists())
            self.assertFalse((testing / "candidate.iso.sha256.building").exists())
            for path in preserved:
                self.assertTrue(path.is_file(), str(path))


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
            self.assertEqual(len(calls), 8)
            production_calls = [
                call for call in calls if "--iso" in call
            ]
            diagnostic_calls = [
                call for call in calls if "--iso" not in call
            ]
            self.assertEqual(len(production_calls), 3)
            self.assertEqual(len(diagnostic_calls), 5)
            for call in production_calls:
                self.assertIn(str(candidate_iso.resolve()), call)
            self.assertTrue(any("--storage-probe-test" in call for call in diagnostic_calls))
            self.assertTrue(any("--storage-write-test" in call for call in diagnostic_calls))
            self.assertTrue(validation.is_file())
            raw = validation.read_bytes()
            self.assertNotIn(b"\r\n", raw)
            evidence = json.loads(raw.decode("utf-8"))
            self.assertEqual(evidence["sha256"], p.sha256_file(candidate_iso))
            self.assertEqual(
                evidence["tests"],
                {
                    "normal": "passed",
                    "storage_probe": "passed",
                    "storage_write": "passed",
                    "exception": "passed",
                    "page_fault": "passed",
                    "block": "passed",
                    "driver": "passed",
                    "dma": "passed",
                },
            )
            self.assertEqual(
                evidence["required_entries"],
                [
                    "normal",
                    "storage_probe",
                    "storage_write",
                    "exception",
                    "page_fault",
                    "block",
                    "driver",
                    "dma",
                ],
            )

    def test_normal_boot_command_has_no_disposable_disk_or_probe_fixture(self):
        command = test_boot._command(
            "qemu-system-x86_64",
            Path("candidate.iso"),
            Path("serial.log"),
            Path("vars.fd"),
            "none",
        )
        self.assertNotIn("piix3-ide", command)
        self.assertNotIn("novadisk", " ".join(str(item) for item in command))
        drives = [
            command[index + 1]
            for index, item in enumerate(command[:-1])
            if item == "-drive"
        ]
        self.assertTrue(all("if=pflash" in drive for drive in drives))

    def test_normal_storage_check_requires_actual_no_device_state_and_rejects_probe(self):
        serial = (
            "[SVC] Storage service: no device.\n"
            "[SVC] Storage service volumes: 0\n"
            "[SVC] Storage service ready.\n"
            "[SVC] Supervisor storage state: no device.\n"
        )
        missing = []
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ):
            test_boot._check_service(serial, missing)
        self.assertEqual(missing, [])

        missing = []
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ):
            test_boot._check_service(
                serial + "[SVC] Supervisor started storage probe PID 9.\n", missing
            )
        self.assertTrue(any("probe" in item for item in missing))

        missing = []
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(
            io.StringIO()
        ):
            test_boot._check_service(
                serial.replace("volumes: 0", "volumes: 3"), missing
            )
        self.assertTrue(any("zero-volume" in item for item in missing))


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
