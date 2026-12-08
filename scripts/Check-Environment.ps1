$ErrorActionPreference = 'Continue'

$ProjectRoot = Split-Path -Parent $PSScriptRoot

Write-Host ''
Write-Host 'NOVA OS Development Environment Check' -ForegroundColor Cyan
Write-Host '=====================================' -ForegroundColor Cyan
Write-Host ''

$Tools = @(
    [pscustomobject]@{ Name = 'Rust compiler'; Command = 'rustc'; Candidates = @(); Arguments = @('--version'); Required = $true }
    [pscustomobject]@{ Name = 'Cargo'; Command = 'cargo'; Candidates = @(); Arguments = @('--version'); Required = $true }
    [pscustomobject]@{ Name = 'Rustup'; Command = 'rustup'; Candidates = @(); Arguments = @('--version'); Required = $true }
    [pscustomobject]@{ Name = 'Git'; Command = 'git'; Candidates = @(); Arguments = @('--version'); Required = $true }
    [pscustomobject]@{ Name = 'QEMU x86-64'; Command = 'qemu-system-x86_64'; Candidates = @('C:\Program Files\qemu\qemu-system-x86_64.exe'); Arguments = @('--version'); Required = $true }
    [pscustomobject]@{ Name = 'Limine host tool'; Command = 'limine'; Candidates = @((Join-Path $ProjectRoot 'tools\limine\limine-tool-windows-x86\limine.exe')); Arguments = @('version', '--version-only'); Required = $true }
    [pscustomobject]@{ Name = 'NASM'; Command = 'nasm'; Candidates = @('C:\Program Files\NASM\nasm.exe'); Arguments = @('-v'); Required = $false }
    [pscustomobject]@{ Name = 'LLVM Clang'; Command = 'clang'; Candidates = @('C:\Program Files\LLVM\bin\clang.exe'); Arguments = @('--version'); Required = $false }
    [pscustomobject]@{ Name = 'LLVM linker'; Command = 'lld-link'; Candidates = @('C:\Program Files\LLVM\bin\lld-link.exe'); Arguments = @('--version'); Required = $false }
    [pscustomobject]@{ Name = 'CMake'; Command = 'cmake'; Candidates = @('C:\Program Files\CMake\bin\cmake.exe'); Arguments = @('--version'); Required = $false }
    [pscustomobject]@{ Name = 'Python'; Command = 'python'; Candidates = @(); Arguments = @('--version'); Required = $false }
    [pscustomobject]@{ Name = 'xorriso'; Command = 'xorriso'; Candidates = @('C:\msys64\usr\bin\xorriso.exe'); Arguments = @('--version'); Required = $false }
    [pscustomobject]@{ Name = '.NET SDKs'; Command = 'dotnet'; Candidates = @(); Arguments = @('--list-sdks'); Required = $false }
    [pscustomobject]@{ Name = 'Visual Studio Code'; Command = 'code'; Candidates = @(); Arguments = @('--version'); Required = $false }
)

$RequiredFailures = 0

foreach ($Tool in $Tools) {
    $Resolved = Get-Command $Tool.Command -ErrorAction SilentlyContinue
    $ToolPath = if ($Resolved) { $Resolved.Source } else { $null }

    if (-not $ToolPath) {
        foreach ($Candidate in $Tool.Candidates) {
            if (Test-Path -LiteralPath $Candidate -PathType Leaf) {
                $ToolPath = $Candidate
                break
            }
        }
    }

    if (-not $ToolPath) {
        $Status = if ($Tool.Required) { 'REQUIRED MISSING' } else { 'OPTIONAL MISSING' }
        Write-Host "[$Status] $($Tool.Name)" -ForegroundColor Yellow
        if ($Tool.Required) { $RequiredFailures++ }
        continue
    }

    try {
        $Output = @(& $ToolPath @($Tool.Arguments) 2>&1)
        $ExitCode = $LASTEXITCODE

        if ($null -eq $ExitCode -or $ExitCode -eq 0) {
            Write-Host "[READY] $($Tool.Name) ($ToolPath)" -ForegroundColor Green
            $Output | ForEach-Object { Write-Host "        $_" }
        }
        else {
            Write-Host "[FAILED] $($Tool.Name) exited with code $ExitCode ($ToolPath)" -ForegroundColor Red
            $Output | ForEach-Object { Write-Host "         $_" }
            if ($Tool.Required) { $RequiredFailures++ }
        }
    }
    catch {
        Write-Host "[FAILED] $($Tool.Name) could not start ($ToolPath): $($_.Exception.Message)" -ForegroundColor Red
        if ($Tool.Required) { $RequiredFailures++ }
    }
}

$FirmwareDirectory = Join-Path $ProjectRoot 'tools\ovmf\x64'
foreach ($FirmwareFile in @('code.fd', 'vars.fd', 'shell.efi')) {
    $FirmwarePath = Join-Path $FirmwareDirectory $FirmwareFile
    if (Test-Path -LiteralPath $FirmwarePath -PathType Leaf) {
        Write-Host "[READY] OVMF firmware: $FirmwarePath" -ForegroundColor Green
    }
    else {
        Write-Host "[MISSING] OVMF firmware: $FirmwarePath" -ForegroundColor Yellow
        $RequiredFailures++
    }
}

Write-Host ''
Write-Host 'Rust target configuration:' -ForegroundColor Cyan
$InstalledTargets = @(rustup target list --installed)
$InstalledTargets | ForEach-Object { Write-Host "[READY] $_" -ForegroundColor Green }
if ($InstalledTargets -notcontains 'x86_64-unknown-none') {
    Write-Host '[REQUIRED MISSING] Rust target x86_64-unknown-none' -ForegroundColor Red
    $RequiredFailures++
}

if ($RequiredFailures -gt 0) {
    Write-Host "`nEnvironment check found $RequiredFailures required issue(s)." -ForegroundColor Red
    exit 1
}

Write-Host "`nRequired tools and OVMF files are available." -ForegroundColor Green
