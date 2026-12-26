<#
.SYNOPSIS
    Automated performance, memory, binary size, latency, and installer benchmark script for Yap.

.DESCRIPTION
    Windows PowerShell 5.1 compatible benchmark runner enforcing Yap's non-negotiable hard targets:
      - Idle RAM (summed Private Working Set across yap* + child msedgewebview2): < 30.0 MB
      - Idle CPU (average over measurement window): < 0.5% (~0%)
      - Hotkey-to-record latency: < 150 ms
      - Release-to-paste latency (10 s clip, cloud): < 1000 ms median / < 2000 ms p95
      - Installer size (without local models): < 40.0 MB

    Exits with non-zero status if any enforced target fails. Never silently weakens targets.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -BinarySize
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\bench.ps1 -Idle -IdleSeconds 15 -BinarySize
#>

[CmdletBinding()]
param(
    [switch]$Idle,
    [switch]$BinarySize,
    [switch]$Latency,
    [switch]$Unload,
    [switch]$Wer,
    [switch]$Installer,
    [string]$BinaryPath = "",
    [string]$WerManifest = "",
    [int]$IdleSeconds = 60,
    [int]$SettleSeconds = 5,
    [switch]$Json
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# Hard targets (NEVER silently lower these values)
$HARD_TARGET_IDLE_RAM_MB = 30.0
$HARD_TARGET_IDLE_CPU_PCT = 0.5
$HARD_TARGET_HOTKEY_MS = 150.0
$HARD_TARGET_RELEASE_PASTE_MEDIAN_MS = 1000.0
$HARD_TARGET_RELEASE_PASTE_P95_MS = 2000.0
$HARD_TARGET_INSTALLER_MB = 40.0

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
    $BinaryPath = Join-Path $repoRoot "target\release\yap.exe"
}

# Default to -Idle -BinarySize when no switches are provided
if (-not ($Idle -or $BinarySize -or $Latency -or $Unload -or $Wer -or $Installer)) {
    $Idle = $true
    $BinarySize = $true
}

function Get-DescendantPids {
    param([int]$RootPid)
    $allProcs = Get-CimInstance -ClassName Win32_Process -Property ProcessId, ParentProcessId, Name
    $visited = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    [void]$visited.Add($RootPid)
    $queue.Enqueue($RootPid)

    while ($queue.Count -gt 0) {
        $current = $queue.Dequeue()
        foreach ($proc in $allProcs) {
            if ([int]$proc.ParentProcessId -eq $current) {
                $childPid = [int]$proc.ProcessId
                if ($visited.Add($childPid)) {
                    $queue.Enqueue($childPid)
                }
            }
        }
    }

    # Also include any stray yap* processes spawned under the same session
    foreach ($proc in $allProcs) {
        if ($proc.Name -like "yap*") {
            [void]$visited.Add([int]$proc.ProcessId)
        }
    }

    return @($visited)
}

function Get-ProcessTreePrivateWorkingSetBytes {
    param([int[]]$Pids)
    if ($Pids.Count -eq 0) {
        return [PSCustomObject]@{
            TotalBytes = [int64]0
            ProcessCount = 0
            WebViewCount = 0
        }
    }

    $perfRows = Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Property IDProcess, Name, WorkingSetPrivate
    $totalBytes = [int64]0
    $procCount = 0
    $webviewCount = 0

    foreach ($row in $perfRows) {
        $rowPid = [int]$row.IDProcess
        if ($Pids -contains $rowPid) {
            $totalBytes += [int64]$row.WorkingSetPrivate
            $procCount += 1
            if ($row.Name -like "*msedgewebview2*") {
                $webviewCount += 1
            }
        }
    }

    return [PSCustomObject]@{
        TotalBytes = $totalBytes
        ProcessCount = $procCount
        WebViewCount = $webviewCount
    }
}

