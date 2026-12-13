$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS TOOLCHAIN REPORT
# ============================================================
# Reports which compilers, assemblers, interpreters and build
# tools exist on this machine, and which are missing.
#
# This script is read-only. It builds nothing, installs nothing
# and changes nothing. A missing optional tool is not an error:
# the required NOVA toolchain is reported in its own section.
#
# See documentation\development\LANGUAGE-AND-TOOLCHAIN-PLAN.md.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

function Resolve-ToolPath {
    param(
        [string]$Name,
        [string[]]$FallbackPaths = @(),
        [string]$FallbackGlob = ''
    )

    $Command = Get-Command $Name -ErrorAction SilentlyContinue

    if ($Command) {
        return [pscustomobject]@{ Path = $Command.Source; OnPath = $true }
    }

    foreach ($FallbackPath in $FallbackPaths) {
        if (Test-Path -LiteralPath $FallbackPath -PathType Leaf) {
            return [pscustomobject]@{ Path = $FallbackPath; OnPath = $false }
        }
    }

    # A version-numbered tool path changes with every update. A glob
    # finds the newest match without hard-coding a version.
    if ($FallbackGlob) {
        $Match = Get-ChildItem -Path $FallbackGlob -ErrorAction SilentlyContinue |
            Sort-Object -Property FullName -Descending |
            Select-Object -First 1

        if ($Match) {
            return [pscustomobject]@{ Path = $Match.FullName; OnPath = $false }
        }
    }

    return $null
}

function Get-FirstLine {
    param(
        [string]$ToolPath,
        [string[]]$Arguments
    )

    $PreviousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'

    try {
        $Line = (& $ToolPath @Arguments 2>&1 | Select-Object -First 1)
    }
    catch {
        # Some installed wrappers are broken, for example npm.ps1 without
        # node. Report the tool as unreadable instead of aborting the report.
        $Line = $null
    }
    finally {
        $ErrorActionPreference = $PreviousPreference
    }

    if (-not $Line) {
        return '(no version output)'
    }

    return ([string]$Line).Trim()
}

$script:Ready = 0
$script:Missing = 0

function Report-Tool {
    param(
        [string]$Name,
        [string[]]$VersionArguments,
        [string[]]$FallbackPaths = @(),
        [string]$FallbackGlob = '',
        [switch]$Required
    )

    $Resolved = Resolve-ToolPath -Name $Name -FallbackPaths $FallbackPaths -FallbackGlob $FallbackGlob

    if (-not $Resolved) {
        if ($Required) {
            Write-Host "[FAIL] $Name is missing and is required." -ForegroundColor Red
        }
        else {
            Write-Host "[MISSING] $Name" -ForegroundColor DarkGray
        }

        $script:Missing++
        return
    }

    $Version = Get-FirstLine -ToolPath $Resolved.Path -Arguments $VersionArguments

    if ($Resolved.OnPath) {
        Write-Host ("[READY] {0,-22} {1}" -f $Name, $Version) -ForegroundColor Green
    }
    else {
        Write-Host ("[READY] {0,-22} {1} (not on PATH)" -f $Name, $Version) -ForegroundColor Yellow
    }

    $script:Ready++
}

function Write-Section {
    param([string]$Title)

    Write-Host ''
    Write-Host $Title -ForegroundColor Cyan
}

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host '        NOVA OS TOOLCHAIN REPORT' -ForegroundColor Cyan
Write-Host '========================================' -ForegroundColor Cyan
Write-Host "Project: $ProjectRoot"
Write-Host "Date:    $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
Write-Host ''
Write-Host '[READY] means the tool exists on this machine.'
Write-Host 'It does not mean NOVA OS supports the language.'
Write-Host 'Only a QEMU boot test proves in-kernel code.'

# ============================================================
# REQUIRED FOR THE NOVA BUILD
# ============================================================

Write-Section 'Required for the NOVA build'

Report-Tool -Name 'cargo' -VersionArguments @('--version') -Required
Report-Tool -Name 'rustc' -VersionArguments @('-V') -Required
Report-Tool -Name 'rustup' -VersionArguments @('-V') -Required
Report-Tool -Name 'xorriso' -VersionArguments @('--version') -FallbackPaths @('C:\msys64\usr\bin\xorriso.exe') -Required
Report-Tool -Name 'qemu-system-x86_64' -VersionArguments @('--version') -FallbackPaths @(
    'C:\Program Files\qemu\qemu-system-x86_64.exe',
    'C:\Program Files\qemu\qemu-system-x86_64w.exe'
) -Required

