#requires -Version 7.0
<#
.SYNOPSIS
    Watch source and embedded asset files, then rebuild and restart Posta.

.EXAMPLE
    .\scripts\watch.ps1
    .\scripts\watch.ps1 -Release
    .\scripts\watch.ps1 assets/mail/trip.eml
    .\scripts\watch.ps1 -Release assets/mail/trip.eml
    .\scripts\watch.ps1 -- --tray
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [switch]$Release,

    [ValidateRange(50, 10000)]
    [int]$DebounceMs = 350,

    [Parameter(ValueFromRemainingArguments)]
    [string[]]$AppArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

# Handle an explicit "--" separator if forwarded literally (e.g. interactive -- --tray).
if ($AppArgs.Count -gt 0 -and $AppArgs[0] -eq '--') {
    $AppArgs = [string[]]@($AppArgs | Select-Object -Skip 1)
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$profileName = $Release ? 'release' : 'debug'
$targetDir = if ($env:CARGO_TARGET_DIR) {
    [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR, $repoRoot)
} else {
    Join-Path $repoRoot 'target'
}
$exePath = Join-Path $targetDir $profileName 'posta.exe'
$buildArgs = $Release ? @('build', '--locked', '--release') : @('build', '--locked')

$watchSpecs = @(
    @{ Path = (Join-Path $repoRoot 'src'); IncludeSubdirectories = $true; Extensions = @('.rs') }
    @{ Path = (Join-Path $repoRoot 'locales'); IncludeSubdirectories = $true; Extensions = @('.ftl') }
    @{ Path = (Join-Path $repoRoot 'assets'); IncludeSubdirectories = $true; Extensions = @('.eml', '.png', '.jpg', '.jpeg', '.webp', '.svg', '.ico') }
    @{ Path = (Join-Path $repoRoot 'vendor'); IncludeSubdirectories = $true; Extensions = @('.rs', '.toml') }
    @{ Path = $repoRoot; IncludeSubdirectories = $false; ExactNames = @('Cargo.toml', 'Cargo.lock') }
)

$sourcePrefix = "posta-watch-$([Guid]::NewGuid().ToString('N'))-"
$watchers = [System.Collections.Generic.List[System.IO.FileSystemWatcher]]::new()
$subscriptions = [System.Collections.Generic.List[string]]::new()
$eventSpecs = @{}
$script:appProcess = $null
$script:launchedAt = [DateTime]::MinValue
$script:reportedExit = $false
$script:hasForeignEvents = $false
$pushedLocation = $false

function Write-WatchLog {
    param([string]$Message)
    Write-Host "[watch $(Get-Date -Format 'HH:mm:ss')] $Message" -ForegroundColor Cyan
}

function Get-RelativePath {
    param([string]$FullPath)
    return [System.IO.Path]::GetRelativePath($repoRoot, $FullPath)
}

function Test-RelevantEvent {
    param(
        [hashtable]$Spec,
        [string]$FullPath
    )
    if ([string]::IsNullOrWhiteSpace($FullPath) -or (Test-Path -LiteralPath $FullPath -PathType Container)) {
        return $false
    }
    $leaf = [System.IO.Path]::GetFileName($FullPath)
    if ($Spec.ContainsKey('ExactNames')) {
        return $leaf -in $Spec.ExactNames
    }
    return [System.IO.Path]::GetExtension($leaf) -in $Spec.Extensions
}

function Stop-AppProcess {
    if ($null -eq $script:appProcess) {
        return
    }
    $proc = $script:appProcess
    $script:appProcess = $null
    $script:reportedExit = $false
    try {
        if (-not $proc.HasExited) {
            Write-WatchLog "Stopping Posta (PID $($proc.Id))..."
            # Ask the window to close first so SQLite and window settings can flush cleanly.
            $closed = try { $proc.CloseMainWindow() } catch { $false }
            if (-not $closed -or -not $proc.WaitForExit(800)) {
                if (-not $proc.HasExited) {
                    $proc.Kill()
                    [void]$proc.WaitForExit(3000)
                }
            }
        }
    } catch {
        # Process may have exited between the check and termination call.
    } finally {
        $proc.Dispose()
    }
}

function Start-AppProcess {
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        Write-WatchLog "Executable not found: $exePath"
        return
    }
    $psi = [System.Diagnostics.ProcessStartInfo]::new($exePath)
    $psi.WorkingDirectory = $repoRoot
    $psi.UseShellExecute = $false
    foreach ($arg in $AppArgs) {
        $psi.ArgumentList.Add($arg)
    }
    $proc = [System.Diagnostics.Process]::Start($psi)
    if ($null -eq $proc) {
        Write-WatchLog "Failed to start Posta: $exePath"
        return
    }
    $script:appProcess = $proc
    $script:launchedAt = [DateTime]::UtcNow
    $script:reportedExit = $false
    Write-WatchLog "Started Posta ($profileName, PID $($proc.Id))"
}

