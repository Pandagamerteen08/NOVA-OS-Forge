# Governance

NOVA OS is an independent project. This file states who decides what, and how
a change reaches `main`.

## Maintainer

Candler Shaw (@Pandagamerteen08) is the owner and the only maintainer. The owner
holds the final decision on every change, and holds the repository, the hosting
and the project name.

Maintenance roles, succession and review authority are documented in
[MAINTAINERS.md](MAINTAINERS.md).

## How a change lands

1. Open a pull request against `main`. Small documentation fixes may be made
directly by the owner.
2. Fill in the pull request template: scope, tests run, documentation.
3. CI must pass, or the pull request must state exactly which check fails and
   why.
4. The owner reviews and merges. Nothing merges without the owner.

## What needs the owner's approval before work starts

- A change to the kernel, the memory model or the boot path.
- A change to the x86-64-first direction, or any ARM64 work.
- A change to a licence file, or to the licensing position in `LICENSES.md`.
- A new third-party component, or a change to `tools/`.
- A change to the security or privacy documents.
- A new service, a network feature or anything that collects user data.

## Disagreement

Technical disagreement is welcome. Argue the design, not the person. If two
options both work, the owner picks one and the reason is written in the pull
request or the commit message.

## Conduct

Conduct reports follow [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). Security
reports follow [SECURITY.md](SECURITY.md).

## Money and ownership

There is no company, no funding and no paid service. The project is not for sale
as a product and makes no promise of support.
