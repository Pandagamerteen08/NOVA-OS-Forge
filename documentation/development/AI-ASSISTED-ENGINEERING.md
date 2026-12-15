# NOVA OS AI-Assisted Engineering Policy

**Status:** Active working policy.
**Last updated:** 2026-12-15.
**Applies to:** every contributor and every AI coding agent working in this
repository.

This document defines how NOVA OS uses AI coding agents without lowering its
engineering standards. [`../../AGENTS.md`](../../AGENTS.md) is the short,
durable instruction file. The enforced rules remain in
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](REPOSITORY-AND-ENGINEERING-STANDARDS.md)
and the scripts under `core/`; this policy explains how people and agents
organize work around them.

AI-generated code is held to the same standards as manually written code. It
needs the same design, tests, review, documentation and honest reporting. The
number of agents, generated lines or completed tasks is **not** evidence of
software quality.

---

## 1. Instruction loading and client differences

- Root [`AGENTS.md`](../../AGENTS.md) is the shared project instruction file.
  Read it at the start of every task. If your client does not load it
  automatically, open it yourself before inspecting or editing files.
- Freebuff's public documentation says root `AGENTS.md` is its instruction
  file (then `CLAUDE.md` if `AGENTS.md` is empty). Desktop project
  instructions are off by default until the user enables them, and content
  past 64,000 characters is truncated. Check the setting if instructions seem
  ignored.
- `AGENTS.md` is used by many common coding agents, including Codex, GitHub
  Copilot and others listed by the AGENTS.md project. Support is not universal:
  some clients prefer `CLAUDE.md` when it exists, and some (for example Gemini
  CLI or Aider) need explicit configuration. Do not assume automatic loading.
- The coordinator must tell every agent to read `AGENTS.md` and must include the
  rule in each assignment brief. Keep `AGENTS.md` short and link to deeper
  documents instead of duplicating manuals. Add a nested `AGENTS.md` only when
  a subsystem has genuinely specialized rules that cannot stay in the root
  file.

Public references checked on 2026-12-15:

- Freebuff, "Project instructions and rules":
  <https://docs.freebuff.page/project-rules/>
- AGENTS.md format and supported-agent list: <https://agents.md/>
- OpenAI Codex AGENTS.md guide:
  <https://developers.openai.com/codex/guides/agents-md>

These references can change. Treat the repository scripts and source as the
authority for build and test commands.

---

## 2. Roles and responsibilities

One person or agent owns each file at a time. A person may hold more than one
role on a small change, but the author of a meaningful change must not be its
only independent reviewer.

| Role | Responsibilities |
| --- | --- |
| **Coordinator / integrator** | Defines scope, records the baseline Git state, assigns non-overlapping file ownership, sets dependency order, owns shared-file decisions, integrates patches, resolves conflicts, runs combined verification, manages commits/pushes when authorized, and writes the final report. |
| **Implementer** | Owns assigned files. Reads `AGENTS.md` and relevant canonical docs, makes the smallest coherent change, adds or updates tests, runs scoped checks, reports failures and limits, and does not edit sibling-owned files. |
| **Independent reviewer** | Reviews the changed code and tests against the request and repository rules. Checks correctness, failure paths, resource cleanup, interrupt-state and memory-safety assumptions, test quality and documentation claims. Must not approve their own change. |
| **Security reviewer** | Reviews changes touching `unsafe`, syscall entry, user pointers, privilege levels, page tables, heap locking, parsers, interrupt routing, DMA or other trust boundaries. Reports findings by severity. Can be combined with the independent reviewer role only when the review is sufficiently independent; high-risk changes should have a dedicated security review. |
| **Test owner** | Owns the tests and harness changes for the task: markers, assertions, fixtures, negative cases and evidence output. Ensures tests check meaningful behavior and independently validate results. Does not weaken tests to obtain a pass. |
| **Documentation owner** | Owns the affected canonical documents, links, generated summaries and evidence labels. Keeps implemented, host-tested, QEMU-tested, CI-verified, physically tested and deferred claims separate. |

The coordinator owns all shared files unless explicitly delegated:
`README.md`, `PROJECT-STATUS.md`, `ROADMAP.md`, `CHANGELOG.md`,
`documentation/README.md`, shared harness/manifests, CI workflows, workspace
manifests and `Cargo.lock`.

---

## 3. Parallel work and dependency order

Parallel work is useful only when assignments are independent. The coordinator
should use as many agents as can be given disjoint files and safely integrated,
not a fixed quota.

1. **Establish baseline.** Check `git status`, branch, local commits, remote
   `main`, and uncommitted changes. Never discard uncommitted work.
2. **Set scope and boundaries.** Write down the goal, non-goals, owned files
   and dependencies for each assignment. Tell each agent what it must not
   touch.