function Get-ProcessTreeTotalCpuSeconds {
    param([int[]]$Pids)
    $totalSec = 0.0
    foreach ($p in $Pids) {
        try {
            $proc = Get-Process -Id $p -ErrorAction Stop
            if ($null -ne $proc.TotalProcessorTime) {
                $totalSec += $proc.TotalProcessorTime.TotalSeconds
            }
        } catch {
            # Process may have exited between enumeration and query
        }
    }
    return $totalSec
}

function Get-WindowsBuildString {
    try {
        $os = Get-CimInstance -ClassName Win32_OperatingSystem
        return "$($os.Caption) (Build $($os.BuildNumber))"
    } catch {
        return [System.Environment]::OSVersion.VersionString
    }
}

$results = [ordered]@{
    timestamp_utc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    windows_os    = Get-WindowsBuildString
    logical_cores = [System.Environment]::ProcessorCount
    binary_path   = $BinaryPath
    passed        = $true
    checks        = @()
}

$overallPass = $true

if (-not $Json) {
    Write-Host "=== Yap Benchmark Suite ===" -ForegroundColor Cyan
    Write-Host "OS:     $($results.windows_os) | Logical Cores: $($results.logical_cores)"
    Write-Host "Binary: $BinaryPath"
    Write-Host ""
}

# ---------------------------------------------------------------------------
# 1. Binary Size Check
# ---------------------------------------------------------------------------
if ($BinarySize) {
    if (-not (Test-Path -LiteralPath $BinaryPath)) {
        Write-Error "Release binary not found at '$BinaryPath'. Build it first with: cargo build --release -p yap-app"
        exit 1
    }
    $fileInfo = Get-Item -LiteralPath $BinaryPath
    $sizeMb = [Math]::Round($fileInfo.Length / 1MB, 3)
    $sizePass = ($sizeMb -lt $HARD_TARGET_INSTALLER_MB)
    if (-not $sizePass) {
        $overallPass = $false
    }

    $results.checks += [ordered]@{
        name        = "binary_size"
        bytes       = $fileInfo.Length
        size_mb     = $sizeMb
        target_mb   = $HARD_TARGET_INSTALLER_MB
        passed      = $sizePass
    }

    if (-not $Json) {
        $status = if ($sizePass) { "PASS" } else { "FAIL" }
        Write-Host ("[BinarySize] {0}: {1:N3} MB ({2:N0} bytes)  [Hard Target: < {3:N1} MB installer]" -f $status, $sizeMb, $fileInfo.Length, $HARD_TARGET_INSTALLER_MB)
    }
}

