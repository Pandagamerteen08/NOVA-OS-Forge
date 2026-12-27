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
build       build the kernel and a validated production ISO candidate
boot-test   boot the production ISO and run isolated diagnostic tests (use --all for all eight)
vm          open the graphical virtual machine
verify      check repository structure and references
links       validate internal Markdown links and heading anchors
badges      write or check the custom NOVA badge SVGs (--check)
clean       remove disposable staging, Python bytecode cache and legacy logs/reports;
            --include-target also removes target/ and devtools/target/; --preview shows the plan
```

The Windows scripts in `scripts/windows/` forward to `nova.ps1` and the shared
implementation in `core/`; the task scripts are thin wrappers that preserve
arguments and exit status. Local diagnostics use terminal output or temporary
files; optional explicit report paths are documented by `--help`.

## Editor analysis and target selection

The workspace is a host development environment; NOVA itself targets
`x86_64-unknown-none`. `.vscode/settings.json` therefore selects that target
for rust-analyzer and its Clippy checks:

- `rust-analyzer.check.command`: `clippy`
- `rust-analyzer.cargo.target`: `x86_64-unknown-none`
- `rust-analyzer.check.targets`: `["x86_64-unknown-none"]`
- `rust-analyzer.cargo.allTargets` and `rust-analyzer.check.allTargets`: `false`

This keeps kernel diagnostics enabled while avoiding host-target builds of the
freestanding kernel and preventing host-only crates and Python tooling from
being forced onto the freestanding target. `.cargo/config.toml` intentionally
does not set `[build] target`; host tests exclude the kernel
(`cargo test --workspace --exclude nova-kernel`) and kernel/freestanding
commands name `--target x86_64-unknown-none` explicitly.

`rust-toolchain.toml` installs the target, rustfmt and Clippy. Rust toolchains
also bundle `rust-lld`; no separate GNU linker installation is required. The
kernel and the `kernel/build.rs` userland ELFs use `rust-lld` with the GNU
linker flavor supplied by the `x86_64-unknown-none` target specification. See
[`LINKER-SCRIPT.md`](LINKER-SCRIPT.md) for the linker-script wiring.

## Suggested workflow

1. Check the environment: `sh scripts/unix/nova.sh env`.
2. Make a focused change.
3. Check formatting: `sh scripts/unix/nova.sh format`.
4. Check both workspaces: `sh scripts/unix/nova.sh check`.
5. Run the tests: `sh scripts/unix/nova.sh test`.
6. Build and boot: `sh scripts/unix/nova.sh build`, then
   `sh scripts/unix/nova.sh boot-test --all`. The production ISO has one
   `NOVA OS` entry; the suite runs `normal`, `storage_probe`, `storage_write`,
   `exception`, `page_fault`, `block`, `driver` and `dma` sequentially and
   builds the five diagnostic images under a temporary directory outside the
   repository.
7. Verify structure and links: `sh scripts/unix/nova.sh verify` and
   `sh scripts/unix/nova.sh links`.
8. Run the Python shared-tooling tests:
   `python -m unittest discover -s core -p 'test_*.py'`.
9. Check custom badges when badge assets change:
   `sh scripts/unix/nova.sh badges --check`.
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
original scripts: a failed build keeps the previous ISO, builds reuse the
existing `target/` directory, and a boot test never modifies the tracked OVMF
variable store or the production ISO. `clean` preserves candidate/known-good
ISOs, manifests, validation evidence and boot inputs; use `--include-target`
when a clean Cargo cache is intended.

## Git

Work directly on `main` by default. Commit and push completed, validated work
directly to `main`. Never create a branch (milestone, feature, fix or
temporary) without asking the owner first and receiving explicit approval. Do
not use a branch or pull request as an automatic workflow requirement. If a
task cannot be completed safely on `main`, stop and ask the owner first. See
D-111 in
[`NOVA-OS-PROJECT-DECISIONS.md`](NOVA-OS-PROJECT-DECISIONS.md).

Check `git status --short --branch` and `git remote -v`. Review `.gitignore`
and inspect staged files before committing. If `origin/main` advances, fetch
and replay local work on top of it without force-push. After pushing, verify
the remote SHA and CI result for that commit.

## Third-party code

Do not copy source code, binaries, assets, or documentation into the project
without recording origin, license, and required notices in
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

[Back to top](#nova-os-development-workflow)
