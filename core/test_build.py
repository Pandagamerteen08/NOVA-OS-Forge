"""Focused tests for build metadata, packaging boundaries and manifest validation."""

from __future__ import annotations

import contextlib
import io
import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import build
import project as p


def _quiet_stdout(test):
    return contextlib.redirect_stdout(io.StringIO())


def _sample_manifest(iso_name=None):
    entries = []
    for index, entry in enumerate(p.BOOT_ENTRIES):
        entries.append(
            {
                "features": list(entry["features"]),
                "kernel": entry["kernel"],
                "key": entry["key"],
                "label": entry["label"],
                "sha256": str(index + 1) * 64,
                "size": 1000 + index,
            }
        )
    runtime_assets = [
        {
            "path": iso_path,
            "source": source,
            "sha256": "e" * 64,
            "size": 100 + index,
        }
        for index, (iso_path, source) in enumerate(
            sorted(p.ISO_RUNTIME_ASSETS.items())
        )
    ]
    return {
        "build": {"timestamp_utc": "2026-01-01T00:00:00Z"},
        "entries": entries,
        "iso": iso_name or p.CANDIDATE_ISO.name,
        "kind": build.MANIFEST_KIND,
        "runtime_assets": runtime_assets,
        "sha256": "a" * 64,
        "size": 123456,
        "source_commit": "c" * 40,
        "source_dirty": False,
        "source_revision_end": {"commit": "c" * 40, "dirty": False},
        "source_revision_start": {"commit": "c" * 40, "dirty": False},
        "toolchain": {"rustc": "rustc 1.0"},
    }


