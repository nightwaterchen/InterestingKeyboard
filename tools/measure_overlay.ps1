<#
.SYNOPSIS
  每秒采样一次键帽模拟器和桌面合成器 dwm.exe 的 CPU、内存、GPU 占用，写出 CSV 并打印汇总。

.EXAMPLE
  # 基线：不开程序，只测整机和 dwm
  powershell -ExecutionPolicy Bypass -File tools\measure_overlay.ps1 -Label S0_基线静置 -Duration 120

  # 程序静置
  powershell -ExecutionPolicy Bypass -File tools\measure_overlay.ps1 -Label S2_静置 -ProcessId 12345 -Duration 120

  # 程序 + 模拟打字，每秒 8 键
  powershell -ExecutionPolicy Bypass -File tools\measure_overlay.ps1 -Label S3_打字 -ProcessId 12345 -Duration 120 -KeysPerSecond 8

.NOTES
  性能计数器通过 CIM 读取，不受系统语言影响。GPU 数据需要 Windows 10 1709 及以上。
  指定 GpuLuid 时 GPU 指标只统计该适配器，另记目标进程在其他卡上的 3D 占用和所选卡的共享内存。
  模拟按键用 SendKeys 发给当前前台窗口，开始前要把焦点放在一个记事本窗口里。
#>
param(
    [Parameter(Mandatory = $true)][string]$Label,
    [int]$ProcessId = 0,
    [string]$ProcessName = "",
    [int]$Duration = 120,
    [double]$KeysPerSecond = 0,
    [int]$TypingSeconds = 0,
    [int]$WarmupSeconds = 5,
    [string]$OutDir = "",
    [ValidatePattern('^(0x[0-9a-fA-F]{8}_0x[0-9a-fA-F]{8})?$')][string]$GpuLuid = ""
)

$ErrorActionPreference = "Stop"
$scriptRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
if ($OutDir -eq "") { $OutDir = Join-Path (Split-Path -Parent $scriptRoot) "measurements" }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# ---- 找到被测进程 ----
$target = $null
if ($ProcessId -gt 0) {
    $target = Get-Process -Id $ProcessId
} elseif ($ProcessName -ne "") {
    $candidates = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue)
    if ($candidates.Count -eq 0) { throw "没有找到进程 $ProcessName" }
    if ($candidates.Count -gt 1) {
        Write-Host "找到多个 $ProcessName 进程（编辑器和游戏可能同名），请改用 -ProcessId 指定：" -ForegroundColor Yellow
        $candidates | Select-Object Id, StartTime, MainWindowTitle, @{n = "WorkingSetMB"; e = { [math]::Round($_.WorkingSet64 / 1MB) } } | Format-Table | Out-Host
        exit 1
    }
    $target = $candidates[0]
}
$dwm = Get-Process -Name dwm | Select-Object -First 1
$cores = [Environment]::ProcessorCount

if ($target) {
    Write-Host ("被测进程：{0} (PID {1})，启动于 {2}" -f $target.ProcessName, $target.Id, $target.StartTime)
} else {
    Write-Host "未指定被测进程：只记录整机和 dwm.exe（基线）"
}

# ---- 模拟打字 ----
$typingJob = $null
if ($KeysPerSecond -gt 0) {
    if ($TypingSeconds -le 0) { $TypingSeconds = $Duration }
    Write-Host "5 秒后开始以每秒 $KeysPerSecond 键模拟打字，持续 $TypingSeconds 秒。请现在点击一个记事本窗口，期间不要切换焦点。" -ForegroundColor Cyan
    Start-Sleep -Seconds 5
    $typingJob = Start-Job -ArgumentList $KeysPerSecond, $TypingSeconds -ScriptBlock {
        param($kps, $seconds)
        Add-Type -AssemblyName System.Windows.Forms
        $text = "the quick brown fox jumps over the lazy dog "
        $intervalMs = 1000.0 / $kps
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $sent = 0
        while ($clock.Elapsed.TotalSeconds -lt $seconds) {
            $due = [math]::Floor($clock.Elapsed.TotalMilliseconds / $intervalMs)
            while ($sent -le $due) {
                [System.Windows.Forms.SendKeys]::SendWait([string]$text[$sent % $text.Length])
                $sent++
            }
            Start-Sleep -Milliseconds 5
        }
        $sent
    }
}

if ($WarmupSeconds -gt 0) {
    Write-Host "预热 $WarmupSeconds 秒，不记录……"
    Start-Sleep -Seconds $WarmupSeconds
}

# ---- 采样 ----
function Get-GpuEngineSum($engines, [int]$procId) {
    if ($procId -le 0) { return 0.0 }
    $prefix = "pid_$($procId)_"
    $sum = 0.0
    foreach ($e in $engines) {
        if ($e.Name.StartsWith($prefix) -and $e.Name.EndsWith("engtype_3D")) { $sum += [double]$e.UtilizationPercentage }
    }
    return $sum
}

function Get-GpuDedicatedMB($memories, [int]$procId) {
    if ($procId -le 0) { return 0.0 }
    $prefix = "pid_$($procId)_"
    $sum = 0.0
    foreach ($m in $memories) {
        if ($m.Name.StartsWith($prefix)) { $sum += [double]$m.DedicatedUsage }
    }
    return [math]::Round($sum / 1MB, 1)
}

