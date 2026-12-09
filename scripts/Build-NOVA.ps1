
$ErrorActionPreference = 'Stop'

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$BuildRoot = Join-Path $ProjectRoot 'build'
$ReportsRoot = Join-Path $BuildRoot 'reports'
$HistoryRoot = Join-Path $ReportsRoot 'history'
$CandidateRoot = Join-Path $BuildRoot 'candidate'
$IsoRoot = Join-Path $CandidateRoot 'iso-root'
$CandidateIso = Join-Path $CandidateRoot 'nova-os-uefi-candidate.iso'

$Timestamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$ReportPath = Join-Path $HistoryRoot "build-$Timestamp.txt"
$LatestReport = Join-Path $ReportsRoot 'latest-build.txt'

New-Item -ItemType Directory -Path $HistoryRoot -Force | Out-Null
New-Item -ItemType Directory -Path $CandidateRoot -Force | Out-Null

$BuildSucceeded = $false
$TranscriptStarted = $false

try {
    Start-Transcript -Path $ReportPath -Force | Out-Null
    $TranscriptStarted = $true

    Push-Location $ProjectRoot

    Write-Host ''
    Write-Host '========================================' -ForegroundColor Cyan
    Write-Host '          NOVA OS BUILD SYSTEM' -ForegroundColor Cyan
    Write-Host '========================================' -ForegroundColor Cyan

    $CargoCommand = Get-Command cargo -ErrorAction Stop
    $RustupCommand = Get-Command rustup -ErrorAction Stop

    $XorrisoCommand = Get-Command xorriso -ErrorAction SilentlyContinue
    $XorrisoPath = $null

    if ($XorrisoCommand) {
        $XorrisoPath = $XorrisoCommand.Source
    }

    if (-not $XorrisoPath) {
        $XorrisoCandidate = 'C:\msys64\usr\bin\xorriso.exe'

        if (Test-Path -LiteralPath $XorrisoCandidate -PathType Leaf) {
            $XorrisoPath = $XorrisoCandidate
        }
    }

    if (-not $XorrisoPath) {
        throw 'xorriso was not found. ISO generation cannot continue.'
    }

    $RequiredFiles = @(
        'kernel\linker.ld',
        'boot\limine\limine.conf',
        'tools\limine\BOOTX64.EFI',
        'tools\limine\limine-uefi-cd.bin'
    )

    foreach ($RelativePath in $RequiredFiles) {
        $FullPath = Join-Path $ProjectRoot $RelativePath

        if (-not (Test-Path -LiteralPath $FullPath -PathType Leaf)) {
            throw "Required input file is missing: $RelativePath"
        }

        Write-Host "[READY] $RelativePath" -ForegroundColor Green
    }

    Write-Host ''
    Write-Host 'Checking Rust target...' -ForegroundColor Cyan

    $InstalledTargets = @(& $RustupCommand.Source target list --installed)
    $TargetExitCode = $LASTEXITCODE

    if ($TargetExitCode -ne 0) {
        throw 'Unable to inspect installed Rust targets.'
    }

    if ($InstalledTargets -notcontains 'x86_64-unknown-none') {
        throw 'Required Rust target x86_64-unknown-none is not installed.'
    }

    Write-Host '[READY] x86_64-unknown-none' -ForegroundColor Green

    Write-Host ''
    Write-Host 'Checking Rust formatting...' -ForegroundColor Cyan

    & $CargoCommand.Source fmt --all -- --check

    if ($LASTEXITCODE -ne 0) {
        throw 'Rust formatting check failed. No ISO was generated.'
    }

    Write-Host '[PASS] Rust formatting' -ForegroundColor Green

    Write-Host ''
    Write-Host 'Compiling NOVA kernel...' -ForegroundColor Cyan

    & $CargoCommand.Source build -p nova-kernel --target x86_64-unknown-none

    if ($LASTEXITCODE -ne 0) {
        throw 'Kernel compilation failed. No ISO was generated.'
    }

    $KernelBinary = Join-Path $ProjectRoot 'target\x86_64-unknown-none\debug\nova-kernel'

    if (-not (Test-Path -LiteralPath $KernelBinary -PathType Leaf)) {
        throw 'Compiled kernel binary was not found.'
    }

    Write-Host '[PASS] Kernel compilation' -ForegroundColor Green

    Write-Host ''
    Write-Host 'Preparing ISO staging directory...' -ForegroundColor Cyan

    if (Test-Path -LiteralPath $IsoRoot) {
        Remove-Item -LiteralPath $IsoRoot -Recurse -Force
    }

    New-Item -ItemType Directory -Path (Join-Path $IsoRoot 'EFI\BOOT') -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $IsoRoot 'boot\limine') -Force | Out-Null

    Copy-Item (Join-Path $ProjectRoot 'tools\limine\BOOTX64.EFI') `
        (Join-Path $IsoRoot 'EFI\BOOT\BOOTX64.EFI') -Force

    Copy-Item (Join-Path $ProjectRoot 'tools\limine\limine-uefi-cd.bin') `
        (Join-Path $IsoRoot 'boot\limine-uefi-cd.bin') -Force

    Copy-Item (Join-Path $ProjectRoot 'boot\limine\limine.conf') `
        (Join-Path $IsoRoot 'boot\limine\limine.conf') -Force

    Copy-Item $KernelBinary `
        (Join-Path $IsoRoot 'boot\limine\nova-kernel') -Force

    Write-Host '[PASS] ISO staging files prepared' -ForegroundColor Green

    Write-Host ''
    Write-Host 'Generating candidate UEFI ISO...' -ForegroundColor Cyan

    if (Test-Path -LiteralPath $CandidateIso) {
        Remove-Item -LiteralPath $CandidateIso -Force
    }


    $XorrisoArguments = @(
        '-as', 'mkisofs',
        '-R',
        '-r',
        '-J',
        '-V', 'NOVA_OS',
        '-e', 'boot/limine-uefi-cd.bin',
        '-no-emul-boot',
        '-o', '.\build\candidate\nova-os-uefi-candidate.iso',
        '.\build\candidate\iso-root'
    )

    & $XorrisoPath @XorrisoArguments

    if ($LASTEXITCODE -ne 0) {
        throw 'xorriso failed to generate the candidate ISO.'
    }

    if (-not (Test-Path -LiteralPath $CandidateIso -PathType Leaf)) {
        throw 'Candidate ISO was not created.'
    }

    $IsoFile = Get-Item -LiteralPath $CandidateIso

    if ($IsoFile.Length -eq 0) {
        throw 'Candidate ISO is empty.'
    }

    $IsoHash = Get-FileHash -LiteralPath $CandidateIso -Algorithm SHA256

    Write-Host ''
    Write-Host '========================================' -ForegroundColor Green
    Write-Host '          BUILD COMPLETED' -ForegroundColor Green
    Write-Host '========================================' -ForegroundColor Green
    Write-Host "Candidate ISO: $CandidateIso"
    Write-Host "Size: $($IsoFile.Length) bytes"
    Write-Host "SHA-256: $($IsoHash.Hash)"

    $BuildSucceeded = $true
}
catch {
    Write-Host ''
    Write-Host '[BUILD FAILED]' -ForegroundColor Red
    Write-Host $_.Exception.Message -ForegroundColor Red
}
finally {
    if ((Get-Location).Path -eq $ProjectRoot) {
        Pop-Location
    }

    if ($TranscriptStarted) {
        Stop-Transcript | Out-Null
    }

    if (Test-Path -LiteralPath $ReportPath) {
        Copy-Item -LiteralPath $ReportPath -Destination $LatestReport -Force
    }
}

if (-not $BuildSucceeded) {
    exit 1
}

exit 0
