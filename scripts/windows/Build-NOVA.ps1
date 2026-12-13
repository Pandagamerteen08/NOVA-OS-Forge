[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WINDOWS BUILD ENTRY POINT
# ============================================================
# This wrapper uses the shared Python implementation. One consolidated ISO
# contains the normal, exception, page-fault and block-test kernels.
#
# The build never writes build\known-good. Promotion is a separate command:
#   .\scripts\windows\nova.ps1 promote-known-good
#
# A failed build never removes the previous candidate or the known-good ISO.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint build @args
exit $LASTEXITCODE
