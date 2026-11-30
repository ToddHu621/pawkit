<#
.SYNOPSIS
    打包小兜（Pawkit）官方按需下载角色包为独立 .pawpet.zip 归档与 SHA256SUMS.txt。

.DESCRIPTION
    读取 tooling/installer/petpacks.ps1 中声明的所有可下载角色包（Get-PawkitDownloadablePetPacks），
    为每个角色包在临时暂存目录构建使用 POSIX 路径分隔符的 .pawpet.zip，使用 ZipFile::OpenRead
    校验归档完整性与 pet-manifest.json 存在性后再原子替换到输出目录，最后写出 SHA256SUMS.txt。

.PARAMETER SourceDirectory
    角色包源码根目录，默认为 <repo>\resources\petpacks。

.PARAMETER OutputDirectory
    产物输出目录，默认为 <repo>\dist\petpacks。
#>
param(
    [string]$SourceDirectory,
    [string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'

$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$installerScripts = Join-Path $projectRoot 'tooling\installer'
. (Join-Path $installerScripts 'petpacks.ps1')

if (-not $SourceDirectory) {
    $SourceDirectory = Join-Path $projectRoot 'resources\petpacks'
}
$sourceDirectoryFull = [IO.Path]::GetFullPath($SourceDirectory)
if (-not (Test-Path -LiteralPath $sourceDirectoryFull -PathType Container)) {
    throw "找不到角色包源码目录：$sourceDirectoryFull"
}

if (-not $OutputDirectory) {
    $OutputDirectory = Join-Path $projectRoot 'dist\petpacks'
}
$outputDirectoryFull = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $outputDirectoryFull -Force | Out-Null
$resolvedOutput = (Get-Item -LiteralPath $outputDirectoryFull -Force).FullName

$packs = @(Get-PawkitDownloadablePetPacks $sourceDirectoryFull)
if ($packs.Count -eq 0) {
    throw "在 $sourceDirectoryFull 中未找到任何可下载角色包。"
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$moveFileAtomic = {
    param([string]$Source, [string]$Destination)
    for ($attempt = 1; $attempt -le 3; $attempt++) {
        try {
            [IO.File]::Move($Source, $Destination)
            return
        } catch {
            if ($attempt -eq 3) { throw }
            Start-Sleep -Milliseconds (250 * $attempt)
        }
    }
}

$stagingParent = Join-Path $resolvedOutput ".staging-petpacks-$PID"
if (Test-Path -LiteralPath $stagingParent) {
    $existingStage = Get-Item -LiteralPath $stagingParent -Force
    if ($existingStage.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "临时暂存路径异常：$stagingParent"
    }
    Remove-Item -LiteralPath $stagingParent -Recurse -Force
}

$artifacts = @()
try {
    New-Item -ItemType Directory -Path $stagingParent -Force | Out-Null

    foreach ($pack in $packs) {
        $manifestPath = Join-Path $pack.FullName 'pet-manifest.json'
        $manifest = [IO.File]::ReadAllText($manifestPath, [Text.Encoding]::UTF8) | ConvertFrom-Json
        $id = if ($manifest.id) { "$($manifest.id)".Trim() } else { '' }
        if ($id -notmatch '^[a-z0-9][a-z0-9-]*$') {
            throw "角色包清单 id 非法（$manifestPath）：'$id'"
        }
        $expectedFolder = "$id.petpack"
        if ($pack.Name -ne $expectedFolder) {
            throw "角色包目录名与清单 id 不一致：目录=$($pack.Name)，清单 id=$id"
        }

        $zipFileName = "$id.pawpet.zip"
        $finalZip = Join-Path $resolvedOutput $zipFileName
        $tempZip = Join-Path $stagingParent $zipFileName
        $backupZip = Join-Path $resolvedOutput ".backup-$zipFileName-$PID"

        if (Test-Path -LiteralPath $finalZip) {
            $existingZip = Get-Item -LiteralPath $finalZip -Force
            if ($existingZip.PSIsContainer -or ($existingZip.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw "角色包目标路径异常：$finalZip"
            }
            try {
                $stream = [IO.File]::Open($existingZip.FullName, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
                $stream.Dispose()
            } catch [IO.IOException], [UnauthorizedAccessException] {
                throw "目标角色包正在被占用，请关闭占用程序后重试：$finalZip"
            }
        }
        if (Test-Path -LiteralPath $backupZip) {
            $backupItem = Get-Item -LiteralPath $backupZip -Force
            if ($backupItem.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "备份路径异常：$backupZip"
            }
            Remove-Item -LiteralPath $backupZip -Force
        }

        $packRootPrefixLen = $pack.FullName.TrimEnd('\').Length + 1
        $files = @(Get-ChildItem -LiteralPath $pack.FullName -Recurse -File | Sort-Object FullName)
        if ($files.Count -eq 0) {
            throw "角色包目录为空：$($pack.FullName)"
        }

        $zipBuilt = $false
        for ($attempt = 1; $attempt -le 3; $attempt++) {
            try {
                if (Test-Path -LiteralPath $tempZip) {
                    Remove-Item -LiteralPath $tempZip -Force -ErrorAction SilentlyContinue
                }
                $archive = [System.IO.Compression.ZipFile]::Open($tempZip, [System.IO.Compression.ZipArchiveMode]::Create)
                try {
                    foreach ($file in $files) {
                        $relativePath = $file.FullName.Substring($packRootPrefixLen).Replace('\', '/')
                        $entryName = "$($pack.Name)/$relativePath"
                        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                            $archive,
                            $file.FullName,
                            $entryName,
                            [System.IO.Compression.CompressionLevel]::Optimal
                        )
                    }
                } finally {
                    $archive.Dispose()
                }
                $zipBuilt = $true
                break
            } catch {
                if ($attempt -eq 3) { throw }
                Start-Sleep -Milliseconds (300 * $attempt)
            }
        }
        if (-not $zipBuilt) {
            throw "构建角色压缩包失败：$zipFileName"
        }

        # 使用 ZipFile::OpenRead 验证归档条目数量、POSIX 路径及核心清单完整性
        $verifyArchive = [System.IO.Compression.ZipFile]::OpenRead($tempZip)
        try {
            if ($verifyArchive.Entries.Count -ne $files.Count) {
                throw "角色包校验失败（$zipFileName）：条目数不匹配（期望 $($files.Count)，实际 $($verifyArchive.Entries.Count)）。"
            }
            $expectedManifestEntry = "$($pack.Name)/pet-manifest.json"
            $hasManifest = $false
            foreach ($entry in $verifyArchive.Entries) {
                $segments = $entry.FullName -split '/'
                if ($entry.FullName.Contains('\') -or $entry.FullName.StartsWith('/') -or ($segments -contains '..')) {
                    throw "角色包校验失败（$zipFileName）：发现异常归档路径 $($entry.FullName)。"
                }
                if ($entry.FullName -eq $expectedManifestEntry -and $entry.Length -gt 0) {
                    $hasManifest = $true
                }
            }
            if (-not $hasManifest) {
                throw "角色包校验失败（$zipFileName）：缺少非空 $expectedManifestEntry。"
            }
        } finally {
            $verifyArchive.Dispose()
        }

        # 原子替换目标压缩包，失败时自动回滚旧文件
        $movedExisting = $false
        $movedNew = $false
        try {
            if (Test-Path -LiteralPath $finalZip) {
                & $moveFileAtomic $finalZip $backupZip
                $movedExisting = $true
            }
            & $moveFileAtomic $tempZip $finalZip
            $movedNew = $true
        } catch {
            $swapError = $_
            if ($movedNew -and (Test-Path -LiteralPath $finalZip)) {
                try { [IO.File]::Move($finalZip, $tempZip) }
                catch { Remove-Item -LiteralPath $finalZip -Force -ErrorAction SilentlyContinue }
            }
            if ($movedExisting -and (Test-Path -LiteralPath $backupZip) -and -not (Test-Path -LiteralPath $finalZip)) {
                try { [IO.File]::Move($backupZip, $finalZip) } catch {}
            }
            throw $swapError
        }

        if ($movedExisting -and (Test-Path -LiteralPath $backupZip)) {
            try {
                Remove-Item -LiteralPath $backupZip -Force
            } catch {
                Write-Warning "清理旧版角色包备份失败（新产物已生效）：$_"
            }
        }

        $zipInfo = Get-Item -LiteralPath $finalZip
        $checksum = (Get-FileHash -LiteralPath $finalZip -Algorithm SHA256).Hash.ToLowerInvariant()
        $artifacts += [pscustomobject]@{
            Path   = $finalZip
            Name   = $zipFileName
            SizeMB = [Math]::Round(($zipInfo.Length / 1MB), 2)
            Sha256 = $checksum
        }
        Write-Output ("已生成角色包：{0} ({1:N2} MB, SHA-256: {2})" -f $finalZip, ($zipInfo.Length / 1MB), $checksum)
    }

    # 原子写入 SHA256SUMS.txt
    $sumsPath = Join-Path $resolvedOutput 'SHA256SUMS.txt'
    $tempSums = Join-Path $stagingParent 'SHA256SUMS.txt'
    $backupSums = Join-Path $resolvedOutput ".backup-SHA256SUMS-$PID.txt"
    $lines = $artifacts | ForEach-Object { "$($_.Sha256)  $($_.Name)" }
    Set-Content -LiteralPath $tempSums -Value $lines -Encoding ascii

    $movedOldSums = $false
    $movedNewSums = $false
    try {
        if (Test-Path -LiteralPath $sumsPath) {
            & $moveFileAtomic $sumsPath $backupSums
            $movedOldSums = $true
        }
        & $moveFileAtomic $tempSums $sumsPath
        $movedNewSums = $true
    } catch {
        $sumsError = $_
        if ($movedNewSums -and (Test-Path -LiteralPath $sumsPath)) {
            try { [IO.File]::Move($sumsPath, $tempSums) }
            catch { Remove-Item -LiteralPath $sumsPath -Force -ErrorAction SilentlyContinue }
        }
        if ($movedOldSums -and (Test-Path -LiteralPath $backupSums) -and -not (Test-Path -LiteralPath $sumsPath)) {
            try { [IO.File]::Move($backupSums, $sumsPath) } catch {}
        }
        throw $sumsError
    }
    if ($movedOldSums -and (Test-Path -LiteralPath $backupSums)) {
        Remove-Item -LiteralPath $backupSums -Force -ErrorAction SilentlyContinue
    }

    Write-Output "已生成校验文件：$sumsPath"
} finally {
    if (Test-Path -LiteralPath $stagingParent) {
        Remove-Item -LiteralPath $stagingParent -Recurse -Force -ErrorAction SilentlyContinue
    }
}
