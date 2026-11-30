@echo off
if exist "%~dp0tooling\installer\install.ps1" (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0tooling\installer\install.ps1"
) else (
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1"
)
if errorlevel 1 pause