3. **Run independent work in parallel.** Examples: read-only kernel audit,
   documentation reconciliation in separate files, workflow/instruction files,
   and artifact-policy analysis. Avoid parallel edits to one file or tightly
   coupled source files.
4. **Sequence dependent work.** Implement source changes before final test
   evidence; run tests before writing evidence documents; update generated
   language counts after staging source changes; integrate before final review.
5. **Integrate centrally.** The coordinator applies or merges all work, checks
   the combined diff, and runs checks on the combined tree.
6. **Review and finalize.** Independent review happens after integration (and
   for critical work, before commit). Fix findings and rerun affected checks.

Do not start a second agent on a file until the first owner has finished or
handed off. Agents must report needed changes in sibling-owned files rather
than making them silently.

---

## 4. Standard workflow

1. **Baseline and read.** Confirm repository state. Read `AGENTS.md`, the
   request, the relevant subsystem document and the standards.
2. **Design in scope.** Prefer the simplest design that fits the existing
   architecture. Do not expand the kernel or add unrelated subsystems.
3. **Implement with tests.** Keep changes coherent. Add regression tests for
   defects. Document every `unsafe` invariant and any changed interrupt or
   resource assumption.
4. **Run the required checks.** Use the command set in `AGENTS.md`. Run the
   smallest relevant checks during development, then the full required set
   before declaring completion. Boot-affecting changes need QEMU evidence.
5. **Independent review.** A reviewer inspects the diff, failure paths, tests
   and claims. Record findings by severity and resolve them. Do not hide a
   defect by changing documentation.
6. **Integrate and verify again.** The coordinator checks the combined tree,
   runs combined tests/Clippy/format/structure checks, and validates
   documentation links.
7. **Commit and synchronize.** When authorized, commit coherent changes with
   conventional prefixes. Push only when the owner asks. Confirm the remote SHA
   and the CI result for the pushed commit.
8. **Report honestly.** State exact commands and results, commit/ISO hashes,
   review outcome, limitations and decisions still needed.

---

## 5. Human approval points

The following decisions need explicit owner approval before the agent acts.
If approval was not given, leave the workspace unchanged and report the
decision needed.

- Promoting a candidate to known-good or replacing, moving, overwriting or
  deleting `build/known-good/` or its ISO. Never promote from an AI workflow
  by default.
- Editing protected paths: `tools/` (including `tools/limine/limine.c`),
  `licenses/`, `LICENSE`, legal/trademark/SPDX text, `CODEOWNERS`,
  `SECURITY.md`, or `build/ovmf-vars.fd`. A protected-path exception must be
  recorded in the commit message.
- Adding or changing dependencies, changing the toolchain or target, or
  changing `Cargo.lock` for a non-trivial dependency decision.
- Major architecture, boot, memory-model, syscall-ABI, security-model or scope
  changes; broad directory reorganization; removing documentation or assets;
  adding a new top-level subsystem or service.
- Weakening or removing CI checks, tests, security policy or required markers.
- Destructive operations: force push, history rewrite, hard reset, deleting
  untracked user files, changing physical disks, publishing releases or
  changing repository visibility.
- Claiming physical-hardware validation or changing the public readiness
  classification without evidence.

Allowed ordinary work (editing source/tests/docs within an assigned scope,
running builds and tests, inspecting logs) does not need a new approval when
the owner has assigned that work. Commit and push authority still follows the
assignment and `AGENTS.md`.

---

## 6. Shared files and conflict handling

- A shared file has one owner at a time. The coordinator assigns ownership
  before work starts.
- Agents read the current file content before editing and re-read before
  retrying after a sibling edit. Never replace a whole file to get around a
  conflict.
- When a change requires a shared file owned by the coordinator, the agent
  reports the exact proposed change and evidence; the coordinator applies it.
- If two agents disagree, compare the evidence against the request and the
  repository standards. Prefer the smallest in-scope, reversible option.
  Security findings take priority over convenience. The coordinator or owner
  decides unresolved questions and records the decision in the task record or
  canonical document.
- Conflicting writes are a process failure. Stop, inspect the combined diff,
  reconcile the changes and record what was lost or changed.

---

## 7. Review and security review

- Every meaningful code change needs an independent review before finalization.
  Kernel runtime, syscall, memory-management, interrupt, storage-parser,
  input-driver and build/harness changes are always meaningful.
- Security review is required for `unsafe`, user/kernel boundaries, pointer or
  buffer validation, privilege transitions, page-table permissions, interrupt
  state, heap synchronization, DMA limits, external-input parsers and artifact
  integrity logic.
- Reviewers inspect the actual diff and source, not only the author's summary.
  They check failure paths, cleanup and reclamation, error/rollback behavior,
  overflow and bounds handling, interrupt-state assumptions, test strength and
  documentation accuracy.
