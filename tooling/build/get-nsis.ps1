param(
    [Parameter(Mandatory=$true)][string]$Directory,
    [string]$ExpectedSha256 = 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8'
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Path $Directory -Force | Out-Null
foreach ($sub in @('nsis-3.13\makensis.exe', 'nsis-3.11\makensis.exe', 'nsis-3.10\makensis.exe')) {
    $cand = Join-Path $Directory $sub
    if (Test-Path -LiteralPath $cand) {
        Write-Output $cand
        return
    }
}
$expected = $ExpectedSha256.Trim().ToLowerInvariant()
$zipPath = Join-Path $Directory 'nsis-3.13.zip'
$haveVerifiedZip = $false
if (Test-Path -LiteralPath $zipPath) {
    $cachedHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($cachedHash -eq $expected) {
        $haveVerifiedZip = $true
    } else {
        Remove-Item -LiteralPath $zipPath -Force
    }
}
if (-not $haveVerifiedZip) {
    $curlExe = Join-Path $env:WINDIR 'System32\curl.exe'
    & $curlExe -fsSL --connect-timeout 10 --max-time 60 'https://downloads.sourceforge.net/project/nsis/NSIS%203/3.13/nsis-3.13.zip' -o $zipPath
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $zipPath) -or (Get-Item -LiteralPath $zipPath).Length -le 1000000) {
        if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
        Write-Output ''
        return
    }
    $actualHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expected) {
        Remove-Item -LiteralPath $zipPath -Force
        throw "nsis-3.13.zip SHA-256 校验失败：期望 $expected，实际 $actualHash"
    }
}
Expand-Archive -LiteralPath $zipPath -DestinationPath $Directory -Force
$exe = Join-Path $Directory 'nsis-3.13\makensis.exe'
if (Test-Path -LiteralPath $exe) {
    Write-Output $exe
    return
}
Write-Output ''