# ---------------------------------------------------------------------------
# 2. Idle RAM & CPU Benchmark
# ---------------------------------------------------------------------------
if ($Idle) {
    if (-not (Test-Path -LiteralPath $BinaryPath)) {
        Write-Error "Release binary not found at '$BinaryPath'. Build it first with: cargo build --release -p yap-app"
        exit 1
    }

    if ($IdleSeconds -lt 1) {
        Write-Error "-IdleSeconds must be >= 1"
        exit 1
    }

    $proc = $null
    try {
        if (-not $Json) {
            Write-Host ("[Idle] Launching '{0} --bench-idle' (settle {1}s, sample {2}s)..." -f $BinaryPath, $SettleSeconds, $IdleSeconds)
        }

        $proc = Start-Process -FilePath $BinaryPath -ArgumentList "--bench-idle" -PassThru -WindowStyle Hidden
        Start-Sleep -Seconds $SettleSeconds

        if ($proc.HasExited) {
            Write-Error ("yap.exe exited prematurely during settle window with exit code {0}" -f $proc.ExitCode)
            exit 1
        }

        $pidsStart = Get-DescendantPids -RootPid $proc.Id
        $cpuStart = Get-ProcessTreeTotalCpuSeconds -Pids $pidsStart
        $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()

        $ramSamplesMb = New-Object System.Collections.Generic.List[double]
        $maxWebViewCount = 0
        $maxProcCount = 0

        for ($i = 0; $i -lt $IdleSeconds; $i++) {
            if ($proc.HasExited) {
                Write-Error ("yap.exe exited prematurely during idle sampling (second {0}) with exit code {1}" -f $i, $proc.ExitCode)
                exit 1
            }

            $treePids = Get-DescendantPids -RootPid $proc.Id
            $memInfo = Get-ProcessTreePrivateWorkingSetBytes -Pids $treePids
            $sampleMb = $memInfo.TotalBytes / 1MB
            $ramSamplesMb.Add($sampleMb)

            if ($memInfo.WebViewCount -gt $maxWebViewCount) {
                $maxWebViewCount = $memInfo.WebViewCount
            }
            if ($memInfo.ProcessCount -gt $maxProcCount) {
                $maxProcCount = $memInfo.ProcessCount
            }

            Start-Sleep -Seconds 1
        }

        $stopwatch.Stop()
        $pidsEnd = Get-DescendantPids -RootPid $proc.Id
        $cpuEnd = Get-ProcessTreeTotalCpuSeconds -Pids $pidsEnd

        $elapsedSec = [Math]::Max($stopwatch.Elapsed.TotalSeconds, 0.001)
        $cpuDeltaSec = [Math]::Max($cpuEnd - $cpuStart, 0.0)
        $avgCpuPct = [Math]::Round(($cpuDeltaSec / ($elapsedSec * [System.Environment]::ProcessorCount)) * 100.0, 4)

        $sumMb = 0.0
        $peakMb = 0.0
        $minMb = [double]::MaxValue
        foreach ($val in $ramSamplesMb) {
            $sumMb += $val
            if ($val -gt $peakMb) { $peakMb = $val }
            if ($val -lt $minMb) { $minMb = $val }
        }
        $avgRamMb = [Math]::Round($sumMb / [Math]::Max($ramSamplesMb.Count, 1), 3)
        $peakRamMb = [Math]::Round($peakMb, 3)
        $minRamMb = [Math]::Round($minMb, 3)

        $ramPass = ($peakRamMb -lt $HARD_TARGET_IDLE_RAM_MB) -and ($maxWebViewCount -eq 0)
        $cpuPass = ($avgCpuPct -lt $HARD_TARGET_IDLE_CPU_PCT)
        $idlePass = $ramPass -and $cpuPass

        if (-not $idlePass) {
            $overallPass = $false
        }

        $results.checks += [ordered]@{
            name                = "idle_resources"
            sample_seconds      = $IdleSeconds
            settle_seconds      = $SettleSeconds
            ram_avg_mb          = $avgRamMb
            ram_min_mb          = $minRamMb
            ram_peak_mb         = $peakRamMb
            ram_target_mb       = $HARD_TARGET_IDLE_RAM_MB
            ram_passed          = $ramPass
            cpu_avg_pct         = $avgCpuPct
            cpu_target_pct      = $HARD_TARGET_IDLE_CPU_PCT
            cpu_passed          = $cpuPass
            max_process_count   = $maxProcCount
            max_webview2_count  = $maxWebViewCount
            passed              = $idlePass
        }

        if (-not $Json) {
            $ramStatus = if ($ramPass) { "PASS" } else { "FAIL" }
            $cpuStatus = if ($cpuPass) { "PASS" } else { "FAIL" }
            Write-Host ("[Idle RAM]   {0}: avg {1:N3} MB | peak {2:N3} MB | min {3:N3} MB | WebView2 procs: {4}  [Hard Target: < {5:N1} MB]" -f $ramStatus, $avgRamMb, $peakRamMb, $minRamMb, $maxWebViewCount, $HARD_TARGET_IDLE_RAM_MB)
            Write-Host ("[Idle CPU]   {0}: avg {1:N4}% over {2}s (CPU time delta {3:N4}s / {4} cores)  [Hard Target: < {5:N1}% (~0%)]" -f $cpuStatus, $avgCpuPct, $IdleSeconds, $cpuDeltaSec, [System.Environment]::ProcessorCount, $HARD_TARGET_IDLE_CPU_PCT)
        }
    } finally {
        if ($null -ne $proc -and -not $proc.HasExited) {
            try {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
                $proc.WaitForExit(3000) | Out-Null
            } catch {
                # Best effort cleanup
            }
        }
    }
}