function Test-PendingEvents {
    param([System.Collections.Generic.HashSet[string]]$Reasons)
    $matched = $false
    $script:hasForeignEvents = $false
    foreach ($ev in @(Get-Event -ErrorAction SilentlyContinue)) {
        $sourceId = $ev.SourceIdentifier
        if (-not $sourceId.StartsWith($sourcePrefix, [StringComparison]::Ordinal)) {
            $script:hasForeignEvents = $true
            continue
        }
        try {
            $info = $eventSpecs[$sourceId]
            if ($null -eq $info) {
                continue
            }
            if ($info.IsError) {
                [void]$Reasons.Add("watcher buffer reset ($($info.Spec.Path))")
                $matched = $true
                continue
            }
            $eventArgs = $ev.SourceEventArgs
            if ($null -eq $eventArgs) {
                continue
            }
            $candidates = if ($eventArgs -is [System.IO.RenamedEventArgs]) {
                @($eventArgs.FullPath, $eventArgs.OldFullPath)
            } else {
                @($eventArgs.FullPath)
            }
            foreach ($candidate in $candidates) {
                if (Test-RelevantEvent -Spec $info.Spec -FullPath $candidate) {
                    [void]$Reasons.Add((Get-RelativePath $candidate))
                    $matched = $true
                }
            }
        } finally {
            Remove-Event -EventIdentifier $ev.EventIdentifier -ErrorAction SilentlyContinue
        }
    }
    return $matched
}

function Register-Watchers {
    $index = 0
    foreach ($spec in $watchSpecs) {
        if (-not (Test-Path -LiteralPath $spec.Path -PathType Container)) {
            continue
        }
        $watcher = [System.IO.FileSystemWatcher]::new($spec.Path)
        $watcher.IncludeSubdirectories = $spec.IncludeSubdirectories
        $watcher.InternalBufferSize = 65536
        $watcher.NotifyFilter = [System.IO.NotifyFilters]::FileName -bor
            [System.IO.NotifyFilters]::LastWrite -bor
            [System.IO.NotifyFilters]::Size -bor
            [System.IO.NotifyFilters]::CreationTime

        foreach ($eventName in @('Changed', 'Created', 'Deleted', 'Renamed', 'Error')) {
            $sourceId = "$sourcePrefix$index-$eventName"
            $eventSpecs[$sourceId] = @{ Spec = $spec; IsError = ($eventName -eq 'Error') }
            [void](Register-ObjectEvent -InputObject $watcher -EventName $eventName -SourceIdentifier $sourceId)
            $subscriptions.Add($sourceId)
        }

        $watcher.EnableRaisingEvents = $true
        $watchers.Add($watcher)
        $index++
    }
}

try {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'cargo not found in PATH.'
    }

    Push-Location -LiteralPath $repoRoot
    $pushedLocation = $true
    Register-Watchers

    Write-WatchLog "Watching src, locales, assets, vendor, Cargo.toml, Cargo.lock ($profileName). Press Ctrl+C to stop."
    if ($AppArgs.Count -gt 0) {
        Write-WatchLog "App args: $($AppArgs -join ' ')"
    }

    $dirty = $true
    $lastChange = $null
    $reasons = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    [void]$reasons.Add('initial build')

    while ($true) {
        if ($null -ne $script:appProcess -and -not $script:reportedExit) {
            try {
                if ($script:appProcess.HasExited) {
                    $script:reportedExit = $true
                    $exitCode = $script:appProcess.ExitCode
                    $uptime = ([DateTime]::UtcNow - $script:launchedAt).TotalSeconds
                    Write-WatchLog "Posta exited (code $exitCode). Waiting for file changes..."
                    if ($exitCode -eq 0 -and $uptime -lt 2.0) {
                        Write-WatchLog 'Hint: exited immediately; another Posta instance (e.g. in the tray) may already hold the single-instance lock.'
                    }
                }
            } catch {
                $script:reportedExit = $true
            }
        }

        if (Test-PendingEvents -Reasons $reasons) {
            $dirty = $true
            $lastChange = [DateTime]::UtcNow
        }

        if ($dirty) {
            if ($null -ne $lastChange) {
                $elapsed = ([DateTime]::UtcNow - $lastChange).TotalMilliseconds
                if ($elapsed -lt $DebounceMs) {
                    Start-Sleep -Milliseconds ([int][Math]::Min(50, [Math]::Ceiling($DebounceMs - $elapsed)))
                    continue
                }
            }

            $summaryList = @($reasons | Sort-Object)
            $reasons.Clear()
            $dirty = $false
            $lastChange = $null

            $summary = if ($summaryList.Count -le 3) {
                $summaryList -join ', '
            } else {
                "$($summaryList[0..2] -join ', ') (+$($summaryList.Count - 3) more)"
            }

            # Stop our managed process before linking so Windows does not lock posta.exe.
            Stop-AppProcess
            Write-WatchLog "Building ($profileName) after: $summary"
            & cargo @buildArgs
            $buildExit = $LASTEXITCODE

            # If more edits arrived while compiling, rebuild instead of launching a stale binary.
            if (Test-PendingEvents -Reasons $reasons) {
                $dirty = $true
                $lastChange = [DateTime]::UtcNow
                Write-WatchLog 'Files changed during build; queueing another rebuild...'
                continue
            }

            if ($buildExit -ne 0) {
                Write-WatchLog "Build failed (exit $buildExit). Waiting for file changes..."
                continue
            }

            Start-AppProcess
            continue
        }

        if ($script:hasForeignEvents) {
            Start-Sleep -Milliseconds 200
        } else {
            [void](Wait-Event -Timeout 1)
        }
    }
} finally {
    Stop-AppProcess
    foreach ($watcher in $watchers) {
        try {
            $watcher.EnableRaisingEvents = $false
            $watcher.Dispose()
        } catch {
        }
    }
    foreach ($sourceId in $subscriptions) {
        Unregister-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue
        Get-Event -SourceIdentifier $sourceId -ErrorAction SilentlyContinue |
            Remove-Event -ErrorAction SilentlyContinue
    }
    if ($pushedLocation) {
        Pop-Location
    }
}
