$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS GRAPHICAL QEMU VIRTUAL MACHINE
# ============================================================
# Thin wrapper around the shared Python command `nova vm`.
# It launches the candidate ISO in a graphical QEMU window with
# OVMF and a disposable variable store.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint vm @args
exit $LASTEXITCODE
