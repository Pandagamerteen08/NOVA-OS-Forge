$ErrorActionPreference = 'Stop'

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$RequiredFiles = @(
    'README.md',
    'Cargo.toml',
    'rust-toolchain.toml',
    '.gitignore',
    '.gitattributes',
    'kernel\Cargo.toml',
    'kernel\src\lib.rs',
    '.vscode\extensions.json',
    'documentation\storage\STORAGE-ARCHITECTURE.md',
    'documentation\hardware\HARDWARE-MATRIX.md'
)

$Missing = @()

foreach ($RelativePath in $RequiredFiles) {
    $FullPath = Join-Path $ProjectRoot $RelativePath
    if (-not (Test-Path -LiteralPath $FullPath -PathType Leaf)) {
        $Missing += $RelativePath
    }
}

if ($Missing.Count -gt 0) {
    Write-Host 'Missing required project files:' -ForegroundColor Red
    $Missing | ForEach-Object { Write-Host " - $_" -ForegroundColor Red }
    exit 1
}

Write-Host 'Required project files are present.' -ForegroundColor Green