"""Remove disposable build staging and generated output. Never removes build/."""

from __future__ import annotations

import argparse
import shutil

import project as p

PRESERVED = [
    p.LEGACY_ISO,
    p.OVMF_VARS,
    p.KNOWN_GOOD_ISO,
    p.KNOWN_GOOD_PREVIOUS_ISO,
    p.KNOWN_GOOD_CHECKSUM_FILE,
    p.KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE,
    p.KNOWN_GOOD_MANIFEST,
    p.KNOWN_GOOD_PREVIOUS_MANIFEST,
    p.CANDIDATE_ISO,
    p.CANDIDATE_MANIFEST,
    p.CHECKSUM_FILE,
    p.PREVIOUS_ISO,
    p.PREVIOUS_MANIFEST,
    p.PREVIOUS_CHECKSUM_FILE,
    p.PREVIOUS_VALIDATION_REPORT,
    p.VALIDATION_REPORT,
    p.LEGACY_VALIDATION_REPORT,
]


def _guard(path):
    resolved = path.resolve()
    root = p.ROOT.resolve()

    if resolved == root or resolved == p.BUILD:
        raise p.ToolError("Refusing to remove " + str(resolved))

    try:
        resolved.relative_to(root)
    except ValueError:
        raise p.ToolError(
            "Refusing to remove a path outside the repository: " + str(resolved)
        )


def _remove(path, label, preview):
    if not path.exists():
        return

    _guard(path)

    if preview:
        p.info("[PREVIEW] Would remove " + label)
        return

    if path.is_dir():
        shutil.rmtree(path)
    else:
        path.unlink()
    p.info("[REMOVED] " + label)


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova clean",
        description=(
            "Remove disposable build staging, generated Python bytecode caches "
            "and legacy generated logs and reports. Testing and known-good "
            "ISOs, checksums, manifests, validation evidence, boot inputs and "
            "previous backups are kept."
        ),
    )
    parser.add_argument(
        "--include-target",
        action="store_true",
        help="also remove both Cargo build directories (target/ and devtools/target/)",
    )
    parser.add_argument(
        "--include-reports",
        action="store_true",
        help=(
            "deprecated compatibility option; legacy generated reports and "
            "logs are now removed by default"
        ),
    )
    parser.add_argument(
        "--preview",
        action="store_true",
        help="show what would be removed and remove nothing",
    )
    args = parser.parse_args(argv)

    p.info("")
    p.info("NOVA OS safe clean")
    p.info("Host: " + p.host_description())

    if args.preview:
        p.info("Preview mode: no file is removed.")

    p.section("Disposable build staging")
    _remove(p.ISO_ROOT, "build/testing/iso-root", args.preview)
    _remove(p.BUILD / "nova-iso-root", "build/nova-iso-root", args.preview)

    if p.TESTING.is_dir():
        temporary = set()
        for pattern in (
            "*-building.iso",
            "*-building.iso.sha256",
            "*-building.json",
            "*.building",
            "*.restore",
        ):
            temporary.update(p.TESTING.glob(pattern))
        for leftover in sorted(temporary):
            _remove(
                leftover,
                leftover.relative_to(p.ROOT).as_posix(),
                args.preview,
            )

    p.section("Python bytecode cache")
    python_cache = p.ROOT / "core" / "__pycache__"
    if python_cache.exists():
        _remove(python_cache, "core/__pycache__", args.preview)
    else:
        p.info("[KEPT] No Python bytecode cache was found.")

    p.section("Optional Cargo output")
    target = p.ROOT / "target"
    devtools_target = p.ROOT / "devtools" / "target"
    if args.include_target:
        _remove(target, "target", args.preview)
        _remove(devtools_target, "devtools/target", args.preview)
        if not target.exists() and not devtools_target.exists():
            p.info("[KEPT] No Cargo build directories were found.")
    else:
        p.info(
            "[KEPT] target and devtools/target "
            "(use --include-target to remove the Cargo caches)"
        )

    p.section("Legacy generated reports and logs")
    if args.include_reports:
        p.info(
            "Note: --include-reports is deprecated; legacy generated reports "
            "and logs are removed by default."
        )

    removable = []
    for directory, pattern in (
        (p.LEGACY_HISTORY, "*.txt"),
        (p.LEGACY_QEMU_REPORTS, "*.log"),
    ):
        if directory.is_dir():
            removable.extend(sorted(directory.glob(pattern)))
    for path in (p.LEGACY_LATEST_BUILD_REPORT, p.LEGACY_PROMOTION_REPORT):
        if path.exists():
            removable.append(path)

    if removable:
        for item in removable:
            _remove(item, item.relative_to(p.ROOT).as_posix(), args.preview)
    else:
        p.info("[KEPT] No legacy generated reports or logs were found.")

    if not args.preview:
        for directory in (p.LEGACY_HISTORY, p.LEGACY_QEMU_REPORTS):
            if directory.is_dir():
                try:
                    if not any(directory.iterdir()):
                        directory.rmdir()
                except OSError:
                    pass

    p.section("Preserved build outputs")
    kept = 0
    for path in PRESERVED:
        if path.is_file():
            p.info(" - " + str(path) + " (" + str(path.stat().st_size) + " bytes)")
            kept += 1

    if kept == 0:
        p.info(" - No build output is present yet.")

    p.info("")
    p.info("Cleanup completed.")
    return 0
