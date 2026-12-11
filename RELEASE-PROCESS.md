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
