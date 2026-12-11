# Deployment

NOVA OS has no installer and no supported production deployment. The current
deployment process is a development ISO for QEMU with OVMF.

## Development build

1. Check prerequisites with `sh scripts/nova env` or
   `.\scripts\nova.ps1 env`.
2. Build with `sh scripts/nova build` or `.\scripts\nova.ps1 build`.
3. The candidate ISO is written to
   `build/candidate/nova-os-uefi-candidate.iso`.
4. Run `sh scripts/nova boot-test` or `.\scripts\nova.ps1 boot-test`.

The boot test creates a temporary OVMF variable store. It must not modify the
tracked template at `tools/ovmf/x64/vars.fd`.

## Physical hardware

Do not write an experimental NOVA OS image to a drive that holds needed data.
Physical-hardware deployment is not verified and is not a supported install
path. A hardware report requires evidence of model, firmware, UEFI mode,
CPU, memory and exact boot behavior.

## Distribution

Before distribution, preserve the licence and notice files in
[LICENSES.md](LICENSES.md), [NOTICE](NOTICE) and
[`third-party/INVENTORY.md`](third-party/INVENTORY.md).
Only an owner-approved release process may publish an image or binary.
