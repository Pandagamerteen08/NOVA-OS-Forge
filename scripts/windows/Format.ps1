[CmdletBinding()]
param(
    [switch]$Fix,
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$RemainingArguments = @()
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS FORMATTING
# ============================================================
# Thin wrapper around the shared Python command `nova format`.
# Without -Fix this script only checks formatting.
# With -Fix it rewrites the workspace sources.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

$Arguments = @()

if ($Fix) {
    $Arguments += '--fix'
}

$Arguments += @($RemainingArguments)

& $EntryPoint format @Arguments
exit $LASTEXITCODE