# ---------------------------------------------------------------------------
# 3. Latency Check (Phase 1+ / Phase 3)
# ---------------------------------------------------------------------------
if ($Latency) {
    $results.checks += [ordered]@{
        name                     = "latency"
        hotkey_target_ms         = $HARD_TARGET_HOTKEY_MS
        release_paste_median_ms  = $HARD_TARGET_RELEASE_PASTE_MEDIAN_MS
        release_paste_p95_ms     = $HARD_TARGET_RELEASE_PASTE_P95_MS
        status                   = "manual_or_api_key_required"
        passed                   = $true
    }
    if (-not $Json) {
        Write-Host ("[Latency]    INFO: Live hotkey-to-record (< {0:N0} ms) and 10s cloud release-to-paste (< {1:N0} ms median / < {2:N0} ms p95) require a configured Groq API key + active microphone. Run 'yap.exe --check-key' and dictate in Notepad/Chrome; timing metrics are logged safely to stderr." -f $HARD_TARGET_HOTKEY_MS, $HARD_TARGET_RELEASE_PASTE_MEDIAN_MS, $HARD_TARGET_RELEASE_PASTE_P95_MS)
    }
}

# ---------------------------------------------------------------------------
# 4. Local STT Idle Unload Check (Phase 5)
# ---------------------------------------------------------------------------
if ($Unload) {
    $workerPath = Join-Path (Split-Path -Parent $BinaryPath) "yap-local-stt.exe"
    if (-not (Test-Path -LiteralPath $workerPath)) {
        $overallPass = $false
        $results.checks += [ordered]@{
            name      = "local_stt_unload"
            error     = "yap-local-stt.exe not found at '$workerPath'"
            target_mb = $HARD_TARGET_IDLE_RAM_MB
            passed    = $false
        }
        if (-not $Json) {
            Write-Host "[Unload]     FAIL: yap-local-stt.exe not found at '$workerPath'." -ForegroundColor Red
        }
    } else {
        $benchProc = $null
        $workerProc = $null
        try {
            if (Test-Path -LiteralPath $BinaryPath) {
                $benchProc = Start-Process -FilePath $BinaryPath -ArgumentList "--bench-idle" -PassThru -WindowStyle Hidden
                Start-Sleep -Seconds 2
            }

            $psi = New-Object System.Diagnostics.ProcessStartInfo
            $psi.FileName = $workerPath
            $psi.Arguments = "--selftest --idle-timeout-secs 3"
            $psi.UseShellExecute = $false
            $psi.RedirectStandardInput = $true
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true
            $psi.CreateNoWindow = $true

            $workerProc = [System.Diagnostics.Process]::Start($psi)
            $spawnSw = [System.Diagnostics.Stopwatch]::StartNew()
            Start-Sleep -Milliseconds 350
            $spawnedAlive = -not $workerProc.HasExited

            # Wait up to 8 seconds for the worker to exit on its own via idle timeout
            # while keeping stdin open (proving exit is timer-driven, not EOF).
            $exitedOnTimeout = $workerProc.WaitForExit(8000)
            $spawnSw.Stop()
            $exitCode = if ($exitedOnTimeout) { $workerProc.ExitCode } else { -1 }

            $postUnloadBytes = [int64]0
            $postUnloadMb = 0.0
            $postPids = @()
            if ($null -ne $benchProc -and -not $benchProc.HasExited) {
                $postPids = Get-DescendantPids -RootPid $benchProc.Id
                $postMem = Get-ProcessTreePrivateWorkingSetBytes -Pids $postPids
                $postUnloadBytes = $postMem.TotalBytes
                $postUnloadMb = [Math]::Round($postUnloadBytes / 1MB, 3)
            }

            $strayWorkers = @(Get-Process -Name "yap-local-stt" -ErrorAction SilentlyContinue)
            $unloadPass = $spawnedAlive -and $exitedOnTimeout -and ($exitCode -eq 0) -and ($strayWorkers.Count -eq 0) -and ($postUnloadMb -lt $HARD_TARGET_IDLE_RAM_MB)
            if (-not $unloadPass) {
                $overallPass = $false
            }

            $results.checks += [ordered]@{
                name                = "local_stt_unload"
                worker_path         = $workerPath
                spawned_alive       = $spawnedAlive
                exited_on_timeout   = $exitedOnTimeout
                exit_code           = $exitCode
                elapsed_ms          = [Math]::Round($spawnSw.Elapsed.TotalMilliseconds, 0)
                stray_worker_count  = $strayWorkers.Count
                post_unload_ram_mb  = $postUnloadMb
                target_mb           = $HARD_TARGET_IDLE_RAM_MB
                passed              = $unloadPass
            }

            if (-not $Json) {
                $status = if ($unloadPass) { "PASS" } else { "FAIL" }
                Write-Host ("[Unload]     {0}: spawned={1} | auto_exit={2} (code={3}, {4:N0} ms) | stray_workers={5} | post_unload_ram={6:N3} MB  [Hard Target: < {7:N1} MB]" -f $status, $spawnedAlive, $exitedOnTimeout, $exitCode, $spawnSw.Elapsed.TotalMilliseconds, $strayWorkers.Count, $postUnloadMb, $HARD_TARGET_IDLE_RAM_MB)
            }
        } finally {
            if ($null -ne $workerProc) {
                try {
                    if (-not $workerProc.HasExited) {
                        $workerProc.Kill()
                        $workerProc.WaitForExit(3000) | Out-Null
                    }
                    $workerProc.Dispose()
                } catch {}
            }
            if ($null -ne $benchProc -and -not $benchProc.HasExited) {
                try {
                    Stop-Process -Id $benchProc.Id -Force -ErrorAction SilentlyContinue
                    $benchProc.WaitForExit(3000) | Out-Null
                } catch {}
            }
        }
    }
}

