[CmdletBinding()]
param(
    [switch]$IncludeTarget,
    [switch]$IncludeReports,
    [switch]$Preview,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$RemainingArguments = @()
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS SAFE CLEAN
# ============================================================
# Thin wrapper around the shared Python command `nova clean`.
# Removes only disposable generated files. Candidate ISOs, the
# known-good ISO, the OVMF variable store, the manifest, checksums,
# the validation record and source files are preserved.
#
# This script never removes the whole build directory.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

$Arguments = @()

if ($IncludeTarget) {
    $Arguments += '--include-target'
}

if ($IncludeReports) {
    $Arguments += '--include-reports'
}

if ($Preview) {
    $Arguments += '--preview'
}

$Arguments += @($RemainingArguments)

& $EntryPoint clean @Arguments
exit $LASTEXITCODE
