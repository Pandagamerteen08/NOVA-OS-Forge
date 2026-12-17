$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WORKSPACE TESTS
# ============================================================
# Thin wrapper around the shared Python command `nova test`.
# Runs the host-side Rust test suite for every host-testable crate.
# The kernel binary is freestanding and has no host test harness.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint test @args
exit $LASTEXITCODE
