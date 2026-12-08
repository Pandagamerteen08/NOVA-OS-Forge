$ErrorActionPreference = 'Stop'

Write-Host 'Checking the NOVA OS Rust workspace...' -ForegroundColor Cyan
cargo check --workspace

if ($LASTEXITCODE -ne 0) {
    throw "Cargo check failed with exit code $LASTEXITCODE."
}

Write-Host 'Checking the freestanding x86-64 Rust target...' -ForegroundColor Cyan
cargo check --workspace --target x86_64-unknown-none

if ($LASTEXITCODE -ne 0) {
    throw "Freestanding target check failed with exit code $LASTEXITCODE."
}

Write-Host 'Host and freestanding workspace checks completed.' -ForegroundColor Green
Write-Host 'These checks do not produce a bootable kernel or image.'
