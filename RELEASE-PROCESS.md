# Release Process

NOVA OS does not publish versioned releases yet. This process is mandatory
before the first published image or binary and may become more restrictive.

## 1. Decide to release

The owner approves a release tag and target branch. A release may stop if:

- `main` is not at the reviewed and approved commit.
- Formatting, tests or build checks are not recorded as passing.
- The kernel has changed since the last QEMU boot evidence.
- Third-party payloads or licence notices do not match the inventory.
- The changelog, project status or README contains known contradiction.
- Security, privacy or licensing review is unresolved.

## 2. Prepare

1. Update `CHANGELOG.md`, `PROJECT-STATUS.md` and `ROADMAP.md`.
2. Verify that all license and notice files match `third-party/INVENTORY.md`.
3. Run the repository verification and host checks.
4. Build the ISO and calculate SHA-256.
5. Run the QEMU boot test and preserve the serial log.
6. Record exact toolchain, host and firmware versions.

## 3. Stop conditions

Stop the release instead of publishing if a required check fails, if an image
contains untracked changes, if protected payload hashes differ, or if the
release cannot be independently reproduced.

No "release candidate" may be described as supported or production-ready.
Physical-hardware success is not inferred from QEMU success.

## 4. Tag and publish

The owner chooses the tag and exact commit. Publishing should include:

- ISO and SHA-256 file.
- Source archive at the same commit.
- Release notes linked to `CHANGELOG.md`.
- Licence and notice set.
- Known limitations and test evidence.

## 5. After release

Update `PROJECT-STATUS.md`, `CHANGELOG.md` and `CITATION.cff` as appropriate.
Do not modify a published source archive or replace a published checksum.
A corrected artifact uses a new release version or tag.

## 6. Making the repository public

Making the repository public exposes every file and every commit. Run this
checklist first. It needs owner approval like a release.

### History, not just the current tree

1. Read the full history with `git log --all --stat`. A file removed today is
   still readable in an old commit.
2. List every branch, local and remote, and every tag. Delete or archive what
   you do not want public.
3. Search the whole history for keys, tokens, passwords, private paths, email
   addresses you do not want public, and machine names.

### Personal information

4. Review `documentation/hardware/DEVELOPMENT-LAPTOP.md`. It records BIOS,
   PCI identifiers, display and monitor details. Generalize or remove what you
   do not want public.
5. Check every screenshot, log and report under `images/`, `documentation/`
   and `build/reports/` for host names, user names and serial numbers.
6. Check the issue templates. Tell reporters not to post serial numbers,
   unique identifiers or unredacted logs.

### Third-party rights

7. Confirm that `third-party/INVENTORY.md` matches the tracked payloads.
8. Confirm that every licence text in `licenses/` is present and unmodified.
9. Confirm the OVMF position record in `third-party/INVENTORY.md` section 4.

### GitHub settings

10. Turn on private vulnerability reporting, because `SECURITY.md` points
    reporters to it.
11. Turn on Dependabot alerts, secret scanning and push protection.
12. Protect `main`. Require a pull request or a passing check before a merge.
13. Limit Actions permissions to the minimum the workflow needs.
14. Set the repository description and topics.
15. Set the social preview image, if there is one.
16. Confirm the licence label on the repository page. It comes from the first
    bytes of `LICENSE`.

### Documents

17. Confirm that `README.md`, `PROJECT-STATUS.md` and `ROADMAP.md` agree with
    each other and with the code.
18. Confirm that `CHANGELOG.md` and `CITATION.cff` are current.
19. Confirm that every document referenced by `documentation/README.md`
    exists.

Do not switch the repository to public while any item fails.
