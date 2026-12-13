$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS GRAPHICAL QEMU VIRTUAL MACHINE
# ============================================================

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$BuildRoot = Join-Path $ProjectRoot 'build'
$ReportsRoot = Join-Path $BuildRoot 'reports\qemu'

$IsoPath = Join-Path $BuildRoot 'candidate\nova-os-uefi-candidate.iso'

$CodeFirmware = Join-Path $ProjectRoot 'tools\ovmf\x64\code.fd'
$VarsTemplate = Join-Path $ProjectRoot 'tools\ovmf\x64\vars.fd'

$Timestamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'

$SerialLogPath = Join-Path $ReportsRoot "graphical-$Timestamp.log"
$LatestLogPath = Join-Path $ReportsRoot 'latest-graphical.log'

$TemporaryVars = Join-Path $env:TEMP "nova-ovmf-graphical-$Timestamp.fd"

function Find-QemuPath {
    $Command = Get-Command 'qemu-system-x86_64' -ErrorAction SilentlyContinue

    if ($Command) {
        return $Command.Source
    }

    $Fallbacks = @(
        'C:\Program Files\qemu\qemu-system-x86_64.exe',
        'C:\Program Files\qemu\qemu-system-x86_64w.exe'
    )

    foreach ($Fallback in $Fallbacks) {
        if (Test-Path -LiteralPath $Fallback -PathType Leaf) {
            return $Fallback
        }
    }

    return $null
}

function ConvertTo-QemuPath {
    param([string]$Path)
    return $Path.Replace('\', '/')
}

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '       NOVA OS GRAPHICAL VIRTUAL MACHINE' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan

# Verify the ISO before the firmware, so the message names the real problem.

if (-not (Test-Path -LiteralPath $IsoPath -PathType Leaf)) {
    Write-Host ''
    Write-Host "[FAIL] No candidate ISO found: $IsoPath" -ForegroundColor Red
    Write-Host 'Run scripts\windows\Build-NOVA.ps1 first.' -ForegroundColor Yellow
    exit 1
}

$QemuPath = Find-QemuPath

if (-not $QemuPath) {
    Write-Host ''
    Write-Host '[FAIL] qemu-system-x86_64 was not found on PATH or in the default install folder.' -ForegroundColor Red
    Write-Host 'Install QEMU or add it to PATH.' -ForegroundColor Yellow
    exit 1
}

foreach ($FirmwareFile in @($CodeFirmware, $VarsTemplate)) {
    if (-not (Test-Path -LiteralPath $FirmwareFile -PathType Leaf)) {
        Write-Host ''
        Write-Host "[FAIL] OVMF firmware file is missing: $FirmwareFile" -ForegroundColor Red
        exit 1
    }
}

New-Item -ItemType Directory -Path $ReportsRoot -Force |
    Out-Null

# Create a disposable UEFI variable store.

Copy-Item -LiteralPath $VarsTemplate -Destination $TemporaryVars -Force

$QemuExitCode = 0

try {
    $QemuArguments = @(
        '-m', '512',
        '-machine', 'q35',
        '-serial', "file:$(ConvertTo-QemuPath $SerialLogPath)",
        '-monitor', 'none',
        '-nic', 'none',
        '-no-reboot',
        '-drive', "if=pflash,format=raw,unit=0,readonly=on,file=$(ConvertTo-QemuPath $CodeFirmware)",
        '-drive', "if=pflash,format=raw,unit=1,file=$(ConvertTo-QemuPath $TemporaryVars)",
        '-boot', 'order=d',
        '-cdrom', (ConvertTo-QemuPath $IsoPath)
    )

    Write-Host ''
    Write-Host "ISO: $IsoPath"
    Write-Host "QEMU: $QemuPath"
    Write-Host "Serial log: $SerialLogPath"
    Write-Host ''
    Write-Host 'Launching graphical virtual machine...' -ForegroundColor Green
    Write-Host 'Close the QEMU window when you want to stop the VM.'
    Write-Host ''

    # No -display none argument: QEMU opens its graphical window.
    & $QemuPath @QemuArguments

    $QemuExitCode = $LASTEXITCODE

    Write-Host ''
    Write-Host "QEMU exit code: $QemuExitCode"

    if (Test-Path -LiteralPath $SerialLogPath -PathType Leaf) {
        Copy-Item -LiteralPath $SerialLogPath -Destination $LatestLogPath -Force
        Write-Host "Serial log saved: $LatestLogPath"
    }
}
finally {
    if (Test-Path -LiteralPath $TemporaryVars) {
        Remove-Item -LiteralPath $TemporaryVars -Force
    }
}

Write-Host ''
Write-Host 'NOVA virtual machine session ended.' -ForegroundColor Cyan

exit $QemuExitCode
