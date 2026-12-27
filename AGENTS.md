# NOVA OS Agent Instructions

This file gives durable working rules for AI coding agents and human
contributors. Read it before you inspect or change the repository. If your
client does not load it automatically, open this file yourself and keep its
rules for the whole task.

- Freebuff support is documented by Freebuff: its root instruction file is
  `AGENTS.md` (then `CLAUDE.md`). Desktop project instructions are off by
  default until the user enables them, and content past 64,000 characters is
  truncated. Check the setting if this file seems ignored.
- Many other agents support `AGENTS.md`, but support and loading rules differ
  by client. Some use `CLAUDE.md` or another filename first, and some need a
  setting. Never assume a tool loads this file automatically.
- The full engineering policy for AI-assisted work is in
  [`documentation/development/AI-ASSISTED-ENGINEERING.md`](documentation/development/AI-ASSISTED-ENGINEERING.md).

## Project state and architecture

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS and is **not** complete.

- The boot path is UEFI firmware with Limine.
- The kernel is Rust `no_std` on `x86_64-unknown-none`, built from `kernel/`
  and shared crates in `crates/`.
- Host-side tooling is Python 3.8+ with the standard library only (`core/`).
  Launchers live in `scripts/unix/` and `scripts/windows/`.
- Bootloader and firmware payloads are tracked in `tools/`. Technical
  documentation lives under `documentation/`; root files hold the entry point,
  status, roadmap, changelog, contribution guide and agent instructions.
  Generated candidate and known-good ISOs live under the ignored `build/`
  directory.

Kernel v1 targets one declared single-processor, QEMU-supported x86-64 profile:
UEFI/Limine boot, CPU/GDT/TSS/IDT/exceptions, frame allocation and isolated
page tables, a locked kernel heap, APIC/IOAPIC/timer/IRQ routing, kernel and
preemptive concurrent ring-3 scheduling, eager x87/SSE (`FXSAVE`/`FXRSTOR`)
owning per user task, validated ABI `0x0410` syscalls 0-51, bounded
`SYS_SPAWN`/`SYS_WAIT`/`SYS_WAIT_TRY`/`SYS_YIELD` process lifecycle, static
ELF64 loading, ATA PIO with a writable FAT32 runtime system volume, PS/2 and
xHCI USB HID input, bounded boot logging, a neutral pre-desktop session with
explicit Terminal launch/close, and PCI/ACPI plus a QEMU `edu` DMA test. The
ring-3 runtime adds a supervisor, service manager, runtime logging, storage,
settings, accounts, device-manager, network (VirtIO-net DHCP/ARP/ICMP/DNS self-
test plus host-verified UDP/TCP echo), audio (Intel HDA playback in QEMU,
opt-in startup chime off by default), display/compositor, package, update,
recovery and first-run setup services, embedded and disk-backed signed `.nexe`
verification at boot, a two-window graphics test and the Terminal, Files, Settings, System
Monitor, Package Manager and Help applications.

- QEMU evidence is not physical-hardware validation. Physical hardware has not
  been tested.
- The current readiness classification and evidence are in the canonical
  [`documentation/reports/KERNEL-COMPLETION-REPORT.md`](documentation/reports/KERNEL-COMPLETION-REPORT.md),
  with the criteria in
  [`documentation/reports/KERNEL-COMPLETION-CRITERIA.md`](documentation/reports/KERNEL-COMPLETION-CRITERIA.md).
  The
  [architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md)
  records the recommended uniprocessor reference profile and deferred work.
  Do not claim more than that report and the recorded CI result for the
  reviewed commit support.
- Not implemented at runtime: the desktop shell (top bar/dock, launcher,
  panels, workspaces), GPU acceleration, SMP, IOMMU/KPTI enforcement, demand
  paging, copy-on-write, a general VFS and kernel file syscalls, VirtIO block,
  AHCI/NVMe and USB mass-storage drivers, package install/remove/rollback transactions, kernel-image delivery
  through updates, a separate recovery environment, an OS-wide application
  login gate (accounts binds and authorizes caller sessions, but user-facing
  apps run unauthenticated until bound), an accessibility screen-reader/TTS
  service, Secure Boot/TPM/IOMMU
  enforcement, signals and threads. Disk-backed signed `.nexe` loading, the
  end-to-end installer-to-disk flow with installed-disk boot, and service-level
  A/B boot-entry switching with rollback are implemented; Limine has no
  boot-attempt counter, so a failed candidate kernel still needs the boot menu
  or recovery. Queued IPC messages carry the sender's current authority: the
  kernel resolves the sender principal and revalidates every queued handle
  transfer at delivery, so a principal revoked, rebound or lowered while a
  message was queued cannot exercise its earlier authority (I-1 closed; host
  policy tests and the QEMU `storage_write` queued-IPC fixture). A
  design document or folder does not make a subsystem exist.

## Engineering expectations

AI-generated work must meet the same standards as manually written work. The
number of agents, generated lines or finished tasks is not quality evidence.

