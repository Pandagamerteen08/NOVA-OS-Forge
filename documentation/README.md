# Documentation index

Every retained document in the repository, in one place. Links are relative to
this folder, so `../` means the repository root.

## Start here

| Document | What it answers |
| --- | --- |
| [README](../README.md) | What NOVA OS is, how to build it, which hosts are supported |
| [PROJECT-STATUS](../PROJECT-STATUS.md) | What works today, and what does not |
| [ROADMAP](../ROADMAP.md) | Detailed subsystem milestones, dependencies, tests and exit criteria |
| [CHANGELOG](../CHANGELOG.md) | The latest meaningful project update |
| [USER-GUIDE](../USER-GUIDE.md) | What a user can run today |
| [Media](../media/README.md) | Screenshots, diagrams and other visual reference material |

## Sources of truth

| Topic | Canonical document |
| --- | --- |
| Architecture direction and long-term phases | [MASTER-ARCHITECTURE-AND-ROADMAP](MASTER-ARCHITECTURE-AND-ROADMAP.md) |
| Detailed implementation roadmap | [ROADMAP](../ROADMAP.md) |
| Current project status | [PROJECT-STATUS](../PROJECT-STATUS.md) |
| Language and toolchain policy | [LANGUAGE-AND-TOOLCHAIN-PLAN](development/LANGUAGE-AND-TOOLCHAIN-PLAN.md) |
| Generated language counts | [LANGUAGES](LANGUAGES.md) |
| Boot process and boot milestones | [BOOT-PLAN](boot/BOOT-PLAN.md) |
| Development workflow | [DEVELOPMENT-WORKFLOW](development/DEVELOPMENT-WORKFLOW.md) |
| Testing strategy | [TESTING-STRATEGY](testing/TESTING-STRATEGY.md) |

`README.md`, `ROADMAP.md`, `PROJECT-STATUS.md` and `CHANGELOG.md` stay at the
repository root. GitHub shows them first and the README links them. Each has
one role: the README introduces the project, the roadmap gives detailed
milestones, the status page gives the current snapshot, and the changelog gives
the latest rolling update. `RELEASE-PROCESS.md` also stays at the root: it is a
release gate used with the status and changelog, and `.github/CODEOWNERS`
assigns it there. The other root files are community, legal, security,
operations and user-facing guides. Architecture detail and subsystem plans live
in this directory.

## Take part

| Document | What it answers |
| --- | --- |
| [CONTRIBUTING](../CONTRIBUTING.md) | How to build, test and send a change |
| [CODE_OF_CONDUCT](../CODE_OF_CONDUCT.md) | How people treat each other |
| [GOVERNANCE](../GOVERNANCE.md) | Who decides what |
| [SUPPORT](../SUPPORT.md) | Where to ask, and what is not supported |
| [SECURITY](../SECURITY.md) | How to report a security problem |
| [AUTHORS](../AUTHORS.md) | Who writes the code |
| [MAINTAINERS](../MAINTAINERS.md) | Who maintains the project and its areas |
| [RELEASE-PROCESS](../RELEASE-PROCESS.md) | How releases are prepared and stopped |
| [ACKNOWLEDGMENTS](../ACKNOWLEDGMENTS.md) | Contributors and third-party projects |
| [CITATION](../CITATION.cff) | Machine-readable citation metadata |

## Legal

| Document | What it answers |
| --- | --- |
| [LICENSE](../LICENSE) | GNU GPL version 3, the main licence |
| [LICENSES](../LICENSES.md) | Which licence applies to which part |
| [licenses/CC-BY-4.0.txt](../licenses/CC-BY-4.0.txt) | The documentation licence text |
| [licenses/EDK-II-BSD-2-Clause-Patent.txt](../licenses/EDK-II-BSD-2-Clause-Patent.txt) | The OVMF firmware licence text |
| [third-party/INVENTORY](../third-party/INVENTORY.md) | Every third-party file, with hashes |
| [TERMS_OF_SERVICE](../TERMS_OF_SERVICE.md) | Draft terms. No service exists yet |
| [PRIVACY_POLICY](../PRIVACY_POLICY.md) | Draft policy. No data is collected today |
| [COPYRIGHT](../COPYRIGHT.md) | Copyright ownership and attribution |
| [TRADEMARKS](../TRADEMARKS.md) | NOVA name and branding policy |
| [NOTICE](../NOTICE) | Third-party notices and provenance |

## Operations

| Document | What it answers |
| --- | --- |
| [DEPLOYMENT](../DEPLOYMENT.md) | How current builds are run and deployed |
| [HARDWARE-SECURITY](../HARDWARE-SECURITY.md) | Hardware and firmware threat scope |
| [API-REFERENCE](../API-REFERENCE.md) | Documented interfaces and stability |
| [REPRODUCIBILITY](../REPRODUCIBILITY.md) | How builds and evidence are reproduced |

## Architecture and design

