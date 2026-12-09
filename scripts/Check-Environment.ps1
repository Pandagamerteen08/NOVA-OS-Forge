
$ErrorActionPreference = 'Stop'

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '       NOVA OS WORKSPACE CHECK' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan

$Cargo = Get-Command cargo -ErrorAction Stop

# ============================================================
# CHECK 1: WINDOWS HOST-COMPATIBLE CRATES
# ============================================================

Write-Host ''
Write-Host '[1/2] Checking Windows-host-compatible workspace crates...' -ForegroundColor Cyan

& $Cargo.Source check --workspace --exclude nova-kernel

if ($LASTEXITCODE -ne 0) {
    throw "Windows host workspace check failed with exit code $LASTEXITCODE."
}

Write-Host '[PASS] Windows host workspace check' -ForegroundColor Green

# ============================================================
# CHECK 2: FREESTANDING X86-64 WORKSPACE
# ============================================================

Write-Host ''
Write-Host '[2/2] Checking freestanding x86-64 workspace...' -ForegroundColor Cyan

& $Cargo.Source check --workspace --target x86_64-unknown-none

if ($LASTEXITCODE -ne 0) {
    throw "Freestanding x86-64 workspace check failed with exit code $LASTEXITCODE."
}

Write-Host '[PASS] Freestanding x86-64 workspace check' -ForegroundColor Green

# ============================================================
# SUMMARY
# ============================================================

Write-Host ''
Write-Host '========================================' -ForegroundColor Green
Write-Host '       WORKSPACE CHECK PASSED' -ForegroundColor Green
Write-Host '========================================' -ForegroundColor Green

Write-Host 'Windows-host-compatible crates: PASS'
Write-Host 'Freestanding x86-64 workspace: PASS'
Write-Host ''
Write-Host 'Note: This check does not generate a bootable ISO.'
