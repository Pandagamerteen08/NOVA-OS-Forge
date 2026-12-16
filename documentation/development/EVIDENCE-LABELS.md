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

## Current state (2026-12-16)

Local host verification is **host-tested** for the declared single-processor
x86-64 QEMU profile: 1,201 workspace tests, 112 Python tooling tests,
host/freestanding/feature Clippy, formatting, repository verification (including
the offline media-integrity check), links, badge check, line-count check and
Markdown lint passed for commit `1af5432`. The six-entry QEMU suite passed on
2026-12-16 against the clean candidate ISO built from `1af5432` (23,191,552
bytes, SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`). Its
manifest, validation JSON, normal serial log and host/Python test output are
in `build/` and in tracked copies under `media/evidence/`.

CI status for the current pushed commit is tracked by the validation badges and
GitHub Actions. Earlier baseline `226c515` passed all six jobs in run
`49840335323`; that result is historical and does not cover later commits.

**CI-verified** applies only when a specific pushed commit has a recorded run
with all required jobs successful. **Physically hardware-tested** remains NOT
RUN; QEMU/OVMF evidence does not prove physical hardware. The classification
for the approved uniprocessor reference scope is **Kernel foundation complete
for the approved uniprocessor reference scope, physical hardware validation
outstanding**; the kernel is **not release-ready**.

The approved scope and deferred features are in the
[architecture scope report](../reports/KERNEL-ARCHITECTURE-SCOPE.md). Genuine
QEMU screenshots live under `media/screenshots/`, conceptual diagrams under
`media/diagrams/`, and logs/test results under `media/evidence/`; all are
indexed in [EVIDENCE-INDEX.md](../reports/EVIDENCE-INDEX.md).

See the [Kernel completion report](../reports/KERNEL-COMPLETION-REPORT.md), the
[Kernel v1 readiness report](../reports/KERNEL-V1-READINESS.md), the
[testing strategy](../testing/TESTING-STRATEGY.md) and the
[hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
for the evidence and the open physical tests.

[Back to top](#nova-os-evidence-labels)
