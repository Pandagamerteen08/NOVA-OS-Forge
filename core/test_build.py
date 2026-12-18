"""Focused tests for build metadata, packaging boundaries and manifest validation."""

from __future__ import annotations

import contextlib
import io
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
        self.assertEqual(keys, ["storage_probe", "exception", "page_fault", "block"])
        self.assertEqual(
            p.DIAGNOSTIC_ENTRY_BY_KEY["storage_probe"]["features"],
            ("storage-probe-test",),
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
            },
        )
        self.assertEqual(
            build.REQUIRED_BOOT_TESTS,
            (
                "normal",
                "storage_probe",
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
            "iso": p.CANDIDATE_ISO.name,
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

    def test_valid_manifest_passes(self):
        manifest = self._manifest()
        build._validate_candidate_manifest(manifest, "a" * 64, 123456)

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


class DiagnosticIsoTests(unittest.TestCase):
    def test_unknown_entry_and_output_inside_repository_are_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            outside = Path(directory) / "diagnostic"
            with self.assertRaises(p.ToolError):
                build.build_diagnostic_iso("missing", outside)
            self.assertFalse(outside.exists())

        inside = p.ROOT / "build" / "candidate" / "diagnostic-never-created"
        self.assertFalse(inside.exists())
        with self.assertRaises(p.ToolError):
            build.build_diagnostic_iso("exception", inside)
        self.assertFalse(inside.exists())

    def test_each_diagnostic_build_is_isolated_single_entry_and_outside_repo(self):
        markers = {
            "storage_probe": b"[TEST] Storage probe test build.",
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


class OutputTests(unittest.TestCase):
    def test_building_metadata_paths_are_siblings(self):
        output = build._Output()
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
