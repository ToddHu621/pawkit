param(
    [string]$SourceExecutable,
    [string]$SourceAssetsDir,
    [switch]$NoLaunch
)
$ErrorActionPreference = 'Stop'
$sourceRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
. (Join-Path $PSScriptRoot 'petpacks.ps1')

if (-not $SourceExecutable) {
    $candidates = @(
        (Join-Path $sourceRoot 'pawkit.exe'),
        (Join-Path $sourceRoot 'target\x86_64-pc-windows-msvc\release\pawkit.exe'),
        (Join-Path $sourceRoot 'target\release\pawkit.exe')
    )
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c) {
            $SourceExecutable = $c
            break
        }
    }
}
if (-not $SourceExecutable -or -not (Test-Path -LiteralPath $SourceExecutable)) {
    throw '找不到小兜客户端程序 pawkit.exe，请先完成构建。'
}
$sourcePath = [System.IO.Path]::GetFullPath($SourceExecutable)

$localProjectAssets = Join-Path $sourceRoot 'assets'
if (-not $SourceAssetsDir -and
    (Test-Path -LiteralPath (Join-Path $localProjectAssets 'keys')) -and
    (Test-Path -LiteralPath (Join-Path $localProjectAssets 'props.png'))) {
    $SourceAssetsDir = $localProjectAssets
}
$petPacksRoot = Join-Path $sourceRoot 'petpacks'
if (-not (Test-Path -LiteralPath $petPacksRoot -PathType Container)) {
    $petPacksRoot = Join-Path $localProjectAssets 'petpacks'
}
$petPacks = @(Get-PawkitBundledPetPacks $petPacksRoot)

$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Peeko'
$registered = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
$installDir = if ($registered.InstallLocation) {
    [IO.Path]::GetFullPath($registered.InstallLocation)
} else {
    Join-Path $env:LOCALAPPDATA 'Programs\Pawkit'
}
if ($installDir -eq [IO.Path]::GetPathRoot($installDir)) {
    throw '请使用独立的应用安装目录。'
}
$exePath = Join-Path $installDir 'pawkit.exe'
$legacyExe = Join-Path $installDir 'peeko.exe'
if ($registered.InstallLocation -and -not (Test-Path -LiteralPath $exePath) -and
    (Test-Path -LiteralPath $legacyExe -PathType Leaf)) {
    $exePath = $legacyExe
}

$instance = $null
if ([System.Threading.Mutex]::TryOpenExisting('Local\Peeko.SingleInstance', [ref]$instance)) {
    $instance.Dispose()
    throw '请先从系统托盘退出小兜，再运行安装程序。'
}
if ((Get-Item -LiteralPath $sourcePath).VersionInfo.ProductName -ne '小兜 · Pawkit') {
    throw '所选文件不是当前小兜客户端，请先完成构建。'
}

$destAssets = Join-Path $installDir 'assets'
New-Item -ItemType Directory -Path $destAssets -Force | Out-Null
if ($sourcePath -ne $exePath) {
    if (Test-Path -LiteralPath $exePath) {
        Copy-Item -LiteralPath $exePath -Destination (Join-Path $installDir 'pawkit-previous.exe') -Force
    }
    Copy-Item -LiteralPath $sourcePath -Destination $exePath -Force
}

foreach ($doc in @('LICENSE', 'THIRD_PARTY_NOTICES.md')) {
    $docPath = Join-Path $sourceRoot $doc
    if (Test-Path -LiteralPath $docPath) {
        Copy-Item -LiteralPath $docPath -Destination (Join-Path $installDir $doc) -Force
    }
}
foreach ($script in @('uninstall.ps1', 'petpacks.ps1')) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $script) -Destination $installDir -Force
}
Copy-PawkitBundledPetPacks -Packs $petPacks -Destination (Join-Path $installDir 'petpacks')

# 同步品牌图标与默认内置宠物（进宝）资产到独立客户端目录，使客户端完全自包含运行
foreach ($iconName in @('pawkit.ico', 'pawkit-logo.png', 'landmarks.json', 'water_bowl.png')) {
    $p = Join-Path $localProjectAssets $iconName
    if (Test-Path -LiteralPath $p) {
        Copy-Item -LiteralPath $p -Destination (Join-Path $destAssets $iconName) -Force
    }
}

if ($SourceAssetsDir -and (Test-Path -LiteralPath $SourceAssetsDir)) {
    $srcAssetsFull = [System.IO.Path]::GetFullPath($SourceAssetsDir)
    foreach ($f in @('props.png', 'landmarks.json', 'water_bowl.png')) {
        $fp = Join-Path $srcAssetsFull $f
        $dstF = Join-Path $destAssets $f
        if (Test-Path -LiteralPath $fp) {
            if (Test-Path -LiteralPath $dstF) { Remove-Item -LiteralPath $dstF -Force }
            Copy-Item -LiteralPath $fp -Destination $dstF -Force
        }
    }
    $srcKeys = Join-Path $srcAssetsFull 'keys'
    if (Test-Path -LiteralPath $srcKeys) {
        $destKeys = Join-Path $destAssets 'keys'
        if (Test-Path -LiteralPath $destKeys) {
            Remove-Item -Path (Join-Path $destKeys '*.png') -Force -ErrorAction SilentlyContinue
        } else {
            New-Item -ItemType Directory -Path $destKeys -Force | Out-Null
        }
        Copy-Item -Path (Join-Path $srcKeys '*') -Destination $destKeys -Recurse -Force
    }
    $srcActions = Join-Path $srcAssetsFull 'actions'
    if (Test-Path -LiteralPath $srcActions) {
        $destActions = Join-Path $destAssets 'actions'
        if (Test-Path -LiteralPath $destActions) {
            Remove-Item -Path (Join-Path $destActions '*.gif') -Force -ErrorAction SilentlyContinue
        } else {
            New-Item -ItemType Directory -Path $destActions -Force | Out-Null
        }
        Copy-Item -Path (Join-Path $srcActions '*.gif') -Destination $destActions -Force
    }
    # 移除旧版 280MB 光流文件，全面采用清晰原动图帧序列
    $dstMotion = Join-Path $destAssets 'motion.jb6'
    if (Test-Path -LiteralPath $dstMotion) {
        Remove-Item -LiteralPath $dstMotion -Force
    }
}

