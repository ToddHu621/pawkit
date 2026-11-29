$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
. (Join-Path $projectRoot 'scripts\installer\petpacks.ps1')
$buildDir = Join-Path $projectRoot 'target\local-debug-build'
$buildExe = Join-Path $buildDir 'debug\pawkit.exe'
$runDir = Join-Path $projectRoot 'target\local-debug-run'
$runExe = Join-Path $runDir 'pawkit.exe'
$stagedExe = Join-Path $runDir "pawkit-$PID.next"
$launcherLock = [System.Threading.Mutex]::new($false, 'Local\Peeko.LocalDebugLauncher')
$ownsLock = $false

function Show-PawkitStartupNotice([string]$message) {
    $created = $false
    $notice = [System.Threading.Mutex]::new($false, 'Local\Peeko.StartupNotice', [ref]$created)
    try {
        if ($created) {
            Add-Type -AssemblyName System.Windows.Forms
            [void][System.Windows.Forms.MessageBox]::Show($message, '小兜 · Pawkit', 'OK', 'Information')
        }
    } finally {
        $notice.Dispose()
    }
}

function Test-PawkitRunning {
    $instance = $null
    if ([System.Threading.Mutex]::TryOpenExisting('Local\Peeko.SingleInstance', [ref]$instance)) {
        $instance.Dispose()
        return $true
    }
    $sessionId = [System.Diagnostics.Process]::GetCurrentProcess().SessionId
    $running = Get-Process -Name pawkit,peeko -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $sessionId }
    return [bool]$running
}

try {
    try {
        $ownsLock = $launcherLock.WaitOne(0)
    } catch [System.Threading.AbandonedMutexException] {
        $ownsLock = $true
    }
    if (-not $ownsLock) {
        Show-PawkitStartupNotice '小兜本地调试版正在启动，请稍候。'
        return
    }
    $alreadyRunning = '小兜已启动或正在启动。要切换到本地调试版，请先从托盘退出小兜。'
    if (Test-PawkitRunning) {
        Show-PawkitStartupNotice $alreadyRunning
        return
    }

    $cargoCommand = Get-Command cargo -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $cargoExe = if ($cargoCommand) { $cargoCommand.Source } else { Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe' }
    Push-Location -LiteralPath $projectRoot
    try {
        & $cargoExe build --bin pawkit --target-dir $buildDir
        if ($LASTEXITCODE -ne 0) {
            throw 'Pawkit debug build failed. The running app was left open.'
        }
    } finally {
        Pop-Location
    }

    if (Test-PawkitRunning) {
        Show-PawkitStartupNotice $alreadyRunning
        return
    }

    # Cargo never builds into the launcher entry point.
    New-Item -ItemType Directory -Path $runDir -Force | Out-Null
    $petPacks = @(Get-PawkitBundledPetPacks (Join-Path $projectRoot 'assets\petpacks'))
    Copy-PawkitBundledPetPacks -Packs $petPacks -Destination (Join-Path $runDir 'petpacks')
    Copy-Item -LiteralPath $buildExe -Destination $stagedExe

    if (Test-Path -LiteralPath $runExe -PathType Leaf) {
        [System.IO.File]::Replace($stagedExe, $runExe, [NullString]::Value)
    } else {
        [System.IO.File]::Move($stagedExe, $runExe)
    }
    Start-Process -FilePath $runExe -WorkingDirectory $projectRoot -WindowStyle Hidden
} catch {
    Write-Error $_ -ErrorAction Continue
    exit 1
} finally {
    if (Test-Path -LiteralPath $stagedExe) {
        Remove-Item -LiteralPath $stagedExe -Force -ErrorAction SilentlyContinue
    }
    if ($ownsLock) {
        $launcherLock.ReleaseMutex()
    }
    $launcherLock.Dispose()
}