class ChecksumTests(unittest.TestCase):
    def test_checksum_record_uses_posix_format(self):
        self.assertEqual(
            build._checksum_record("a" * 64, "candidate.iso"),
            "a" * 64 + "  candidate.iso\n",
        )

    def test_checksum_file_is_written_with_lf_on_every_host(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "artifact.iso.sha256"
            p.write_text_lf(path, "abc\r\ndef\n")
            self.assertEqual(path.read_bytes(), b"abc\ndef\n")

    def test_checksum_record_matches_strict_lf_and_legacy_crlf(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "artifact.iso.sha256"
            digest = "a" * 64
            p.write_text_lf(path, build._checksum_record(digest, "artifact.iso"))
            self.assertTrue(
                build._checksum_record_matches(path, digest, "artifact.iso")
            )

            path.write_bytes(
                (digest + "  artifact.iso\r\n").encode("utf-8")
            )
            self.assertTrue(
                build._checksum_record_matches(path, digest, "artifact.iso")
            )

            path.write_text(
                build._checksum_record(digest, "artifact.iso") + "extra\n",
                encoding="utf-8",
            )
            self.assertFalse(
                build._checksum_record_matches(path, digest, "artifact.iso")
            )
            self.assertFalse(
                build._checksum_record_matches(path, "b" * 64, "artifact.iso")
            )
            self.assertFalse(
                build._checksum_record_matches(
                    Path(directory) / "missing.iso.sha256",
                    digest,
                    "artifact.iso",
                )
            )


class MetadataTests(unittest.TestCase):
    def test_version_line_returns_none_without_tool(self):
        self.assertIsNone(build._version_line(None, ["--version"]))

    def test_version_line_returns_first_nonempty_line(self):
        completed = SimpleNamespace(stdout="\n  tool 1.2.3  \nsecond line\n")
        with mock.patch.object(build.p, "run", return_value=completed):
            self.assertEqual(
                build._version_line(Path("tool"), ["--version"]),
                "tool 1.2.3",
            )
            build.p.run.assert_called_once()
            arguments = build.p.run.call_args.args[0]
            self.assertEqual(arguments, ["tool", "--version"])

    def test_build_metadata_contains_host_and_time(self):
        metadata = build._build_metadata()
        self.assertRegex(metadata["timestamp_utc"], r"^\d{4}-\d{2}-\d{2}T")
        self.assertTrue(metadata["host"])
        self.assertTrue(metadata["platform_system"])
        self.assertTrue(metadata["platform_machine"])
        self.assertTrue(metadata["python"])

    def test_toolchain_metadata_keys_and_values(self):
        with mock.patch.object(build.p, "find_tool", return_value=Path("rustc")), \
                mock.patch.object(build.p, "find_qemu", return_value=Path("qemu")), \
                mock.patch.object(
                    build,
                    "_version_line",
                    side_effect=lambda tool, args: str(tool) + " " + args[0],
                ):
            metadata = build._toolchain_metadata(
                Path("cargo"), Path("rustup"), Path("xorriso")
            )
        self.assertEqual(
            metadata,
            {
                "cargo": "cargo --version",
                "rustc": "rustc -V",
                "rustup": "rustup -V",
                "xorriso": "xorriso --version",
                "qemu": "qemu --version",
                "python": metadata["python"],
            },
        )
        self.assertTrue(metadata["python"])


class ProductionMetadataTests(unittest.TestCase):
    def test_artifact_directories_and_metadata_paths_match_layout(self):
        self.assertEqual(p.BUILD, p.ROOT / "build")
        self.assertEqual(p.PRODUCTION, p.BUILD / "production")
        self.assertEqual(p.TESTING, p.BUILD / "testing")
        self.assertEqual(p.KNOWN_GOOD_DIR, p.BUILD / "known good ISO")
        self.assertIs(p.CANDIDATE, p.TESTING)
        self.assertEqual(
            p.CANDIDATE_ISO, p.TESTING / "nova-os-uefi-candidate.iso"
        )
        self.assertEqual(
            p.CANDIDATE_MANIFEST, p.TESTING / "nova-os-uefi-candidate.json"
        )
        self.assertEqual(
            p.CHECKSUM_FILE,
            p.TESTING / "nova-os-uefi-candidate.iso.sha256",
        )
        self.assertEqual(
            p.VALIDATION_REPORT,
            p.TESTING / "nova-os-uefi-candidate.validation.json",
        )
        self.assertEqual(
            p.PREVIOUS_ISO, p.TESTING / "nova-os-uefi-previous.iso"
        )
        self.assertEqual(
            p.PREVIOUS_MANIFEST, p.TESTING / "nova-os-uefi-previous.json"
        )
        self.assertEqual(
            p.PREVIOUS_CHECKSUM_FILE,
            p.TESTING / "nova-os-uefi-previous.iso.sha256",
        )
        self.assertEqual(
            p.PREVIOUS_VALIDATION_REPORT,
            p.TESTING / "nova-os-uefi-previous.validation.json",
        )
        self.assertEqual(
            p.KNOWN_GOOD_ISO,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-working.iso",
        )
        self.assertEqual(
            p.KNOWN_GOOD_PREVIOUS_ISO,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-previous.iso",
        )
        self.assertEqual(
            p.KNOWN_GOOD_MANIFEST,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-working.json",
        )
        self.assertEqual(
            p.KNOWN_GOOD_PREVIOUS_MANIFEST,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-previous.json",
        )
        self.assertEqual(
            p.KNOWN_GOOD_CHECKSUM_FILE,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-working.iso.sha256",
        )
        self.assertEqual(
            p.KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE,
            p.KNOWN_GOOD_DIR / "nova-os-uefi-previous.iso.sha256",
        )

    def test_production_has_one_nova_os_entry(self):
        self.assertEqual(
            p.BOOT_ENTRIES,
            (
                {
                    "key": "normal",
                    "label": "NOVA OS",
                    "kernel": "nova-kernel",
                    "features": (),
                },
            ),
        )
        self.assertEqual(p.BOOT_ENTRY_INDEX, {"normal": 1})
        self.assertIs(p.BOOT_ENTRY_BY_KEY["normal"], p.BOOT_ENTRIES[0])

    def test_diagnostic_kernels_are_separate_and_not_in_production_entries(self):
        keys = [entry["key"] for entry in p.DIAGNOSTIC_ENTRIES]
        self.assertEqual(
            keys,
            ["storage_probe", "storage_write", "exception", "page_fault", "block"],
        )
        self.assertEqual(
            p.DIAGNOSTIC_ENTRY_BY_KEY["storage_probe"]["features"],
            ("storage-probe-test",),
        )
        self.assertEqual(
            p.DIAGNOSTIC_ENTRY_BY_KEY["storage_write"]["features"],
            ("storage-write-test",),
        )
        self.assertNotIn(p.DIAGNOSTIC_ENTRY_BY_KEY["block"], p.BOOT_ENTRIES)
        production_kernels = {entry["kernel"] for entry in p.BOOT_ENTRIES}
        for entry in p.DIAGNOSTIC_ENTRIES:
            self.assertNotIn(entry["kernel"], production_kernels)
            self.assertNotIn(entry["label"], {p.BOOT_ENTRIES[0]["label"]})

    def test_runtime_assets_are_explicit_and_sources_exist(self):
        expected = {
            "assets/audio/startup/startup-chime.wav",
            "assets/fonts/spleen/spleen-8x16.bdf",
            "assets/fonts/spleen/LICENSE",
            "assets/fonts/spleen/AUTHORS",
        }
        self.assertEqual(set(p.ISO_RUNTIME_ASSETS), expected)
        self.assertEqual(build.ISO_RUNTIME_ASSETS, p.ISO_RUNTIME_ASSETS)
        for iso_path, source in p.ISO_RUNTIME_ASSETS.items():
            self.assertEqual(iso_path, source)
            self.assertTrue((p.ROOT / source).is_file(), source)
        for relative in expected:
            self.assertIn(relative, build.REQUIRED_FILES)

    def test_expected_iso_paths_are_single_kernel_and_runtime_assets(self):
        self.assertEqual(
            build._expected_iso_paths(),
            {
                "EFI/BOOT/BOOTX64.EFI",
                "boot/limine-uefi-cd.bin",
                "boot/limine/limine.conf",
                "boot/limine/nova-kernel",
                "assets/audio/startup/startup-chime.wav",
                "assets/fonts/spleen/spleen-8x16.bdf",
                "assets/fonts/spleen/LICENSE",
                "assets/fonts/spleen/AUTHORS",
                "startup.nexe",
                "system/setup.nexe",
                "system/installer.nexe",
                "system/apps/org.nova.terminal.nexe",
                "system/apps/org.nova.settings.nexe",
                "system/apps/org.nova.help.nexe",
                "system/apps/org.nova.files.nexe",
                "system/apps/org.nova.system-monitor.nexe",
                "system/apps/org.nova.package-manager.nexe",
                "system/packages/org.nova.terminal.npkg",
                "system/packages/org.nova.settings.npkg",
                "system/packages/org.nova.help.npkg",
                "system/packages/org.nova.files.npkg",
                "system/packages/org.nova.system-monitor.npkg",
                "system/packages/org.nova.package-manager.npkg",
            },
        )
        self.assertEqual(
            {path for path in build._expected_iso_paths() if path.endswith(".nexe")},
            set(build.ISO_NEXE_ARTIFACTS),
        )
        self.assertEqual(
            build.REQUIRED_BOOT_TESTS,
            (
                "normal",
                "storage_probe",
                "storage_write",
                "exception",
                "page_fault",
                "block",
                "driver",
                "dma",
            ),
        )

    def test_external_tempdir_creates_directory_outside_repository(self):
        directory = p.external_tempdir("nova-test-build-")
        try:
            self.assertTrue(directory.is_dir())
            with self.assertRaises(ValueError):
                directory.resolve().relative_to(p.ROOT.resolve())
        finally:
            shutil.rmtree(directory, ignore_errors=True)


class LimineConfigTests(unittest.TestCase):
    def test_production_limine_config_is_single_nova_os_entry(self):
        config = p.LIMINE_CONF.read_text(encoding="utf-8")
        entry = p.BOOT_ENTRIES[0]
        build._validate_single_entry_config(config, entry, forbid_diagnostics=True)
        self.assertEqual(build._limine_menu_entries(config), ["/NOVA OS"])
        self.assertIn("timeout: 0", config)
        self.assertIn("default_entry: 1", config)
        self.assertIn("path: boot():/boot/limine/nova-kernel", config)
        for diagnostic in p.DIAGNOSTIC_ENTRIES:
            self.assertNotIn(diagnostic["label"], config)
            self.assertNotIn(diagnostic["kernel"], config)

    def test_config_validation_rejects_extra_entries_and_diagnostic_references(self):
        config = p.LIMINE_CONF.read_text(encoding="utf-8")
        entry = p.BOOT_ENTRIES[0]

        with self.assertRaises(p.ToolError):
            build._validate_single_entry_config(
                config
                + "\n/NOVA OS - CPU Exception Test\n"
                + "    protocol: limine\n"
                + "    path: boot():/boot/limine/nova-kernel-exception\n",
                entry,
                forbid_diagnostics=True,
            )

        with self.assertRaises(p.ToolError):
            build._validate_single_entry_config(
                config + "\n# nova-kernel-block\n",
                entry,
                forbid_diagnostics=True,
            )

        with self.assertRaises(p.ToolError):
            build._validate_single_entry_config(
                config.replace("timeout: 0", "timeout: 15"),
                entry,
                forbid_diagnostics=True,
            )

    def test_config_validation_requires_deterministic_paging_and_hhdm(self):
        config = p.LIMINE_CONF.read_text(encoding="utf-8")
        entry = p.BOOT_ENTRIES[0]
        for required in ("paging_mode: 4level", "kaslr: no", "randomise_hhdm_base: no"):
            with self.subTest(setting=required):
                self.assertIn(required, config)
                broken = config.replace(required, required.split(":")[0] + ": yes")
                with self.assertRaises(p.ToolError):
                    build._validate_single_entry_config(
                        broken, entry, forbid_diagnostics=True
                    )

        moved = config.replace("paging_mode: 4level\n", "").replace(
            "/NOVA OS\n", "paging_mode: 4level\n/NOVA OS\n"
        )
        with self.assertRaises(p.ToolError):
            build._validate_single_entry_config(moved, entry, forbid_diagnostics=True)

    def test_diagnostic_limine_configs_have_one_entry(self):
        for entry in p.DIAGNOSTIC_ENTRIES:
            with self.subTest(entry=entry["key"]):
                config = build._diagnostic_limine_config(entry)
                build._validate_single_entry_config(config, entry)
                self.assertEqual(
                    build._limine_menu_entries(config),
                    ["/" + entry["label"]],
                )
                self.assertIn("timeout: 0", config)
                self.assertIn(
                    "path: boot():/boot/limine/" + entry["kernel"],
                    config,
                )


class ManifestTests(unittest.TestCase):
    def _manifest(self):
        return _sample_manifest()

    def test_valid_manifest_passes(self):
        manifest = self._manifest()
        build._validate_candidate_manifest(manifest, "a" * 64, 123456)
        previous = _sample_manifest(p.PREVIOUS_ISO.name)
        build._validate_candidate_manifest(
            previous, "a" * 64, 123456, iso_name=p.PREVIOUS_ISO.name
        )
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(
                manifest, "a" * 64, 123456, iso_name=p.PREVIOUS_ISO.name
            )
    def test_legacy_manifest_without_optional_metadata_passes(self):
        manifest = self._manifest()
        for field in (
            "build",
            "toolchain",
            "source_revision_start",
            "source_revision_end",
        ):
            manifest.pop(field)
        build._validate_candidate_manifest(manifest, "a" * 64, 123456)

    def test_invalid_manifest_fields_are_rejected(self):
        cases = (
            ("kind", "other-iso"),
            ("kind", "consolidated-test-iso"),
            ("iso", "other.iso"),
            ("sha256", "b" * 64),
            ("size", 999),
            ("size", True),
            ("entries", []),
        )
        for field, value in cases:
            with self.subTest(field=field, value=value):
                manifest = self._manifest()
                manifest[field] = value
                with self.assertRaises(p.ToolError):
                    build._validate_candidate_manifest(
                        manifest, "a" * 64, 123456
                    )

    def test_invalid_kernel_entry_is_rejected(self):
        manifest = self._manifest()
        manifest["entries"][0]["key"] = "unexpected"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"][0]["sha256"] = "short"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"][0]["size"] = 0
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"][0]["features"] = ["exception-test"]
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"].append(dict(manifest["entries"][0]))
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

    def test_invalid_runtime_assets_are_rejected(self):
        manifest = self._manifest()
        manifest.pop("runtime_assets")
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["runtime_assets"][0]["path"] = "assets/badges/generated/languages.svg"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["runtime_assets"][0]["source"] = "assets/fonts/spleen/README.md"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["runtime_assets"][0]["sha256"] = "short"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["runtime_assets"][0]["size"] = 0
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["runtime_assets"].pop()
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

    def _valid_nexe_artifacts(self):
        artifacts = []
        for path in sorted(build._expected_iso_paths()):
            if path in build.ISO_NEXE_ARTIFACTS:
                artifacts.append(
                    {
                        "path": path,
                        "kind": "nexe",
                        "id": build.ISO_NEXE_ARTIFACTS[path]["id"],
                        "version": build.NEXE_VERSION,
                        "payload_source": build.ISO_NEXE_ARTIFACTS[path]["payload"],
                        "payload_sha256": "d" * 64,
                        "sha256": "e" * 64,
                        "size": 100,
                        "key_id": 1894866988,
                        "signed": True,
                    }
                )
            elif path in build.ISO_PACKAGE_FILES:
                package_id = path.rsplit("/", 1)[-1].removesuffix(".npkg")
                artifacts.append(
                    {
                        "path": path,
                        "kind": "npkg",
                        "id": package_id,
                        "version": build.NEXE_VERSION,
                        "app_nexe_path": "system/apps/" + package_id + ".nexe",
                        "app_nexe_sha256": "e" * 64,
                        "sha256": "f" * 64,
                        "size": 100,
                        "key_id": 1894866988,
                        "signed": True,
                    }
                )
        return artifacts

    def test_signed_artifact_manifest_records(self):
        manifest = self._manifest()
        manifest["nexe_artifacts"] = self._valid_nexe_artifacts()
        build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["nexe_artifacts"] = self._valid_nexe_artifacts()
        manifest["nexe_artifacts"][0]["signed"] = False
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["nexe_artifacts"] = self._valid_nexe_artifacts()
        manifest["nexe_artifacts"][0]["key_id"] = 0
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["nexe_artifacts"] = self._valid_nexe_artifacts()[1:]
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["nexe_artifacts"] = self._valid_nexe_artifacts()
        package = next(
            item for item in manifest["nexe_artifacts"] if item["kind"] == "npkg"
        )
        package["app_nexe_sha256"] = "0" * 64
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

    def test_signing_key_must_stay_outside_repository(self):
        with mock.patch.object(build.os, "environ", {"NOVA_DEV_SIGNING_KEY": str(p.ROOT / "Cargo.toml")}):
            with self.assertRaises(p.ToolError):
                build._dev_signing_key()

    def test_source_revision_mismatch_is_rejected(self):
        manifest = self._manifest()
        manifest["source_revision_start"]["dirty"] = True
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["source_revision_end"]["commit"] = "d" * 40
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        del manifest["source_revision_end"]
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)


