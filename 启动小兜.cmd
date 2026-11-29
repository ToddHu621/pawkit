@echo off
setlocal
if exist "%~dp0dist\current-release.txt" (
    for /f "usebackq delims=" %%R in ("%~dp0dist\current-release.txt") do (
        if exist "%~dp0dist\%%R\pawkit.exe" (
            start "" /d "%~dp0dist\%%R" "%~dp0dist\%%R\pawkit.exe"
            exit /b
        )
    )
)
if exist "%~dp0target\x86_64-pc-windows-msvc\release\pawkit.exe" (
    start "" "%~dp0target\x86_64-pc-windows-msvc\release\pawkit.exe"
) else if exist "%~dp0target\release\pawkit.exe" (
    start "" "%~dp0target\release\pawkit.exe"
) else if exist "%~dp0pawkit.exe" (
    start "" "%~dp0pawkit.exe"
) else (
    echo Executable pawkit.exe not found. Please run cargo build --release first.
    pause
)