$rows = New-Object System.Collections.Generic.List[object]
$clock = [Diagnostics.Stopwatch]::StartNew()
$lastElapsed = 0.0
$lastTargetCpu = if ($target) { $target.TotalProcessorTime.TotalSeconds } else { 0.0 }
$dwmId = $dwm.Id
# 格式化计数器第一次读取常为 0，先读一次
[void](Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue)
[void](Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$dwmId")
[void](Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'")
$targetId = if ($target) { $target.Id } else { 0 }

Write-Host "开始采样 $Duration 秒……"
for ($i = 1; $i -le $Duration; $i++) {
    $nextTick = $i * 1000
    $wait = $nextTick - $clock.ElapsedMilliseconds
    if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }

    $elapsed = $clock.Elapsed.TotalSeconds
    $span = $elapsed - $lastElapsed
    $lastElapsed = $elapsed

    $engines = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue)
    $memories = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue)
    if ($GpuLuid) {
        $onCard = "*_luid_${GpuLuid}_phys_*"
        $other = @($engines.Where({ $_.Name -notlike $onCard }))
        $engines = @($engines.Where({ $_.Name -like $onCard }))
        $memories = @($memories.Where({ $_.Name -like $onCard }))
        if (!$engines.Count) { throw "没有找到显卡 $GpuLuid 的性能计数器" }
    }
    $cpuTotal = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime

    $gpuTotal = 0.0
    foreach ($e in $engines) { if ($e.Name.EndsWith("engtype_3D")) { $gpuTotal += [double]$e.UtilizationPercentage } }

    # dwm.exe 属于系统账户，用计数器读取，普通权限即可；该值是各核之和，折算成占全机的百分比
    $dwmPerf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$dwmId" -ErrorAction SilentlyContinue
    $dwmCpu = if ($dwmPerf) { [double]$dwmPerf.PercentProcessorTime / $cores } else { 0.0 }

    $row = [ordered]@{
        t_s             = [math]::Round($elapsed, 1)
        sys_cpu_pct     = [double]$cpuTotal
        sys_gpu3d_pct   = [math]::Round($gpuTotal, 1)
        dwm_cpu_pct     = [math]::Round($dwmCpu, 2)
        dwm_gpu3d_pct   = [math]::Round((Get-GpuEngineSum $engines $dwmId), 1)
        app_cpu_pct     = 0.0
        app_gpu3d_pct   = 0.0
        app_ws_mb       = 0.0
        app_private_mb  = 0.0
        app_gpu_mem_mb  = 0.0
        app_threads     = 0
        app_handles     = 0
    }

    if ($target) {
        $target.Refresh()
        if ($target.HasExited) { Write-Host "被测进程已退出，停止采样。" -ForegroundColor Yellow; break }
        $cpuNow = $target.TotalProcessorTime.TotalSeconds
        $row.app_cpu_pct = [math]::Round(($cpuNow - $lastTargetCpu) / $span / $cores * 100, 2)
        $lastTargetCpu = $cpuNow
        $row.app_gpu3d_pct = [math]::Round((Get-GpuEngineSum $engines $targetId), 1)
        $row.app_ws_mb = [math]::Round($target.WorkingSet64 / 1MB, 1)
        $row.app_private_mb = [math]::Round($target.PrivateMemorySize64 / 1MB, 1)
        $row.app_gpu_mem_mb = Get-GpuDedicatedMB $memories $targetId
        $row.app_threads = $target.Threads.Count
        $row.app_handles = $target.HandleCount
    }

    if ($GpuLuid) {
        $row.app_other_gpu3d_pct = Get-GpuEngineSum $other $targetId
        $shared = 0.0
        foreach ($m in $memories) {
            if ($targetId -gt 0 -and $m.Name.StartsWith("pid_${targetId}_")) { $shared += [double]$m.SharedUsage }
        }
        $row.app_gpu_shared_mb = [math]::Round($shared / 1MB, 1)
    }
    $rows.Add([pscustomobject]$row)
    if ($i % 10 -eq 0) { Write-Host ("  {0}/{1} 秒" -f $i, $Duration) }
}

if ($typingJob) {
    $sent = Receive-Job -Job $typingJob -Wait
    Remove-Job -Job $typingJob
    Write-Host "模拟打字共发送 $sent 键。"
}

# ---- 输出 ----
$stamp = Get-Date -Format "yyyyMMdd_HHmmss"
$csvPath = Join-Path $OutDir "$($stamp)_$($Label).csv"
$rows | Export-Csv -Path $csvPath -NoTypeInformation -Encoding UTF8
Write-Host "原始数据：$csvPath"

function Get-Percentile([double[]]$values, [double]$p) {
    if ($values.Count -eq 0) { return 0 }
    $sorted = $values | Sort-Object
    $index = [math]::Min($sorted.Count - 1, [math]::Max(0, [math]::Ceiling($p * $sorted.Count) - 1))
    return $sorted[$index]
}

$columns = @("sys_cpu_pct", "sys_gpu3d_pct", "dwm_cpu_pct", "dwm_gpu3d_pct")
if ($target) { $columns += @("app_cpu_pct", "app_gpu3d_pct", "app_ws_mb", "app_private_mb", "app_gpu_mem_mb", "app_threads", "app_handles") }
if ($target -and $GpuLuid) { $columns += @("app_other_gpu3d_pct", "app_gpu_shared_mb") }

$summary = foreach ($c in $columns) {
    $values = [double[]]@($rows | ForEach-Object { $_.$c })
    [pscustomobject]@{
        指标   = $c
        中位数 = Get-Percentile $values 0.5
        P95    = Get-Percentile $values 0.95
        最大   = ($values | Measure-Object -Maximum).Maximum
    }
}
Write-Host ""
Write-Host "汇总：$Label（$($rows.Count) 个样本）" -ForegroundColor Green
$summary | Format-Table -AutoSize | Out-Host
$summary | Export-Csv -Path (Join-Path $OutDir "$($stamp)_$($Label)_汇总.csv") -NoTypeInformation -Encoding UTF8
