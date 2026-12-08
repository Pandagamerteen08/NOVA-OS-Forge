$ErrorActionPreference = 'Continue'

Write-Host ''
Write-Host 'NOVA OS Development Environment Check' -ForegroundColor Cyan
Write-Host '=====================================' -ForegroundColor Cyan
Write-Host ''

$Commands = @(
    'rustc',
    'cargo',
    'rustup',
    'git',
    'code',
    'qemu-system-x86_64',
    'nasm',
    'yasm',
    'clang',
    'clangd',
    'lld',
    'cmake',
    'ninja',
    'python',
    'xorriso',
    'gdb',
    'dotnet'
)

foreach ($Command in $Commands) {
    $Found = Get-Command $Command -ErrorAction SilentlyContinue

    if ($Found) {
        Write-Host "[FOUND]   $Command : $($Found.Source)" -ForegroundColor Green
    }
    else {
        Write-Host "[MISSING] $Command" -ForegroundColor Yellow
    }
}

Write-Host ''
Write-Host 'This checks command availability only. It does not verify versions,'
Write-Host 'target configuration, or whether a toolchain can build NOVA OS.'