class IsoStagingTests(unittest.TestCase):
    def _write_files(self, root, paths):
        for relative in paths:
            target = root / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(b"fixture")

    def test_exact_production_staging_passes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write_files(root, build._expected_iso_paths())
            with _quiet_stdout(self):
                build._validate_iso_staging(root)

    def test_stage_static_copies_only_allowlisted_runtime_assets(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory) / "iso-root"
            with _quiet_stdout(self):
                build._stage_static(root)
            (root / "boot" / "limine" / "nova-kernel").write_bytes(b"kernel")
            for relative in sorted(build.ISO_NEXE_FILES | build.ISO_PACKAGE_FILES):
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"signed-fixture")
            with _quiet_stdout(self):
                build._validate_iso_staging(root)

            for iso_path, source in p.ISO_RUNTIME_ASSETS.items():
                self.assertEqual(
                    (root / iso_path).read_bytes(),
                    (p.ROOT / source).read_bytes(),
                )
            self.assertFalse(
                (root / "assets" / "fonts" / "spleen" / "README.md").exists()
            )
            self.assertFalse((root / "assets" / "badges").exists())

    def test_unapproved_files_are_rejected(self):
        unapproved = (
            "assets/badges/generated/languages.svg",
            "assets/fonts/spleen/README.md",
            "assets/branding/nova-mark.png",
            "documentation/boot/BOOT-PLAN.md",
            "README.md",
        )
        for relative in unapproved:
            with self.subTest(path=relative):
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    self._write_files(
                        root, build._expected_iso_paths() | {relative}
                    )
                    with _quiet_stdout(self):
                        with self.assertRaises(p.ToolError) as raised:
                            build._validate_iso_staging(root)
                    self.assertIn(relative, str(raised.exception))

    def test_missing_required_file_and_extra_directory_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = build._expected_iso_paths()
            self._write_files(root, paths)
            (root / "assets" / "fonts" / "spleen" / "AUTHORS").unlink()
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError) as raised:
                    build._validate_iso_staging(root)
            self.assertIn("AUTHORS", str(raised.exception))

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write_files(root, build._expected_iso_paths())
            (root / "assets" / "empty-extra").mkdir(parents=True)
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError) as raised:
                    build._validate_iso_staging(root)
            self.assertIn("assets/empty-extra", str(raised.exception))

    def test_iso_file_allowlist_is_exact(self):
        expected = build._expected_iso_paths()
        with mock.patch.object(
            build,
            "_iso_files",
            return_value=set(expected) | build.ISO_GENERATED_FILES,
        ):
            with _quiet_stdout(self):
                build._validate_iso_files(Path("xorriso"), Path("candidate.iso"))

        with mock.patch.object(
            build,
            "_iso_files",
            return_value=set(expected)
            | build.ISO_GENERATED_FILES
            | {"assets/fonts/spleen/README.md"},
        ):
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError):
                    build._validate_iso_files(
                        Path("xorriso"), Path("candidate.iso")
                    )

    def test_diagnostic_staging_uses_its_own_exact_allowlist(self):
        entry = p.DIAGNOSTIC_ENTRY_BY_KEY["exception"]
        allowed = build._diagnostic_expected_paths(entry)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            self._write_files(root, allowed)
            with _quiet_stdout(self):
                build._validate_iso_staging(root, allowed)
            (root / "assets" / "audio" / "startup").mkdir(parents=True)
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError):
                    build._validate_iso_staging(root, allowed)


