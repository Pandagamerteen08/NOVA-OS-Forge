# Validation Results - 2026-12-11

> **Later status, 2026-12-11:** the Clippy lint below was fixed in
> `crates/memory/src/frame.rs`, and run 72 passed every job on `main` at commit
> `80cbd31`. Keep this page as the record of run 48. Read run 72 for the current
> state.

This file records what GitHub Actions actually reported for branch
`infrastructure/cross-platform-tooling`. It replaces section 5 of
[`INFRASTRUCTURE-AUDIT-2026-12-11.md`](INFRASTRUCTURE-AUDIT-2026-12-11.md), which was
written before the first workflow run and therefore lists the checks as not run.

Workflow: [NOVA OS Validation, run 48](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/runs/48701674372)
on commit `55e3038`.

## Job results

| Job | Result | Notes |
| --- | --- | --- |
| Host checks (ubuntu-latest) | failure | Every step passed except Clippy |
| Host checks (macos-latest) | failure | Every step passed except Clippy |
| Host checks (windows-latest) | failure | Every step passed except Clippy |
| QEMU boot validation (Linux) | success | ISO built, QEMU boot passed |
| QEMU boot validation (Windows) | see run page | Long-running; result is on the run page |
| FreeBSD tooling check (advisory) | see run page | Advisory; result is on the run page |

Steps that passed on all three hosts: Python syntax (`compileall`), `nova --help`,
`cargo check --workspace --exclude nova-kernel`,
`cargo check --workspace --target x86_64-unknown-none`, `cargo fmt --all -- --check`,
`cargo test --workspace --exclude nova-kernel`, and `nova verify`.

This is the first run in which the shared tooling executed on macOS and Windows as
well as Linux, so the Python entry points, the task command set and the structure
verification are confirmed on all three hosts.

## The Clippy failure

The job failure is one lint, in test code of a crate this change does not touch:

```text
error: manually reimplementing `div_ceil`
   --> crates/memory/src/frame.rs:603:30
    |
603 |         const WORDS: usize = (FRAMES + BITS_PER_WORD - 1) / BITS_PER_WORD;
    |                              ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
    = note: `-D clippy::manual-div-ceil` implied by `-D warnings`
```

The line is inside the `supports_more_than_four_gibibytes_of_usable_memory` test.
The suggested fix is:

```rust
const WORDS: usize = FRAMES.div_ceil(BITS_PER_WORD);
```

This lint is not caused by the new tooling: the previous Windows workflow ran the
same command on the same file. It was not applied here because the change touches
kernel source, which this task was scoped to preserve, and the file is too large to
replace byte-for-byte from this environment. Apply it locally, or approve it and it
can be made in a separate commit.

Nothing was weakened to hide this: the Clippy gate is unchanged and still fails the
job.
