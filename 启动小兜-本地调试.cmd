@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\dev\start-local-debug.ps1"
set "PAWKIT_DEBUG_EXIT=%errorlevel%"
if not "%PAWKIT_DEBUG_EXIT%"=="0" pause
exit /b %PAWKIT_DEBUG_EXIT%
