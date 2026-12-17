$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS PROJECT STRUCTURE VERIFICATION
# ============================================================
# Thin wrapper around the shared Python command `nova verify`.
# Checks required files, directory names, launcher placement,
# VS Code task references, boot markers, badges, documentation
# links, media assets and .gitignore boot-payload rules.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

& $EntryPoint verify @args
exit $LASTEXITCODE
