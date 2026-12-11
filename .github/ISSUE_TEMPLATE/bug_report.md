---
name: Bug report
about: Report a defect in NOVA OS or in its development tooling
title: ""
labels: bug
assignees: ""
---

## What happened

<!-- A clear, short description of the defect. -->

## What you expected

## Steps to reproduce

1.
2.
3.

## Host and toolchain

- Host operating system and version:
- Architecture (x86-64, ARM64, other):
- `rustc --version`:
- `cargo --version`:
- QEMU version, if the problem is a boot test:
- Did you boot in QEMU, on hardware, or both?

## Command output

<!-- Paste the command, the exit code, and the last lines of output. -->

```text

```

## Checks

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo test --workspace --exclude nova-kernel` passes
- [ ] This is not a security problem (those go to SECURITY.md, not here)

## Extra context

<!-- Serial logs, screenshots, or a link to a public log. Do not paste secrets. -->