$srcFonts = $null
if ($SourceAssetsDir) {
    $candidateFonts = Join-Path ([System.IO.Path]::GetFullPath($SourceAssetsDir)) 'fonts'
    if (Test-Path -LiteralPath $candidateFonts) {
        $srcFonts = $candidateFonts
    }
}
if (-not $srcFonts) {
    $fallbackFonts = Join-Path $localProjectAssets 'fonts'
    if (Test-Path -LiteralPath $fallbackFonts) {
        $srcFonts = $fallbackFonts
    }
}
if ($srcFonts) {
    $destFonts = Join-Path $destAssets 'fonts'
    if (Test-Path -LiteralPath $destFonts) {
        Remove-Item -Path (Join-Path $destFonts '*.ttf') -Force -ErrorAction SilentlyContinue
    } else {
        New-Item -ItemType Directory -Path $destFonts -Force | Out-Null
    }
    Copy-Item -Path (Join-Path $srcFonts '*.ttf') -Destination $destFonts -Force
}

$shell = New-Object -ComObject WScript.Shell
$desktop = $shell.SpecialFolders.Item('Desktop')
$programs = $shell.SpecialFolders.Item('Programs')
$legacyDesktop = Join-Path $desktop '皮可.lnk'
$prevDesktop = Join-Path $desktop '爪兜.lnk'
$newDesktop = Join-Path $desktop '小兜.lnk'
$entries = @(
    @((Join-Path $programs '小兜.lnk'), ''),
    @((Join-Path $programs '小兜设置.lnk'), '--settings')
)
if (-not $registered.InstallLocation -or (Test-Path -LiteralPath $newDesktop) -or
    (Test-Path -LiteralPath $prevDesktop) -or (Test-Path -LiteralPath $legacyDesktop)) {
    $entries += ,@($newDesktop, '')
}
foreach ($entry in $entries) {
    $link = $shell.CreateShortcut($entry[0])
    $link.TargetPath = $exePath
    $link.Arguments = $entry[1]
    $link.WorkingDirectory = $installDir
    $link.IconLocation = $exePath + ',0'
    $link.Description = '小兜 · Pawkit · 真宠桌面陪伴与轻提醒客户端'
    $link.Save()
}
$ownedTargets = @($exePath, $legacyExe)
foreach ($oldLink in @(
    $legacyDesktop,
    (Join-Path $programs '皮可.lnk'),
    (Join-Path $programs '皮可设置.lnk'),
    $prevDesktop,
    (Join-Path $programs '爪兜.lnk'),
    (Join-Path $programs '爪兜设置.lnk')
)) {
    if ((Test-Path -LiteralPath $oldLink) -and ($ownedTargets -contains $shell.CreateShortcut($oldLink).TargetPath)) {
        Remove-Item -LiteralPath $oldLink -Force
    }
}
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$startup = Get-ItemProperty -LiteralPath $runKey -ErrorAction SilentlyContinue
if ($startup.Peeko) {
    Set-ItemProperty -LiteralPath $runKey -Name Peeko -Value ('"' + $exePath + '"')
}

New-Item -Path $key -Force | Out-Null
$version = (Get-Item -LiteralPath $exePath).VersionInfo.FileVersion
$psExe = Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe'
$values = @{
    DisplayName     = '小兜 · Pawkit'
    DisplayVersion  = $version
    Publisher       = 'Pawkit'
    InstallLocation = $installDir
    DisplayIcon     = $exePath + ',0'
    UninstallString = ('"' + $psExe + '" -NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $installDir 'uninstall.ps1') + '"')
}
foreach ($name in $values.Keys) {
    New-ItemProperty -Path $key -Name $name -Value $values[$name] -PropertyType String -Force | Out-Null
}
foreach ($name in @('NoModify', 'NoRepair')) {
    New-ItemProperty -Path $key -Name $name -Value 1 -PropertyType DWord -Force | Out-Null
}

$sizeBytes = (Get-ChildItem -LiteralPath $installDir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
$sizeKb = [int][Math]::Ceiling(($sizeBytes / 1024.0))
New-ItemProperty -Path $key -Name 'EstimatedSize' -Value $sizeKb -PropertyType DWord -Force | Out-Null

if (-not $NoLaunch) {
    Start-Process -FilePath $exePath -WorkingDirectory $installDir -WindowStyle Hidden
}
try {
    if (-not ('PawkitShellNotify' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class PawkitShellNotify {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, string dwItem1, IntPtr dwItem2);
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
'@
    }
    [PawkitShellNotify]::SHChangeNotify(0x00002000, 0x0005, $exePath, [IntPtr]::Zero)
    [PawkitShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
} catch {}
Write-Output ('小兜 · Pawkit ' + $version + ' 已安装：' + $exePath)
