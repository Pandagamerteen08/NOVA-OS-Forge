# Pull request

## Summary

<!-- What changes, and why. Keep it to a few lines. -->

## Scope

- [ ] This changes development tooling or documentation only
- [ ] This changes kernel or crate source (say which crate):
- [ ] This changes build or boot behaviour

## Tests run

<!-- Paste the exact commands and their result. Write NOT RUN if you did not run one. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo check --workspace --exclude nova-kernel`
- [ ] `cargo check --workspace --target x86_64-unknown-none`
- [ ] `cargo test --workspace --exclude nova-kernel`
- [ ] `nova verify`
- [ ] ISO build
- [ ] QEMU boot test

## Documentation

- [ ] README or other documentation is updated, or no update is needed
- [ ] No secrets, tokens or private data are included
- [ ] The Windows launcher `scripts/windows/nova.ps1` and the nine task scripts in `scripts/windows/` still work on Windows, or this pull request explains why they changed

## Related issue

Closes #
