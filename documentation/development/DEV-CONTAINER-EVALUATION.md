# NOVA OS Dev Container Evaluation

**Status:** Recommendation for owner decision. No `.devcontainer/` files were
created.
**Last updated:** 2026-12-15

This document evaluates whether NOVA OS should add a VS Code Dev Container. It
does not commit to a container configuration. Any configuration that changes
the supported development environment needs owner approval first.

## 1. What the current workflow needs

The requirements below come from `rust-toolchain.toml`, `.cargo/config.toml`,
`core/build.py`, `core/test_boot.py`, `core/project.py`, `CONTRIBUTING.md` and
the GitHub Actions workflow.

| Requirement | Current project need | Container package or action |
| --- | --- | --- |
| Rust toolchain | `rustup` with stable, `rustfmt`, `clippy`, target `x86_64-unknown-none`, minimal profile | Install `rustup`, then let `rust-toolchain.toml` select the toolchain; pre-install the target and components in the image |
| Cargo workspace | 22 library crates plus `nova-kernel` (23 members); host tests exclude the kernel; freestanding checks build for `x86_64-unknown-none` | No extra service; `.cargo/config.toml` supplies target flags and `kernel/linker.ld` |
| Python | Python 3.8 or newer, standard library only | Distribution `python3` package |
| ISO generation | `xorriso` | Distribution `xorriso` package |
| Virtual machine | `qemu-system-x86_64`; OVMF and Limine are tracked in `tools/` | Distribution `qemu-system-x86` package; no firmware download |
| Source control and tooling | `git`, CA certificates, `curl` to install `rustup` | `git`, `ca-certificates`, `curl` |
| Editor tasks | `.vscode/tasks.json` calls `sh scripts/unix/nova.sh` on Unix and PowerShell on Windows | Linux container uses the POSIX launcher |
| Debugging | No tracked GDB launch configuration; QEMU serial logs and structured markers are the current evidence path | Optional `gdb` never required by current checks |

The build uses `cargo build -p nova-kernel --target x86_64-unknown-none`: the
production ISO builds the normal kernel only, and diagnostic tests build
individual feature variants in temporary images. It does not require a C compiler
for external dependencies: the workspace has no non-workspace crates. A base
image still needs ordinary shell utilities and certificates for `rustup`.

## 2. Host platform differences

| Environment | Tooling | QEMU and display | Main constraints |
| --- | --- | --- | --- |
| Windows 10/11 (primary host) | PowerShell launchers delegate to `core/cli.py`; needs Python, MSYS2 `xorriso`, QEMU installer | Native QEMU window works; CI pins QEMU package 2026.8.11 (QEMU 11.1.0) on Windows | Native workflow is the owner's primary path. A container needs Docker Desktop or another runtime with WSL2. |
| Linux | POSIX launcher; `python3`, `xorriso`, `qemu-system-x86` from packages | Native QEMU window or headless; CI runs Ubuntu QEMU | Closest to the container environment and Ubuntu CI. |
| macOS | POSIX launcher; Homebrew `xorriso` and `qemu` | Intel and Apple silicon run x86-64 QEMU under emulation; native window works | CI covers host checks only. A Linux container on Apple silicon adds another emulation layer and is slower. |
| Linux container | POSIX launcher; exact package list in the image | Headless `boot-test` works with TCG; `nova vm` needs display forwarding | Reproducible and isolated, but adds Docker, image maintenance and a second environment to document. |

The QEMU boot harness is headless: it passes `-display none`, captures serial
output to a file, and drives the monitor through standard input. It does not
enable KVM or request host acceleration. When no accelerator such as KVM is
available, as on Linux CI or in an ordinary container, QEMU uses software
emulation (TCG), which is adequate for the seven-test sequential suite but slower for
interactive use. `nova vm` is different: it launches a graphical
QEMU with no explicit display option, so it needs a working display server.
A container should be treated as headless for boot tests unless display
forwarding is configured deliberately.

CPU time and timing can differ in a container. The boot harness has explicit
timeouts and minimum preemption counts, so container runs must still pass the
same markers and thresholds. A pass in a container does not replace the host
checks on Windows, Linux and macOS, and does not test physical hardware.

## 3. Advantages

- One reproducible Linux environment matches the Ubuntu CI tool set and POSIX
  launcher without requiring MSYS2 or a separate QEMU install on Windows.
- Toolchain drift is reduced: the image provides `rustup`, and
  `rust-toolchain.toml` remains the single source of truth for components and
  the bare-metal target.
- Onboarding is shorter: open the folder, accept the container, run
  `sh scripts/unix/nova.sh env`, then the normal commands.
- The container isolates build dependencies and avoids changing the host's
  Rust or Python installation.
- OVMF and Limine are already tracked, so boot tests need no network access
  after image build.

## 4. Disadvantages and maintenance

- **New dependency.** Contributors without Docker or Podman cannot use it.
  Windows users must have a working container backend; the container does not
  replace the native primary workflow.
- **Not a substitute for host coverage.** It cannot test the PowerShell
  launchers, macOS host behavior or physical hardware. Windows and macOS host
  checks remain necessary.
