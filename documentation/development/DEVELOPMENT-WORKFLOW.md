# NOVA OS Development Workflow

## Host environment

NOVA OS development is supported on Windows, Linux, Unix, and macOS. The
shared tooling is Python 3.8 or newer with the standard library only. Every
host builds the kernel for `x86_64-unknown-none`.

Required on every host:

- Python 3.8 or newer.
- `rustup` with the stable toolchain. [`rust-toolchain.toml`](../../rust-toolchain.toml)
  adds `rustfmt`, `clippy` and the x86-64 bare-metal target.
- `xorriso`.
- QEMU with `qemu-system-x86_64`.

See [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md) for per-host install
examples and [`../../tools/README.md`](../../tools/README.md) for the expected
local tool layout and firmware sources.

## Commands

Use `sh scripts/unix/nova.sh <command>` on Linux, Unix, and macOS. On Windows use
`scripts/windows/nova.ps1 <command>`. The commands are:

```text
env         check host tools, payloads and source files
check       check the host and freestanding workspaces
test        run the host-side workspace tests
format      check formatting; --fix applies it
build       build the kernel and a validated ISO candidate
boot-test   boot the ISO in QEMU and check the serial markers
vm          open the graphical virtual machine
verify      check repository structure and references
links       validate internal Markdown links and heading anchors
languages   write or check the language summary (--check)
line-counts write or check the line-count report (--check)
report      report installed host toolchains
clean       remove disposable staging; --preview shows the plan
```

The Windows scripts in `scripts/windows/` still work on Windows. The
shared implementation is in `core/`.

## Suggested workflow

1. Check the environment: `sh scripts/unix/nova.sh env`.
2. Make a focused change.
3. Check formatting: `sh scripts/unix/nova.sh format`.
4. Check both workspaces: `sh scripts/unix/nova.sh check`.
5. Run the tests: `sh scripts/unix/nova.sh test`.
6. Build and boot: `sh scripts/unix/nova.sh build`, then
   `sh scripts/unix/nova.sh boot-test --all`.
7. Verify structure and links: `sh scripts/unix/nova.sh verify` and
   `sh scripts/unix/nova.sh links`.
8. Run the Python shared-tooling tests:
   `python -m unittest discover -s core -p 'test_*.py'`.
9. Regenerate and check language and line-count reports after staging tracked
   file changes: `languages` / `languages --check` and `line-counts` /
   `line-counts --check`.
10. Lint Markdown when Node.js/npx is available: `npx --yes markdownlint-cli2@0.24.2`.
11. Check the diff with `git diff --check` and record architectural changes in
    documentation.
12. Test boot changes in QEMU before physical hardware.

```mermaid
flowchart TD
    A["env: check host tools"] --> B[Make one focused change]
    B --> C["format: check formatting"]
    C --> D["check: host and freestanding workspaces"]
    D --> E["test: workspace tests"]
    E --> F["build: kernel and ISO candidate"]
    F --> G["boot-test: QEMU serial markers"]
    G --> H[Review artifacts and documentation]
    H --> I[Commit and push]
```

The exact command set, commit rules and definition of done are in
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](REPOSITORY-AND-ENGINEERING-STANDARDS.md).
Every contributor and AI coding agent must also read
[`../../AGENTS.md`](../../AGENTS.md). Parallel and AI-assisted work follows
[`AI-ASSISTED-ENGINEERING.md`](AI-ASSISTED-ENGINEERING.md). Candidate and
known-good ISO handling is in
[`ISO-ARTIFACT-MANAGEMENT.md`](ISO-ARTIFACT-MANAGEMENT.md), the optional Linux
container proposal is in
[`DEV-CONTAINER-EVALUATION.md`](DEV-CONTAINER-EVALUATION.md), and the proposed
future repository layout is in
[`../architecture/REPOSITORY-STRUCTURE.md`](../architecture/REPOSITORY-STRUCTURE.md).
The kernel linker script and its layout contract are in
[`LINKER-SCRIPT.md`](LINKER-SCRIPT.md).

## Build scripts

The platform launchers in `scripts/` are thin host-side entry points; shared
logic is in `core/`. They must explain what they do and must not silently
modify physical disks. The shared tooling keeps the safety rules of the
original scripts: a failed build keeps the previous ISO, and a boot test never
modifies the tracked OVMF variable store.

## Git

Verify the active branch and remote with `git status --short --branch` and
`git remote -v`. Review `.gitignore` and inspect staged files before
committing.

## Third-party code

Do not copy source code, binaries, assets, or documentation into the project
without recording origin, license, and required notices in
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

[Back to top](#nova-os-development-workflow)
