$ErrorActionPreference = 'Stop'

if (-not ('PawkitUninstallNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PawkitUninstallNative {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindowW(string lpClassName, string lpWindowName);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PostMessageW(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int MessageBoxW(IntPtr hWnd, string lpText, string lpCaption, uint uType);
}
'@
}

function Show-PawkitMessage {
    param(
        [string]$Message,
        [switch]$IsError
    )
    $flags = if ($IsError) { 0x00000010 -bor 0x00010000 } else { 0x00000040 -bor 0x00010000 }
    [void][PawkitUninstallNative]::MessageBoxW([IntPtr]::Zero, $Message, '小兜 · Pawkit 卸载程序', [uint32]$flags)
}

function Test-PawkitMutexHeld {
    $instance = $null
    if ([System.Threading.Mutex]::TryOpenExisting('Local\Peeko.SingleInstance', [ref]$instance)) {
        $instance.Dispose()
        return $true
    }
    return $false
}

function Request-PawkitGracefulClose {
    if (-not (Test-PawkitMutexHeld)) {
        return $true
    }
    $hwnd = [PawkitUninstallNative]::FindWindowW('PawkitTray', $null)
    if ($hwnd -eq [IntPtr]::Zero) {
        $hwnd = [PawkitUninstallNative]::FindWindowW('PeekoTray', $null)
    }
    if ($hwnd -ne [IntPtr]::Zero) {
        # WM_APP + 6 (0x8006): graceful quit IPC handled by tray wndproc
        [void][PawkitUninstallNative]::PostMessageW($hwnd, [uint32]0x8006, [IntPtr]::Zero, [IntPtr]::Zero)
        for ($i = 0; $i -lt 30; $i++) {
            Start-Sleep -Milliseconds 100
            if (-not (Test-PawkitMutexHeld)) {
                return $true
            }
        }
    }
    return (-not (Test-PawkitMutexHeld))
}

try {
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Peeko'
    $registered = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
    $installDir = [IO.Path]::GetFullPath($PSScriptRoot)
    if (-not $registered.InstallLocation -or [IO.Path]::GetFullPath($registered.InstallLocation) -ne $installDir) {
        Show-PawkitMessage -Message '请从系统的「已安装的应用」列表卸载小兜 · Pawkit。' -IsError
        exit 1
    }
    $executables = @((Join-Path $installDir 'pawkit.exe'), (Join-Path $installDir 'peeko.exe'))
    if (-not (Request-PawkitGracefulClose)) {
        Show-PawkitMessage -Message '未能自动关闭正在运行的小兜，请先从右下角系统托盘右键退出小兜，再重新运行卸载。' -IsError
        exit 2
    }

    $shell = New-Object -ComObject WScript.Shell
    $desktop = $shell.SpecialFolders.Item('Desktop')
    $programs = $shell.SpecialFolders.Item('Programs')
    $links = @(
        (Join-Path $desktop '小兜.lnk'),
        (Join-Path $programs '小兜.lnk'),
        (Join-Path $programs '小兜设置.lnk'),
        (Join-Path $desktop '爪兜.lnk'),
        (Join-Path $programs '爪兜.lnk'),
        (Join-Path $programs '爪兜设置.lnk'),
        (Join-Path $desktop '皮可.lnk'),
        (Join-Path $programs '皮可.lnk'),
        (Join-Path $programs '皮可设置.lnk')
    )
    foreach ($path in $links) {
        if ((Test-Path -LiteralPath $path) -and ($executables -contains $shell.CreateShortcut($path).TargetPath)) {
            Remove-Item -LiteralPath $path -Force
        }
    }

    $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
    $startup = Get-ItemProperty -LiteralPath $runKey -ErrorAction SilentlyContinue
    if ($startup.Peeko -and ($executables -contains $startup.Peeko.Trim('"'))) {
        Remove-ItemProperty -LiteralPath $runKey -Name Peeko
    }
    Remove-Item -LiteralPath $key -ErrorAction SilentlyContinue

    $assetsDir = Join-Path $installDir 'assets'
    if (Test-Path -LiteralPath $assetsDir) {
        $assets = Get-Item -LiteralPath $assetsDir -Force
        if ($assets.PSIsContainer -and $assets.Parent.FullName -eq $installDir -and
            -not ($assets.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $assets.FullName -Recurse -Force
        }
    }
    $petPackScript = Join-Path $installDir 'petpacks.ps1'
    if (Test-Path -LiteralPath $petPackScript -PathType Leaf) {
        . $petPackScript
        Remove-PawkitBundledPetPacks (Join-Path $installDir 'petpacks')
    }
    foreach ($name in @('pawkit.exe', 'peeko.exe', 'pawkit-previous.exe', 'peeko-previous.exe', 'assets_path.txt', 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'uninstall.ps1', 'petpacks.ps1')) {
        $path = Join-Path $installDir $name
        if (Test-Path -LiteralPath $path) {
            Remove-Item -LiteralPath $path -Force
        }
    }
    if (-not (Get-ChildItem -LiteralPath $installDir -Force -ErrorAction SilentlyContinue)) {
        Remove-Item -LiteralPath $installDir -Force
    }
    Show-PawkitMessage -Message '小兜 · Pawkit 已卸载完成。你的陪伴时长、待办、饮水记录与设置仍安全保留在本机用户数据目录中。'
} catch {
    Show-PawkitMessage -Message ("卸载小兜 · Pawkit 时遇到错误：`r`n" + $_.Exception.Message) -IsError
    exit 1
}
