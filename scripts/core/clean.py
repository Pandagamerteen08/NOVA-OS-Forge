"""Remove disposable build staging. Never removes the build directory."""

from __future__ import annotations

import argparse
import shutil

import project as p

PRESERVED = [
    p.LEGACY_ISO,
    p.OVMF_VARS,
    p.KNOWN_GOOD_ISO,
    p.CANDIDATE_ISO,
    p.CANDIDATE_MANIFEST,
    p.CHECKSUM_FILE,
    p.PREVIOUS_ISO,
    p.KNOWN_GOOD_PREVIOUS_ISO,
    p.KNOWN_GOOD_CHECKSUM_FILE,
    p.LATEST_BUILD_REPORT,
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
            "Remove disposable build staging. Candidate ISOs, the known-good "
            "ISO, the OVMF variable store and the latest report are kept."
        ),
    )
    parser.add_argument(
        "--include-target",
        action="store_true",
        help="also remove the Cargo build directory (target/)",
    )
    parser.add_argument(
        "--include-reports",
        action="store_true",
        help="also remove old build and QEMU report history",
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
    _remove(p.ISO_ROOT, "build/candidate/iso-root", args.preview)
    _remove(p.BUILD / "nova-iso-root", "build/nova-iso-root", args.preview)

    if p.CANDIDATE.is_dir():
        for leftover in sorted(p.CANDIDATE.glob("*-building.iso")):
            _remove(leftover, "build/candidate/" + leftover.name, args.preview)

    p.section("Optional Cargo output")
    if args.include_target:
        _remove(p.ROOT / "target", "target", args.preview)
    else:
        p.info("[KEPT] target (use --include-target to remove the Cargo cache)")

    p.section("Optional report history")
    if args.include_reports:
        if p.HISTORY.is_dir():
            for report in sorted(p.HISTORY.glob("*.txt")):
                _remove(report, "build/reports/history/" + report.name, args.preview)
        if p.QEMU_REPORTS.is_dir():
            for log in sorted(p.QEMU_REPORTS.glob("*.log")):
                _remove(log, "build/reports/qemu/" + log.name, args.preview)
    else:
        p.info(
            "[KEPT] build/reports (use --include-reports to remove old "
            "reports)"
        )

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
