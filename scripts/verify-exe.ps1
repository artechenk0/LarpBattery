param([Parameter(Mandatory)][string]$Exe, [switch]$Smoke)
$ErrorActionPreference = 'Stop'
$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (!$dumpbin) {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $dumpbin = & $vswhere -latest -products '*' -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' |
        Select-Object -First 1
}
if (!$dumpbin) { throw 'MSVC dumpbin.exe required' }
$report = & $dumpbin /headers /dependents $Exe | Out-String
if ($LASTEXITCODE -ne 0 -or $report -notmatch '8664 machine' -or
    $report -notmatch '20B magic' -or $report -notmatch '2 subsystem \(Windows GUI\)') {
    throw 'Expected a Windows GUI PE32+ x64 executable'
}
if ($report -match '(?im)^\s*(WebView2Loader|vcruntime\w*|msvcp\d\w*|concrt\d\w*|ucrtbase|api-ms-win-crt-[\w-]+)\.dll\s*$') {
    throw "Unexpected runtime dependency: $($Matches[0])"
}
if ($Smoke) {
    $app = Start-Process -FilePath $Exe -ArgumentList '--demo' -WindowStyle Hidden -PassThru
    try {
        for ($i = 0; $i -lt 60; $i++) {
            Start-Sleep -Milliseconds 500
            $app.Refresh()
            if ($app.HasExited) { throw "Demo exited during startup ($($app.ExitCode))" }
            if ($app.MainWindowTitle -eq 'BatteryShow' -and
                (Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id) AND Name='msedgewebview2.exe'")) {
                return
            }
        }
        throw 'Demo window with WebView2 did not appear'
    } finally {
        if (!$app.HasExited) { $app.Kill($true); $app.WaitForExit() }
    }
}
