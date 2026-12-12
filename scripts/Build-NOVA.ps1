[CmdletBinding()]
param(
    [switch]$ExceptionTest,
    [switch]$PageFaultTest
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS BUILD SYSTEM
# ============================================================
# Compiles the kernel, generates a UEFI ISO candidate, validates it
# and writes a build report with a SHA-256 checksum.
#
# Safety rules:
#   - A failed build never removes the previous candidate ISO.
#   - The previous candidate is kept as nova-os-uefi-previous.iso.
#   - build\known-good and build\ovmf-vars.fd are never touched.

$ProjectRoot = Split-Path -Parent $PSScriptRoot

$BuildRoot = Join-Path $ProjectRoot 'build'
$ReportsRoot = Join-Path $BuildRoot 'reports'
$HistoryRoot = Join-Path $ReportsRoot 'history'

# A controlled exception test build has its own directory and its own ISO
# names. It never replaces the normal candidate or the known-good ISO.
if ($ExceptionTest) {
    $ModeName = 'controlled exception test'
    $CandidateFolder = 'exception-test'
    $CandidateIsoName = 'nova-os-uefi-exception-candidate.iso'
    $PreviousIsoName = 'nova-os-uefi-exception-previous.iso'
    $TemporaryIsoName = 'nova-os-uefi-exception-building.iso'
    $KernelFeatures = @('--features', 'exception-test')
}
elseif ($PageFaultTest) {
    $ModeName = 'controlled page-fault test'
    $CandidateFolder = 'page-fault-test'
    $CandidateIsoName = 'nova-os-uefi-page-fault-candidate.iso'
    $PreviousIsoName = 'nova-os-uefi-page-fault-previous.iso'
    $TemporaryIsoName = 'nova-os-uefi-page-fault-building.iso'
    $KernelFeatures = @('--features', 'page-fault-test')
}
else {
    $ModeName = 'normal'
    $CandidateFolder = 'candidate'
    $CandidateIsoName = 'nova-os-uefi-candidate.iso'
    $PreviousIsoName = 'nova-os-uefi-previous.iso'
    $TemporaryIsoName = 'nova-os-uefi-building.iso'
    $KernelFeatures = @()
}

$CandidateRoot = Join-Path $BuildRoot $CandidateFolder
$IsoRoot = Join-Path $CandidateRoot 'iso-root'

$CandidateIso = Join-Path $CandidateRoot $CandidateIsoName
$PreviousIso = Join-Path $CandidateRoot $PreviousIsoName
$TemporaryIso = Join-Path $CandidateRoot $TemporaryIsoName
$ChecksumFile = Join-Path $CandidateRoot "$CandidateIsoName.sha256"

# xorriso from MSYS2 expects POSIX-style paths. Relative paths with
# forward slashes work for both the MSYS2 build and a native Windows build.
$TemporaryIsoArgument = "build/$CandidateFolder/$TemporaryIsoName"
$IsoRootArgument = "build/$CandidateFolder/iso-root"

$Timestamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$ReportPath = Join-Path $HistoryRoot "build-$Timestamp.txt"
$LatestReport = Join-Path $ReportsRoot 'latest-build.txt'

$BuildSucceeded = $false
$TranscriptStarted = $false
$LocationPushed = $false
$FailureMessage = $null

# ============================================================
# HELPER
# ============================================================

# xorriso writes its banner to stderr. PowerShell 5.1 turns native stderr
# output into an error record, so query calls run with Continue and the
# exit code is checked explicitly.
function Invoke-XorrisoQuery {
    param(
        [string]$ToolPath,
        [string[]]$Arguments
    )

    $PreviousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'

    try {
        $Output = (& $ToolPath @Arguments 2>&1 | Out-String)
        $ExitCode = $LASTEXITCODE
    }
    finally {
        $ErrorActionPreference = $PreviousPreference
    }

    return [pscustomobject]@{
        Output = $Output
        ExitCode = $ExitCode
    }
}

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
    Write-Host "Started: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"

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

    & $CargoPath build -p nova-kernel --target x86_64-unknown-none @KernelFeatures

    if ($LASTEXITCODE -ne 0) {
        throw "NOVA kernel compilation failed with exit code $LASTEXITCODE."
    }

    $KernelBinary = Join-Path $ProjectRoot 'target\x86_64-unknown-none\debug\nova-kernel'

    if (-not (Test-Path -LiteralPath $KernelBinary -PathType Leaf)) {
        # Some Rust versions append .exe on a Windows host.
        $WindowsKernelBinary = "$KernelBinary.exe"

        if (Test-Path -LiteralPath $WindowsKernelBinary -PathType Leaf) {
            $KernelBinary = $WindowsKernelBinary
        }
    }

    if (-not (Test-Path -LiteralPath $KernelBinary -PathType Leaf)) {
        throw 'Kernel compilation reported success, but the kernel binary was not found.'
    }

    $KernelFile = Get-Item -LiteralPath $KernelBinary

    if ($KernelFile.Length -eq 0) {
        throw 'The compiled kernel binary is empty.'
    }

    Write-Host '[PASS] Kernel compilation' -ForegroundColor Green
    Write-Host "Kernel: $KernelBinary"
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
        '-o', $TemporaryIsoArgument,
        $IsoRootArgument
    )

    & $XorrisoPath @XorrisoArguments

    if ($LASTEXITCODE -ne 0) {
        throw "xorriso failed to generate the temporary ISO with exit code $LASTEXITCODE."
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
    # VALIDATE BOOT RECORD AND KERNEL STAGING
    # ========================================================

    $ListingResult = Invoke-XorrisoQuery `
        -ToolPath $XorrisoPath `
        -Arguments @('-indev', $TemporaryIsoArgument, '-ls', '/boot/limine')

    if ($ListingResult.ExitCode -ne 0) {
        throw "Unable to list the ISO contents (xorriso exit code $($ListingResult.ExitCode))."
    }

    if ($ListingResult.Output -notmatch 'nova-kernel') {
        throw 'The generated ISO does not contain boot/limine/nova-kernel.'
    }

    Write-Host '[PASS] Kernel present in ISO' -ForegroundColor Green

    $ElToritoResult = Invoke-XorrisoQuery `
        -ToolPath $XorrisoPath `
        -Arguments @('-indev', $TemporaryIsoArgument, '-report_el_torito', 'plain')

    if ($ElToritoResult.ExitCode -ne 0) {
        throw "Unable to read the El Torito record (xorriso exit code $($ElToritoResult.ExitCode))."
    }

    if ($ElToritoResult.Output -notmatch 'El Torito boot img') {
        throw 'The generated ISO has no El Torito boot image.'
    }

    if ($ElToritoResult.Output -notmatch 'UEFI') {
        throw 'The El Torito boot image is not marked as UEFI.'
    }

    Write-Host '[PASS] El Torito UEFI boot record present' -ForegroundColor Green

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

    # Keep exactly one previous candidate so a later failed build
    # is never left without the last known valid image.
    if (Test-Path -LiteralPath $CandidateIso -PathType Leaf) {
        Copy-Item `
            -LiteralPath $CandidateIso `
            -Destination $PreviousIso `
            -Force

        Write-Host "[KEPT] Previous candidate: $PreviousIso"
    }

    Move-Item `
        -LiteralPath $TemporaryIso `
        -Destination $CandidateIso `
        -Force

    if (-not (Test-Path -LiteralPath $CandidateIso -PathType Leaf)) {
        throw 'The validated ISO could not be promoted to the candidate location.'
    }

    $FinalIso = Get-Item -LiteralPath $CandidateIso

    $ChecksumText = "$($IsoHash.Hash.ToLowerInvariant())  $CandidateIsoName"
    Set-Content -LiteralPath $ChecksumFile -Value $ChecksumText -Encoding ASCII

    Write-Host '[PASS] Candidate ISO created' -ForegroundColor Green
    Write-Host "Checksum file: $ChecksumFile"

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
    Write-Host "Report: $ReportPath"

    $BuildSucceeded = $true
}
catch {
    $FailureMessage = $_.Exception.Message

    Write-Host ''
    Write-Host '========================================' -ForegroundColor Red
    Write-Host '             BUILD FAILED' -ForegroundColor Red
    Write-Host '========================================' -ForegroundColor Red
    Write-Host $FailureMessage -ForegroundColor Red
    Write-Host 'No new ISO was promoted. The previous candidate is unchanged.' -ForegroundColor Yellow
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
