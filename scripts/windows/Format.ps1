[CmdletBinding()]
param(
    [switch]$Fix
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS FORMATTING
# ============================================================
# Without -Fix this script only checks formatting.
# With -Fix it rewrites the workspace sources.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$Cargo = Get-Command cargo -ErrorAction Stop

Push-Location -LiteralPath $ProjectRoot

try {
    if ($Fix) {
        Write-Host 'Applying Rust formatting...' -ForegroundColor Cyan
        & $Cargo.Source fmt --all

        if ($LASTEXITCODE -ne 0) {
            throw "cargo fmt failed with exit code $LASTEXITCODE."
        }

        Write-Host '[PASS] Formatting applied' -ForegroundColor Green
        exit 0
    }

    Write-Host 'Checking Rust formatting...' -ForegroundColor Cyan
    & $Cargo.Source fmt --all -- --check

    if ($LASTEXITCODE -ne 0) {
        Write-Host '[FAIL] Formatting check failed. Run scripts\windows\Format.ps1 -Fix to apply formatting.' -ForegroundColor Red
        exit $LASTEXITCODE
    }

    Write-Host '[PASS] Formatting check' -ForegroundColor Green
    exit 0
}
finally {
    Pop-Location
}
