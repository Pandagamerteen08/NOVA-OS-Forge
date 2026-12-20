# NOVA Development Trust Root

`nova-dev-root.pub` is the public, development-only trust anchor used to
validate signed NOVA development payloads (`.nexe`, `.nlib`, `.ndrv`, `.npkg`
and repository metadata) while the production key ceremony remains outside
this milestone. The matching private key is kept outside Git and must never be
committed or copied into the repository.

## Format

The file is UTF-8 text with one `key=value` field per line:

```text
NOVA-TRUST-V1
key_id=1894866988
public_key=d09e24e00cccec14e53503fa76f33c9d006bbfcdff1423d77eedaa5c8d13e3d7
purposes=127
valid_from=0
valid_until=4294967295
```

| Field | Meaning |
| --- | --- |
| `NOVA-TRUST-V1` | Required format marker on the first line. |
| `key_id` | Non-zero key identifier derived by `nova-devtools` from the first four bytes of SHA-256 over the 32-byte Ed25519 public key, in little-endian order. |
| `public_key` | 64 lowercase hexadecimal characters encoding the 32-byte Ed25519 verifying key. |
| `purposes` | Bit mask of allowed key purposes from `crates/formats/src/crypto.rs`: `system=1`, `app=2`, `package=4`, `driver=8`, `repo=16`, `stable=32`, `dev=64`, `test=128`. `127` permits all purposes except the explicit test-only bit. |
| `valid_from` | Inclusive validity start tick; `0` means valid from the start of the development epoch. |
| `valid_until` | Exclusive validity end tick; `4294967295` is the development upper bound. |

This record identifies a development/test root only. Production releases must
use an owner-controlled offline private key and a separately reviewed trust
record; neither is present in this repository. The development root was rotated
on 2026-12-19 (new `key_id=1894866988`) after the previous external development
key file was removed during log cleanup; the matching new private key stays
external to the repository and the CI secret `NOVA_DEV_SIGNING_KEY` uses it.
Only this development anchor changed; no production key or trust mechanism was
altered. The `nova-devtools` test
`dev_root_public_metadata_matches_derived_key_id` validates the key ID,
public-key encoding, purpose mask and validity fields.
