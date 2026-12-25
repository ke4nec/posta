#requires -Version 7.0
<#
.SYNOPSIS
    Run Posta's out-of-process Windows UI Automation end-to-end test suite.

.DESCRIPTION
    Compiles `posta.exe` and the `tests/e2e.rs` harness with `--features e2e-test`,
    isolating single-instance mutexes/pipes, temporary data directories, session-scoped
    Windows credentials, and in-memory TLS IMAP/POP3/SMTP test servers.
    Screenshots and diagnostic artifacts are written under `target/e2e/`.

.EXAMPLE
    .\scripts\e2e.ps1
    .\scripts\e2e.ps1 -Release
    .\scripts\e2e.ps1 -Filter e2e_02_imap_smtp
    .\scripts\e2e.ps1 -NoCapture
    .\scripts\e2e.ps1 -IncludeIgnored -Filter e2e_07b
#>
[CmdletBinding()]
param(
    [switch]$Release,
    [string]$Filter = '',
    [switch]$NoCapture,
    # Also run the slow cases that are ignored by default (real backoff waits of a minute or more).
    [switch]$IncludeIgnored
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $cargoArgs = @(
        'test',
        '--locked',
        '--features', 'e2e-test',
        '--test', 'e2e'
    )
    if ($Release) {
        $cargoArgs += '--release'
    }
    $cargoArgs += '--'
    $cargoArgs += '--test-threads=1'
    if ($NoCapture) {
        $cargoArgs += '--nocapture'
    }
    if ($IncludeIgnored) {
        $cargoArgs += '--include-ignored'
    }
    if (-not [string]::IsNullOrWhiteSpace($Filter)) {
        $cargoArgs += $Filter
    }

    Write-Host "[e2e] Running: cargo $($cargoArgs -join ' ')" -ForegroundColor Cyan
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        exit $LASTEXITCODE
    }

    $artifactDir = Join-Path $repoRoot 'target\e2e'
    if (Test-Path -LiteralPath $artifactDir) {
        $shots = @(Get-ChildItem -LiteralPath $artifactDir -Filter '*.png')
        Write-Host "[e2e] Completed successfully. $($shots.Count) screenshot(s) saved in target\e2e\." -ForegroundColor Green
    }
}
finally {
    Pop-Location
}
