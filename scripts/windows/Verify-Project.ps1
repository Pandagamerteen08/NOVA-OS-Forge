$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS PROJECT STRUCTURE VERIFICATION
# ============================================================
# Checks that required files exist, that directory names follow
# the repository convention, that the VS Code tasks only call
# existing scripts, and that .gitignore does not hide the tracked
# boot payloads that the build needs.

$ProjectRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

$RequiredFiles = @(
    'README.md',
    'PROJECT-STATUS.md',
    'Cargo.toml',
    'Cargo.lock',
    'rust-toolchain.toml',
    'rustfmt.toml',
    '.gitignore',
    '.gitattributes',
    '.cargo\config.toml',
    'kernel\Cargo.toml',
    'kernel\linker.ld',
    'kernel\src\lib.rs',
    'kernel\src\main.rs',
    'crates\boot-protocol\Cargo.toml',
    'crates\boot-protocol\src\lib.rs',
    'crates\graphics\Cargo.toml',
    'crates\graphics\src\lib.rs',
    'crates\graphics\src\tests.rs',
    'boot\limine\limine.conf',
    '.vscode\extensions.json',
    '.vscode\tasks.json',
    'scripts\README.md',
    'core\README.md',
    'core\cli.py',
    'core\boot_markers.json',
    'scripts\windows\Build-NOVA.ps1',
    'scripts\windows\Check-Environment.ps1',
    'scripts\windows\Check-Workspace.ps1',
    'scripts\windows\Clean.ps1',
    'scripts\windows\Format.ps1',
    'scripts\windows\Report-Toolchains.ps1',
    'scripts\windows\Run-NOVA-VM.ps1',
    'scripts\windows\Test.ps1',
    'scripts\windows\Test-NOVA.ps1',
    'scripts\windows\Verify-Project.ps1',
    'scripts\unix\README.md',
    'scripts\unix\nova.sh',
    'scripts\unix\boot-test.sh',
    'scripts\unix\build.sh',
    'scripts\unix\check.sh',
    'scripts\unix\check-all.sh',
    'scripts\unix\clean.sh',
    'scripts\unix\env.sh',
    'scripts\unix\format.sh',
    'scripts\unix\languages.sh',
    'scripts\unix\promote.sh',
    'scripts\unix\report.sh',
    'scripts\unix\run-host-checks.sh',
    'scripts\unix\test.sh',
    'scripts\unix\verify.sh',
    'scripts\unix\vm.sh',
    'tools\README.md',
    'tools\limine\BOOTX64.EFI',
    'tools\limine\limine-uefi-cd.bin',
    'tools\limine\limine-tool-windows-x86\limine.exe',
    'tools\ovmf\x64\code.fd',
    'tools\ovmf\x64\vars.fd',
    'documentation\storage\STORAGE-ARCHITECTURE.md',
    'documentation\storage\PARTITION-VIEW.md',
    'documentation\hardware\HARDWARE.md'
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

# ============================================================
# DIRECTORY NAME CONVENTION
# ============================================================

$UppercaseDirectories = @(Get-ChildItem -LiteralPath $ProjectRoot -Directory -Recurse |
    Where-Object {
        $_.FullName -notmatch '[\\/](\.git|target|\.freebuff|build)([\\/]|$)' -and
        $_.FullName -notmatch '[\\/]\.github[\\/]ISSUE_TEMPLATE([\\/]|$)' -and
        $_.Name -cmatch '[A-Z]'
    })

if ($UppercaseDirectories.Count -gt 0) {
    Write-Host 'Directories below the repository root must use lowercase names:' -ForegroundColor Red
    $UppercaseDirectories | ForEach-Object { Write-Host " - $($_.FullName)" -ForegroundColor Red }
    exit 1
}

# ============================================================
# VS CODE TASK SCRIPT REFERENCES
# ============================================================

$AllowedScriptsRoot = @('.gitkeep', 'README.md', 'unix', 'windows')
$UnexpectedScriptsRoot = @(Get-ChildItem -LiteralPath (Join-Path $ProjectRoot 'scripts') |
    Where-Object { $AllowedScriptsRoot -notcontains $_.Name })

if ($UnexpectedScriptsRoot.Count -gt 0) {
    Write-Host 'The scripts root must contain only README.md, .gitkeep and the platform folders:' -ForegroundColor Red
    $UnexpectedScriptsRoot | ForEach-Object { Write-Host " - scripts/$($_.Name)" -ForegroundColor Red }
    exit 1
}

$WrongPlatformFiles = @()
$WrongPlatformFiles += @(
    Get-ChildItem -LiteralPath (Join-Path $ProjectRoot 'scripts\unix') -File |
        Where-Object { $_.Extension -in @('.ps1', '.psm1', '.psd1') } |
        ForEach-Object { "scripts/unix/$($_.Name)" }
)
$WrongPlatformFiles += @(
    Get-ChildItem -LiteralPath (Join-Path $ProjectRoot 'scripts\windows') -File |
        Where-Object { ($_.Extension -in @('.sh', '.bash', '.zsh')) -or ($_.Name -eq 'nova') } |
        ForEach-Object { "scripts/windows/$($_.Name)" }
)

if ($WrongPlatformFiles.Count -gt 0) {
    Write-Host 'Launchers are in the wrong platform folder:' -ForegroundColor Red
    $WrongPlatformFiles | ForEach-Object { Write-Host " - $_" -ForegroundColor Red }
    exit 1
}

$TasksPath = Join-Path $ProjectRoot '.vscode\tasks.json'
$TasksContent = Get-Content -LiteralPath $TasksPath -Raw
$ScriptReferences = [regex]::Matches($TasksContent, 'scripts[\//]([A-Za-z0-9_\/\-]+\.ps1)')
$BrokenTaskReferences = @()

foreach ($Reference in $ScriptReferences) {
    $ScriptName = $Reference.Groups[1].Value
    $ScriptPath = Join-Path $ProjectRoot (Join-Path 'scripts' $ScriptName)

    if (-not (Test-Path -LiteralPath $ScriptPath -PathType Leaf)) {
        $BrokenTaskReferences += $ScriptName
    }
}

if ($BrokenTaskReferences.Count -gt 0) {
    Write-Host 'VS Code tasks call scripts that do not exist:' -ForegroundColor Red
    $BrokenTaskReferences | Sort-Object -Unique | ForEach-Object { Write-Host " - $_" -ForegroundColor Red }
    exit 1
}

# ============================================================
# GIT IGNORE RULES FOR REQUIRED BOOT PAYLOADS
# ============================================================

$IgnoredPatterns = @()
$IgnorePath = Join-Path $ProjectRoot '.gitignore'

foreach ($Line in Get-Content -LiteralPath $IgnorePath) {
    $TrimmedLine = $Line.Trim()

    if ($TrimmedLine -match '^[!]?(\*\.(efi|fd|bin))$') {
        $IgnoredPatterns += $TrimmedLine
    }
}

if ($IgnoredPatterns.Count -gt 0) {
    Write-Host 'The .gitignore file hides boot payloads that the build requires:' -ForegroundColor Red
    $IgnoredPatterns | ForEach-Object { Write-Host " - $_" -ForegroundColor Red }
    Write-Host 'Limine and OVMF payloads are tracked project inputs. Remove these rules.' -ForegroundColor Red
    exit 1
}

Write-Host 'Required project files are present.' -ForegroundColor Green
Write-Host 'Directory names follow the lowercase convention.' -ForegroundColor Green
Write-Host 'Platform launchers are in the correct folders.' -ForegroundColor Green
Write-Host 'VS Code task script references are valid.' -ForegroundColor Green
Write-Host 'Boot payloads are not hidden by .gitignore.' -ForegroundColor Green

exit 0
