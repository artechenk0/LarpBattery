# Read-only sampling of one running BatteryShow instance and its WebView2 tree.
[CmdletBinding()]
param(
    [ValidateRange(0, 3600)][int]$Seconds = 300,
    [int]$AppProcessId = 0
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Get-BatterySample {
    param([int]$RootId)
    $rows = @(Get-CimInstance -ClassName Win32_Process -Filter "Name='BatteryShow.exe' OR Name='msedgewebview2.exe'" -Property ProcessId,ParentProcessId,CreationDate,Name,WorkingSetSize,UserModeTime,KernelModeTime)
    $root = @($rows | Where-Object { $_.ProcessId -eq $RootId -and $_.Name -eq 'BatteryShow.exe' })
    if ($root.Count -ne 1) { throw 'BatteryShow is no longer running.' }
    $tree = @{}
    $tree[$RootId] = $root[0]
    do {
        $count = $tree.Count
        foreach ($row in $rows) {
            $parent = $tree[[int]$row.ParentProcessId]
            if ($row.Name -eq 'msedgewebview2.exe' -and $parent -and $row.CreationDate -ge $parent.CreationDate) {
                $tree[[int]$row.ProcessId] = $row
            }
        }
    } while ($tree.Count -gt $count)
    $ticks = @{}
    $bytes = 0.0
    foreach ($row in $tree.Values) {
        $bytes += [double]$row.WorkingSetSize
        $key = "$($row.ProcessId)/$($row.CreationDate.Ticks)"
        $ticks[$key] = [long]$row.UserModeTime + [long]$row.KernelModeTime
    }
    [pscustomobject]@{
        Created = $root[0].CreationDate
        WebViews = $tree.Count - 1
        MiB = $bytes / 1MB
        CpuTicks = $ticks
    }
}

if (-not $AppProcessId) {
    $apps = @(Get-Process -Name BatteryShow -ErrorAction SilentlyContinue)
    if ($apps.Count -ne 1) { throw 'Start one BatteryShow instance or specify -AppProcessId.' }
    $AppProcessId = $apps[0].Id
}
$first = Get-BatterySample $AppProcessId
$previous = $first
$clock = [Diagnostics.Stopwatch]::StartNew()
$totalCpu = 0.0
$totalMemory = $first.MiB
$peak = $first.MiB
$peakChildren = $first.WebViews
$count = 1
while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
    $remaining = $Seconds * 1000 - $clock.ElapsedMilliseconds
    Start-Sleep -Milliseconds ([int][Math]::Max(1.0, [Math]::Min([double]$remaining, 5000.0)))
    $sample = Get-BatterySample $AppProcessId
    if ($sample.Created -ne $first.Created) { throw 'BatteryShow restarted during sampling.' }
    foreach ($key in $sample.CpuTicks.Keys) {
        if ($previous.CpuTicks.ContainsKey($key)) {
            $totalCpu += $sample.CpuTicks[$key] - $previous.CpuTicks[$key]
        }
    }
    $count++
    $totalMemory += $sample.MiB
    $peak = [Math]::Max($peak, $sample.MiB)
    $peakChildren = [Math]::Max($peakChildren, $sample.WebViews)
    $previous = $sample
}
$clock.Stop()
[pscustomobject]@{
    ProcessId = $AppProcessId
    OS = [Environment]::OSVersion.Version.ToString()
    Seconds = [Math]::Round($clock.Elapsed.TotalSeconds, 2)
    Samples = $count
    MeanCpuPercent = if ($count -gt 1) {
        [Math]::Round(100 * $totalCpu / $clock.Elapsed.Ticks / [Environment]::ProcessorCount, 3)
    }
    MeanWorkingSetMiB = [Math]::Round($totalMemory / $count, 2)
    PeakWorkingSetMiB = [Math]::Round($peak, 2)
    WebViewProcessesStart = $first.WebViews
    WebViewProcessesPeak = $peakChildren
    WebViewProcessesEnd = $previous.WebViews
}
