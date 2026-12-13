$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WINDOWS ENTRY POINT
# ============================================================
# Runs the shared Python tooling so Windows, Linux, Unix, and macOS
# use one implementation. The Windows scripts are in scripts\windows\.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$Cli = Join-Path $ProjectRoot 'core\cli.py'

if (-not (Test-Path -LiteralPath $Cli -PathType Leaf)) {
    throw "Shared tooling was not found: $Cli"
}

$Python = $null
$PythonPrefix = @()

foreach ($CandidateName in @('python3', 'python', 'py')) {
    $Candidate = Get-Command $CandidateName -ErrorAction SilentlyContinue
    if (-not $Candidate) {
        continue
    }

    $Prefix = if ($CandidateName -eq 'py') { @('-3') } else { @() }
    $Check = @($Prefix) + @(
        '-c',
        'import sys; raise SystemExit(0 if sys.version_info >= (3, 8) else 1)'
    )

    # A Windows Store alias writes an install hint to stderr and exits
    # nonzero. With ErrorActionPreference = Stop, that stderr becomes a
    # terminating error before the fallback can run.
    $PreviousPreference = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & $Candidate.Source @Check 2>$null
    $CheckExit = $LASTEXITCODE
    $ErrorActionPreference = $PreviousPreference

    if ($CheckExit -eq 0) {
        $Python = $Candidate
        $PythonPrefix = $Prefix
        break
    }
}

if (-not $Python) {
    throw 'Python 3.8 or newer was not found. Install it and run this command again.'
}

& $Python.Source @PythonPrefix $Cli @args

exit $LASTEXITCODE
