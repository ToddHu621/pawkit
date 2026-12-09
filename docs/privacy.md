# 小兜 · Pawkit 隐私与数据透明白皮书

> **核心承诺**：小兜 · Pawkit 坚持 **100% 本地优先、零遥测（Zero Telemetry）、零账号系统、零静默上传**。软件不内置任何数据统计、埋点 SDK、设备指纹采集或自动崩溃上报服务。

---

## 1. 本机读取的数据（全部只读，绝不篡改第三方应用文件）

| 功能模块 | 读取位置 / 系统接口 | 触发前提 | 数据用途与隐私边界 |
| --- | --- | --- | --- |
| **硬件性能与温度功耗** | Windows PDH / `NtQuerySystemInformation`、NVIDIA `nvml.dll`、ACPI 热区、只读内存映射 `Global\HWiNFO_SENS_SM2`、本机回环 `127.0.0.1:8085/data.json`（LibreHardwareMonitor） | 打开「性能」页或在胶囊钉选性能指标时按需采样；锁屏/息屏时 0 轮询 | 实时展示 CPU/内存/GPU/网速与传感器读数；零内核驱动，读不到时诚实显示 `--` |
| **累计网络流量** | WinRT `NetworkInformation::GetConnectionProfiles` / `GetNetworkUsageAsync` | 打开「性能」页时每 30 秒查询一次 | 仅统计 WLAN / WWAN / 以太网累计字节数，不读取任何网络包内容或访问网址 |
| **无线外设与手机电量** | Windows 蓝牙 PnP / BLE GATT `0x2A19`&`0x2BED` / 被动 BLE 广播 / USB 2.4G HID / 只读 `%LOCALAPPDATA%\Packages\Microsoft.YourPhone_*\LocalState\StartMenu\StartMenuCompanion.json` | 开启无线设备模块时按需监听 | 仅展示外设与手机电量及充电状态；绝不写入 Phone Link 目录 |
| **音乐状态与实时频谱** | Windows SMTC 会话 API、网易云本机缓存元数据、Windows 10 20348+ 按进程 WASAPI 环回（`VAD\Process_Loopback`） | 仅在音乐播放且胶囊/音乐页可见时按需激活 | 频谱 PCM 采样**仅驻留内存**做 512 点 FFT 后立即丢弃，绝不录制、绝不落盘、绝不联网 |
| **安全剪贴板历史** | Win32 `AddClipboardFormatListener` | 开启剪贴板记录时 | 自动跳过密码管理器标记（`ExcludeClipboardContentFromMonitorProcessing`、`CanIncludeInClipboardHistory == 0`）、内置 10 款密码管理器及用户自定义忽略名单 |
| **AI 会话与本地 Token 统计** | 本机 `.codex/sessions`、`.claude/projects` 等 JSONL 日志，以及用户主动开启后只读扫描的非容器 WSL 发行版 `\\wsl.localhost\<distro>\home\*\(.claude\|.codex)` | 开启 AI 额度/会话模块（WSL 扫描默认关闭） | 仅统计 Token 数量、本地公开单价估算费用与会话状态；绝不修改或刷新第三方客户端 OAuth 登录态 |

---

## 2. 本机写入的数据（全部集中于 `%APPDATA%\Pawkit` 与系统凭据库）

可通过环境变量 `PAWKIT_DATA_DIR` 重定向数据目录；卸载程序不会擅自删除你的个人数据。

| 文件 / 存储位置 | 保存内容 | 安全与清理策略 |
| --- | --- | --- |
| `settings.json` | 外观、胶囊排序、提醒、插件开关、常用短语、自定义别名等偏好 | 原子写入（写临时文件 + `MoveFileExW` 替换）；**绝不含密码、Cookie 或 API Key** |
| `daily.json` | 饮水杯数、久坐记录、待办清单、置物架文件路径列表 | 置物架仅记文件路径，不复制原文件 |
| `clipboard.json` & `clipboard-images/` | 非敏感文本与截图缩略图历史 | 支持按 `退出清空 / 1天 / 7天 / 30天` 自动过期清理；点击「清空」保留收藏项 |
| `ai-quota-cache.json` | 最近 24 小时内 AI 额度百分比与重置倒计时缓存 | 仅存百分比与重置时间，**零密钥、零 Token**，超 24 小时启动时自动丢弃 |
| `probe-guard.json` & `probe-pending.json` | 硬件传感器/HID 探针熔断自保护状态 | 仅记录探针标识与暂停原因，可在「设置 → 系统性能」随时一键恢复 |
| `backups/` | 导入外部配置前自动留存的 `settings-before-import-*.json` | 自动滚动最多保留最近 **5** 份，防止目录无限膨胀 |
| `themes/` & `plugins/` & `petpacks/` | 用户导入的主题包、外部插件与桌宠角色包 | 仅按需读取；ZIP 配置备份导入时严格校验文件名与 JSON 结构，拒绝路径穿越 |
| **Windows 凭据管理器** | 邮箱授权码（`Pawkit.Mail`）、AI API Key / Cookie（`Pawkit.AiQuota`）、和风天气 Key | 交由操作系统 DPAPI 加密隔离保管，绝不进入 `settings.json` 或导出的 `.zip` 配置备份 |

---

## 3. 联网请求清单（全透明，按需触发）

| 能力 | 默认状态 | 触发时机与访问目标 |
| --- | --- | --- |
| 桌宠舞台、性能监控、蓝牙/Phone Link、安全剪贴板、置物架、工具箱、消息闪烁、诊断包 | 开启 | **0 网络请求（100% 离线运行）** |
| 双城天气与城市检索 | 开启（可关） | Open-Meteo 公开天气/地理编码接口，或用户自选和风天气 API；关闭即零请求 |
| 在线歌词检索 | 开启（可关） | 本地 `.lrc` 缓存优先；未命中时检索公开歌词接口，可在「设置 → 歌词」关闭联网 |
| 今日行情（Stock Watch） | 关闭/按需 | 仅开启且配置自选后拉取公开行情接口 |
| 日程 ICS 订阅 | **默认关闭** | 仅向用户主动填写的 HTTPS `.ics` 链接拉取 |
| 邮箱验证码（IMAP over TLS） | **默认关闭** | 仅连接用户配置的 IMAP 服务器（强制 TLS），只读检索验证码邮件 |
| AI 额度 API / 中转站查询 | **默认关闭** | 仅请求用户手动添加的渠道域名；禁用跨站重定向防止 `Authorization` 泄露，遵守 `429 Retry-After` 指数退避 |
| 检查更新 & 按需下载角色包 | 可选（可关） | 访问 GitHub Releases 拉取版本清单或用户主动点击下载的 `.pawpet.zip`，所有安装包与角色包强制校验 `SHA-256` |
| 本机通知接口（Notice API） | **默认关闭** | 仅绑定 `127.0.0.1` 本机回环端口，强制校验随机本地令牌，拒绝外部网卡访问 |

---

## 4. 系统权限与安全边界

- **标准用户权限即可完整运行**：绝不要求管理员（UAC）提权，绝不安装内核驱动，绝不修改其他应用程序的二进制文件或注入 DLL。
- **尊重 Windows UIPI 边界**：剪贴板直贴遇到管理员权限窗口时，系统会拦截模拟输入；小兜会提前比对进程完整性级别并提示你手动 `Ctrl+V`，避免静默失效或卡键。
- **反崩溃探针熔断**：对可能触发驱动异常的硬件/HID 读取实施 `write-through` 启动标记与耗时熔断，一旦探针卡死或崩溃，下次启动自动跳过故障探针并通知用户，永不陷入无限闪退循环。