class HybridIsoTests(unittest.TestCase):
    def test_hybrid_gpt_and_esp_validation_accepts_complete_report(self):
        report = SimpleNamespace(
            returncode=0,
            stdout=(
                "System area summary: MBR protective-msdos-label cyl-align-off GPT\n"
                "MBR partition      :   1   0x00  0xee            1        6943\n"
                "GPT partname local :   2  EFI boot partition\n"
                "GPT partition path :   2  /boot/limine-uefi-cd.bin\n"
            ),
        )
        with mock.patch.object(build.p, "run", return_value=report) as run:
            with _quiet_stdout(self):
                build._validate_hybrid_uefi(Path("xorriso"), Path("candidate.iso"))
        self.assertIn("-report_system_area", run.call_args.args[0])

    def test_hybrid_validation_rejects_a_non_hybrid_report(self):
        report = SimpleNamespace(returncode=0, stdout="El Torito catalog  : 10  1\n")
        with mock.patch.object(build.p, "run", return_value=report):
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError):
                    build._validate_hybrid_uefi(Path("xorriso"), Path("candidate.iso"))

    def test_hybrid_validation_rejects_a_missing_efi_partition(self):
        report = SimpleNamespace(
            returncode=0,
            stdout="System area summary: MBR protective-msdos-label GPT\n",
        )
        with mock.patch.object(build.p, "run", return_value=report):
            with _quiet_stdout(self):
                with self.assertRaises(p.ToolError):
                    build._validate_hybrid_uefi(Path("xorriso"), Path("candidate.iso"))


