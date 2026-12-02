# 发布包和安装器只分发这里列出的随附可运行角色，不包含制作素材。
$pawkitBundledPetPackFolders = [ordered]@{
    'orange-tabby-real-walk.petpack' = '橘虎斑角色包'
}

# 可按需独立下载的角色包（从源码目录打包为独立 .pawpet.zip，不随默认安装包分发）。
$pawkitDownloadablePetPackFolders = [ordered]@{
    'siamese-seal-point.petpack' = '暹罗猫角色包'
    'shiba-light-tan.petpack' = '柴犬角色包'
}

# 历史版本曾随包分发过的角色包目录名，用于卸载旧版安装目录时彻底清理（不影响 %APPDATA%\Pawkit\petpacks）。
$pawkitLegacyBundledPetPackFolders = @(
    'orange-tabby-real-walk.petpack'
    'siamese-seal-point.petpack'
    'shiba-light-tan.petpack'
)

function Resolve-PawkitPetPacks([string]$Directory, [System.Collections.IDictionary]$Folders, [string]$KindLabel) {
    foreach ($name in $Folders.Keys) {
        $pack = Join-Path $Directory $name
        if (-not (Test-Path -LiteralPath $pack -PathType Container)) {
            # 素材目录按角色归档，便携版的可运行包已在同一层。
            $pack = Join-Path (Join-Path $Directory $Folders[$name]) $name
        }
        if (-not (Test-Path -LiteralPath (Join-Path $pack 'pet-manifest.json') -PathType Leaf)) {
            throw "找不到${KindLabel}的清单：$pack"
        }
        Get-Item -LiteralPath $pack
    }
}

function Get-PawkitBundledPetPacks([string]$Directory) {
    Resolve-PawkitPetPacks -Directory $Directory -Folders $pawkitBundledPetPackFolders -KindLabel '随附角色'
}

function Get-PawkitDownloadablePetPacks([string]$Directory) {
    Resolve-PawkitPetPacks -Directory $Directory -Folders $pawkitDownloadablePetPackFolders -KindLabel '可下载角色'
}

function Copy-PawkitBundledPetPacks([IO.DirectoryInfo[]]$Packs, [string]$Destination) {
    $destFull = [IO.Path]::GetFullPath($Destination)
    New-Item -ItemType Directory -Path $destFull -Force | Out-Null
    $destItem = Get-Item -LiteralPath $destFull -Force
    if (-not $destItem.PSIsContainer -or ($destItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "角色包目标目录异常：$destFull"
    }
    foreach ($pack in $Packs) {
        $target = [IO.Path]::GetFullPath((Join-Path $destItem.FullName $pack.Name))
        if ([IO.Path]::GetFullPath($pack.FullName).TrimEnd('\') -ieq $target.TrimEnd('\')) {
            continue
        }
        $existing = Get-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        if ($existing) {
            if ($existing.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                throw "角色包目标路径为符号链接，已拒绝覆盖：$target"
            }
            if ($existing.PSIsContainer -and $existing.Parent.FullName -ne $destItem.FullName) {
                throw "角色包目标路径超出目录范围：$target"
            }
            Remove-Item -LiteralPath $existing.FullName -Recurse -Force
        }
        New-Item -ItemType Directory -Path $target -Force | Out-Null
        foreach ($item in (Get-ChildItem -LiteralPath $pack.FullName -Force)) {
            Copy-Item -LiteralPath $item.FullName -Destination $target -Recurse -Force
        }
    }
}

function Remove-PawkitBundledPetPacks([string]$Directory) {
    $fullPath = [IO.Path]::GetFullPath($Directory).TrimEnd('\')
    $root = Get-Item -LiteralPath $fullPath -Force -ErrorAction SilentlyContinue
    if (-not $root -or -not $root.PSIsContainer -or $root.FullName -ne $fullPath -or
        ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        return
    }
    $namesToRemove = @($pawkitLegacyBundledPetPackFolders)
    foreach ($name in $pawkitBundledPetPackFolders.Keys) {
        if ($namesToRemove -notcontains $name) {
            $namesToRemove += $name
        }
    }
    foreach ($name in $namesToRemove) {
        $target = Join-Path $root.FullName $name
        $pack = Get-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        if ($pack -and $pack.PSIsContainer -and $pack.FullName -eq $target -and
            $pack.Parent.FullName -eq $root.FullName -and
            -not ($pack.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $pack.FullName -Recurse -Force
        }
    }
    if (-not (Get-ChildItem -LiteralPath $root.FullName -Force)) {
        Remove-Item -LiteralPath $root.FullName -Force
    }
}