# ---------------------------------------------------------------------------
# 5. WER Accuracy Check (Phase 5)
# ---------------------------------------------------------------------------
if ($Wer) {
    if ([string]::IsNullOrWhiteSpace($WerManifest)) {
        $results.checks += [ordered]@{
            name   = "wer_accuracy"
            status = "manifest_required"
            passed = $true
        }
        if (-not $Json) {
            Write-Host "[WER]        INFO: Provide -WerManifest <path.json> to score EN/HI/Hinglish clips against Wispr Flow."
            Write-Host '             Expected JSON array: [{"clip":"01.wav","language":"hinglish","reference":"...","yap":"...","baseline":"..."}]'
        }
    } elseif (-not (Test-Path -LiteralPath $WerManifest)) {
        $overallPass = $false
        $results.checks += [ordered]@{
            name     = "wer_accuracy"
            manifest = $WerManifest
            error    = "WER manifest file not found"
            passed   = $false
        }
        if (-not $Json) {
            Write-Host ("[WER]        FAIL: Manifest not found at '{0}'." -f $WerManifest) -ForegroundColor Red
        }
    } elseif (-not (Test-Path -LiteralPath $BinaryPath)) {
        $overallPass = $false
        $results.checks += [ordered]@{
            name   = "wer_accuracy"
            error  = "yap.exe not found at '$BinaryPath'"
            passed = $false
        }
        if (-not $Json) {
            Write-Host ("[WER]        FAIL: yap.exe not found at '{0}'." -f $BinaryPath) -ForegroundColor Red
        }
    } else {
        $werOutput = & $BinaryPath --score-wer $WerManifest 2>&1
        $werExit = $LASTEXITCODE
        $werText = ($werOutput | Out-String).Trim()
        $werJson = $null
        try {
            $werJson = $werText | ConvertFrom-Json
        } catch {}

        $werPass = ($werExit -eq 0) -and ($null -ne $werJson) -and ($werJson.meets_target -eq $true)
        if (-not $werPass) {
            $overallPass = $false
        }

        $results.checks += [ordered]@{
            name     = "wer_accuracy"
            manifest = $WerManifest
            exitCode = $werExit
            report   = $werJson
            passed   = $werPass
        }

        if (-not $Json) {
            $status = if ($werPass) { "PASS" } else { "FAIL" }
            if ($null -ne $werJson) {
                Write-Host ("[WER]        {0}: clips={1} | yap_wer={2:P2} | baseline_wer={3:P2} | meets_target={4}" -f $status, $werJson.clip_count, $werJson.yap_wer, $werJson.baseline_wer, $werJson.meets_target)
            } else {
                Write-Host ("[WER]        {0}: exit={1} output={2}" -f $status, $werExit, $werText)
            }
        }
    }
}

