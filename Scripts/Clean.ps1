$ErrorActionPreference = 'Stop'

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$Targets = @('target', 'build', 'dist', 'artifacts')

foreach ($Target in $Targets) {
    $Path = Join-Path $ProjectRoot $Target

    if (Test-Path -LiteralPath $Path) {
        Remove-Item -LiteralPath $Path -Recurse -Force
        Write-Host "Removed $Target" -ForegroundColor Yellow
    }
}

Write-Host 'Generated build output cleanup completed.' -ForegroundColor Green