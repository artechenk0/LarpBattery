@echo off
setlocal
cd /d "%~dp0..\.." || exit /b 1
if not exist "target\debug\battery-probe.exe" (
    echo Run .\scripts\build.ps1 first.
    pause
    exit /b 1
)
echo G435 smart polling. Press Ctrl+C to stop.
"target\debug\battery-probe.exe" --g435-smart
if errorlevel 1 pause