class DiagnosticIsoTests(unittest.TestCase):
    def test_unknown_entry_and_output_inside_repository_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            outside = Path(directory) / "diagnostic"
            with self.assertRaises(p.ToolError):
                build.build_diagnostic_iso("missing", outside)
            self.assertFalse(outside.exists())

        inside = p.TESTING / "diagnostic-never-created"
        self.assertFalse(inside.exists())
        with self.assertRaises(p.ToolError):
            build.build_diagnostic_iso("exception", inside)
        self.assertFalse(inside.exists())

    def test_each_diagnostic_build_is_isolated_single_entry_and_outside_repo(self):
        markers = {
            "storage_probe": b"[TEST] Storage probe test build.",
            "storage_write": b"[TEST] Storage write test build.",
            "exception": b"[TEST] Controlled CPU exception test build.",
            "page_fault": b"[TEST] Controlled page-fault test build.",
            "block": (
                b"[ATA] Primary master probe started.\n"
                b"[STORAGE] Generic read-only block reader active: \n"
                b"[GPT] Protective MBR valid.\n"
                b"[PARTITION] Bounded partition view active.\n"
                b"[FAT] Read-only FAT validation complete.\n"
            ),
        }
        for entry_key, marker in markers.items():
            with self.subTest(entry=entry_key):
                entry = p.DIAGNOSTIC_ENTRY_BY_KEY[entry_key]
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    output_root = root / "diagnostic-output"
                    iso_path = output_root / (
                        "nova-diagnostic-" + entry_key + ".iso"
                    )
                    kernel = root / "fake-kernel"
                    kernel.write_bytes(b"fake-elf\n" + marker)

                    calls = []

                    def fake_run(arguments, **kwargs):
                        calls.append([str(item) for item in arguments])
                        if "-o" in arguments:
                            iso_path.write_bytes(b"iso-fixture")
                        return SimpleNamespace(returncode=0, stdout="")

                    with mock.patch.object(
                        build.p, "find_tool", return_value=Path("cargo")
                    ), mock.patch.object(
                        build.p, "find_xorriso", return_value=Path("xorriso")
                    ), mock.patch.object(
                        build.p, "run", side_effect=fake_run
                    ), mock.patch.object(
                        build, "_kernel_binary", return_value=kernel
                    ) as kernel_binary, mock.patch.object(
                        build, "_validate_diagnostic_iso"
                    ) as validate_iso, _quiet_stdout(self):
                        iso = build.build_diagnostic_iso(entry_key, output_root)

                    staging = output_root / "diagnostic-iso-root"
                    self.assertEqual(iso, iso_path.resolve())
                    self.assertTrue(iso_path.is_file())
                    self.assertFalse(iso_path.resolve().is_relative_to(
                        p.ROOT.resolve()
                    ))
                    kernel_binary.assert_called_once()
                    validate_iso.assert_called_once_with(
                        Path("xorriso"), iso_path.resolve(), entry
                    )

                    cargo_call = calls[0]
                    self.assertEqual(
                        cargo_call[:7],
                        [
                            "cargo",
                            "build",
                            "-p",
                            "nova-kernel",
                            "--target",
                            p.KERNEL_TARGET,
                            "--features",
                        ],
                    )
                    self.assertEqual(cargo_call[7:], list(entry["features"]))
                    self.assertTrue(any("-as" in call and "mkisofs" in call for call in calls))
                    mkisofs = next(
                        call for call in calls if "-as" in call and "mkisofs" in call
                    )
                    for option in (
                        "--efi-boot-part",
                        "--efi-boot-image",
                        "--protective-msdos-label",
                    ):
                        self.assertIn(option, mkisofs)

                    config = (
                        staging / "boot" / "limine" / "limine.conf"
                    ).read_text(encoding="utf-8")
                    build._validate_single_entry_config(config, entry)
                    self.assertEqual(
                        build._limine_menu_entries(config),
                        ["/" + entry["label"]],
                    )
                    self.assertEqual(
                        (staging / "boot" / "limine" / entry["kernel"]).read_bytes(),
                        kernel.read_bytes(),
                    )
                    files = {
                        path.relative_to(staging).as_posix()
                        for path in staging.rglob("*")
                        if path.is_file()
                    }
                    self.assertEqual(files, build._diagnostic_expected_paths(entry))
                    self.assertFalse(
                        (staging / "assets").exists(),
                        "diagnostic fixture must not stage production runtime assets",
                    )


