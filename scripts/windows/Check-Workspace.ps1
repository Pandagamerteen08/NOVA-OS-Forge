$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WORKSPACE CHECK
# ============================================================
# Thin wrapper around the shared Python command `nova check`.
# It checks the host-testable crates and the complete freestanding
# x86-64 workspace. It writes no ISO and changes no source file.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint check @args
exit $LASTEXITCODE
