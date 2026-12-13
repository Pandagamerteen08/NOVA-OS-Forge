$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS ENVIRONMENT CHECK
# ============================================================
# Verifies the host tools, Rust components, firmware payloads and
# source files that the NOVA build and boot-test scripts need.
# This script builds nothing and changes nothing.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

$script:Failures = New-Object System.Collections.Generic.List[string]
$script:Warnings = New-Object System.Collections.Generic.List[string]

function Write-Section {
    param([string]$Title)

    Write-Host ''
    Write-Host $Title -ForegroundColor Cyan
}

function Add-Failure {
    param([string]$Message)

    $script:Failures.Add($Message)
    Write-Host "[FAIL] $Message" -ForegroundColor Red
}

function Add-Warning {
    param([string]$Message)

    $script:Warnings.Add($Message)
    Write-Host "[WARN] $Message" -ForegroundColor Yellow
}

function Resolve-ToolPath {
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

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '      NOVA OS ENVIRONMENT CHECK' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan
Write-Host "Project: $ProjectRoot"

# ============================================================
# RUST TOOLCHAIN
# ============================================================

Write-Section 'Rust toolchain'

$CargoPath = Resolve-ToolPath -Name 'cargo'
$RustcPath = Resolve-ToolPath -Name 'rustc'
$RustupPath = Resolve-ToolPath -Name 'rustup'

foreach ($Tool in @(
    @{ Name = 'cargo'; Path = $CargoPath },
    @{ Name = 'rustc'; Path = $RustcPath },
    @{ Name = 'rustup'; Path = $RustupPath }
)) {
    if ($Tool.Path) {
        Write-Host "[READY] $($Tool.Name): $($Tool.Path)" -ForegroundColor Green
    }
    else {
        Add-Failure "$($Tool.Name) was not found. Install the Rust toolchain."
    }
}

if ($CargoPath) {
    $CargoVersion = (& $CargoPath --version 2>&1 | Out-String).Trim()
    Write-Host "        $CargoVersion"
}

if ($RustupPath) {
    $InstalledTargets = @(& $RustupPath target list --installed 2>&1)

    if ($LASTEXITCODE -ne 0) {
        Add-Failure 'Unable to list installed Rust targets.'
    }
    elseif ($InstalledTargets -notcontains 'x86_64-unknown-none') {
        Add-Failure 'Rust target x86_64-unknown-none is not installed. Run: rustup target add x86_64-unknown-none'
    }
    else {
        Write-Host '[READY] Rust target x86_64-unknown-none' -ForegroundColor Green
    }

    $InstalledComponents = @(& $RustupPath component list --installed 2>&1)

    # Component names carry a target suffix, for example
    # rustfmt-x86_64-pc-windows-msvc, so match the prefix.
    $HasRustfmt = @($InstalledComponents | Where-Object { $_ -like 'rustfmt*' }).Count -gt 0
    $HasClippy = @($InstalledComponents | Where-Object { $_ -like 'clippy*' }).Count -gt 0

    if (-not $HasRustfmt) {
        Add-Failure 'The rustfmt component is not installed. Run: rustup component add rustfmt'
    }
    else {
        Write-Host '[READY] rustfmt component' -ForegroundColor Green
    }

    if (-not $HasClippy) {
        Add-Warning 'The clippy component is not installed. It is optional but recommended.'
    }
    else {
        Write-Host '[READY] clippy component' -ForegroundColor Green
    }
}

# ============================================================
# ISO AND VIRTUAL MACHINE TOOLS
# ============================================================

Write-Section 'ISO and virtual machine tools'

$XorrisoPath = Resolve-ToolPath -Name 'xorriso' -FallbackPaths @('C:\msys64\usr\bin\xorriso.exe')

if ($XorrisoPath) {
    Write-Host "[READY] xorriso: $XorrisoPath" -ForegroundColor Green
}
else {
    Add-Failure 'xorriso was not found. Install it (MSYS2: pacman -S xorriso) or add it to PATH.'
}

$QemuPath = Resolve-ToolPath -Name 'qemu-system-x86_64' -FallbackPaths @(
    'C:\Program Files\qemu\qemu-system-x86_64.exe',
    'C:\Program Files\qemu\qemu-system-x86_64w.exe'
)

if ($QemuPath) {
    Write-Host "[READY] qemu-system-x86_64: $QemuPath" -ForegroundColor Green
}
else {
    Add-Failure 'qemu-system-x86_64 was not found. Install QEMU for Windows to run boot tests.'
}

# ============================================================
# BOOT PAYLOADS
# ============================================================

Write-Section 'Boot payloads and firmware'

$PayloadFiles = @(
    'boot\limine\limine.conf',
    'tools\limine\BOOTX64.EFI',
    'tools\limine\limine-uefi-cd.bin',
    'tools\ovmf\x64\code.fd',
    'tools\ovmf\x64\vars.fd'
)

foreach ($RelativePath in $PayloadFiles) {
    $FullPath = Join-Path $ProjectRoot $RelativePath

    if (Test-Path -LiteralPath $FullPath -PathType Leaf) {
        $Size = (Get-Item -LiteralPath $FullPath).Length
        Write-Host "[READY] $RelativePath ($Size bytes)" -ForegroundColor Green
    }
    else {
        Add-Failure "Required boot payload is missing: $RelativePath"
    }
}

# ============================================================
# PROJECT SOURCE FILES
# ============================================================

Write-Section 'Project structure'

$SourceFiles = @(
    'Cargo.toml',
    'Cargo.lock',
    'rust-toolchain.toml',
    'rustfmt.toml',
    '.cargo\config.toml',
    'kernel\Cargo.toml',
    'kernel\linker.ld',
    'kernel\src\main.rs',
    'kernel\src\lib.rs',
    'crates\boot-protocol\Cargo.toml',
    'scripts\windows\Build-NOVA.ps1',
    'scripts\windows\Test-NOVA.ps1',
    'scripts\unix\nova.sh',
    'core\cli.py',
    'core\boot_markers.json'
)

foreach ($RelativePath in $SourceFiles) {
    $FullPath = Join-Path $ProjectRoot $RelativePath

    if (Test-Path -LiteralPath $FullPath -PathType Leaf) {
        Write-Host "[READY] $RelativePath" -ForegroundColor Green
    }
    else {
        Add-Failure "Required project file is missing: $RelativePath"
    }
}

# ============================================================
# SUMMARY
# ============================================================

Write-Host ''

if ($script:Failures.Count -eq 0) {
    Write-Host '========================================' -ForegroundColor Green
    Write-Host '   ENVIRONMENT CHECK PASSED' -ForegroundColor Green
    Write-Host '========================================' -ForegroundColor Green

    if ($script:Warnings.Count -gt 0) {
        Write-Host "Warnings: $($script:Warnings.Count)"
    }

    exit 0
}

Write-Host '========================================' -ForegroundColor Red
Write-Host '   ENVIRONMENT CHECK FAILED' -ForegroundColor Red
Write-Host '========================================' -ForegroundColor Red
Write-Host "Problems found: $($script:Failures.Count)" -ForegroundColor Red

foreach ($Failure in $script:Failures) {
    Write-Host " - $Failure" -ForegroundColor Red
}

if ($script:Warnings.Count -gt 0) {
    Write-Host "Warnings: $($script:Warnings.Count)" -ForegroundColor Yellow
}

exit 1
