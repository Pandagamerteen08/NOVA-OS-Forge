$ErrorActionPreference = 'Stop'

cargo fmt --all -- --check

if ($LASTEXITCODE -ne 0) {
    throw 'Formatting check failed. Run cargo fmt --all to apply formatting.'
}

Write-Host 'Formatting check passed.' -ForegroundColor Green