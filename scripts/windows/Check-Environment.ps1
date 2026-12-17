$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS ENVIRONMENT CHECK
# ============================================================
# Thin wrapper around the shared Python command `nova env`.
# It checks the host tools, Rust components, firmware payloads and
# source files that the NOVA build and boot-test scripts need.
# It builds nothing and changes nothing.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint env @args
exit $LASTEXITCODE
