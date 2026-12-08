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
    'scripts\Check-Environment.ps1',
    'tools\README.md',
    'tools\limine\limine-tool-windows-x86\limine.exe',
    'tools\ovmf\README.md',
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

$UppercaseDirectories = Get-ChildItem -LiteralPath $ProjectRoot -Directory -Recurse |
    Where-Object {
        $_.FullName -notmatch '[\\/](\.git|target|\.freebuff)([\\/]|$)' -and
        $_.Name -cmatch '[A-Z]'
    }

if ($UppercaseDirectories.Count -gt 0) {
    Write-Host 'Directories below the repository root must use lowercase names:' -ForegroundColor Red
    $UppercaseDirectories | ForEach-Object { Write-Host " - $($_.FullName)" -ForegroundColor Red }
    exit 1
}

Write-Host 'Required project files are present.' -ForegroundColor Green
