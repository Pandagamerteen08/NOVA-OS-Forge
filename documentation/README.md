# Documentation index

Every document in the repository, in one place. Links are relative to this
folder, so `../` means the repository root.

## Start here

| Document | What it answers |
| --- | --- |
| [README](../README.md) | What NOVA OS is, how to build it, which hosts are supported |
| [PROJECT-STATUS](../PROJECT-STATUS.md) | What works today, and what does not |
| [ROADMAP](../ROADMAP.md) | The plan, in order |
| [MASTER-ARCHITECTURE-AND-ROADMAP](MASTER-ARCHITECTURE-AND-ROADMAP.md) | The long design |
| [PROJECT-ROADMAP](PROJECT-ROADMAP.md) | Milestones |
| [LANGUAGES](LANGUAGES.md) | Which files count, in the project's own groups |

## Take part

| Document | What it answers |
| --- | --- |
| [CONTRIBUTING](../CONTRIBUTING.md) | How to build, test and send a change |
| [CODE_OF_CONDUCT](../CODE_OF_CONDUCT.md) | How people treat each other |
| [GOVERNANCE](../GOVERNANCE.md) | Who decides what |
| [SUPPORT](../SUPPORT.md) | Where to ask, and what is not supported |
| [SECURITY](../SECURITY.md) | How to report a security problem |
| [AUTHORS](../AUTHORS.md) | Who writes the code |
| [CHANGELOG](../CHANGELOG.md) | What changed, by date |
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
| [USER-GUIDE](../USER-GUIDE.md) | What users can run today |
| [REPRODUCIBILITY](../REPRODUCIBILITY.md) | How builds and evidence are reproduced |

## Development

| Folder | Contents |
| --- | --- |
| [development/](development/) | Cross-platform tooling, ARM64 notes, workflow |
| [audit/](audit/) | The infrastructure audit and the validation results |
| [testing/](testing/) | Test strategy |
| [performance/](performance/) | Performance notes |
| [compatibility/](compatibility/) | What runs where |

## Design

| Folder | Contents |
| --- | --- |
| [architecture/](architecture/) | Kernel and system design |
| [architectures/](architectures/) | Per-architecture notes, including x86-64 and ARM64 |
| [boot/](boot/) | The Limine boot path |
| [graphics/](graphics/) | The graphics stack |
| [storage/](storage/) | Storage and file systems |
| [hardware/](hardware/) | Hardware support |
| [desktop/](desktop/) | The user environment |
| [applications/](applications/) | Programs that run on NOVA |
| [formats/](formats/) | On-disk and in-memory formats |
| [security/](security/) | Security model |

## Keeping this list correct

When you add a document, add a row here in the same pull request. A stale index
is worse than no index.