- **Display limits.** Graphical `nova vm` requires X11 or Wayland forwarding
  and host-side setup. Headless `boot-test` is reliable without it.
- **Emulation speed.** TCG is slower than native virtualisation. Long QEMU
  runs and timing-sensitive tests can take more wall-clock time.
- **Image maintenance.** Base image updates, distribution package versions
  (`xorriso`, QEMU), Rust stable updates and extension changes need periodic
  review. The GitHub Linux job also installs distribution QEMU with `apt`, so
  drift between the container and CI must be checked when upgrading.
- **Image size and supply chain.** A QEMU-capable image is larger than a
  toolchain-only image. The base image and packages should come from trusted
  distributions and be pinned to an explicit tag or digest.
- **Scope creep.** Installing every recommended VS Code extension from
  `.vscode/extensions.json` into the image would add unrelated language and
  tooling weight. Keep container extensions minimal.
- **Maintenance ownership.** Every addition needs an owner who rebuilds and
  verifies it. Without that, a stale container becomes a misleading second
  supported path.

## 5. Recommendation

**Conditional recommendation: add one optional, minimal Linux Dev Container
after owner approval, and keep the native Windows, Linux and macOS workflows as
first-class supported paths.** Do not make the container the default host, and
do not require it in CI.

A container is worthwhile if the owner wants a repeatable Linux environment
for headless host checks and QEMU boot tests on any desktop OS. It is not
needed for Kernel v1 closeout, and the repository is already reproducible from
documented host tools. If the owner does not want another environment to
maintain, the correct choice is to keep the current native workflow and add no
container files.

### Proposed minimal configuration outline (evaluation only)

If approved, use one shared configuration with this shape:

```text
.devcontainer/
  devcontainer.json        VS Code / Dev Container metadata
  Dockerfile               Reproducible Linux environment
```

Outline, not files:

- Base image: Debian stable (slim) or Ubuntu LTS, pinned to an explicit tag or
  digest. Debian stable is preferred for a small, stable base; Ubuntu LTS is
  closer to the GitHub `ubuntu-latest` runner.
- Packages: `ca-certificates`, `curl`, `git`, `python3`, `xorriso`,
  `qemu-system-x86`, and basic shell utilities. Add `gdb` only if a debugger
  workflow is approved.
- Rust: install `rustup` in the image and pre-install the stable toolchain with
  `rustfmt`, `clippy` and `x86_64-unknown-none`; keep `rust-toolchain.toml`
  authoritative and do not duplicate a pinned Rust version in two places.
- User: non-root user with configurable UID/GID to avoid root-owned files in
  the mounted workspace.
- VS Code: install only `rust-lang.rust-analyzer` by default; leave optional
  extensions to each developer.
- Validation hook: run `python3 -m compileall -q core` and
  `sh scripts/unix/nova.sh env` after creation. Do not run QEMU automatically
  on open.
- Runtime: no `privileged` container, no required `/dev/kvm`, no host network.
  The workspace is mounted at a container path; no machine-specific host path
  goes into tracked files.
- QEMU GUI: headless only by default. If the owner needs `nova vm`, document
  explicit X11 or Wayland socket forwarding instead of assuming it works.

### Questions requiring owner approval

1. **Add a shared container or keep native-only?**
   - Recommended: add an optional `.devcontainer/` after approval, with native
     workflows unchanged.
   - Alternative: no container files; keep host setup documentation only.
   - Consequences: adding files creates a maintained environment and a public
     expectation that it builds; not adding keeps the repository smaller and
     avoids Docker support questions. This is the primary approval decision.
2. **Base distribution and scope.**
   - Recommended: Debian stable slim with headless QEMU and no GUI forwarding.
   - Alternative: Ubuntu LTS closer to CI, or Debian/Ubuntu with X11/Wayland
     forwarding for `nova vm`.
   - Consequences: Debian stable is smaller and slower-moving; Ubuntu matches
     CI more closely; GUI forwarding adds host-specific socket and environment
     configuration and is harder to verify across Windows, macOS and Linux.
3. **Include debugger tooling in the container now?**
   - Recommended: no; add `gdb` only when a tracked kernel debug workflow
     (QEMU `-s -S`, symbols, launch configuration) exists.
   - Alternative: include `gdb` and optional extensions immediately.
   - Consequences: adding it early increases image size without a tested debug
     procedure; deferring keeps the container focused on the checks the
     repository actually runs.

## 6. `.gitignore` and local state

Current `.gitignore` already ignores `/target/`, `**/target/`, `/build/`,
Python bytecode, `.env*`, editor swap files and OS metadata. Container images
and container runtimes keep their state outside the repository, and VS Code
server state lives outside the workspace. No `.gitignore` change is needed for
this evaluation.

If a container is approved later:

- Track the shared `.devcontainer/` files; do not ignore the directory itself.
- If local-only overrides are needed, ignore only a narrow pattern such as
  `.devcontainer/*.local.json`, documented next to the shared files. Do not add
  broad ignore rules for editor or container state.
- Do not put host-specific absolute paths, user names, display sockets or
  credentials into tracked container or workspace files.

[Back to top](#nova-os-dev-container-evaluation)
