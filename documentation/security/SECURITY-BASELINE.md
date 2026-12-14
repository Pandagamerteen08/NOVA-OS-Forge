# NOVA OS Security Baseline

This document records engineering goals. It is not a security certification.

## Kernel and memory safety

- Prefer safe Rust.
- Keep unsafe blocks small and documented.
- Validate pointer, length, and alignment assumptions.
- Use checked arithmetic for sizes and offsets.
- Separate user and kernel memory when implemented.
- Define clear ownership for DMA and device memory.

## Privilege boundaries

- Define kernel/user boundaries.
- Keep privileged interfaces narrow.
- Apply least privilege to services and applications.
- Require authorization for destructive storage operations.
- Do not allow ordinary applications to terminate protected processes.

### Implemented controls (K4.10 to K4.15)

These controls are implemented and QEMU-tested against deterministic test
processes. They are not a certification and do not cover general applications.

- Ring 3 runs through a DPL 3 `int 0x80` gate. Kernel image and HHDM mappings
  remain supervisor-only in every process root.
- ELF64 input is validated with checked arithmetic and rejected before mapping
  on bad identity, type, architecture, bounds, alignment, address, permission
  or entry point.
- User buffers are never dereferenced directly. Every page in the range must be
  present, user-accessible and, for a write, writable. Kernel, noncanonical and
  unmapped pointers return defined errors.
- W^X is enforced per page: W+X ELF segments are rejected, code is read-only
  and executable, and data and stacks are NX.
- Ring-3 faults with a live loaded process are contained and recorded. Ring-0
  faults remain fatal and are never reported as user errors.
- Process teardown releases only owned user data and table frames. Shared
  kernel frames are excluded by construction.

Limits: one processor, sequential user execution, kernel mapped in every user
space (no KPTI), no process-creation call, no signals, no filesystem loader,
no MAC or capability model. Every process has the same syscall rights.

## Storage safety

- Validate partition tables and filesystem metadata. The read-only GPT
  validator checks both copies, CRCs, bounds, overlaps and GUID uniqueness
  before reporting a partition; see
  [../storage/GPT.md](../storage/GPT.md).
- Publish a partition set only when the whole selected entry array passed.
  The parser fills a bounded caller-owned list and leaves it empty on every
  error, so a partial scan cannot be mistaken for a validated table.
- Make a validated partition a distinct type. `gpt::PartitionEntry` has
  private fields and only the parser builds it, so a caller cannot pass an
  arbitrary range off as a partition. A separate generic `BlockRange` makes no
  GPT claim and may cover GPT metadata; it must not be used as a partition.
- Validate FAT volume metadata before it can be used. The read-only FAT
  validator checks the boot sector, variant, checked geometry, FAT capacity,
  FAT32 extended fields, FSInfo and backup boot sector through a bounded
  partition view, and returns a private-field result only on success; see
  [../storage/FAT-VALIDATION.md](../storage/FAT-VALIDATION.md).
- Read FAT entries only through the validated table layer. Every table read
  uses the same bounded partition view, is checked against the declared FAT
  region and entry capacity, and preserves partition-relative and absolute
  LBAs plus the original transport error.
- Bound every cluster chain by the validated data-cluster count. A cycle or an
  over-long chain must return a traversal-limit error, never loop or allocate a
  visited set proportional to attacker-controlled input. Free, reserved, bad
  and out-of-range next clusters are errors, not chain continuations.
- Select a FAT copy deterministically: copy 0 for FAT12, FAT16 and mirrored
  FAT32; the validated active copy when FAT32 mirroring is disabled. Do not
  compare, trust or repair copies silently.
- Do not treat FAT metadata or table validation as mounting. Neither layer reads
  a directory entry or file data, and neither has a write method.
- Preserve device failures. A transport error keeps its failing LBA and the
  original device error, and is never reported as a malformed table.
- Keep the storage path read-only until writes have power-loss, partial-write
  and corruption tests.
- Avoid writing to a disk before the user confirms the target.
- Make destructive installer operations explicit.
- Provide recovery and diagnostic paths.
- Test power-loss and interrupted-write behavior.

## Drivers

- Validate device-provided data.
- Track resource ownership and cleanup.
- Isolate failures where practical.
- Do not treat untrusted device firmware or data as trusted input.

## Updates and supply chain

- Review dependency licenses and provenance.
- Pin and audit dependencies as the project matures.
- Design authenticated update delivery before public releases.
- Avoid silently executing downloaded code.

## Reporting

Security features must be described according to their actual implementation
and test status. A design document is not evidence that a control exists.

[Back to top](#nova-os-security-baseline)
