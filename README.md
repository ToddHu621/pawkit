# 小兜 · Pawkit

> **把家里的毛孩子带到工位陪班 —— 有事轻探头，无事静相伴。**

**小兜（Pawkit）** 是一款原生 Windows 10/11 真宠桌面陪伴与轻提醒客户端，基于 Rust + `eframe`/`egui` + Win32 分层窗口逐像素 Alpha 透明合成构建，静态链接运行库、零外部运行时依赖。

- **客户端与角色解耦**：**「小兜 · Pawkit」** 是通用桌面陪伴客户端；海豹手套重点色布偶猫 **「进宝（Jinbao）」** 作为默认内置角色开箱即用，随包附带 **橘虎斑、暹罗猫、柴犬** 三套角色包，也支持在「设置 → 桌宠角色」自定义宠物档案或导入 `.petpack` 角色包。

---

## 核心特性

### 1. 真宠透明舞台与多形态陪伴
- **日常 / 精简 / 贴边探头 / 办公四形态**：支持完整桌面舞台（猫窝、食碗、水杯、毛线球）、单宠精简模式、左/右/底边贴边探头模式，以及随键鼠输入实时互动的 **办公模式（Office Mode，支持自定义办公桌与键鼠配色）**。
- **免点击顺毛交互与零遮挡**：光标靠近轮廓即可触发歪头注视与弹性顺毛；空白区域 `100%` 鼠标点击穿透，全屏游戏/视频/演示自动隐身避让。
- **显卡自愈渲染**：默认 OpenGL 透明合成，检测到显卡驱动异常时自动写入切换标记并回退至 Direct3D 12 兼容模式。

### 2. 百宝袋（Paw Panel）14 大主题页签 & 顶部灵动胶囊 / 刘海态
- 支持 **猫旁跟随 / 桌面自由停留 / 屏幕顶部固定（悬浮胶囊态 & 贴顶凹肩刘海态）/ 嵌入任务栏** 四种锚定方式，提供 **8 套全域皮肤**（极夜纯黑、奶油暖白、晴雪磨砂、深空磨砂、流光幻彩、初樱柔粉、液态玻璃、晨昏自动）及 `.pawtheme.json` 外部主题包。
- **14 个单一主题页签**（可在设置中按需增减）：
  `音乐` · `待办` · `饮水` · `专注` · `久坐` · `天气` · `日程` · `收纳` · `剪贴板` · `邮箱` · `AI 额度` · `养宠` · `无线设备` · `今日行情`

### 3. AI 开发者与办公轻助手
- **AI 额度监控（`plugins/ai-quota`）**：支持本机客户端零配置只读识别（`Codex`、`Claude`、`Kimi Code`、`Kiro`、`OpenCode`、`WorkBuddy`、`Antigravity CLI`）、官方 API 余额/套餐（`DeepSeek`、`智谱 GLM / Z.ai`、`MiniMax`、`月之暗面`、`OpenRouter`、`OpenCode Go` 等）与聚合中转站。
- **AI Sessions 监控（`plugins/ai-sessions`）**：实时感知本机 AI Coding 代理会话状态（运行中 / 待审批 / 已完成）并支持一键切回会话窗口。
- **今日行情（`plugins/stock-watch`）**：默认关闭、按需开启，支持 A 股 / 港股 / 美股自选列表、持仓盈亏、分时与日 K 线及顶部胶囊钉选。
- **隐私优先办公提醒**：微信 / 企微 / 飞书 / 钉钉 / QQ 仅通过 `RegisterShellHookWindow` 监听任务栏闪烁（绝不读取聊天内容）；IMAP over TLS 只读提取邮箱验证码（凭据仅存 Windows 凭据管理器，60 秒自动防窥打码）；防隐私剪贴板自动过滤密码管理器内容；无线蓝牙外设低电量提醒。

