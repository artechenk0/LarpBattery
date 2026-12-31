@echo off
setlocal
cd /d "%~dp0" || exit /b 1
powershell.exe -NoProfile -File "%~dp0scripts\build.ps1"
if errorlevel 1 (
    echo BatteryShow build failed. See docs\development\build.md.
    pause
    exit /b 1
)
echo Ready: target\portable\BatteryShow.exe
pause