- Rust and freestanding rules: use the pinned stable toolchain and components
  from `rust-toolchain.toml`. The kernel stays `no_std`; do not pull `std` or
  hosted assumptions into it. The host workspace deliberately excludes
  `nova-kernel`; check it separately for `x86_64-unknown-none`.
- Keep architecture-specific code in the architecture area, portable policy in
  crates, and crate code out of kernel internals. Do not duplicate logic
  between the kernel and a crate.
- Do not add a dependency or change `Cargo.lock` without a reason, a licence
  check, and an owner decision for anything non-trivial.
- Library code must not panic on input-driven conditions. Return errors.
  Use checked arithmetic for sizes, offsets and indices derived from external
  input. Validate geometry and buffers before writing.
- No avoidable `unsafe`. Every `unsafe` block must be small, narrowly
  interfaced, and carry a comment stating the invariant it relies on. Public
  contracts that a caller could get wrong must be documented.
- Preserve security and interrupt invariants when touching low-level code:
  the syscall entry clears the direction flag (`cld`) before Rust; user frames
  are validated (exact CS/SS and canonical RIP/RSP) and RFLAGS is sanitized
  (clearing NT/TF/IOPL) before `iretq`; syscall and kernel interrupt gates
  clear `IF`; the single-TSS `RSP0` scheme relies on kernel gates keeping
  interrupts disabled; address-space teardown never releases shared kernel
  frames, is retryable and releases child tables before the root; process
  teardown rejects a running process. Each user task owns an `FxSaveArea`
  switched with eager `FXSAVE`/`FXRSTOR`. Do not expand these assumptions
  silently; document a change and test it.
- Protected paths need an explicit owner exception recorded in the commit
  message before any change: `tools/` in full (including
  `tools/limine/limine.c`), `licenses/` and `LICENSE`, `build/production/`,
  `build/testing/`, `build/known good ISO/`, `build/tests/`, `build/ovmf-vars.fd`,
  and `Cargo.lock` (except an intended dependency change). Never edit legal or
  licence text without approval.

## Required verification

Run the smallest set that covers the change. For any Rust code or workspace
configuration change, the required set is:

```bash
cargo fmt --all -- --check
cargo test --workspace --exclude nova-kernel
cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings
cargo check --workspace --target x86_64-unknown-none
cargo clippy --workspace --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features block-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features exception-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features page-fault-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features storage-probe-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features storage-write-test --target x86_64-unknown-none -- -D warnings
python core/cli.py verify
python core/cli.py links
python -m unittest discover -s core -p 'test_*.py'
```

Also run `cargo check --workspace --exclude nova-kernel` for host compile
coverage when needed. Run `cargo fmt --all` only when you intend to rewrite
sources.

For boot-affecting, kernel-runtime, harness or ISO-build changes, also run:

```bash
python core/cli.py build
python core/cli.py boot-test --all
```

The testing candidate ISO at `build/testing/` has one Limine entry named
`NOVA OS` and the normal kernel only; it auto-boots with `timeout: 0`.
`build/production/` is reserved for an owner-approved production release and
currently holds no ISO. The known-good ISOs are preserved under
`build/known good ISO/`. The QEMU suite
runs eight sequential tests: `normal`, `storage_probe`, `storage_write`,
`exception`, `page_fault`, `block`, `driver` and `dma`. Normal, driver and DMA
boot the production ISO (`normal` attaches no disk). The storage-probe,
storage-write, exception, page-fault and block tests build isolated temporary
single-entry diagnostic images outside the repository; storage-probe,
storage-write and block attach disposable disks (storage-write uses two normal
boots on one disk plus a fault boot on a fresh `blkdebug` disk), and the
temporary images are removed after the run. The
launchers `sh scripts/unix/nova.sh <command>` and
`scripts/windows/nova.ps1 <command>` run the same shared tooling. The
runtime acceptance scenarios live in `core/runtime_acceptance.py` (`logging`,
`ui`, `update`, `recovery`, `usb`, `window`, `audio`, `network`, `install`,
`disk-nexe`, `boot-switch`) and run against one candidate ISO. Do not weaken markers, harness assertions, CI jobs or
feature coverage to get a pass.

For documentation-only changes:

- Run `git diff --check`.
- Run `python core/cli.py verify`.
- Check every relative link and heading anchor you add or change.
  `python core/cli.py links` checks internal Markdown links and anchors, and
  `python core/cli.py verify` runs the same check as part of repository
  verification.
- Run the Markdown lint check with Node.js/npx available:
  `npx --yes markdownlint-cli2@0.24.2`. It uses the tracked
  `.markdownlint-cli2.jsonc` configuration (`MD013` line length and `MD033`
  inline HTML are intentionally disabled). CI runs this check on Ubuntu; if
  Node.js is not available locally, state that it was not run.

A formatting or Clippy failure is a failure, even if tests pass. CI
(`.github/workflows/rust-check.yml`) must remain at least as strict as these
checks.

## Testing and QEMU rules

- Do not claim behavior you did not observe. A build is not a runtime test; a
  host test is not a QEMU boot; a QEMU boot is not physical-hardware proof; a
  serial log is not proof of screen appearance.
