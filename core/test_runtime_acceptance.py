"""Focused tests for runtime acceptance harness helpers."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import runtime_acceptance
import runtime_logs


class FakeProcess:
    def __init__(self, returncode: int) -> None:
        self.returncode = returncode

    def poll(self) -> int:
        return self.returncode


class LoggingShutdownWaitTests(unittest.TestCase):
    def test_waits_for_rotated_current_boot_session_record(self):
        states = [
            (2, True),   # stale active file before rotation
            (2, False),  # rotated, new active file not written yet
            (3, False),  # new active file present but empty
            (3, True),   # record flushed
        ]
        calls = []

        def reader():
            calls.append(1)
            return states.pop(0)

        count = runtime_acceptance._wait_runtime_log_session_record(
            Path("unused.img"), 2, timeout=1.0, state_reader=reader
        )
        self.assertEqual(count, 3)
        self.assertEqual(len(calls), 4)

    def test_waits_for_first_boot_record_without_baseline(self):
        states = [(0, False), (1, False), (1, True)]
        count = runtime_acceptance._wait_runtime_log_session_record(
            Path("unused.img"), 0, timeout=1.0, state_reader=lambda: states.pop(0)
        )
        self.assertEqual(count, 1)

    def test_retries_transient_live_image_errors(self):
        states = [runtime_logs.FatImageError("mid-write"), (1, True)]

        def reader():
            item = states.pop(0)
            if isinstance(item, Exception):
                raise item
            return item

        count = runtime_acceptance._wait_runtime_log_session_record(
            Path("unused.img"), 0, timeout=1.0, state_reader=reader
        )
        self.assertEqual(count, 1)

    def test_times_out_without_current_boot_record(self):
        with self.assertRaises(runtime_acceptance.AcceptanceError) as context:
            runtime_acceptance._wait_runtime_log_session_record(
                Path("unused.img"), 1, timeout=0.05,
                state_reader=lambda: (1, True),
            )
        self.assertIn("not persisted", str(context.exception))

    def test_non_io_reader_error_is_not_retried(self):
        def reader():
            raise TypeError("programming error")

        with self.assertRaises(TypeError):
            runtime_acceptance._wait_runtime_log_session_record(
                Path("unused.img"), 0, timeout=5.0, state_reader=reader
            )

    def test_reads_session_state_from_fat_image(self):
        with tempfile.TemporaryDirectory() as tmp:
            disk = Path(tmp) / "disk.img"
            record = (
                b'{"seq":7,"level":"info","component":"session",'
                b'"message":"Neutral session started"}\n'
            )
            runtime_acceptance.build_fat32_disk(
                disk,
                34 * 1024 * 1024,
                {
                    "/system/runtime-logs/session/runtime.log": record,
                    "/system/runtime-logs/session/runtime.log.1": record,
                },
            )
            count, persisted = runtime_acceptance._runtime_log_session_state(disk)
            self.assertEqual(count, 2)
            self.assertTrue(persisted)


class QemuExitDetectionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def _run(self, serial_text, returncode: int = 1):
        run = object.__new__(runtime_acceptance.QemuRun)
        run.serial = self.root / "serial.log"
        run.stdout_path = self.root / "stdout.log"
        run.stderr_path = self.root / "stderr.log"
        run.process = FakeProcess(returncode)
        if serial_text is not None:
            run.serial.write_text(serial_text, encoding="utf-8")
        return run

    def test_wait_fails_fast_when_qemu_exits_without_markers(self):
        run = self._run("[BOOT] started\n")
        with self.assertRaises(runtime_acceptance.AcceptanceError) as context:
            run.wait(["[INSTALLER] verified"], 30.0)
        message = str(context.exception)
        self.assertIn("QEMU exited with code 1", message)
        self.assertIn("[INSTALLER] verified", message)
        self.assertIn("[BOOT] started", message)

    def test_wait_returns_markers_written_before_exit(self):
        run = self._run("[INSTALLER] verified\n", returncode=0)
        text = run.wait(["[INSTALLER] verified"], 30.0)
        self.assertIn("[INSTALLER] verified", text)

    def test_wait_count_fails_fast_when_qemu_exits(self):
        run = self._run("[SESSION] Neutral session ready\n")
        with self.assertRaises(runtime_acceptance.AcceptanceError) as context:
            run.wait_count("[SESSION] Neutral session ready", 2, 30.0)
        self.assertIn("QEMU exited with code 1", str(context.exception))


class InstallFailureReportTests(unittest.TestCase):
    def test_missing_target_is_reported(self):
        lines = runtime_acceptance._describe_install_target(Path("absent.img"))
        self.assertEqual(lines, ["target disk: missing"])

    def test_failure_report_contains_phase_error_and_serial(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run = object.__new__(runtime_acceptance.QemuRun)
            run.serial = root / "serial.log"
            run.stdout_path = root / "stdout.log"
            run.stderr_path = root / "stderr.log"
            run.process = FakeProcess(1)
            run.serial.write_text("[INSTALLER] write started\n", encoding="utf-8")
            run.stdout_path.write_text("qemu stdout line\n", encoding="utf-8")
            run.stderr_path.write_text("qemu stderr line\n", encoding="utf-8")
            target = root / "target.img"
            report = root / "report"
            runtime_acceptance._write_install_failure_report(
                report, "installer", run, target, RuntimeError("test failure")
            )
            text = (report / "install-failure-report.txt").read_text(encoding="utf-8")
            self.assertIn("phase: installer", text)
            self.assertIn("error: test failure", text)
            self.assertIn("qemu exit code: 1", text)
            self.assertIn("[INSTALLER] write started", text)
            self.assertIn("target disk: missing", text)
            self.assertIn("install-failure-serial.log", text)
            self.assertEqual(
                (report / "install-failure-serial.log").read_text(encoding="utf-8"),
                "[INSTALLER] write started\n",
            )
            self.assertEqual(
                (report / "install-failure-qemu-stdout.log").read_text(encoding="utf-8"),
                "qemu stdout line\n",
            )
            self.assertEqual(
                (report / "install-failure-qemu-stderr.log").read_text(encoding="utf-8"),
                "qemu stderr line\n",
            )


if __name__ == "__main__":
    unittest.main()
