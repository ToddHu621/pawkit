# 发布包和安装器只分发这里列出的可运行角色，不包含制作素材。
$pawkitBundledPetPackFolders = [ordered]@{
    'orange-tabby-real-walk.petpack' = '橘虎斑角色包'
    'siamese-seal-point.petpack' = '暹罗猫角色包'
    'shiba-light-tan.petpack' = '柴犬角色包'
}

function Get-PawkitBundledPetPacks([string]$Directory) {
    foreach ($name in $pawkitBundledPetPackFolders.Keys) {
        $pack = Join-Path $Directory $name
        if (-not (Test-Path -LiteralPath $pack -PathType Container)) {
            # 素材目录按角色归档，便携版的可运行包已在同一层。
            $pack = Join-Path (Join-Path $Directory $pawkitBundledPetPackFolders[$name]) $name
        }
        if (-not (Test-Path -LiteralPath (Join-Path $pack 'pet-manifest.json') -PathType Leaf)) {
            throw "找不到随附角色的清单：$pack"
        }
        Get-Item -LiteralPath $pack
    }
}

function Copy-PawkitBundledPetPacks([IO.DirectoryInfo[]]$Packs, [string]$Destination) {
    foreach ($pack in $Packs) {
        $target = [IO.Path]::GetFullPath((Join-Path $Destination $pack.Name))
        if ($pack.FullName -eq $target) {
            continue
        }
        New-Item -ItemType Directory -Path $target -Force | Out-Null
        foreach ($item in (Get-ChildItem -LiteralPath $pack.FullName -Force)) {
            Copy-Item -LiteralPath $item.FullName -Destination $target -Recurse -Force
        }
    }
}

function Remove-PawkitBundledPetPacks([string]$Directory) {
    $fullPath = [IO.Path]::GetFullPath($Directory)
    $root = Get-Item -LiteralPath $fullPath -Force -ErrorAction SilentlyContinue
    if (-not $root.PSIsContainer -or $root.FullName -ne $fullPath -or
        ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        return
    }
    foreach ($name in $pawkitBundledPetPackFolders.Keys) {
        $target = Join-Path $root.FullName $name
        $pack = Get-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
        if ($pack.PSIsContainer -and $pack.FullName -eq $target -and
            $pack.Parent.FullName -eq $root.FullName -and
            -not ($pack.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $pack.FullName -Recurse -Force
        }
    }
    if (-not (Get-ChildItem -LiteralPath $root.FullName -Force)) {
        Remove-Item -LiteralPath $root.FullName -Force
    }
}