class CandidateManifestTests(unittest.TestCase):
    def test_size_and_runtime_assets_come_from_new_image_and_sources(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = SimpleNamespace(
                iso=root / "candidate.iso",
                building=root / "candidate.building.iso",
            )
            output.iso.write_bytes(b"old")
            output.building.write_bytes(b"new-image-bytes")
            kernels = {
                entry["key"]: {
                    "key": entry["key"],
                    "label": entry["label"],
                    "kernel": entry["kernel"],
                    "features": list(entry["features"]),
                    "sha256": "1" * 64,
                    "size": 1000,
                }
                for entry in p.BOOT_ENTRIES
            }
            with mock.patch.object(
                build, "_build_metadata", return_value={"host": "test"}
            ), mock.patch.object(
                build, "_toolchain_metadata", return_value={"rustc": "test"}
            ):
                manifest = build._candidate_manifest(
                    output,
                    "a" * 64,
                    ("c" * 40, False),
                    ("c" * 40, False),
                    kernels,
                    Path("cargo"),
                    Path("rustup"),
                    Path("xorriso"),
                )
            self.assertEqual(manifest["size"], len(b"new-image-bytes"))
            self.assertEqual(manifest["iso"], "candidate.iso")
            self.assertEqual(manifest["kind"], "production-iso")
            self.assertEqual(
                manifest["entries"],
                [kernels[entry["key"]] for entry in p.BOOT_ENTRIES],
            )
            self.assertEqual(len(manifest["entries"]), 1)
            self.assertEqual(manifest["entries"][0]["label"], "NOVA OS")
            self.assertEqual(
                manifest["runtime_assets"],
                build._runtime_asset_records(),
            )
            for asset in manifest["runtime_assets"]:
                self.assertEqual(
                    asset["sha256"],
                    p.sha256_file(p.ROOT / asset["source"]),
                )
            manifest["iso"] = p.CANDIDATE_ISO.name
            build._validate_candidate_manifest(
                manifest, "a" * 64, len(b"new-image-bytes")
            )


class TestingRotationTests(unittest.TestCase):
    def _prepare(self, directory):
        root = Path(directory) / "testing"
        root.mkdir()
        iso = root / "nova-os-uefi-candidate.iso"
        iso.write_bytes(b"old-testing-iso")
        digest = p.sha256_file(iso)
        size = iso.stat().st_size
        manifest = _sample_manifest()
        manifest["sha256"] = digest
        manifest["size"] = size
        checksum = root / "nova-os-uefi-candidate.iso.sha256"
        p.write_text_lf(checksum, build._checksum_record(digest, iso.name))
        manifest_path = root / "nova-os-uefi-candidate.json"
        build._write_json_file(manifest_path, manifest)
        validation = root / "nova-os-uefi-candidate.validation.json"
        build._write_json_file(
            validation,
            {
                "iso": str(iso.resolve()),
                "required_entries": ["normal"],
                "sha256": digest,
                "size": size,
                "source_commit": "c" * 40,
                "source_dirty": False,
                "tests": {"normal": "passed"},
            },
        )
        output = SimpleNamespace(
            iso=iso,
            previous=root / "nova-os-uefi-previous.iso",
            checksum=checksum,
            manifest=manifest_path,
            validation=validation,
            previous_checksum=root / "nova-os-uefi-previous.iso.sha256",
            previous_manifest=root / "nova-os-uefi-previous.json",
            previous_validation=root / "nova-os-uefi-previous.validation.json",
        )
        return output, digest, size

    def test_rotation_preserves_previous_iso_checksum_manifest_and_evidence(self):
        with tempfile.TemporaryDirectory() as directory:
            output, digest, size = self._prepare(directory)
            build._rotate_previous_testing(output, digest, size)

            self.assertEqual(output.previous.read_bytes(), b"old-testing-iso")
            self.assertTrue(
                build._checksum_record_matches(
                    output.previous_checksum, digest, output.previous.name
                )
            )
            previous = json.loads(
                output.previous_manifest.read_text(encoding="utf-8")
            )
            self.assertEqual(previous["iso"], output.previous.name)
            self.assertEqual(previous["sha256"], digest)
            self.assertEqual(previous["size"], size)
            self.assertEqual(previous["source_commit"], "c" * 40)
            build._validate_candidate_manifest(
                previous, digest, size, iso_name=output.previous.name
            )
            evidence = json.loads(
                output.previous_validation.read_text(encoding="utf-8")
            )
            self.assertEqual(evidence["iso"], str(output.previous.resolve()))
            self.assertEqual(evidence["sha256"], digest)
            self.assertEqual(evidence["size"], size)
            self.assertFalse(
                (output.previous_manifest.parent / (output.previous_manifest.name + ".building")).exists()
            )

    def test_rotation_rejects_broken_current_metadata_before_copy(self):
        with tempfile.TemporaryDirectory() as directory:
            output, digest, size = self._prepare(directory)
            output.manifest.unlink()
            with self.assertRaises(p.ToolError):
                build._rotate_previous_testing(output, digest, size)
            self.assertFalse(output.previous.exists())
            self.assertFalse(output.previous_manifest.exists())

    def test_rotation_removes_stale_previous_validation_without_current_record(self):
        with tempfile.TemporaryDirectory() as directory:
            output, digest, size = self._prepare(directory)
            output.validation.unlink()
            output.previous_validation.write_text("stale\n", encoding="utf-8")
            build._rotate_previous_testing(output, digest, size)
            self.assertFalse(output.previous_validation.exists())


class KnownGoodManifestTests(unittest.TestCase):
    def _write_iso(self, directory):
        iso = Path(directory) / "nova-os-uefi-working.iso"
        iso.write_bytes(b"known-good-bytes")
        return iso, p.sha256_file(iso), iso.stat().st_size

    def test_known_good_manifest_round_trip_writes_checksum_and_manifest(self):
        with tempfile.TemporaryDirectory() as directory:
            iso, digest, size = self._write_iso(directory)
            manifest = build._known_good_manifest(
                iso.name,
                "current",
                digest,
                size,
                "Retained pre-existing known-good ISO; original manifest unavailable.",
            )
            build._validate_known_good_manifest(
                manifest, iso.name, digest, size, role="current"
            )
            build._write_known_good_metadata(iso, manifest, digest)
            checksum_path, manifest_path = build._known_good_metadata_paths(iso)
            self.assertEqual(checksum_path, Path(directory) / (iso.name + ".sha256"))
            self.assertEqual(manifest_path, Path(directory) / "nova-os-uefi-working.json")
            self.assertTrue(
                build._checksum_record_matches(checksum_path, digest, iso.name)
            )
            loaded = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(loaded, manifest)
            self.assertNotIn(b"\r\n", manifest_path.read_bytes())
            self.assertFalse(
                (Path(directory) / (manifest_path.name + ".building")).exists()
            )

    def test_known_good_manifest_accepts_missing_source_provenance(self):
        with tempfile.TemporaryDirectory() as directory:
            iso, digest, size = self._write_iso(directory)
            manifest = build._known_good_manifest(
                iso.name,
                "previous",
                digest,
                size,
                "Migrated legacy backup; source provenance is not available.",
            )
            self.assertIsNone(manifest["source_commit"])
            self.assertIsNone(manifest["source_dirty"])
            build._validate_known_good_manifest(
                manifest, iso.name, digest, size, role="previous"
            )

    def test_known_good_manifest_rejects_invalid_fields(self):
        with tempfile.TemporaryDirectory() as directory:
            iso, digest, size = self._write_iso(directory)
            base = build._known_good_manifest(
                iso.name,
                "current",
                digest,
                size,
                "Retained known-good ISO.",
                source_commit="c" * 40,
                source_dirty=False,
            )
            cases = (
                ("kind", "production-iso"),
                ("iso", "nova-os-uefi-previous.iso"),
                ("sha256", "b" * 64),
                ("size", size + 1),
                ("size", True),
                ("role", "extra"),
                ("source_commit", "short"),
                ("source_dirty", "no"),
                ("provenance", "   "),
            )
            for field, value in cases:
                with self.subTest(field=field, value=value):
                    manifest = dict(base)
                    manifest[field] = value
                    with self.assertRaises(p.ToolError):
                        build._validate_known_good_manifest(
                            manifest, iso.name, digest, size
                        )
            with self.assertRaises(p.ToolError):
                build._validate_known_good_manifest(
                    base, iso.name, digest, size, role="previous"
                )


class KnownGoodPromotionTests(unittest.TestCase):
    def test_promotion_writes_current_and_previous_known_good_manifests(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            testing = root / "build" / "testing"
            known_good = root / "build" / "known good ISO"
            testing.mkdir(parents=True)
            known_good.mkdir(parents=True)
            candidate = testing / "nova-os-uefi-candidate.iso"
            candidate.write_bytes(b"new-candidate-iso")
            candidate_hash = p.sha256_file(candidate)
            candidate_size = candidate.stat().st_size
            manifest = _sample_manifest()
            manifest["sha256"] = candidate_hash
            manifest["size"] = candidate_size
            manifest_path = testing / "nova-os-uefi-candidate.json"
            build._write_json_file(manifest_path, manifest)
            checksum_path = testing / "nova-os-uefi-candidate.iso.sha256"
            p.write_text_lf(
                checksum_path,
                build._checksum_record(candidate_hash, candidate.name),
            )
            validation = testing / "nova-os-uefi-candidate.validation.json"
            build._write_json_file(
                validation,
                {
                    "iso": str(candidate.resolve()),
                    "required_entries": list(build.REQUIRED_BOOT_TESTS),
                    "sha256": candidate_hash,
                    "size": candidate_size,
                    "source_commit": "c" * 40,
                    "source_dirty": False,
                    "tests": {
                        name: "passed" for name in build.REQUIRED_BOOT_TESTS
                    },
                },
            )

            working = known_good / "nova-os-uefi-working.iso"
            working.write_bytes(b"old-known-good-iso")
            old_hash = p.sha256_file(working)
            old_size = working.stat().st_size
            working_checksum = known_good / "nova-os-uefi-working.iso.sha256"
            p.write_text_lf(
                working_checksum,
                build._checksum_record(old_hash, working.name),
            )
            old_manifest = build._known_good_manifest(
                working.name,
                "current",
                old_hash,
                old_size,
                "Retained known-good manifest.",
                source_commit="d" * 40,
                source_dirty=False,
            )
            working_manifest = known_good / "nova-os-uefi-working.json"
            build._write_json_file(working_manifest, old_manifest)

            values = {
                "ROOT": root,
                "BUILD": root / "build",
                "TESTING": testing,
                "CANDIDATE_ISO": candidate,
                "CANDIDATE_MANIFEST": manifest_path,
                "CHECKSUM_FILE": checksum_path,
                "VALIDATION_REPORT": validation,
                "KNOWN_GOOD_DIR": known_good,
                "KNOWN_GOOD_ISO": working,
                "KNOWN_GOOD_PREVIOUS_ISO": known_good
                / "nova-os-uefi-previous.iso",
                "KNOWN_GOOD_CHECKSUM_FILE": working_checksum,
                "KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE": known_good
                / "nova-os-uefi-previous.iso.sha256",
                "KNOWN_GOOD_MANIFEST": working_manifest,
                "KNOWN_GOOD_PREVIOUS_MANIFEST": known_good
                / "nova-os-uefi-previous.json",
                "KNOWN_GOOD_BUILDING_ISO": testing
                / "nova-os-uefi-known-good-building.iso",
                "KNOWN_GOOD_BUILDING_CHECKSUM": testing
                / "nova-os-uefi-known-good-building.iso.sha256",
                "KNOWN_GOOD_BUILDING_MANIFEST": testing
                / "nova-os-uefi-known-good-building.json",
            }
            with mock.patch.multiple(p, **values), mock.patch.object(
                build.p, "source_revision", return_value=("c" * 40, False)
            ), mock.patch.object(
                build.p, "find_xorriso", return_value=Path("xorriso")
            ), mock.patch.object(build, "validate_iso"), contextlib.redirect_stdout(
                io.StringIO()
            ):
                code = build._promote_known_good()

            self.assertEqual(code, 0)
            self.assertEqual(working.read_bytes(), b"new-candidate-iso")
            self.assertTrue(
                build._checksum_record_matches(
                    working_checksum, candidate_hash, working.name
                )
            )
            current_manifest = json.loads(
                working_manifest.read_text(encoding="utf-8")
            )
            build._validate_known_good_manifest(
                current_manifest,
                working.name,
                candidate_hash,
                candidate_size,
                role="current",
            )
            self.assertEqual(current_manifest["source_commit"], "c" * 40)
            self.assertEqual(
                current_manifest["promoted_from"],
                "build/testing/nova-os-uefi-candidate.iso",
            )

            previous = values["KNOWN_GOOD_PREVIOUS_ISO"]
            self.assertEqual(previous.read_bytes(), b"old-known-good-iso")
            self.assertTrue(
                build._checksum_record_matches(
                    values["KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE"],
                    old_hash,
                    previous.name,
                )
            )
            previous_manifest = json.loads(
                values["KNOWN_GOOD_PREVIOUS_MANIFEST"].read_text(
                    encoding="utf-8"
                )
            )
            build._validate_known_good_manifest(
                previous_manifest,
                previous.name,
                old_hash,
                old_size,
                role="previous",
            )
            self.assertEqual(previous_manifest["source_commit"], "d" * 40)
            for key in (
                "KNOWN_GOOD_BUILDING_ISO",
                "KNOWN_GOOD_BUILDING_CHECKSUM",
                "KNOWN_GOOD_BUILDING_MANIFEST",
            ):
                self.assertFalse(Path(values[key]).exists(), key)


class OutputTests(unittest.TestCase):
    def test_building_metadata_paths_are_siblings(self):
        output = build._Output()
        self.assertEqual(output.root, p.TESTING)
        self.assertEqual(output.iso, p.CANDIDATE_ISO)
        self.assertEqual(output.manifest, p.CANDIDATE_MANIFEST)
        self.assertEqual(output.previous_manifest, p.PREVIOUS_MANIFEST)
        self.assertEqual(output.previous_checksum, p.PREVIOUS_CHECKSUM_FILE)
        self.assertEqual(
            output.previous_validation, p.PREVIOUS_VALIDATION_REPORT
        )
        self.assertEqual(
            output.building_checksum,
            output.checksum.with_name(output.checksum.name + ".building"),
        )
        self.assertEqual(
            output.building_manifest,
            output.manifest.with_name(output.manifest.name + ".building"),
        )
        self.assertEqual(output.label, "production single-entry ISO")


if __name__ == "__main__":
    unittest.main()
