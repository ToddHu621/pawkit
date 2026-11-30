# 工位状态示例插件（`hello-status`）

`hello-status` 是 Pawkit（小兜）的官方外部插件最小示例，演示如何通过**零编译的 JSON stdin/stdout 行协议**向桌面胶囊和百宝袋面板输出实时状态、声明式组件树、交互按钮、轻提醒气泡与桌宠互动信号。

## 目录结构

```text
hello-status/
├── plugin.json   # 外部插件清单（元数据、入口命令、轮询与超时策略）
├── run.ps1       # PowerShell 执行脚本（纯 .NET 内置 API，零外部依赖）
└── README.md     # 本说明文档
```

## 安装到本机小兜

将整个 `hello-status` 文件夹复制到小兜的外部插件目录：

```text
%APPDATA%\Peeko\plugins\hello-status\
```

> 若通过环境变量 `PEEKO_DATA_DIR` 自定义了用户数据目录，则目标路径为 `%PEEKO_DATA_DIR%\plugins\hello-status\`。

完成后，打开小兜设置中的插件管理页面触发刷新并启用「工位状态示例」，即可在百宝袋看到该插件卡片，并点击卡片底部的 **「向小兜打个招呼」** 按钮触发一条轻提醒与桌宠 `celebrate` 庆祝动作。

## 本地命令行测试

在 PowerShell 中直接模拟宿主机发送单行 JSON 请求，即可验证脚本输出是否为单行合法 UTF-8 JSON：

### 1. 测试定时轮询（`tick`）

```powershell
echo '{"op":"tick","plugin_id":"hello-status","config":{},"now_unix":1795600000}' | powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1
```

预期返回单行紧凑 JSON，包含：
- `status_text`：插件状态栏摘要
- `capsule`：顶部摘要胶囊（`{ "text": "HH:mm · X.Xh", "tone": "sage" }`）
- `panel`：声明式百宝袋卡片（含 `banner`、`key_value`、`progress_bar`、`button` 节点）
- `notices`: `[]`
- `pet_signals`: `[]`

### 2. 测试交互按钮（`action` / `ping`）

```powershell
echo '{"op":"action","plugin_id":"hello-status","action_id":"ping","payload":"ping","config":{},"now_unix":1795600000}' | powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1
```

预期返回的单行 JSON 中：
- `notices` 包含 1 条 `NoticeRequest`（`urgent: false`、`duration_secs: 6`）
- `pet_signals` 包含 `["celebrate"]`
- 卡片 `banner` 与顶部 `capsule` 色调切换为 `"accent"`

## 编写外部 PowerShell 插件的注意事项

1. **避免 stdout 输出 BOM**：使用 `New-Object System.Text.UTF8Encoding($false)` 设置 `[Console]::OutputEncoding`，防止 Rust 侧 `serde_json` 因开头 `EF BB BF` 解析失败。
2. **兼容带/不带 BOM 的 UTF-8 stdin**：通过 `StreamReader([Console]::OpenStandardInput(), [System.Text.Encoding]::UTF8, $true)` 读取输入并剔除潜在的 `U+FEFF`，确保命令行管道测试与宿主机直接管道调用均不乱码。
3. **指定足够的序列化深度**：Windows PowerShell 5.1 中 `ConvertTo-Json` 默认 `-Depth` 为 `2`，嵌套 `panel.nodes` 必须显式传入 `-Depth 8 -Compress`。
4. **控制执行耗时**：脚本应尽量避免慢速 WMI/网络阻塞调用，确保在 `plugin.json` 声明的 `timeout_ms`（本例为 `4000ms`）内完成并退出。