### 4. 14-Crate 微内核 + 双轨插件扩展
- 内置 10 个独立领域插件 Crate（见 [docs/plugin-architecture.md](docs/plugin-architecture.md)）。
- 支持 `%APPDATA%\Peeko\plugins\` 外部进程 JSON IPC 插件与 `%APPDATA%\Peeko\themes\` 外部主题包。
- 提供默认关闭的本机 `127.0.0.1` Notice API（需携带随机令牌），便于构建脚本或自动化工具向桌宠和百宝袋推送通知与状态摘要。

---

## 隐私、本地数据与网络边界

Pawkit 遵循 **本地优先、零遥测（Zero Telemetry）** 原则，不收集任何统计数据或崩溃上报。

| 能力 | 默认状态 | 数据与网络说明 |
| --- | --- | --- |
| 桌宠舞台、健康打卡、待办、养宠、文件收纳、剪贴板、蓝牙电量、消息闪烁、诊断日志 | 本地运行 | **100% 本机处理，零网络请求** |
| 本机 AI 会话 & Claude/Codex 本地 Token 统计 | 本地只读 | 仅读取本机会话与缓存文件，不修改登录态 |
| 双城天气与城市定位 | 开启（可关） | 调用公开 HTTPS 天气与出口城市接口；可在「设置 → 天气」手动指定城市或关闭 |
| 在线歌词检索 | 开启（可关） | 本地缓存优先，可在「设置 → 歌词」关闭联网检索 |
| 日程 ICS 订阅 | **默认关闭** | 仅在用户主动开启并填写 URL 时发起请求 |
| 邮箱验证码（IMAP over TLS） | **默认关闭** | 授权码仅存于 Windows 凭据管理器（`Peeko.Mail`），不写入配置文件 |
| AI 额度 API / 中转站查询 | **默认关闭 / 未配置** | 仅针对用户主动添加的账号发起请求，密钥存于 Windows 凭据管理器（`Peeko.AiQuota`） |
| 今日行情（Stock Watch） | **默认关闭** | 仅在用户主动开启并添加自选标的时拉取公开行情 |
| 本机通知接口（Notice API） | **默认关闭** | 仅监听 `127.0.0.1` 回环地址并强制校验本地令牌 |

> **历史数据目录兼容说明**：为确保从早期版本无缝升级，用户配置、陪伴记录、角色包、外部插件、主题包与本地诊断日志继续沿用 `%APPDATA%\Peeko` 目录（可通过环境变量 `PEEKO_DATA_DIR` 覆盖）。卸载程序不会删除用户数据目录。

---

## 安装与构建

### 方式一：Windows 图形安装包 / 便携压缩包（推荐）
在仓库根目录执行打包脚本，将在 `dist\releases\v<版本>-<提交>\` 生成：
- `Pawkit-Setup-v<版本>-x64.exe`（标准图形安装包，支持无缝覆盖升级与自动优雅退出旧进程）
- `Pawkit-v<版本>-windows-x64.zip`（免安装便携压缩包）
- `SHA256SUMS.txt`（全产物 SHA-256 校验清单）

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build\package.ps1
```

使用已构建程序打包时，可通过 `-SkipBuild -SourceCommit <提交>` 指定源码提交。

### 方式二：本机一键快速安装
直接双击根目录下的 **`安装小兜.cmd`**，即可安装小兜及随附角色到 `%LOCALAPPDATA%\Programs\Pawkit`。也可解压便携包直接运行目录内的 `pawkit.exe`。

### 方式三：从源码开发构建与测试（Windows 10/11 x64）
需要 Rust `1.81+`（`x86_64-pc-windows-msvc`）与 Windows 10/11 SDK（提供 `rc.exe`）：

```powershell
cargo test --locked --workspace
cargo build --locked --release --bin pawkit --target x86_64-pc-windows-msvc
```

导出动作预览视频（需要 `ffmpeg` 位于 `PATH` 或设置 `FFMPEG_PATH`）：

```powershell
cargo run --locked --features art-tools --example export_action_videos
```

---

## 项目目录

- `src/`：宿主窗口、透明舞台、百宝袋面板、设置中心与壳层诊断/托盘服务。
- `crates/`：`pawkit-core`（微内核 SDK）、`pawkit-pet`（桌宠动画引擎）、`pawkit-ext`（外部插件与主题运行时）。
- `plugins/`：10 个内置独立领域插件 Crate。
- `assets/petpacks/`：随包分发的角色包（橘虎斑、暹罗猫、柴犬）。
- `scripts/build/`、`scripts/installer/`、`scripts/art/`：构建校验、安装包制作与美术导出工具。
- `docs/`：设计规范（[docs/DESIGN.md](docs/DESIGN.md)）与插件架构文档（[docs/plugin-architecture.md](docs/plugin-architecture.md)）。

---

## 开源协议、安全与贡献

- **开源协议**：本项目代码采用 [MIT License](LICENSE) 开源。
- **第三方声明与商标说明**：依赖开源组件、vendored 补丁说明、字体许可及第三方品牌商标免责声明详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
- **安全与漏洞披露**：详见 [SECURITY.md](SECURITY.md)。
- **参与贡献**：详见 [CONTRIBUTING.md](CONTRIBUTING.md)。
