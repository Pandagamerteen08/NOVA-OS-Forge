$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS TOOLCHAIN REPORT
# ============================================================
# Thin wrapper around the shared Python command `nova report`.
# Reports which compilers, assemblers, interpreters and build
# tools exist on this machine, and which are missing.
#
# This script is read-only. It builds nothing, installs nothing
# and changes nothing. A missing optional tool is not an error:
# the required NOVA toolchain is reported in its own section.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint report @args
exit $LASTEXITCODE