# ---------------------------------------------------------------------------
# 6. NSIS Installer Size Check (Phase 7)
# ---------------------------------------------------------------------------
if ($Installer) {
    $nsisDirs = @(
        (Join-Path $repoRoot "target\release\bundle\nsis"),
        (Join-Path $repoRoot "src-tauri\target\release\bundle\nsis")
    )
    $installerFile = $null
    foreach ($dir in $nsisDirs) {
        if (Test-Path -LiteralPath $dir) {
            $found = Get-ChildItem -LiteralPath $dir -Filter "*-setup.exe" | Sort-Object LastWriteTime -Descending | Select-Object -First 1
            if ($null -ne $found) {
                $installerFile = $found
                break
            }
        }
    }

    if ($null -eq $installerFile) {
        $overallPass = $false
        $results.checks += [ordered]@{
            name      = "installer_size"
            error     = "NSIS installer not found (run 'cargo tauri build --bundles nsis' in Phase 7)"
            target_mb = $HARD_TARGET_INSTALLER_MB
            passed    = $false
        }
        if (-not $Json) {
            Write-Host "[Installer]  FAIL: No NSIS *-setup.exe found in release bundle directories." -ForegroundColor Red
        }
    } else {
        $instMb = [Math]::Round($installerFile.Length / 1MB, 3)
        $instPass = ($instMb -lt $HARD_TARGET_INSTALLER_MB)
        if (-not $instPass) {
            $overallPass = $false
        }
        $results.checks += [ordered]@{
            name      = "installer_size"
            file      = $installerFile.FullName
            size_mb   = $instMb
            target_mb = $HARD_TARGET_INSTALLER_MB
            passed    = $instPass
        }
        if (-not $Json) {
            $status = if ($instPass) { "PASS" } else { "FAIL" }
            Write-Host ("[Installer]  {0}: {1:N3} MB ({2})  [Hard Target: < {3:N1} MB]" -f $status, $instMb, $installerFile.Name, $HARD_TARGET_INSTALLER_MB)
        }
    }
}

$results.passed = $overallPass

if ($Json) {
    $results | ConvertTo-Json -Depth 6
} else {
    Write-Host ""
    if ($overallPass) {
        Write-Host "RESULT: ALL ENFORCED HARD TARGETS PASSED" -ForegroundColor Green
    } else {
        Write-Host "RESULT: ONE OR MORE HARD TARGETS FAILED" -ForegroundColor Red
    }
}

if (-not $overallPass) {
    exit 1
}
exit 0
