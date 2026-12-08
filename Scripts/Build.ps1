$ErrorActionPreference = 'Stop'

Write-Host 'Checking the NOVA OS Rust workspace...' -ForegroundColor Cyan
cargo check --workspace

if ($LASTEXITCODE -ne 0) {
    throw "Cargo check failed with exit code $LASTEXITCODE."
}

Write-Host 'Workspace check completed.' -ForegroundColor Green
Write-Host 'This is a host-side workspace check, not a bootable kernel build.'