[CmdletBinding()]
param(
    [string]$IsoPath,
    [int]$TimeoutSeconds = 180,
    [switch]$ExceptionTest,
    [switch]$PageFaultTest,
    [switch]$DriverTest,
    [switch]$DmaTest,
    [switch]$StorageProbeTest,
    [switch]$StorageWriteTest,
    [switch]$BlockTest,
    [switch]$All
)

$ErrorActionPreference = 'Stop'

# ============================================================
# NOVA OS WINDOWS QEMU BOOT TEST
# ============================================================
# This wrapper uses the shared Python harness. Production boot uses the one
# NOVA OS entry from the production ISO. Diagnostic tests build isolated,
# temporary single-entry test images from source and remove them afterwards.
# The marker definitions are read from core/boot_markers.json by that harness.
#
# Use -All to run the normal production boot, the isolated storage-probe and
# storage-write tests, the exception, page-fault and block tests, plus the
# driver and DMA tests.
# -IsoPath applies only to the production tests (normal, driver, DMA).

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
    if ($StorageProbeTest -or $StorageWriteTest -or $ExceptionTest -or $PageFaultTest -or $DriverTest -or $DmaTest -or $BlockTest) {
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
elseif ($StorageProbeTest) {
    $Arguments += '--storage-probe-test'
}
elseif ($StorageWriteTest) {
    $Arguments += '--storage-write-test'
}
elseif ($BlockTest) {
    $Arguments += '--block-test'
}

& $EntryPoint @Arguments
exit $LASTEXITCODE
