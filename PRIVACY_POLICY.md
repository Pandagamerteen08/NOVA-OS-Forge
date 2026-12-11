# NOVA OS Privacy Policy

> **DRAFT - NOT IN FORCE - LEGAL REVIEW REQUIRED**
>
> This draft describes what the repository currently contains. It does not
> claim behaviour that has not been implemented, and it does not promise
> future behaviour. Items marked **PLACEHOLDER** need an owner decision.

**Version:** 0.1 draft
**Last updated:** 2026-12-11

## 1. Scope

This policy covers the NOVA OS source repository, the development tooling in
it, and boot images that a developer builds from it.

## 2. Current state: no data collection by NOVA OS

The current kernel does not contain a network stack. It does not open a
socket, contact a server, create an account or send a report.

The QEMU boot test starts the virtual machine with networking disabled
(`-nic none`). The test reads the emulated serial port and writes a log on the
developer's own computer.

The development tooling runs on the developer's computer. It calls local
tools: `cargo`, `rustup`, `xorriso` and `qemu-system-x86_64`. It does not send
their output to the NOVA OS project.

NOVA OS therefore does not currently collect, sell or share personal data. It
has no telemetry, no analytics, no advertising identifier, no account, no
crash-report upload and no automatic update check.

## 3. Data that the project can receive

| Source | Data | Why |
| --- | --- | --- |
| GitHub repository hosting | Whatever GitHub collects for repository visitors and contributors | GitHub operates the service under its own privacy statement |
| A GitHub issue or pull request that you open | The text, attachments and account name you choose to publish | To discuss and review the change |
| A private security report | The report content and your contact details | To investigate and reply |

Do not put personal data, credentials or private logs into a public issue.

## 4. Third-party software and services

These components are separate from NOVA OS and have their own policies:

- GitHub, which hosts the repository.
- The Rust toolchain, including `cargo` and `rustup`. `rustup` may download a
  toolchain or a component from the Rust distribution servers.
- QEMU, OVMF and Limine, which run locally but are separate projects.
- Python, which runs the shared tooling locally.

A developer's package manager may also contact its own repositories. Those
requests are made by the package manager, not by NOVA OS.

## 5. Diagnostic and crash data

**Current state:** none is collected or transmitted.

The kernel writes diagnostic text to the emulated serial port during a QEMU
run. The boot test stores that text in `build/reports/qemu/` on the local
computer. It is not uploaded.

**PLACEHOLDER:** if a future crash-reporting feature is added, this section
must state what is collected, where it is stored, how long it is kept, and how
a user consents and withdraws consent.

## 6. Update and network behaviour

**Current state:** none. There is no updater and no network stack.

**PLACEHOLDER:** if a future updater or network stack is added, this section
must state which endpoints are contacted, what is sent, and how a user can
disable it.

## 7. Installation and first use

No installer exists yet. A future installer may show licence and privacy
information. Any acceptance record would be handled according to this policy,
and the project would ask the owner before it collected or stored acceptance
data.

## 8. Children

The project is a software development project. It does not knowingly collect
personal data from anyone, including children.

## 9. Your choices and rights

You can use the software without contacting the project. If you open an issue
or a pull request, you can ask for it to be edited or removed where the law
allows. GitHub controls the hosting data, so some requests must go to GitHub.

## 10. Changes

A material change to this policy would be dated in this file and recorded in
the repository history. A draft does not become effective until the project
publishes it as effective.

## 11. Contact

The project contact is the repository owner on GitHub. A dedicated privacy
address does not exist yet.

## 12. Decisions still required

- Legal review of this draft.
- Whether a dedicated privacy contact will exist.
- The retention period for private security reports.
- The exact behaviour of any future network, update, crash-reporting or
  installer feature before it ships.
