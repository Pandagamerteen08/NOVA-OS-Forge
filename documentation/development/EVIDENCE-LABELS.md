# NOVA OS Evidence Labels

This page defines the evidence labels used in NOVA OS documentation. Use the
same label only for the same kind of evidence. A higher label does not replace a
lower one; state the scope and the exact evidence.

The labels are separate. A build is not a host test. A host test is not a QEMU
boot. A QEMU boot is not physical-hardware validation. CI configuration is not a
CI result.

## Labels

| Label | Meaning | Required evidence | Does not prove |
| --- | --- | --- | --- |
| **Implemented** | The source or document exists and is part of the tracked repository. | Source path, build or syntax check, and a short statement of the implemented scope. | Tests, runtime behavior, QEMU behavior, hardware behavior or release quality. |
| **Host-tested** | Named tests or checks ran on a development host and passed. | Exact command, commit, test count or check result, and the host operating system. | Freestanding target behavior, QEMU boot, physical hardware or untested paths. |
| **QEMU-tested** | The built artifact booted in QEMU/OVMF and the required markers passed. | Source commit, ISO size and SHA-256, boot entry, exact command, serial-log markers and result. | Physical hardware, firmware variation, real devices, screen appearance or release readiness. |
| **CI-verified** | The pushed commit passed the required GitHub Actions jobs. | Run ID, commit SHA, workflow name and the result of every required job. | Physical hardware. A workflow file alone is not evidence. |
| **Physically hardware-tested** | The artifact ran on a real x86-64 machine with recorded machine, firmware and result evidence. | Machine and firmware details, ISO hash, boot entry, serial capture and pass/fail result, as required by the hardware checklist. | Support for every machine, every device or release readiness. |
| **Release-ready** | A defined release scope has all required evidence, documentation, artifact approval and owner sign-off. | The release scope, all lower evidence for that scope, physical validation where claimed, known-good promotion approval and a release record. | General-purpose OS completeness or support beyond the declared scope. |

## Rules

- Name the scope. "QEMU-tested" is not a whole-project claim; say which entry
  and which commit.
- Use **PASS**, **FAIL** or **NOT RUN** for each check. Never report NOT RUN as
  PASS.
- Do not use **Release-ready** without a defined release scope and explicit
  owner approval. Kernel v1 is **not** release-ready.
- Do not use **Physically hardware-tested** from QEMU evidence. QEMU does not
  prove physical hardware support.
- Keep current evidence separate from history and plans. A design document does
  not make a subsystem implemented.

## Historical state (2026-12-17)

This section records the 2026-12-17 stabilization measurement. Current
candidate and validation evidence are in
[PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
[EVIDENCE-INDEX.md](../reports/EVIDENCE-INDEX.md). Local host verification is
**host-tested** for the declared single-processor x86-64 QEMU profile. The
2026-12-17 stabilization commit
`606de54701898a11af4f5f0883afc753a04b5429` defines a seven-test QEMU suite:
`normal`, `driver` and `dma` use the production ISO, and `storage_probe`,
`exception`, `page_fault` and `block` build isolated temporary diagnostic
images outside the repository. The clean candidate ISO (10,110,976 bytes,
SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`,
`source_dirty: false`) passed all seven tests. Local host checks passed: 1,757
workspace tests across 70 test binaries, 138 Python tooling tests, formatting,
host/freestanding and four kernel-feature Clippy configurations (the current
harness runs five including `storage-write-test`), `nova verify`,
links, badge check and Markdown lint. CI results for the pushed stabilization
commit are checked in GitHub Actions and recorded in
[PROJECT-STATUS.md](../../PROJECT-STATUS.md). Historical 2026-12-16 results
(1,214 workspace tests, 114 Python tooling tests, and the six-entry QEMU pass
for clean candidate `2080ca0`, 23,678,976 bytes, SHA-256
`f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) remain
records of that earlier tree. The candidate ISO, checksum, manifest and
machine-readable validation record remain local under `build/`; historical
tracked test records remain in Git history rather than under `media/`.

Implementation commit `1e72a6b` passed GitHub Actions run `49893573628` with
all six jobs successful; later commits have their own tracked runs. Earlier
baseline `226c515` passed run `49840335323` as a historical record.

**CI-verified** applies only when a specific pushed commit has a recorded run
with all required jobs successful. **Physically hardware-tested** remains NOT
RUN; QEMU/OVMF evidence does not prove physical hardware. For the uniprocessor
reference scope used in the recorded validation, the classification is **Kernel
foundation complete for the uniprocessor reference scope, physical hardware
validation outstanding**; the kernel is **not release-ready**. The document's
mixed approval/recommendation wording for the architecture scope report was
resolved as Q-013 in
[NOVA-OS-PROJECT-DECISIONS.md](NOVA-OS-PROJECT-DECISIONS.md).

The reference scope and deferred features used for the recorded validation are
in the [architecture scope report](../reports/KERNEL-ARCHITECTURE-SCOPE.md). Genuine
QEMU screenshots live under `media/screenshots/` and conceptual diagrams under
`media/diagrams/`; they are indexed in
[EVIDENCE-INDEX.md](../reports/EVIDENCE-INDEX.md). `media/` is visual-only;
logs and nonvisual records are not tracked there.

See the [Kernel completion report](../reports/KERNEL-COMPLETION-REPORT.md), the
[Kernel v1 readiness report](../reports/KERNEL-V1-READINESS.md), the
[testing strategy](../testing/TESTING-STRATEGY.md) and the
[hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
for the evidence and the open physical tests.

[Back to top](#nova-os-evidence-labels)
