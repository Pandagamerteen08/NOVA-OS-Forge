[CmdletBinding()]
param(
    [string]$IsoPath,
    [int]$TimeoutSeconds = 90,
    [switch]$ExceptionTest,
    [switch]$PageFaultTest
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS QEMU BOOT TEST
# ============================================================
# Boots the candidate ISO under OVMF firmware in QEMU with a
# serial log and checks that the kernel reaches its banner.
#
# OVMF variable store: a temporary copy is used for every run.
# tools\ovmf and build\ovmf-vars.fd are never modified.

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$BuildRoot = Join-Path $ProjectRoot 'build'
$ReportsRoot = Join-Path $BuildRoot 'reports\qemu'
$MarkerManifest = Join-Path $ProjectRoot 'scripts\core\boot_markers.json'

if (-not $IsoPath) {
    $CandidateIso = Join-Path $BuildRoot 'candidate\nova-os-uefi-candidate.iso'
    $WorkingIso = Join-Path $BuildRoot 'nova-os-uefi.iso'
    $ExceptionIso = Join-Path $BuildRoot 'exception-test\nova-os-uefi-exception-candidate.iso'
    $PageFaultIso = Join-Path $BuildRoot 'page-fault-test\nova-os-uefi-page-fault-candidate.iso'

    if ($PageFaultTest -and (Test-Path -LiteralPath $PageFaultIso -PathType Leaf)) {
        $IsoPath = $PageFaultIso
    }
    elseif ($ExceptionTest -and (Test-Path -LiteralPath $ExceptionIso -PathType Leaf)) {
        $IsoPath = $ExceptionIso
    }
    elseif (Test-Path -LiteralPath $CandidateIso -PathType Leaf) {
        $IsoPath = $CandidateIso
    }
    elseif (Test-Path -LiteralPath $WorkingIso -PathType Leaf) {
        $IsoPath = $WorkingIso
    }
}

function Find-ToolPath {
    param(
        [string]$Name,
        [string[]]$FallbackPaths = @()
    )

    $Command = Get-Command $Name -ErrorAction SilentlyContinue

    if ($Command) {
        return $Command.Source
    }

    foreach ($FallbackPath in $FallbackPaths) {
        if (Test-Path -LiteralPath $FallbackPath -PathType Leaf) {
            return $FallbackPath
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
Write-Host '        NOVA OS QEMU BOOT TEST' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan

if (-not $IsoPath -or -not (Test-Path -LiteralPath $IsoPath -PathType Leaf)) {
    Write-Host '[FAIL] No ISO image found. Run scripts\Build-NOVA.ps1 first.' -ForegroundColor Red
    exit 1
}

$IsoPath = (Resolve-Path -LiteralPath $IsoPath).Path

$QemuPath = Find-ToolPath -Name 'qemu-system-x86_64' -FallbackPaths @(
    'C:\Program Files\qemu\qemu-system-x86_64.exe',
    'C:\Program Files\qemu\qemu-system-x86_64w.exe'
)

if (-not $QemuPath) {
    Write-Host '[FAIL] qemu-system-x86_64 was not found.' -ForegroundColor Red
    exit 1
}

$CodeFirmware = Join-Path $ProjectRoot 'tools\ovmf\x64\code.fd'
$VarsTemplate = Join-Path $ProjectRoot 'tools\ovmf\x64\vars.fd'

foreach ($FirmwareFile in @($CodeFirmware, $VarsTemplate)) {
    if (-not (Test-Path -LiteralPath $FirmwareFile -PathType Leaf)) {
        Write-Host "[FAIL] OVMF firmware file is missing: $FirmwareFile" -ForegroundColor Red
        exit 1
    }
}

New-Item -ItemType Directory -Path $ReportsRoot -Force | Out-Null

$Timestamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$SerialLogPath = Join-Path $ReportsRoot "boot-$Timestamp.log"
$LatestLogPath = Join-Path $ReportsRoot 'latest-boot.log'
$QemuStdoutLog = Join-Path $ReportsRoot "qemu-stdout-$Timestamp.log"
$QemuStderrLog = Join-Path $ReportsRoot "qemu-stderr-$Timestamp.log"

$TemporaryVars = Join-Path ([System.IO.Path]::GetTempPath()) "nova-ovmf-vars-$Timestamp.fd"
Copy-Item -LiteralPath $VarsTemplate -Destination $TemporaryVars -Force

$QemuProcess = $null
$QemuExitedEarly = $false

try {
    $QemuArguments = @(
        '-m', '512',
        '-machine', 'q35',
        '-display', 'none',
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
    Write-Host "Timeout: $TimeoutSeconds seconds"

    if ($ExceptionTest) {
        Write-Host 'Test mode: CPU exception (#UD, vector 6)' -ForegroundColor Yellow
    }

    if ($PageFaultTest) {
        Write-Host 'Test mode: page fault (#PF, vector 14)' -ForegroundColor Yellow
    }

    Write-Host ''
    Write-Host 'Starting QEMU...' -ForegroundColor Cyan

    $QemuProcess = Start-Process `
        -FilePath $QemuPath `
        -ArgumentList $QemuArguments `
        -RedirectStandardOutput $QemuStdoutLog `
        -RedirectStandardError $QemuStderrLog `
        -PassThru `
        -WindowStyle Hidden

    $Deadline = (Get-Date).AddSeconds($TimeoutSeconds)

    # The marker list comes from one file that the Python harness in
    # scripts\core\test_boot.py reads too. Two hand-kept lists
    # drifted once: the Windows jobs kept demanding markers the kernel
    # had renamed, so a built ISO still failed the boot step.
    if (-not (Test-Path -LiteralPath $MarkerManifest -PathType Leaf)) {
        Write-Host "[FAIL] The boot marker manifest is missing: $MarkerManifest" -ForegroundColor Red
        exit 1
    }

    try {
        $Manifest = Get-Content -LiteralPath $MarkerManifest -Raw | ConvertFrom-Json
    }
    catch {
        Write-Host "[FAIL] The boot marker manifest is not valid JSON: $MarkerManifest" -ForegroundColor Red
        exit 1
    }

    $Sections = @('normal')

    if ($ExceptionTest) {
        $Sections += 'exception'
    }

    if ($PageFaultTest) {
        $Sections += 'page_fault'
    }

    $Markers = @()

    foreach ($Section in $Sections) {
        $Entries = $Manifest.$Section

        if (-not $Entries) {
            Write-Host "[FAIL] boot_markers.json has no '$Section' list." -ForegroundColor Red
            exit 1
        }

        foreach ($Entry in $Entries) {
            $Markers += [pscustomobject]@{
                Text = [string]$Entry.text
                Description = [string]$Entry.description
            }
        }
    }

    while ((Get-Date) -lt $Deadline) {
        Start-Sleep -Milliseconds 500

        if (Test-Path -LiteralPath $SerialLogPath -PathType Leaf) {
            $CurrentLog = Get-Content -LiteralPath $SerialLogPath -Raw -ErrorAction SilentlyContinue

            if ($CurrentLog) {
                $AllMarkersSeen = $true

                foreach ($Marker in $Markers) {
                    if ($CurrentLog -notmatch [regex]::Escape($Marker.Text)) {
                        $AllMarkersSeen = $false
                        break
                    }
                }

                if ($AllMarkersSeen) {
                    break
                }
            }
        }

        if ($QemuProcess.HasExited) {
            $QemuExitedEarly = $true
            break
        }
    }

    if ($QemuProcess -and -not $QemuProcess.HasExited) {
        Write-Host 'Stopping QEMU...' -ForegroundColor Yellow
        Stop-Process -Id $QemuProcess.Id -Force -ErrorAction SilentlyContinue
        $QemuProcess.WaitForExit(10000) | Out-Null
    }
}
finally {
    if ($QemuProcess -and -not $QemuProcess.HasExited) {
        Stop-Process -Id $QemuProcess.Id -Force -ErrorAction SilentlyContinue
    }

    if (Test-Path -LiteralPath $TemporaryVars) {
        Remove-Item -LiteralPath $TemporaryVars -Force -ErrorAction SilentlyContinue
    }
}

# ============================================================
# ANALYSE SERIAL LOG
# ============================================================

$SerialLog = ''

if (Test-Path -LiteralPath $SerialLogPath -PathType Leaf) {
    $SerialLog = Get-Content -LiteralPath $SerialLogPath -Raw
    Copy-Item -LiteralPath $SerialLogPath -Destination $LatestLogPath -Force
}

if (-not $SerialLog) {
    Write-Host ''
    Write-Host '[FAIL] QEMU produced no serial output.' -ForegroundColor Red
    Write-Host 'The ISO did not reach the NOVA kernel.' -ForegroundColor Red

    if ($QemuExitedEarly -and $QemuProcess) {
        Write-Host "QEMU exit code: $($QemuProcess.ExitCode)" -ForegroundColor Yellow
    }

    foreach ($LogPath in @($QemuStderrLog, $QemuStdoutLog)) {
        if (Test-Path -LiteralPath $LogPath -PathType Leaf) {
            $QemuOutput = Get-Content -LiteralPath $LogPath -Raw -ErrorAction SilentlyContinue

            if ($QemuOutput) {
                if ($LogPath -eq $QemuStderrLog) {
                    Write-Host 'QEMU standard error:' -ForegroundColor Yellow
                }
                else {
                    Write-Host 'QEMU standard output:' -ForegroundColor Yellow
                }

                Write-Host $QemuOutput.TrimEnd()
            }
        }
    }

    exit 1
}

$RequiredMarkers = $Markers

$MissingMarkers = @()

foreach ($Marker in $RequiredMarkers) {
    if ($SerialLog -match [regex]::Escape($Marker.Text)) {
        Write-Host "[PASS] Serial marker: $($Marker.Description)" -ForegroundColor Green
    }
    else {
        Write-Host "[FAIL] Missing serial marker: $($Marker.Description)" -ForegroundColor Red
        $MissingMarkers += $Marker.Text
    }
}

# Validate that PCI discovery actually found and stored devices.

$PciDiscoveredMatch = [regex]::Match(
    $SerialLog,
    '\[PCI\] Devices discovered:\s*(\d+)'
)

$PciStoredMatch = [regex]::Match(
    $SerialLog,
    '\[PCI\] Devices stored:\s*(\d+)'
)

if (
    $PciDiscoveredMatch.Success -and
    $PciStoredMatch.Success -and
    [int]$PciDiscoveredMatch.Groups[1].Value -gt 0 -and
    [int]$PciStoredMatch.Groups[1].Value -gt 0 -and
    [int]$PciStoredMatch.Groups[1].Value -le
        [int]$PciDiscoveredMatch.Groups[1].Value
) {
    Write-Host "[PASS] PCI devices discovered: $($PciDiscoveredMatch.Groups[1].Value)" -ForegroundColor Green
    Write-Host "[PASS] PCI devices stored: $($PciStoredMatch.Groups[1].Value)" -ForegroundColor Green
}
else {
    Write-Host '[FAIL] PCI device discovery returned no valid inventory.' -ForegroundColor Red
    $MissingMarkers += 'Valid PCI device inventory'
}

# The process tests create, fault and destroy processes. The free-frame
# count must be the same before and after, or a process leaked frames.
$FramesBeforeMatch = [regex]::Match(
    $SerialLog,
    '\[LOADER\] Frames before processes:\s*(\d+)'
)

$FramesAfterMatch = [regex]::Match(
    $SerialLog,
    '\[PROCESS\] Frames after processes:\s*(\d+)'
)

if ($FramesBeforeMatch.Success -and $FramesAfterMatch.Success) {
    $FramesBefore = [int]$FramesBeforeMatch.Groups[1].Value
    $FramesAfter = [int]$FramesAfterMatch.Groups[1].Value

    if ($FramesBefore -eq $FramesAfter) {
        Write-Host "[PASS] Free frames before and after the process tests: $FramesBefore" -ForegroundColor Green
    }
    else {
        Write-Host "[FAIL] Process tests leaked frames: $FramesBefore before, $FramesAfter after." -ForegroundColor Red
        $MissingMarkers += 'equal frame counts around the process tests'
    }
}
else {
    Write-Host '[FAIL] The boot log does not report frames before and after the process tests.' -ForegroundColor Red
    $MissingMarkers += 'frame count around the process tests'
}

Write-Host ''
Write-Host 'Serial output:' -ForegroundColor Cyan
Write-Host '----------------------------------------'
Write-Host $SerialLog.TrimEnd()
Write-Host '----------------------------------------'

if ($MissingMarkers.Count -gt 0) {
    Write-Host ''
    Write-Host '========================================' -ForegroundColor Red
    Write-Host '        QEMU BOOT TEST FAILED' -ForegroundColor Red
    Write-Host '========================================' -ForegroundColor Red
    Write-Host "Serial log: $SerialLogPath" -ForegroundColor Red
    exit 1
}

Write-Host ''
Write-Host '========================================' -ForegroundColor Green
Write-Host '       QEMU BOOT TEST PASSED' -ForegroundColor Green
Write-Host '========================================' -ForegroundColor Green
Write-Host "Serial log: $SerialLogPath"

exit 0
