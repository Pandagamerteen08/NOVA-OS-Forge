[CmdletBinding()]
param(
    [switch]$IncludeTarget,
    [switch]$IncludeReports,
    [switch]$Preview
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS SAFE CLEAN
# ============================================================
# Removes only disposable generated files.
#
# Always preserved:
#   build\known-good\              known-working ISO backup
#   build\*.iso                    previous working ISO at the old location
#   build\candidate\*.iso          current candidate ISO and its checksum
#   build\ovmf-vars.fd             local OVMF variable store
#   build\reports\latest-build.txt latest build report
#   build\reports\initial-inventory.txt
#   tools\ and all source files
#
# This script never removes the whole build directory.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$BuildRoot = Join-Path $ProjectRoot 'build'

function Remove-GeneratedItem {
    param(
        [string]$Path,
        [string]$Label
    )

    if (-not (Test-Path -LiteralPath $Path)) {
        return
    }

    if ($Preview) {
        Write-Host "[PREVIEW] Would remove $Label" -ForegroundColor Yellow
        return
    }

    Remove-Item -LiteralPath $Path -Recurse -Force
    Write-Host "[REMOVED] $Label" -ForegroundColor Yellow
}

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '        NOVA OS SAFE CLEAN' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan

if ($Preview) {
    Write-Host 'Preview mode: no file is removed.'
}

# ============================================================
# DISPOSABLE BUILD STAGING
# ============================================================

Remove-GeneratedItem -Path (Join-Path $BuildRoot 'candidate\iso-root') -Label 'build\candidate\iso-root'
Remove-GeneratedItem -Path (Join-Path $BuildRoot 'nova-iso-root') -Label 'build\nova-iso-root'

Get-ChildItem -LiteralPath (Join-Path $BuildRoot 'candidate') -Filter '*-building.iso' -File -ErrorAction SilentlyContinue |
    ForEach-Object {
        Remove-GeneratedItem -Path $_.FullName -Label "build\candidate\$($_.Name)"
    }

# ============================================================
# OPTIONAL CARGO OUTPUT
# ============================================================

if ($IncludeTarget) {
    Remove-GeneratedItem -Path (Join-Path $ProjectRoot 'target') -Label 'target'
}
else {
    Write-Host '[KEPT] target (use -IncludeTarget to remove the Cargo cache)'
}

# ============================================================
# OPTIONAL BUILD REPORT HISTORY
# ============================================================

if ($IncludeReports) {
    $HistoryRoot = Join-Path $BuildRoot 'reports\history'

    Get-ChildItem -LiteralPath $HistoryRoot -Filter '*.txt' -File -ErrorAction SilentlyContinue |
        ForEach-Object {
            Remove-GeneratedItem -Path $_.FullName -Label "build\reports\history\$($_.Name)"
        }

    Get-ChildItem -LiteralPath (Join-Path $BuildRoot 'reports\qemu') -Filter '*.log' -File -ErrorAction SilentlyContinue |
        ForEach-Object {
            Remove-GeneratedItem -Path $_.FullName -Label "build\reports\qemu\$($_.Name)"
        }
}
else {
    Write-Host '[KEPT] build\reports (use -IncludeReports to remove old reports)'
}

# ============================================================
# REPORT PRESERVED OUTPUTS
# ============================================================

Write-Host ''
Write-Host 'Preserved build outputs:' -ForegroundColor Green

$PreservedFiles = @(
    (Join-Path $BuildRoot 'nova-os-uefi.iso'),
    (Join-Path $BuildRoot 'ovmf-vars.fd'),
    (Join-Path $BuildRoot 'known-good\nova-os-uefi-working.iso'),
    (Join-Path $BuildRoot 'candidate\nova-os-uefi-candidate.iso'),
    (Join-Path $BuildRoot 'candidate\nova-os-uefi-candidate.iso.sha256'),
    (Join-Path $BuildRoot 'candidate\nova-os-uefi-previous.iso'),
    (Join-Path $BuildRoot 'reports\latest-build.txt')
)

$PreservedCount = 0

foreach ($PreservedFile in $PreservedFiles) {
    if (Test-Path -LiteralPath $PreservedFile -PathType Leaf) {
        $Item = Get-Item -LiteralPath $PreservedFile
        Write-Host " - $($Item.FullName) ($($Item.Length) bytes)" -ForegroundColor Green
        $PreservedCount += 1
    }
}

if ($PreservedCount -eq 0) {
    Write-Host ' - No build output is present yet.'
}

Write-Host ''
Write-Host 'Cleanup completed.' -ForegroundColor Green
exit 0
