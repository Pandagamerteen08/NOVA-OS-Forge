# NOVA OS Security Policy

**Status:** Active. This policy covers the repository and the current
experimental kernel.

## Supported versions

NOVA OS has no released version. The `main` branch is the only supported
tree, and it is experimental. No version is supported for production use.

## Reporting a vulnerability

Do not open a public issue for a security problem.

Use GitHub private vulnerability reporting:

1. Open the repository Security tab on GitHub.
2. Choose "Report a vulnerability".
3. Describe the problem and how to reproduce it.

A dedicated security email address does not exist yet. If private reporting
is unavailable, contact the repository owner through GitHub and ask for a
private channel before you send technical details.

## What to include

- The affected revision or commit.
- The build host and the target, for example Windows and `x86_64-unknown-none`.
- The QEMU version and the firmware used, if the problem is in a boot image.
- The exact steps, commands or input that reproduce the problem.
- The impact you believe the problem has.

## Scope

The kernel and the host tooling are in scope. Examples include memory-safety
faults, unsafe-block invariant violations, boot failures caused by malformed
input, and tooling that can damage a developer's files.

The following are not security vulnerabilities in the current project:

- A missing feature that the project documents as not implemented.
- A crash in QEMU, OVMF or Limine that occurs without a NOVA defect.
- A problem that needs an attacker with physical access to a machine that is
  already running an experimental build.

## Disclosure

Please give the project time to investigate and to prepare a fix before you
publish details. This project cannot promise a response time, a fix time or a
reward. It is a small project, and reports are handled on a best-effort basis.

## Testing safely

Test only on systems you own or have clear permission to use. Do not test
against other people's machines or networks. Use QEMU before physical
hardware, and never write experimental images to a disk you need.

[Back to top](#nova-os-security-policy)