- Findings are reported as critical, high, medium or low with file/line
  evidence. Critical and high findings block completion until fixed and
  rechecked. Medium findings are fixed or explicitly accepted by the owner and
  documented. Low findings are fixed or listed as known limitations.
- The author must not be the sole reviewer of their change. A reviewer's
  statement that a check passed is not a substitute for the check output when
  the coordinator can run it.

---

## 8. Preventing invented or overstated results

- Run the command in the current workspace and report what it printed and its
  exit status. Do not rely on memory, expectation or another agent's summary
  for a PASS claim.
- Use only **PASS**, **FAIL** or **NOT RUN** for each check. Never turn NOT RUN,
  a skipped test, a timeout or a missing tool into PASS.
- Do not invent test counts, log markers, commit hashes, ISO hashes, CI run IDs,
  job results, agent counts or concurrency numbers. If you did not see it, say
  so.
- Host tests do not prove QEMU behavior. QEMU does not prove physical-hardware
  behavior. A serial log does not prove screen layout. A CI configuration file
  does not prove a CI run passed.
- When tools or network access are unavailable, report the limitation and what
  remains unverified.
- Evidence must be reproducible: name the commit, command, artifact hash and
  result. Keep raw logs outside tracked paths unless the project intentionally
  tracks the evidence.
- Do not hide defects by editing documentation, weakening assertions or
  changing markers. Fix the cause, add a regression test where practical and
  rerun the relevant checks.

---

## 9. Tracking AI-generated changes and verification

AI-assisted work must be traceable without turning the repository into a diary
of every prompt. Use this minimum record in the task report, pull request or
commit/PR notes:

| Item | What to record |
| --- | --- |
| Agent role and scope | Which role worked on which files; the coordinator and independent reviewer names/roles. |
| Change summary | What changed and why; any design or scope decision. |
| Verification | Exact commands with PASS/FAIL/NOT RUN and observed output summary; QEMU/CI evidence where applicable. |
| Review | Reviewer findings and how each was resolved; any accepted limitation. |
| Artifacts | Commit SHA, ISO size/SHA-256 if built, CI run ID if confirmed. |
| Limits | Unfinished work, untested environments, deferred items and open owner decisions. |

- Commit messages describe the change and reason in the normal repository
  style. If a coordinator uses an AI assistant, note AI assistance in the pull
  request or closeout record where the owner wants that provenance; do not
  claim human authorship that did not occur.
- Do not commit agent transcripts, temporary logs, private prompts or generated
  clutter. Track durable decisions in canonical docs and verification evidence
  in the normal reports/CI systems.
- Third-party code and assets follow the repository's third-party inventory
  and licence rules regardless of how they were found or generated.

---

## 10. Default team topology

Scale the team to the independent work and review capacity, not to a target
agent count. A practical default:

- **Small documentation or configuration change:** coordinator + one implementer
  or documentation owner + an independent link/structure reviewer.
- **Normal code change:** one implementer, one independent reviewer (with a
  test owner when the harness changes), one documentation owner where claims or
  canonical docs change, and the coordinator as integrator.
- **Kernel runtime, security or low-level change:** two or more implementers
  with disjoint files when work splits cleanly, a dedicated security reviewer,
  an independent code reviewer, a test/harness owner and the coordinator.
- **Broad, multi-subsystem program:** coordinator plus parallel implementers
  limited to disjoint file ownership, specialist reviewers for critical areas,
  documentation owners and a final independent integration reviewer. Keep the
  number of simultaneous writers below the coordinator's ability to inspect
  and integrate every change.

The largest concurrency a team can use is the number of genuinely independent,
non-overlapping workstreams that can be verified. Do not spawn extra agents to
inflate activity.

---

## 11. Completion checklist

Before an AI-assisted task is called complete:

- [ ] Baseline and final Git state were checked; uncommitted work was
      preserved.
- [ ] Every agent read `AGENTS.md`; file ownership did not overlap.
- [ ] Changes are in scope, match the architecture and contain no silent
      dependency or toolchain changes.
- [ ] Required Rust checks and repository verification ran, with exact results
      recorded.
- [ ] Boot-affecting changes have a QEMU run on the candidate ISO; known-good
      artifacts are untouched.
- [ ] Every `unsafe` block or changed low-level invariant is justified and
      documented.
- [ ] Independent review (and security review where required) is complete and
      findings are resolved or recorded.
- [ ] Documentation, status labels, relative links and generated language
      counts are current.
- [ ] The report says PASS / FAIL / NOT RUN honestly, lists hashes actually
      observed and states what could not be tested.
- [ ] Owner decisions still needed are written down instead of guessed.

---

[Back to top](#nova-os-ai-assisted-engineering-policy)