| Document | What it answers |
| --- | --- |
| [MASTER-ARCHITECTURE-AND-ROADMAP](MASTER-ARCHITECTURE-AND-ROADMAP.md) | Canonical architecture direction and phase table |
| [architecture/DESIGN-PRINCIPLES](architecture/DESIGN-PRINCIPLES.md) | Rules that shape the kernel design |
| [architecture/HARDWARE-ABSTRACTION](architecture/HARDWARE-ABSTRACTION.md) | How hardware access is separated from portable code |
| [architectures/ARCHITECTURE-PORTS](architectures/ARCHITECTURE-PORTS.md) | Port boundaries and per-architecture requirements |
| [development/ARM64-PORTABILITY-NOTES](development/ARM64-PORTABILITY-NOTES.md) | What an ARM64 port would need |
| [ROADMAP](../ROADMAP.md) | Subsystem status, sequence, risks and exit criteria |
| [boot/BOOT-PLAN](boot/BOOT-PLAN.md) | The Limine boot path and boot milestones |

## Subsystems

| Document | What it answers |
| --- | --- |
| [graphics/GRAPHICS-ARCHITECTURE](graphics/GRAPHICS-ARCHITECTURE.md) | The framebuffer stack and the vendor-neutral GPU direction |
| [storage/STORAGE-ARCHITECTURE](storage/STORAGE-ARCHITECTURE.md) | Block devices and filesystem layering |
| [storage/CAPACITY-REPORTING-SPEC](storage/CAPACITY-REPORTING-SPEC.md) | How storage capacity is reported and validated |
| [hardware/HARDWARE-MATRIX](hardware/HARDWARE-MATRIX.md) | Which hardware is tested and at what level |
| [hardware/NOVA-OS-Hardware-and-Driver-Research](hardware/NOVA-OS-Hardware-and-Driver-Research.md) | Hardware and driver research notes |
| [hardware/DEVELOPMENT-LAPTOP](hardware/DEVELOPMENT-LAPTOP.md) | The development machine and its devices |
| [desktop/DESKTOP-ARCHITECTURE](desktop/DESKTOP-ARCHITECTURE.md) | The planned user environment |
| [desktop/DESKTOP-COMPONENTS](desktop/DESKTOP-COMPONENTS.md) | Desktop components and their boundaries |
| [applications/APPLICATION-ARCHITECTURE](applications/APPLICATION-ARCHITECTURE.md) | How applications will be structured and loaded |
| [applications/FILE-FORMAT-COMPATIBILITY-PLAN](applications/FILE-FORMAT-COMPATIBILITY-PLAN.md) | Which file formats applications may support |
| [formats/NOVA-OS-FILE-FORMAT-CATALOG](formats/NOVA-OS-FILE-FORMAT-CATALOG.md) | Established and proposed file formats |
| [security/SECURITY-BASELINE](security/SECURITY-BASELINE.md) | The security model and current baseline |
| [compatibility/COMPATIBILITY-PLAN](compatibility/COMPATIBILITY-PLAN.md) | What runs where, and at what compatibility level |

## Development

| Document | What it answers |
| --- | --- |
| [development/DEVELOPMENT-WORKFLOW](development/DEVELOPMENT-WORKFLOW.md) | Day-to-day commands and review flow |
| [development/REPOSITORY-AND-ENGINEERING-STANDARDS](development/REPOSITORY-AND-ENGINEERING-STANDARDS.md) | Enforced repository and engineering rules |
| [development/LANGUAGE-AND-TOOLCHAIN-PLAN](development/LANGUAGE-AND-TOOLCHAIN-PLAN.md) | Language roles, statuses, assembly formats and adoption gates |
| [development/CROSS-PLATFORM-TOOLING](development/CROSS-PLATFORM-TOOLING.md) | The shared host tooling design |
| [development/NOVA-OS-PROJECT-DECISIONS](development/NOVA-OS-PROJECT-DECISIONS.md) | Settled decisions and open questions |
| [testing/TESTING-STRATEGY](testing/TESTING-STRATEGY.md) | Test levels, evidence and QEMU policy |
| [performance/PERFORMANCE-PRINCIPLES](performance/PERFORMANCE-PRINCIPLES.md) | How performance is measured and reported |

## Audit and validation records

These are dated records of past states. They are not current status. Read
`PROJECT-STATUS.md` for the current state.

| Document | What it records |
| --- | --- |
| [audit/INFRASTRUCTURE-AUDIT-2026-12-11](audit/INFRASTRUCTURE-AUDIT-2026-12-11.md) | Infrastructure audit before the first workflow run |
| [audit/VALIDATION-RESULTS-2026-12-11](audit/VALIDATION-RESULTS-2026-12-11.md) | CI run 48 results and the Clippy failure at that time |
| [audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10](audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md) | Language and licence inventory from that date |
| [audit/REPOSITORY-AUDIT-2026-12-10](audit/REPOSITORY-AUDIT-2026-12-10.md) | Repository structure and duplication audit |
| [audit/SUBSYSTEM-AUDIT-2026-12-10](audit/SUBSYSTEM-AUDIT-2026-12-10.md) | Subsystem implementation audit |

## Historical

| Document | What it is |
| --- | --- |
| [PROJECT-ROADMAP](PROJECT-ROADMAP.md) | Superseded pointer kept for its history notes. Not a current roadmap |

## Keeping this list correct

When you add, move or remove a document, update this index in the same change.
A stale index is worse than no index. Audit records keep their original date and
wording; do not rewrite them to match the current implementation.
