$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WINDOWS ENTRY POINT
# ============================================================
# Runs the shared Python tooling so Windows, macOS, Linux and
# FreeBSD use one implementation. The existing PowerShell scripts
# in scripts\ remain available and unchanged.

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$Cli = Join-Path $ProjectRoot 'scripts\core\cli.py'

if (-not (Test-Path -LiteralPath $Cli -PathType Leaf)) {
    throw "Shared tooling was not found: $Cli"
}

$Python = Get-Command python3 -ErrorAction SilentlyContinue
if (-not $Python) {
    $Python = Get-Command python -ErrorAction SilentlyContinue
}
if (-not $Python) {
    $Python = Get-Command py -ErrorAction SilentlyContinue
}

if (-not $Python) {
    throw 'Python 3 was not found. Install it and run this command again.'
}

if ($Python.Name -eq 'py.exe') {
    & $Python.Source -3 $Cli @args
}
else {
    & $Python.Source $Cli @args
}

exit $LASTEXITCODE
