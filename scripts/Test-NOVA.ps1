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

    $Markers = @(
        'Kernel entry point reached.',
        '[CPU] Vendor: ',
        '[CPU] Features detected: ',
        '[CPU] Runtime descriptor validation passed.',
        '[MEMORY] Paging capability detection complete.',
        '[MEMORY] Physical address width: ',
        '[MEMORY] Active paging validation passed.',
        '[PCI] PCI configuration access initialized.',
        '[PCI] Enumeration complete.',
        'NOVA kernel is alive.'
    )


    if ($ExceptionTest) {
        $Markers += @(
            '[TEST] Controlled CPU exception test build.',
            '[TEST] IST 1 stack check: PASS',
            '[TEST] IST 2 stack check: PASS',
            '[TEST] IST 3 stack check: PASS',
            '[TEST] Triggering invalid opcode (UD2).',
            '[EXCEPTION] Type: INVALID OPCODE',
            '[EXCEPTION] Vector: 0x6',
            '[EXCEPTION] Error code: 0x0',
            '[EXCEPTION] Code segment: 0x8',
            '[EXCEPTION] IST: none (kernel stack)',
            '[EXCEPTION] System halted.'
        )
    }

    if ($PageFaultTest) {
        $Markers += @(
            '[TEST] Controlled page-fault test build.',
            '[TEST] Triggering page fault at 0xffffc800000000',
            '[EXCEPTION] Type: PAGE FAULT',
            '[EXCEPTION] Vector: 0xe',
            '[EXCEPTION] Page fault address: 0xffffc800000000',
            '[EXCEPTION] Page-fault error: 0x0',
            '[EXCEPTION] Not present: yes',
            '[EXCEPTION] Write access: no',
            '[EXCEPTION] User access: no',
            '[EXCEPTION] Instruction fetch: no',
            '[EXCEPTION] System halted.'
        )
    }

    while ((Get-Date) -lt $Deadline) {
        Start-Sleep -Milliseconds 500

        if (Test-Path -LiteralPath $SerialLogPath -PathType Leaf) {
            $CurrentLog = Get-Content -LiteralPath $SerialLogPath -Raw -ErrorAction SilentlyContinue

            if ($CurrentLog) {
                $AllMarkersSeen = $true

                foreach ($Marker in $Markers) {
                    if ($CurrentLog -notmatch [regex]::Escape($Marker)) {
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

$RequiredMarkers = @(
    @{ Text = 'NOVA OS'; Description = 'kernel banner' },
    @{ Text = 'Kernel entry point reached.'; Description = 'kernel entry point' },
    @{ Text = '[MEMORY] Paging capability detection complete.'; Description = 'paging capability detection' },
    @{ Text = '[MEMORY] Physical address width: '; Description = 'physical address width' },
    @{ Text = '[MEMORY] Active paging validation passed.'; Description = 'active paging validation' },
    @{ Text = '[MEMORY] Limine memory map discovered.'; Description = 'memory map discovery' },
    @{ Text = '[MEMORY] Memory map validation successful.'; Description = 'memory map validation' },
    @{ Text = '[MEMORY] Physical frame allocator initialized.'; Description = 'physical frame allocator initialization' },
    @{ Text = '[MEMORY] Test frame allocated at:'; Description = 'physical frame allocation' },
    @{ Text = '[MEMORY] Test frame released successfully.'; Description = 'physical frame release' },
    @{ Text = '[MEMORY] Frame allocation verification passed.'; Description = 'frame allocation verification' },
    @{ Text = '[MEMORY] TLB self-test passed.'; Description = 'TLB self-test' },
    @{ Text = '[MEMORY] Kernel layout validated:'; Description = 'kernel layout validation' },
    @{ Text = '[MEMORY] Heap mapped:'; Description = 'heap mapping' },
    @{ Text = '[MEMORY] Heap guard pages are unmapped.'; Description = 'heap guard pages' },
    @{ Text = '[MEMORY] Heap initialized:'; Description = 'heap initialization' },
    @{ Text = '[MEMORY] Heap self-test passed:'; Description = 'heap self-test' },
    @{ Text = '[ACPI] RSDP validated:'; Description = 'ACPI RSDP validation' },
    @{ Text = '[ACPI] Root table:'; Description = 'ACPI root table' },
    @{ Text = '[ACPI] MADT found:'; Description = 'ACPI MADT discovery' },
    @{ Text = '[ACPI] Local APIC base:'; Description = 'local APIC base' },
    @{ Text = '[ACPI] Interrupt topology validated.'; Description = 'interrupt topology validation' },
    @{ Text = '[PAT] Uncacheable device mapping support ready.'; Description = 'PAT uncacheable mapping' },
    @{ Text = '[APIC] CPUID APIC support:'; Description = 'APIC CPUID support' },
    @{ Text = '[APIC] Local APIC physical window:'; Description = 'local APIC window mapping' },
    @{ Text = '[APIC] Local APIC ID:'; Description = 'local APIC identification' },
    @{ Text = '[APIC] Local APIC version:'; Description = 'local APIC version' },
    @{ Text = '[APIC] Spurious vector:'; Description = 'local APIC spurious vector' },
    @{ Text = '[APIC] I/O APIC registers read:'; Description = 'I/O APIC register reads' },
    @{ Text = '[APIC] Register access complete.'; Description = 'APIC register access' },
    @{ Text = '[TIME] Local APIC timer calibrated:'; Description = 'local APIC timer calibration' },
    @{ Text = '[IRQ] Registered interrupt vectors: 2'; Description = 'IRQ registration' },
    @{ Text = '[IRQ] Registration checks passed.'; Description = 'IRQ registration checks' },
    @{ Text = '[IRQ] Local APIC timer ticks:'; Description = 'local APIC timer delivery' },
    @{ Text = '[IRQ] I/O APIC interrupts:'; Description = 'I/O APIC interrupt delivery' },
    @{ Text = '[IRQ] Unhandled interrupts: 0'; Description = 'no unhandled interrupt vector' },
    @{ Text = '[IRQ] Dispatch checks passed.'; Description = 'IRQ dispatch checks' },
    @{ Text = '[IRQ] Controlled interrupt test passed.'; Description = 'controlled interrupt test' },
    @{ Text = '[IRQ] Test sources masked; interrupts disabled.'; Description = 'interrupt test cleanup' },
    @{ Text = '[SCHED] Tasks created: 3'; Description = 'scheduler task creation' },
    @{ Text = '[SCHED] Round-robin policy passed.'; Description = 'scheduler round-robin policy' },
    @{ Text = '[SCHED] Switch order:'; Description = 'context switch order' },
    @{ Text = '[SCHED] Context switch test passed.'; Description = 'context switch test' },
    @{ Text = '[SYSCALL] Syscall entry test passed.'; Description = 'syscall entry test' },
    @{ Text = '[SYSCALL] Syscalls under preemption:'; Description = 'syscalls under preemption' },
    @{ Text = '[USER] Ring-3 test started.'; Description = 'ring-3 test start' },
    @{ Text = '[USER] Ring-3 test passed.'; Description = 'ring-3 test' },
    @{ Text = '[LOADER] ELF64 images validated and mapped: 4.'; Description = 'ELF64 validation and mapping' },
    @{ Text = '[PROCESS] Address-space map, protect and unmap passed.'; Description = 'reusable address-space operations' },
    @{ Text = '[LOADER] Loader, syscall, lifecycle and isolation tests passed.'; Description = 'loader and isolation tests' },
    @{ Text = '[PROCESS] All process frames were reclaimed.'; Description = 'process frame reclamation' },
    @{ Text = '[LOADER] Malformed ELF64 image rejected; no frames remain.'; Description = 'malformed image rejection' },
    @{ Text = '[PROCESS] Repeated lifecycle cycles passed.'; Description = 'repeated process lifecycle' },
    @{ Text = '[ISOLATION] Private code frames differ'; Description = 'process address-space isolation' },
    @{ Text = '[ISOLATION] Code pages are read-only and executable'; Description = 'user write-xor-execute policy' },
    @{ Text = '[ISOLATION] Cross-process writes were rejected.'; Description = 'cross-process write protection' },
    @{ Text = '[ISOLATION] User code cannot read the supervisor-only kernel image.'; Description = 'kernel mapping protection' },
    @{ Text = '[ISOLATION] Invalid user instruction terminated the process.'; Description = 'invalid user instruction handling' },
    @{ Text = '[ISOLATION] Execution from the non-executable stack was rejected.'; Description = 'stack no-execute enforcement' },
    @{ Text = '[PROCESS] User task finished: D'; Description = 'process user task' },
    @{ Text = '[PROCESS] Process test passed.'; Description = 'process test' },
    @{ Text = '[SCHED] Preemption order:'; Description = 'preemption order' },
    @{ Text = '[SCHED] Interrupt-driven preemption test passed.'; Description = 'preemption test' },
    @{ Text = '[SCHED] Scheduler tick observed:'; Description = 'scheduler tick delivery' },
    @{ Text = '[SCHED] Scheduler self-test passed.'; Description = 'scheduler self-test' },
    @{ Text = '[SCHED] Tick stopped; interrupts disabled.'; Description = 'scheduler test cleanup' },
    @{ Text = '[PCI] PCI configuration access initialized.'; Description = 'PCI configuration access' },
    @{ Text = '[PCI] Enumeration complete.'; Description = 'PCI enumeration completed' },
    @{ Text = 'NOVA kernel is alive.'; Description = 'kernel liveness' }
)

if ($ExceptionTest) {
    $RequiredMarkers += @(
        @{ Text = '[EXCEPTION] NOVA CPU EXCEPTION'; Description = 'CPU exception handler entered' },
        @{ Text = '[EXCEPTION] Type: INVALID OPCODE'; Description = 'invalid-opcode exception identified' },
        @{ Text = '[EXCEPTION] Vector: 0x6'; Description = 'exception vector 6' },
        @{ Text = '[EXCEPTION] System halted.'; Description = 'exception handler halted safely' }
    )
}

if ($PageFaultTest) {
    $RequiredMarkers += @(
        @{ Text = '[TEST] Controlled page-fault test build.'; Description = 'page-fault test build identified' },
        @{ Text = '[TEST] Triggering page fault at 0xffffc800000000'; Description = 'controlled page fault issued' },
        @{ Text = '[EXCEPTION] Type: PAGE FAULT'; Description = 'page fault identified' },
        @{ Text = '[EXCEPTION] Vector: 0xe'; Description = 'page-fault vector 14' },
        @{ Text = '[EXCEPTION] Page fault address: 0xffffc800000000'; Description = 'CR2 reported the faulting address' },
        @{ Text = '[EXCEPTION] Page-fault error: 0x0'; Description = 'error code decoded' },
        @{ Text = '[EXCEPTION] Not present: yes'; Description = 'not-present cause reported' },
        @{ Text = '[EXCEPTION] Write access: no'; Description = 'read access reported' },
        @{ Text = '[EXCEPTION] User access: no'; Description = 'supervisor access reported' },
        @{ Text = '[EXCEPTION] Instruction fetch: no'; Description = 'data access reported' },
        @{ Text = '[EXCEPTION] System halted.'; Description = 'page-fault handler halted safely' }
    )
}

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
