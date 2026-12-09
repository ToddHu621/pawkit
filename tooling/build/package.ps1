param(
    [switch]$SkipBuild,
    [string]$Executable,
    [string]$AssetsDir,
    [string]$NsisCompiler,
    [string]$OutputDirectory,
    [string]$SourceCommit
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$installerScripts = Join-Path $projectRoot 'tooling\installer'
. (Join-Path $installerScripts 'petpacks.ps1')
Push-Location $projectRoot
try {
    $version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $env:CARGO_ENCODED_RUSTFLAGS = @(
        '-C', 'target-feature=+crt-static',
        "--remap-path-prefix=$cargoHome=cargo",
        "--remap-path-prefix=$projectRoot=pawkit",
        '-C', 'link-arg=/PDBALTPATH:%_PDB%'
    ) -join [char]0x1f

    if (-not $SkipBuild) {
        cargo build --locked --release --bin pawkit --target x86_64-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { throw 'Release 构建失败' }
        cargo build --locked --release -p pawkit-ctl --bin pawkit-ctl --target x86_64-pc-windows-msvc
        if ($LASTEXITCODE -ne 0) { throw 'pawkit-ctl Release 构建失败' }
    }

    if (-not $Executable) {
        $targetDirectory = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $projectRoot 'target' }
        $Executable = Join-Path $targetDirectory 'x86_64-pc-windows-msvc\release\pawkit.exe'
    }
    $binary = Get-Item -LiteralPath $Executable
    $psExe = Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe'
    & $psExe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'check-runtime.ps1') -Executable $binary.FullName
    if ($LASTEXITCODE -ne 0) { throw '运行库静态链接检查未通过' }

    if ($binary.VersionInfo.FileVersion -ne $version -and $binary.VersionInfo.FileVersion -ne "$version.0") {
        throw "程序版本信息不匹配：$($binary.VersionInfo.FileVersion) != $version"
    }

    if ($binary.VersionInfo.ProductName -ne '小兜 · Pawkit') {
        throw '打包程序缺少小兜产品信息，请先重新构建。'
    }

    if (-not $AssetsDir) {
        $localAssets = Join-Path $projectRoot 'resources'
        if ((Test-Path -LiteralPath (Join-Path $localAssets 'keys')) -and
            ((Test-Path -LiteralPath (Join-Path $localAssets 'props.webp')) -or
             (Test-Path -LiteralPath (Join-Path $localAssets 'props.png')))) {
            $AssetsDir = $localAssets
        }
    }
    if (-not $AssetsDir -or -not (Test-Path -LiteralPath (Join-Path $AssetsDir 'keys')) -or
        (-not (Test-Path -LiteralPath (Join-Path $AssetsDir 'props.webp')) -and
         -not (Test-Path -LiteralPath (Join-Path $AssetsDir 'props.png')))) {
        throw '找不到内置宠物资产目录（keys/ 与 props.webp 或 props.png），请通过 -AssetsDir 指定'
    }
    $assetsSrcFull = [IO.Path]::GetFullPath($AssetsDir)
    $petPacks = @(Get-PawkitBundledPetPacks (Join-Path $projectRoot 'resources\petpacks'))

    if (-not $OutputDirectory) {
        if ($SkipBuild -and $SourceCommit -notmatch '^[0-9a-fA-F]{7,40}$') {
            throw '打包已构建程序时，请用 -SourceCommit 指定生成该程序的提交，或用 -OutputDirectory 指定输出目录。'
        }
        if ($SkipBuild) {
            $revision = git rev-parse --verify --short=7 "$SourceCommit^{commit}"
        } else {
            $revision = git rev-parse --verify --short=7 HEAD
        }
        if ($LASTEXITCODE -ne 0 -or $revision -notmatch '^[0-9a-f]{7,40}$') {
            throw '无法读取发行所需的 Git 提交。'
        }
        if (-not $SkipBuild) {
            $changes = git --no-optional-locks status --porcelain
            if ($LASTEXITCODE -ne 0) { throw '无法核对发行源码状态。' }
            if ($changes) { $revision += '-dirty' }
        }
        $OutputDirectory = Join-Path $projectRoot "dist\releases\v$version-$revision"
    }
    $outputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
    New-Item -ItemType Directory -Path $outputDirectory -Force | Out-Null

    if (-not $NsisCompiler) {
        $cmdNsis = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($cmdNsis) { $NsisCompiler = $cmdNsis.Source }
        elseif ($env:NSIS_HOME) { $NsisCompiler = Join-Path $env:NSIS_HOME 'makensis.exe' }
        elseif (Test-Path (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe')) {
            $NsisCompiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'
        }
    }
    if (-not $NsisCompiler -or -not (Test-Path -LiteralPath $NsisCompiler)) {
        $nsisCache = Join-Path $projectRoot 'target\tools'
        $dlResult = (& $psExe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'get-nsis.ps1') -Directory $nsisCache | Select-Object -Last 1)
        if ($dlResult) { $NsisCompiler = "$dlResult".Trim() }
    }

    # 每个发行目录同时提供安装包与可独立运行的便携版（先暂存校验再原子切换，避免中途失败破坏旧产物）。
    $stageName = "Pawkit-v$version-windows-x64"
    $stageDir = Join-Path $outputDirectory $stageName
    $portableZip = Join-Path $outputDirectory "$stageName.zip"
    $resolvedOutput = (Get-Item -LiteralPath $outputDirectory).FullName
    if (Test-Path -LiteralPath $stageDir) {
        $existingStage = Get-Item -LiteralPath $stageDir -Force
        if (-not $existingStage.PSIsContainer -or $existingStage.Parent.FullName -ne $resolvedOutput -or
            ($existingStage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw '便携版目标目录无法确认。'
        }
        $runningExe = Join-Path $existingStage.FullName 'pawkit.exe'
        if (Test-Path -LiteralPath $runningExe -PathType Leaf) {
            try {
                $stream = [IO.File]::Open($runningExe, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
                $stream.Dispose()
            } catch [IO.IOException], [UnauthorizedAccessException] {
                throw '便携版程序正在使用。请退出该程序，或用 -OutputDirectory 指定另一发行目录。'
            }
        }
    }
    if (Test-Path -LiteralPath $portableZip) {
        $existingZip = Get-Item -LiteralPath $portableZip -Force
        if ($existingZip.PSIsContainer -or ($existingZip.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw '便携压缩包目标路径无法确认。'
        }
        try {
            $zipStream = [IO.File]::Open($existingZip.FullName, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
            $zipStream.Dispose()
        } catch [IO.IOException], [UnauthorizedAccessException] {
            throw '便携压缩包正在使用。请关闭占用程序，或用 -OutputDirectory 指定另一发行目录。'
        }
    }

    $stagingParent = Join-Path $resolvedOutput ".staging-$stageName-$PID"
    $stagingDir = Join-Path $stagingParent $stageName
    $stagingZip = Join-Path $stagingParent "$stageName.zip"
    $backupDir = Join-Path $resolvedOutput ".backup-$stageName-$PID"
    $backupZip = Join-Path $resolvedOutput ".backup-$stageName-$PID.zip"

    foreach ($tempPath in @($stagingParent, $backupDir, $backupZip)) {
        if (Test-Path -LiteralPath $tempPath) {
            $tempItem = Get-Item -LiteralPath $tempPath -Force
            if ($tempItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "临时暂存路径异常：$tempPath"
            }
            Remove-Item -LiteralPath $tempPath -Recurse -Force
        }
    }

    $moveAtomic = {
        param([string]$Source, [string]$Destination, [bool]$IsDirectory)
        for ($attempt = 1; $attempt -le 6; $attempt++) {
            try {
                if ($IsDirectory) {
                    [IO.Directory]::Move($Source, $Destination)
                } else {
                    [IO.File]::Move($Source, $Destination)
                }
                return
            } catch {
                if ($attempt -eq 6) {
                    if ($IsDirectory -and -not (Test-Path -LiteralPath $Destination)) {
                        Copy-Item -LiteralPath $Source -Destination $Destination -Recurse -Force
                        return
                    }
                    throw
                }
                [GC]::Collect()
                [GC]::WaitForPendingFinalizers()
                Start-Sleep -Milliseconds 400
            }
        }
    }

    try {
        New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
        Copy-Item -LiteralPath $binary.FullName -Destination (Join-Path $stagingDir 'pawkit.exe') -Force
        $ctlBinary = Join-Path $binary.Directory.FullName 'pawkit-ctl.exe'
        if (Test-Path -LiteralPath $ctlBinary -PathType Leaf) {
            Copy-Item -LiteralPath $ctlBinary -Destination (Join-Path $stagingDir 'pawkit-ctl.exe') -Force
        }
        Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE') -Destination (Join-Path $stagingDir 'LICENSE') -Force
        $thirdPartyNotices = Join-Path $projectRoot 'THIRD_PARTY_NOTICES.md'
        if (Test-Path -LiteralPath $thirdPartyNotices) {
            Copy-Item -LiteralPath $thirdPartyNotices -Destination (Join-Path $stagingDir 'THIRD_PARTY_NOTICES.md') -Force
        }
        Copy-Item -LiteralPath (Join-Path $installerScripts 'install-pawkit.cmd') -Destination (Join-Path $stagingDir '安装小兜.cmd') -Force
        $stagingInstaller = Join-Path $stagingDir 'tooling\installer'
        New-Item -ItemType Directory -Path $stagingInstaller -Force | Out-Null
        foreach ($script in @('install.ps1', 'uninstall.ps1', 'petpacks.ps1')) {
            Copy-Item -LiteralPath (Join-Path $installerScripts $script) -Destination $stagingInstaller -Force
        }
        $stagingAssets = Join-Path $stagingDir 'assets'
        $stagingKeys = Join-Path $stagingAssets 'keys'
        $stagingActions = Join-Path $stagingAssets 'actions'
        New-Item -ItemType Directory -Path $stagingKeys -Force | Out-Null
        New-Item -ItemType Directory -Path $stagingActions -Force | Out-Null
        foreach ($brandFile in @('pawkit.ico', 'pawkit-logo.png')) {
            Copy-Item -LiteralPath (Join-Path $projectRoot ('resources\' + $brandFile)) -Destination $stagingAssets -Force
        }
        foreach ($af in @('landmarks.json', 'props.webp', 'props.png', 'water_bowl.webp', 'water_bowl.png')) {
            $srcAf = Join-Path $assetsSrcFull $af
            if (Test-Path -LiteralPath $srcAf) {
                Copy-Item -LiteralPath $srcAf -Destination (Join-Path $stagingAssets $af) -Force
            }
        }
        Copy-Item -Path (Join-Path $assetsSrcFull 'keys\*') -Destination $stagingKeys -Recurse -Force
        $srcActions = Join-Path $assetsSrcFull 'actions'
        if (Test-Path -LiteralPath $srcActions) {
            Copy-Item -Path (Join-Path $srcActions '*.gif') -Destination $stagingActions -Force
        }
        # 纯 Windows 原生系统字体方案：不随发行包分发第三方闭源字体文件。
        $stagingPetPacks = Join-Path $stagingDir 'petpacks'
        Copy-PawkitBundledPetPacks -Packs $petPacks -Destination $stagingPetPacks

        $stagedExePath = Join-Path $stagingDir 'pawkit.exe'
        if (-not (Test-Path -LiteralPath $stagedExePath -PathType Leaf) -or (Get-Item -LiteralPath $stagedExePath).Length -le 0) {
            throw '暂存便携目录校验失败：pawkit.exe 缺失或为空。'
        }

        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zipDone = $false
        for ($attempt = 1; $attempt -le 5; $attempt++) {
            try {
                if (Test-Path -LiteralPath $stagingZip) {
                    Remove-Item -LiteralPath $stagingZip -Force -ErrorAction SilentlyContinue
                }
                [System.IO.Compression.ZipFile]::CreateFromDirectory(
                    $stagingDir,
                    $stagingZip,
                    [System.IO.Compression.CompressionLevel]::Optimal,
                    $true
                )
                $zipDone = $true
                break
            } catch {
                if ($attempt -eq 5) { throw }
                Start-Sleep -Milliseconds (500 * $attempt)
            }
        }
        if (-not $zipDone) { throw '生成便携压缩包失败' }

        $zipArchive = [System.IO.Compression.ZipFile]::OpenRead($stagingZip)
        try {
            if ($zipArchive.Entries.Count -eq 0) {
                throw '暂存便携压缩包校验失败：压缩包为空。'
            }
            $expectedZipExe = "$stageName/pawkit.exe"
            $hasExpectedZipExe = $false
            foreach ($entry in $zipArchive.Entries) {
                if ($entry.FullName.Replace('\', '/') -eq $expectedZipExe -and $entry.Length -gt 0) {
                    $hasExpectedZipExe = $true
                    break
                }
            }
            if (-not $hasExpectedZipExe) {
                throw "暂存便携压缩包校验失败：缺少 $expectedZipExe。"
            }
        } finally {
            $zipArchive.Dispose()
        }

        $movedExistingDir = $false
        $movedExistingZip = $false
        $movedNewDir = $false
        $movedNewZip = $false
        try {
            if (Test-Path -LiteralPath $stageDir) {
                & $moveAtomic $stageDir $backupDir $true
                $movedExistingDir = $true
            }
            if (Test-Path -LiteralPath $portableZip) {
                & $moveAtomic $portableZip $backupZip $false
                $movedExistingZip = $true
            }

            & $moveAtomic $stagingDir $stageDir $true
            $movedNewDir = $true

            & $moveAtomic $stagingZip $portableZip $false
            $movedNewZip = $true
        } catch {
            $swapError = $_
            if ($movedNewZip -and (Test-Path -LiteralPath $portableZip)) {
                try { [IO.File]::Move($portableZip, $stagingZip) }
                catch { Remove-Item -LiteralPath $portableZip -Force -ErrorAction SilentlyContinue }
            }
            if ($movedNewDir -and (Test-Path -LiteralPath $stageDir)) {
                try { [IO.Directory]::Move($stageDir, $stagingDir) }
                catch { Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue }
            }
            if ($movedExistingZip -and (Test-Path -LiteralPath $backupZip) -and -not (Test-Path -LiteralPath $portableZip)) {
                try { [IO.File]::Move($backupZip, $portableZip) } catch {}
            }
            if ($movedExistingDir -and (Test-Path -LiteralPath $backupDir) -and -not (Test-Path -LiteralPath $stageDir)) {
                try { [IO.Directory]::Move($backupDir, $stageDir) } catch {}
            }
            throw $swapError
        }

        if ($movedExistingDir -and (Test-Path -LiteralPath $backupDir)) {
            try {
                Remove-Item -LiteralPath $backupDir -Recurse -Force
            } catch {
                Write-Warning "清理旧版便携目录备份失败（新产物已生效）：$_"
            }
        }
        if ($movedExistingZip -and (Test-Path -LiteralPath $backupZip)) {
            try {
                Remove-Item -LiteralPath $backupZip -Force
            } catch {
                Write-Warning "清理旧版便携压缩包备份失败（新产物已生效）：$_"
            }
        }
    } finally {
        if (Test-Path -LiteralPath $stagingParent) {
            Remove-Item -LiteralPath $stagingParent -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
    $stagePetPacks = Join-Path $stageDir 'petpacks'
    Write-Output "已生成便携压缩包：$portableZip"
    $artifacts = @(
        (Join-Path $stageDir 'pawkit.exe'),
        $portableZip
    )

    if ($NsisCompiler -and (Test-Path -LiteralPath $NsisCompiler)) {
        $setup = Join-Path $outputDirectory "Pawkit-Setup-v$version-x64.exe"
        $ctlSourcePath = Join-Path $binary.Directory.FullName 'pawkit-ctl.exe'
        $nsisArgs = @(
            '/V2', '/WX',
            "/DAPP_VERSION=$version",
            "/DPROJECT_DIR=$projectRoot",
            "/DSOURCE_EXE=$($binary.FullName)",
            "/DASSETS_SRC_DIR=$assetsSrcFull",
            "/DPETPACKS_SRC_DIR=$stagePetPacks",
            "/DOUTPUT_FILE=$setup"
        )
        if (Test-Path -LiteralPath $ctlSourcePath -PathType Leaf) {
            $nsisArgs += "/DSOURCE_CTL_EXE=$ctlSourcePath"
        }
        $nsisArgs += (Join-Path $installerScripts 'setup.nsi')
        & $NsisCompiler @nsisArgs
        if ($LASTEXITCODE -ne 0) { throw 'NSIS 安装包构建失败' }
        $artifacts += $setup
        Write-Output "已生成图形安装包：$setup"
    } else {
        Write-Output '提示：当前环境无法在线获取 NSIS 编译器，已生成便携客户端发布目录与校验文件（安装 NSIS 后重跑即可生成 Setup.exe）。'
    }

    $artifacts | ForEach-Object {
        $checksum = (Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash.ToLowerInvariant()
        $relative = $_.Substring($resolvedOutput.Length + 1).Replace('\', '/')
        "$checksum  $relative"
    } | Set-Content -LiteralPath (Join-Path $outputDirectory 'SHA256SUMS.txt') -Encoding ascii

    # 通知 Windows 资源管理器刷新覆盖后的可执行文件图标缓存，避免同路径仍显示旧图标。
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
        foreach ($itemPath in @($binary.FullName, (Join-Path $stageDir 'pawkit.exe'))) {
            if (Test-Path -LiteralPath $itemPath) {
                [PawkitShellNotify]::SHChangeNotify(0x00002000, 0x0005, $itemPath, [IntPtr]::Zero)
            }
        }
        [PawkitShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
    } catch {
        # 图标缓存刷新失败不影响打包结果
    }
} finally {
    Pop-Location
}
