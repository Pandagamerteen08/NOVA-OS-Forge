[CmdletBinding()]
param(
    [string]$IsoPath,
    [int]$TimeoutSeconds = 90,
    [switch]$ExceptionTest,
    [switch]$PageFaultTest,
    [switch]$DriverTest,
    [switch]$DmaTest,
    [switch]$BlockTest,
    [switch]$All
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WINDOWS QEMU BOOT TEST
# ============================================================
# This wrapper uses the shared Python harness. It selects a Limine menu entry
# from the one consolidated ISO. The marker definitions are read from
# scripts/core/boot_markers.json by that harness.
#
# Use -All to run the required normal, exception, page-fault and block tests,
# plus the existing driver and DMA tests, against the same ISO.

$EntryPoint = Join-Path $PSScriptRoot 'nova.ps1'

if (-not (Test-Path -LiteralPath $EntryPoint -PathType Leaf)) {
    throw "Shared Windows entry point was not found: $EntryPoint"
}

$Arguments = @('boot-test')

if ($IsoPath) {
    $Arguments += @('--iso', $IsoPath)
}

if ($TimeoutSeconds -gt 0) {
    $Arguments += @('--timeout', [string]$TimeoutSeconds)
}

if ($All) {
    if ($ExceptionTest -or $PageFaultTest -or $DriverTest -or $DmaTest -or $BlockTest) {
        throw 'Use -All by itself, or select one test switch.'
    }

    $Arguments += '--all'
}
elseif ($ExceptionTest) {
    $Arguments += '--exception-test'
}
elseif ($PageFaultTest) {
    $Arguments += '--page-fault-test'
}
elseif ($DriverTest) {
    $Arguments += '--driver-test'
}
elseif ($DmaTest) {
    $Arguments += '--dma-test'
}
elseif ($BlockTest) {
    $Arguments += '--block-test'
}

& $EntryPoint @Arguments
exit $LASTEXITCODE