- State each check as **PASS**, **FAIL** or **NOT RUN**, with the exact command.
  Never report NOT RUN as PASS. If a tool is missing or a run times out, say so.
- Use the current testing candidate ISO under `build/testing/`. Never write,
  change, move or delete `build/known good ISO/` (or `build/production/`)
  during ordinary development, builds or tests. Promotion is a separate
  owner-approved command; do not run it unless the owner explicitly asks.
- `python core/cli.py clean` removes disposable staging, the Python bytecode
  cache and legacy generated logs/reports; `--include-target` also removes
  `target/` and `devtools/target/`. It preserves candidate and known-good
  ISOs, checksums, manifests, validation evidence and boot inputs. Builds
  reuse `target/`; do not add committed Cargo output or one-off target
  directories.
- Genuine evidence images come from real test output. `core/capture_evidence.py`
  boots the ISO in QEMU and saves a framebuffer PNG with the QEMU monitor
  `screendump` command. Label log-derived images as log excerpts; never
  fabricate or reconstruct a result image.
- Do not hide failures by changing expectations, weakening tests or editing
  documentation to match a broken result. Fix the cause or report the defect.
- Record what was tested, what was not tested, the source commit and the ISO
  SHA-256 when reporting QEMU results. Never invent a hash, log line, CI run ID
  or test count.

## Documentation maintenance

- Keep one canonical document per topic under `documentation/`. Update
  `documentation/README.md` and the README document map when adding, moving or
  removing a document.
- Label capability claims honestly: implemented, host-tested, QEMU-tested,
  CI-verified, physically tested or deliberately deferred. Distinguish current
  evidence from plans and history.
- Update status, readiness, testing and hardware-validation documents when the
  evidence changes. Do not inflate readiness; physical-hardware validation is
  still outstanding.
- Keep relative links valid and follow the repository's naming and style
  rules. Do not duplicate subsystem manuals in `AGENTS.md`; link to them.
- Do not keep a redundant `.gitkeep` in a tracked subtree that already holds a
  meaningful tracked file other than `.gitkeep` or `.gitignore`. Ignored files
  do not count as content. Never remove `.gitignore`.

## Git and synchronization

- Work directly on `main` by default. Never create another branch (milestone,
  feature, fix or temporary) without asking the owner first and receiving
  explicit approval. The owner's default answer to a branch request is no. Do
  not use a branch or pull request as an automatic workflow requirement.
- Commit and push completed, validated work directly to `main`. If a task
  genuinely cannot be completed safely on `main`, stop and ask the owner
  before creating a branch.
- Never force-push, rewrite history, use `git reset --hard` or run destructive
  clean commands. If `origin/main` advances, fetch and replay local work on
  top of it without force. Preserve existing uncommitted changes; never
  discard or overwrite another contributor's work.
- Agents do **not** commit, push or merge unless the coordinator or owner
  explicitly assigns that action. Stage only the files you own.
- Use conventional commit prefixes (`feat:`, `fix:`, `docs:`, `refactor:`,
  `test:`, `build:`, `chore:`). The subject says what changed; the body says
  why. Keep one coherent change per commit.
- After a push, confirm the remote SHA and the GitHub Actions result before
  calling the work done. Do not claim CI passed without checking the run for
  the pushed commit.
- Major changes, broad reorganizations, dependency additions, protected-path
  exceptions and artifact promotions need owner approval.

## Multi-agent coordination

- One agent owns a file or a shared file at a time. Treat all shared files
  (`README.md`, `PROJECT-STATUS.md`, `ROADMAP.md`, `CHANGELOG.md`,
  `documentation/README.md`, shared harness and CI files, manifests) as
  coordinator-owned unless assigned. Do not let two agents edit one file in
  parallel.
- Read this file and the relevant canonical docs before starting. Stay inside
  your assigned scope and file list. If a sibling owns a change you need,
  report it to the coordinator; do not edit around them.
- Work in dependency order. Wait for prerequisite outputs before integrating
  dependent work. The coordinator owns integration, shared-file decisions,
  final validation and synchronization, and must run checks on the combined
  tree, not only on individual patches.
- Meaningful changes need independent review by someone other than the author.
  Security-sensitive changes (unsafe code, syscalls, user pointers, privilege
  boundaries, parsing, DMA, interrupts) need an explicit security review. See
  the detailed roles, approval gates and review workflow in
  [`documentation/development/AI-ASSISTED-ENGINEERING.md`](documentation/development/AI-ASSISTED-ENGINEERING.md).
- If agents disagree, compare the evidence and repository rules, prefer the
  simplest in-scope option, and let the coordinator or owner decide. Record the
  decision; do not resolve conflicts by overwriting a sibling's work.

## Honest reporting

Every report must stand alone. Include:

- what changed and which files were touched;
- the exact verification commands and their observed results
  (PASS / FAIL / NOT RUN);
- the commit or artifact hashes you actually saw;
- tests or environments you could not run;
- remaining limitations, known gaps and unanswered decisions.

Do not invent agent counts, concurrency, test results, review outcomes or CI
status. Report incomplete work plainly. Real reproducibility, independent
review and accurate limits are the evidence of quality.