$RustupResolved = Resolve-ToolPath -Name 'rustup'
$RustupPath = $null

if ($RustupResolved) {
    $RustupPath = $RustupResolved.Path
}

if ($RustupPath) {
    $Targets = @(& $RustupPath target list --installed 2>&1)

    if ($Targets -contains 'x86_64-unknown-none') {
        Write-Host '[READY] Rust target x86_64-unknown-none' -ForegroundColor Green
        $script:Ready++
    }
    else {
        Write-Host '[FAIL] Rust target x86_64-unknown-none is not installed.' -ForegroundColor Red
        $script:Missing++
    }

    $Components = @(& $RustupPath component list --installed 2>&1)

    foreach ($Component in @('rustfmt', 'clippy', 'llvm-tools', 'rust-src')) {
        if (@($Components | Where-Object { $_ -like "$Component*" }).Count -gt 0) {
            Write-Host "[READY] Rust component $Component" -ForegroundColor Green
            $script:Ready++
        }
        else {
            Write-Host "[MISSING] Rust component $Component" -ForegroundColor DarkGray
            $script:Missing++
        }
    }
}

# ============================================================
# C AND C++ TOOLCHAINS
# ============================================================

Write-Section 'C and C++ toolchains'

Report-Tool -Name 'clang' -VersionArguments @('--version')
Report-Tool -Name 'gcc' -VersionArguments @('--version')
Report-Tool -Name 'cl' -VersionArguments @() -FallbackGlob 'C:\Program Files\Microsoft Visual Studio\*\*\VC\Tools\MSVC\*\bin\Hostx64\x64\cl.exe'
Report-Tool -Name 'zig' -VersionArguments @('version')

Write-Section 'Assemblers and linkers'

Report-Tool -Name 'nasm' -VersionArguments @('-v')
Report-Tool -Name 'ld' -VersionArguments @('--version')
Report-Tool -Name 'ld.lld' -VersionArguments @('--version')
Report-Tool -Name 'lld-link' -VersionArguments @('--version')
Report-Tool -Name 'rust-lld' -VersionArguments @('-flavor', 'gnu', '--version') -FallbackGlob (Join-Path $env:USERPROFILE '.rustup\toolchains\*\lib\rustlib\*\bin\rust-lld.exe')

# ============================================================
# LANGUAGES AND RUNTIMES NOT USED BY THE BUILD
# ============================================================

Write-Section 'Other languages and runtimes (not used by the build)'

Report-Tool -Name 'python' -VersionArguments @('--version')
Report-Tool -Name 'node' -VersionArguments @('--version')
Report-Tool -Name 'npm' -VersionArguments @('--version')
Report-Tool -Name 'dotnet' -VersionArguments @('--version')
Report-Tool -Name 'java' -VersionArguments @('-version')
Report-Tool -Name 'go' -VersionArguments @('version')
Report-Tool -Name 'lua' -VersionArguments @('-v')
Report-Tool -Name 'swift' -VersionArguments @('--version')
Report-Tool -Name 'kotlinc' -VersionArguments @('-version')
Report-Tool -Name 'ruby' -VersionArguments @('--version')
Report-Tool -Name 'perl' -VersionArguments @('-e', 'print $^V')

Write-Section 'Build, packaging and version control'

Report-Tool -Name 'cmake' -VersionArguments @('--version')
Report-Tool -Name 'make' -VersionArguments @('--version')
Report-Tool -Name 'ninja' -VersionArguments @('--version')
Report-Tool -Name 'git' -VersionArguments @('--version')

# ============================================================
# SUMMARY
# ============================================================

Write-Host ''
Write-Host '========================================' -ForegroundColor Cyan
Write-Host "Ready: $script:Ready    Missing or not found: $script:Missing"
Write-Host 'This report does not prove that any language runs on NOVA OS.'
Write-Host 'Only a QEMU boot test proves in-kernel code.'
Write-Host '========================================' -ForegroundColor Cyan

exit 0
