
$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS BUILD SYSTEM
# ============================================================

$ProjectRoot = Split-Path -Parent $PSScriptRoot

$BuildRoot = Join-Path $ProjectRoot 'build'
$ReportsRoot = Join-Path $BuildRoot 'reports'
$HistoryRoot = Join-Path $ReportsRoot 'history'
$CandidateRoot = Join-Path $BuildRoot 'candidate'
$IsoRoot = Join-Path $CandidateRoot 'iso-root'

$CandidateIso = Join-Path $CandidateRoot 'nova-os-uefi-candidate.iso'
$TemporaryIso = Join-Path $CandidateRoot 'nova-os-uefi-building.iso'

$Timestamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$ReportPath = Join-Path $HistoryRoot "build-$Timestamp.txt"
$LatestReport = Join-Path $ReportsRoot 'latest-build.txt'

$BuildSucceeded = $false
$TranscriptStarted = $false
$LocationPushed = $false

# ============================================================
# PREPARE REPORT LOCATIONS
# ============================================================

New-Item -ItemType Directory -Path $HistoryRoot -Force | Out-Null
New-Item -ItemType Directory -Path $CandidateRoot -Force | Out-Null

try {
    Start-Transcript -Path $ReportPath -Force | Out-Null
    $TranscriptStarted = $true

    Push-Location -LiteralPath $ProjectRoot
    $LocationPushed = $true

    Write-Host ''
    Write-Host '========================================' -ForegroundColor Cyan
    Write-Host '          NOVA OS BUILD SYSTEM' -ForegroundColor Cyan
    Write-Host '========================================' -ForegroundColor Cyan

    Write-Host ''
    Write-Host "Project: $ProjectRoot"

    # ========================================================
    # CHECK REQUIRED TOOLS
    # ========================================================

    Write-Host ''
    Write-Host 'Checking required tools...' -ForegroundColor Cyan

    $CargoCommand = Get-Command cargo -ErrorAction Stop
    $RustupCommand = Get-Command rustup -ErrorAction Stop

    $CargoPath = $CargoCommand.Source
    $RustupPath = $RustupCommand.Source

    if (-not $CargoPath -or -not $RustupPath) {
        throw 'Unable to resolve the Cargo or Rustup executable path.'
    }

    Write-Host '[READY] Cargo' -ForegroundColor Green
    Write-Host '[READY] Rustup' -ForegroundColor Green

    # ========================================================
    # FIND XORRISO
    # ========================================================

    Write-Host ''
    Write-Host 'Checking ISO generation tools...' -ForegroundColor Cyan

    $XorrisoPath = $null
    $XorrisoCommand = Get-Command xorriso -ErrorAction SilentlyContinue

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
        throw 'xorriso was not found. Install it or add it to PATH.'
    }

    Write-Host "[READY] xorriso: $XorrisoPath" -ForegroundColor Green

    # ========================================================
    # VERIFY REQUIRED PROJECT FILES
    # ========================================================

    Write-Host ''
    Write-Host 'Checking required project files...' -ForegroundColor Cyan

    $RequiredFiles = @(
        'Cargo.toml',
        'Cargo.lock',
        'kernel\Cargo.toml',
        'kernel\linker.ld',
        'kernel\src\main.rs',
        'boot\limine\limine.conf',
        'tools\limine\BOOTX64.EFI',
        'tools\limine\limine-uefi-cd.bin'
    )

    foreach ($RelativePath in $RequiredFiles) {
        $FullPath = Join-Path $ProjectRoot $RelativePath

        if (-not (Test-Path -LiteralPath $FullPath -PathType Leaf)) {
            throw "Required project file is missing: $RelativePath"
        }

        Write-Host "[READY] $RelativePath" -ForegroundColor Green
    }

    # ========================================================
    # VERIFY RUST TARGET
    # ========================================================

    Write-Host ''
    Write-Host 'Checking Rust target...' -ForegroundColor Cyan

    $InstalledTargets = @(& $RustupPath target list --installed)

    if ($LASTEXITCODE -ne 0) {
        throw 'Unable to inspect installed Rust targets.'
    }

    if ($InstalledTargets -notcontains 'x86_64-unknown-none') {
        throw 'Required target x86_64-unknown-none is not installed.'
    }

    Write-Host '[READY] x86_64-unknown-none' -ForegroundColor Green

    # ========================================================
    # CHECK RUST FORMATTING
    # ========================================================

    Write-Host ''
    Write-Host 'Checking Rust formatting...' -ForegroundColor Cyan

    & $CargoPath fmt --all -- --check

    if ($LASTEXITCODE -ne 0) {
        throw 'Rust formatting check failed. No new ISO was generated.'
    }

    Write-Host '[PASS] Rust formatting' -ForegroundColor Green

    # ========================================================
    # COMPILE KERNEL
    # ========================================================

    Write-Host ''
    Write-Host 'Compiling NOVA kernel...' -ForegroundColor Cyan

    & $CargoPath build -p nova-kernel --target x86_64-unknown-none

    if ($LASTEXITCODE -ne 0) {
        throw 'NOVA kernel compilation failed.'
    }

    $KernelBinary = Join-Path $ProjectRoot `
        'target\x86_64-unknown-none\debug\nova-kernel'

    if (-not (Test-Path -LiteralPath $KernelBinary -PathType Leaf)) {
        throw 'Kernel compilation reported success, but the kernel binary was not found.'
    }

    $KernelFile = Get-Item -LiteralPath $KernelBinary

    if ($KernelFile.Length -eq 0) {
        throw 'The compiled kernel binary is empty.'
    }

    Write-Host '[PASS] Kernel compilation' -ForegroundColor Green
    Write-Host "Kernel size: $($KernelFile.Length) bytes"

    # ========================================================
    # PREPARE ISO STAGING DIRECTORY
    # ========================================================

    Write-Host ''
    Write-Host 'Preparing ISO staging directory...' -ForegroundColor Cyan

    if (Test-Path -LiteralPath $IsoRoot) {
        Remove-Item -LiteralPath $IsoRoot -Recurse -Force
    }

    New-Item -ItemType Directory `
        -Path (Join-Path $IsoRoot 'EFI\BOOT') `
        -Force | Out-Null

    New-Item -ItemType Directory `
        -Path (Join-Path $IsoRoot 'boot\limine') `
        -Force | Out-Null

    Copy-Item `
        -LiteralPath (Join-Path $ProjectRoot 'tools\limine\BOOTX64.EFI') `
        -Destination (Join-Path $IsoRoot 'EFI\BOOT\BOOTX64.EFI') `
        -Force

    Copy-Item `
        -LiteralPath (Join-Path $ProjectRoot 'tools\limine\limine-uefi-cd.bin') `
        -Destination (Join-Path $IsoRoot 'boot\limine-uefi-cd.bin') `
        -Force

    Copy-Item `
        -LiteralPath (Join-Path $ProjectRoot 'boot\limine\limine.conf') `
        -Destination (Join-Path $IsoRoot 'boot\limine\limine.conf') `
        -Force

    Copy-Item `
        -LiteralPath $KernelBinary `
        -Destination (Join-Path $IsoRoot 'boot\limine\nova-kernel') `
        -Force

    Write-Host '[PASS] ISO staging files prepared' -ForegroundColor Green

    # ========================================================
    # GENERATE TEMPORARY ISO
    # ========================================================

    Write-Host ''
    Write-Host 'Generating temporary UEFI ISO...' -ForegroundColor Cyan

    if (Test-Path -LiteralPath $TemporaryIso) {
        Remove-Item -LiteralPath $TemporaryIso -Force
    }

    $XorrisoArguments = @(
        '-as', 'mkisofs',
        '-R',
        '-r',
        '-J',
        '-V', 'NOVA_OS',
        '-e', 'boot/limine-uefi-cd.bin',
        '-no-emul-boot',
        '-o', '.\build\candidate\nova-os-uefi-building.iso',
        '.\build\candidate\iso-root'
    )

    & $XorrisoPath @XorrisoArguments

    if ($LASTEXITCODE -ne 0) {
        throw 'xorriso failed to generate the temporary ISO.'
    }

    if (-not (Test-Path -LiteralPath $TemporaryIso -PathType Leaf)) {
        throw 'xorriso reported success, but the temporary ISO was not created.'
    }

    # ========================================================
    # VALIDATE ISO
    # ========================================================

    Write-Host ''
    Write-Host 'Validating generated ISO...' -ForegroundColor Cyan

    $IsoFile = Get-Item -LiteralPath $TemporaryIso

    if ($IsoFile.Length -lt 34816) {
        throw 'Generated ISO is unexpectedly small.'
    }

    $IsoStream = [System.IO.File]::OpenRead($TemporaryIso)

    try {
        $null = $IsoStream.Seek(32769, [System.IO.SeekOrigin]::Begin)

        $SignatureBytes = New-Object byte[] 5
        $BytesRead = $IsoStream.Read($SignatureBytes, 0, 5)

        if ($BytesRead -ne 5) {
            throw 'Unable to read the ISO9660 volume descriptor.'
        }

        $IsoSignature = [System.Text.Encoding]::ASCII.GetString($SignatureBytes)

        if ($IsoSignature -ne 'CD001') {
            throw 'Generated file does not contain the expected ISO9660 signature.'
        }
    }
    finally {
        $IsoStream.Dispose()
    }

    Write-Host '[PASS] ISO9660 signature validation' -ForegroundColor Green

    # ========================================================
    # CALCULATE CHECKSUM
    # ========================================================

    $IsoHash = Get-FileHash `
        -LiteralPath $TemporaryIso `
        -Algorithm SHA256

    # ========================================================
    # PROMOTE VALIDATED ISO TO CANDIDATE
    # ========================================================

    Write-Host ''
    Write-Host 'Promoting validated ISO to candidate...' -ForegroundColor Cyan

    Move-Item `
        -LiteralPath $TemporaryIso `
        -Destination $CandidateIso `
        -Force

    if (-not (Test-Path -LiteralPath $CandidateIso -PathType Leaf)) {
        throw 'The validated ISO could not be promoted to the candidate location.'
    }

    $FinalIso = Get-Item -LiteralPath $CandidateIso

    Write-Host '[PASS] Candidate ISO created' -ForegroundColor Green

    # ========================================================
    # BUILD SUMMARY
    # ========================================================

    Write-Host ''
    Write-Host '========================================' -ForegroundColor Green
    Write-Host '          BUILD COMPLETED' -ForegroundColor Green
    Write-Host '========================================' -ForegroundColor Green

    Write-Host "Candidate ISO: $CandidateIso"
    Write-Host "Size: $($FinalIso.Length) bytes"
    Write-Host "SHA-256: $($IsoHash.Hash)"

    $BuildSucceeded = $true
}
catch {
    Write-Host ''
    Write-Host '========================================' -ForegroundColor Red
    Write-Host '             BUILD FAILED' -ForegroundColor Red
    Write-Host '========================================' -ForegroundColor Red
    Write-Host $_.Exception.Message -ForegroundColor Red
}
finally {
    # Remove only the incomplete temporary ISO.
    # Never remove the previous candidate or known-good ISO here.

    if (Test-Path -LiteralPath $TemporaryIso) {
        Remove-Item -LiteralPath $TemporaryIso -Force -ErrorAction SilentlyContinue
    }

    if ($LocationPushed) {
        Pop-Location
    }

    if ($TranscriptStarted) {
        Stop-Transcript | Out-Null
    }

    if (Test-Path -LiteralPath $ReportPath -PathType Leaf) {
        Copy-Item `
            -LiteralPath $ReportPath `
            -Destination $LatestReport `
            -Force
    }
}

if (-not $BuildSucceeded) {
    exit 1
}

exit 0
