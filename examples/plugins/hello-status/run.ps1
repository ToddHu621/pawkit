$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = $utf8NoBom

$stdinReader = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), [System.Text.Encoding]::UTF8, $true)
$rawLine = $stdinReader.ReadLine()
if ($null -ne $rawLine) {
    $rawLine = $rawLine.TrimStart([char]0xFEFF)
}
$req = $null
if (-not [string]::IsNullOrWhiteSpace($rawLine)) {
    try {
        $req = $rawLine | ConvertFrom-Json
    } catch {
        $req = $null
    }
}

$op = if ($null -ne $req -and $req.PSObject.Properties['op']) { [string]$req.op } else { 'tick' }
$actionId = if ($null -ne $req -and $req.PSObject.Properties['action_id']) { [string]$req.action_id } else { '' }
$pluginId = if ($null -ne $req -and $req.PSObject.Properties['plugin_id'] -and -not [string]::IsNullOrWhiteSpace([string]$req.plugin_id)) {
    [string]$req.plugin_id
} else {
    'hello-status'
}
$nowUnix = if ($null -ne $req -and $req.PSObject.Properties['now_unix'] -and $null -ne $req.now_unix) {
    [string]$req.now_unix
} else {
    [string][DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
}

$now = Get-Date
$clock = $now.ToString('HH:mm')
$machineName = [System.Environment]::MachineName

$uptimeSecs = [System.Diagnostics.Stopwatch]::GetTimestamp() / [System.Diagnostics.Stopwatch]::Frequency
$uptimeHours = [math]::Round($uptimeSecs / 3600.0, 1)
$uptimeFmt = $uptimeHours.ToString('0.0', [System.Globalization.CultureInfo]::InvariantCulture)
$uptimeText = "$uptimeFmt 小时"

$dayMinutes = $now.Hour * 60 + $now.Minute
$dayFraction = [math]::Round([math]::Min([math]::Max($dayMinutes / 1440.0, 0.0), 1.0), 3)
$dayPercent = [int][math]::Round($dayFraction * 100.0)

$isPing = ($op -eq 'action' -and $actionId -eq 'ping')

$bannerText = if ($isPing) {
    '已向小兜发出工位招呼，宠物正在回应你'
} else {
    '工位状态在线，外部插件 JSON 协议运行正常'
}
$bannerTone = if ($isPing) { 'accent' } else { 'sage' }
$capsuleTone = if ($isPing) { 'accent' } else { 'sage' }
$statusText = if ($isPing) {
    "已响应互动 $clock · 开机 $uptimeText"
} else {
    "已同步 $clock · 开机 $uptimeText"
}

$notices = @()
$petSignals = @()
if ($isPing) {
    $notices = @(
        [ordered]@{
            plugin_id     = $pluginId
            dedup_key     = "hello-status-ping-$nowUnix"
            title         = '工位状态示例'
            body          = "收到来自 $machineName 的招呼（$clock，已开机 $uptimeText）"
            urgent        = $false
            duration_secs = 6
        }
    )
    $petSignals = @('celebrate')
}

$response = [ordered]@{
    status_text = $statusText
    capsule     = [ordered]@{
        text = "$clock · ${uptimeFmt}h"
        tone = $capsuleTone
    }
    panel       = [ordered]@{
        title    = '工位状态示例'
        subtitle = "$machineName · $clock"
        nodes    = @(
            [ordered]@{
                kind = 'banner'
                text = $bannerText
                tone = $bannerTone
            },
            [ordered]@{
                kind  = 'key_value'
                label = '当前设备'
                value = $machineName
                tone  = 'neutral'
            },
            [ordered]@{
                kind  = 'key_value'
                label = '开机时长'
                value = $uptimeText
                tone  = 'sapphire'
            },
            [ordered]@{
                kind     = 'progress_bar'
                label    = '今日时间进度'
                fraction = $dayFraction
                detail   = "$clock · $dayPercent%"
                tone     = 'accent'
            },
            [ordered]@{
                kind      = 'button'
                label     = '向小兜打个招呼'
                action_id = 'ping'
                payload   = 'ping'
                tone      = 'accent'
            }
        )
    }
    notices     = $notices
    pet_signals = $petSignals
}

$json = $response | ConvertTo-Json -Depth 8 -Compress
[Console]::Out.WriteLine($json)
