<#
.SYNOPSIS
    按标准语义化版本（SemVer 2.0）一键升级 小兜 · Pawkit 工作区版本号。
.DESCRIPTION
    同步更新：
      1. 根 Cargo.toml ([workspace.package] version) —— 14 个 Crate 统一继承
      2. apps/desktop/app.rc (FILEVERSION / PRODUCTVERSION / ProductVersion / FileVersion)
      3. apps/desktop/pawkit.manifest (assemblyIdentity version)
      4. README.md (Release 安装包与便携包下载文件名)
      5. Cargo.lock (离线刷新工作区 Crate 版本条目，不改动外部依赖版本)
.EXAMPLE
    .\tooling\build\bump-version.ps1 patch    # 0.1.1 -> 0.1.2（小更新/修复）
    .\tooling\build\bump-version.ps1 minor    # 0.1.2 -> 0.2.0（大功能更新）
    .\tooling\build\bump-version.ps1 major    # 0.2.0 -> 1.0.0（正式里程碑）
    .\tooling\build\bump-version.ps1 0.1.2    # 显式指定版本号
#>
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$Target
)

$ErrorActionPreference = 'Stop'
$utf8NoBom = [Text.UTF8Encoding]::new($false)
$projectRoot = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent

$cargoTomlPath = Join-Path $projectRoot 'Cargo.toml'
$cargoToml = [IO.File]::ReadAllText($cargoTomlPath, $utf8NoBom)
$curMatch = [regex]::Match($cargoToml, '(?ms)^\[workspace\.package\].*?^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"')
if (-not $curMatch.Success) {
    throw '无法在根 Cargo.toml 的 [workspace.package] 中解析当前版本号。'
}

$curMajor = [int]$curMatch.Groups[1].Value
$curMinor = [int]$curMatch.Groups[2].Value
$curPatch = [int]$curMatch.Groups[3].Value
$currentVersion = "$curMajor.$curMinor.$curPatch"

$normalized = $Target.Trim().TrimStart('v', 'V')
switch ($normalized.ToLowerInvariant()) {
    'patch' {
        $newMajor = $curMajor; $newMinor = $curMinor; $newPatch = $curPatch + 1
    }
    'minor' {
        $newMajor = $curMajor; $newMinor = $curMinor + 1; $newPatch = 0
    }
    'major' {
        $newMajor = $curMajor + 1; $newMinor = 0; $newPatch = 0
    }
    default {
        if ($normalized -notmatch '^(\d+)\.(\d+)\.(\d+)$') {
            throw "无效版本参数 '$Target'。请传入 patch / minor / major 或标准语义化版本号（例如 0.1.2、0.2.0）。"
        }
        $newMajor = [int]$Matches[1]
        $newMinor = [int]$Matches[2]
        $newPatch = [int]$Matches[3]
    }
}

$nextVersion = "$newMajor.$newMinor.$newPatch"
$nextComma = "$newMajor,$newMinor,$newPatch,0"
$nextQuad = "$newMajor.$newMinor.$newPatch.0"

Write-Output "Pawkit 版本升级：$currentVersion -> $nextVersion"

# 1. 根 Cargo.toml
$cargoUpdated = [regex]::Replace(
    $cargoToml,
    '(?ms)(^\[workspace\.package\].*?^version\s*=\s*")\d+\.\d+\.\d+(")',
    "`${1}$nextVersion`${2}",
    1
)
[IO.File]::WriteAllText($cargoTomlPath, $cargoUpdated, $utf8NoBom)

# 2. apps/desktop/app.rc
$rcPath = Join-Path $projectRoot 'apps\desktop\app.rc'
$rcRaw = [IO.File]::ReadAllText($rcPath, $utf8NoBom)
$rcUpdated = $rcRaw
$rcUpdated = [regex]::Replace($rcUpdated, '(?m)^(\s*FILEVERSION\s+)\d+,\d+,\d+,\d+', "`${1}$nextComma")
$rcUpdated = [regex]::Replace($rcUpdated, '(?m)^(\s*PRODUCTVERSION\s+)\d+,\d+,\d+,\d+', "`${1}$nextComma")
$rcUpdated = [regex]::Replace($rcUpdated, '(VALUE\s+"ProductVersion",\s*")\d+\.\d+\.\d+(")', "`${1}$nextVersion`${2}")
$rcUpdated = [regex]::Replace($rcUpdated, '(VALUE\s+"FileVersion",\s*")\d+\.\d+\.\d+(")', "`${1}$nextVersion`${2}")
[IO.File]::WriteAllText($rcPath, $rcUpdated, $utf8NoBom)

# 3. apps/desktop/pawkit.manifest
$manifestPath = Join-Path $projectRoot 'apps\desktop\pawkit.manifest'
$manifestRaw = [IO.File]::ReadAllText($manifestPath, $utf8NoBom)
$manifestUpdated = [regex]::Replace(
    $manifestRaw,
    '(<assemblyIdentity\s+version=")\d+\.\d+\.\d+\.\d+(")',
    "`${1}$nextQuad`${2}",
    1
)
[IO.File]::WriteAllText($manifestPath, $manifestUpdated, $utf8NoBom)

# 4. README.md
$readmePath = Join-Path $projectRoot 'README.md'
$readmeRaw = [IO.File]::ReadAllText($readmePath, $utf8NoBom)
$readmeUpdated = $readmeRaw
$readmeUpdated = [regex]::Replace($readmeUpdated, 'Pawkit-Setup-v\d+\.\d+\.\d+-x64\.exe', "Pawkit-Setup-v$nextVersion-x64.exe")
$readmeUpdated = [regex]::Replace($readmeUpdated, 'Pawkit-v\d+\.\d+\.\d+-windows-x64\.zip', "Pawkit-v$nextVersion-windows-x64.zip")
[IO.File]::WriteAllText($readmePath, $readmeUpdated, $utf8NoBom)

# 5. 离线刷新 Cargo.lock 工作区 Crate 版本（不触碰任何第三方依赖版本）
Push-Location $projectRoot
try {
    cargo update --workspace --offline
    if ($LASTEXITCODE -ne 0) {
        throw '离线更新 Cargo.lock 工作区版本失败。'
    }
} finally {
    Pop-Location
}

Write-Output "已同步更新 Cargo.toml / apps/desktop/app.rc / apps/desktop/pawkit.manifest / README.md / Cargo.lock 至 v$nextVersion。"
Write-Output "后续发版步骤："
Write-Output "  1. 在 CHANGELOG.md 补充 v$nextVersion 更新条目"
Write-Output "  2. cargo test --locked --workspace"
Write-Output "  3. powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\package.ps1"
Write-Output "  4. git tag -a v$nextVersion -m `"Release v$nextVersion`" && git push origin main v$nextVersion"
