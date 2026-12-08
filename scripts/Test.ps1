$ErrorActionPreference = 'Stop'

cargo test --workspace

if ($LASTEXITCODE -ne 0) {
    throw "Cargo tests failed with exit code $LASTEXITCODE."
}

Write-Host 'Workspace tests completed.' -ForegroundColor Green