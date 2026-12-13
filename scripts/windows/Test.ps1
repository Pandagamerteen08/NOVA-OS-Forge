$ErrorActionPreference = 'Stop'

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location -LiteralPath $ProjectRoot

# ============================================================
# NOVA OS WORKSPACE TESTS
# ============================================================
# Runs the host-side Rust test suite for every workspace crate.
# The kernel binary is freestanding and has no host test harness.

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '       NOVA OS WORKSPACE TESTS' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan

$Cargo = Get-Command cargo -ErrorAction Stop

Write-Host ''
Write-Host 'Running cargo test --workspace...' -ForegroundColor Cyan

& $Cargo.Source test --workspace

if ($LASTEXITCODE -ne 0) {
    Write-Host ''
    Write-Host '========================================' -ForegroundColor Red
    Write-Host '        WORKSPACE TESTS FAILED' -ForegroundColor Red
    Write-Host '========================================' -ForegroundColor Red
    exit $LASTEXITCODE
}

Write-Host ''
Write-Host '========================================' -ForegroundColor Green
Write-Host '       WORKSPACE TESTS PASSED' -ForegroundColor Green
Write-Host '========================================' -ForegroundColor Green

exit 0
