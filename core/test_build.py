"""Focused tests for build metadata, checksum format and manifest validation."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import build
import project as p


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
        return {
            "build": {"timestamp_utc": "2026-01-01T00:00:00Z"},
            "entries": entries,
            "iso": p.CANDIDATE_ISO.name,
            "kind": "consolidated-test-iso",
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
        manifest["entries"][1]["sha256"] = "short"
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"][2]["size"] = 0
        with self.assertRaises(p.ToolError):
            build._validate_candidate_manifest(manifest, "a" * 64, 123456)

        manifest = self._manifest()
        manifest["entries"][3]["features"] = ["block-test", "extra"]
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


class CandidateManifestTests(unittest.TestCase):
    def test_size_comes_from_new_image_before_promotion(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = SimpleNamespace(
                iso=root / "candidate.iso",
                building=root / "candidate.building.iso",
            )
            output.iso.write_bytes(b"old")
            output.building.write_bytes(b"new-image-bytes")
            kernels = {
                entry["key"]: {"key": entry["key"]}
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
            self.assertEqual(
                manifest["entries"],
                [kernels[entry["key"]] for entry in p.BOOT_ENTRIES],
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


if __name__ == "__main__":
    unittest.main()
