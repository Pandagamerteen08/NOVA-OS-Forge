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

## Storage safety

- Validate partition tables and filesystem metadata.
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
