<div align="center">

<img src="resources/pawkit-logo.png" alt="小兜 Pawkit Logo" width="88" height="88" />

# 小兜 · Pawkit

**把自家毛孩子写进桌面陪你办公，再塞进一只可藏进任务栏的灵动岛百宝袋。**  
*A native Windows desktop pet & dynamic island toolbox — built in Rust with zero telemetry.*

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows)](https://github.com/ToddHu621/pawkit/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-CE422B?style=flat-square&logo=rust)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/License-MIT-15805C?style=flat-square)](LICENSE)
[![Release](https://img.shields.io/github/v/release/ToddHu621/pawkit?style=flat-square&color=E3203A&label=Release)](https://github.com/ToddHu621/pawkit/releases/latest)
[![Zero Telemetry](https://img.shields.io/badge/Telemetry-Zero-2E8B57?style=flat-square)](#-隐私优先与网络边界)

[立即下载](#-10-秒上手立即下载) · [核心功能](#-功能详解与实机展示) · [桌宠与角色包](#-1-活猫办公陪伴--多形态真宠舞台) · [隐私边界](#-隐私优先与网络边界) · [源码构建](#️-从源码构建与扩展)

</div>

---

## ⚡ 10 秒上手（立即下载）

普通用户**无需配置任何编程环境**，直接前往 [**Releases 最新版本页**](https://github.com/ToddHu621/pawkit/releases/latest) 下载：

| 版本 | 文件名 | 适用场景 |
| --- | --- | --- |
| **图形安装版（推荐）** | `Pawkit-Setup-v0.3.0-x64.exe` | 标准安装向导，自动创建桌面快捷方式，支持无缝覆盖升级 |
| **绿色便携版** | `Pawkit-v0.3.0-windows-x64.zip` | 免安装，解压后双击 `pawkit.exe` 即可运行 |
| **扩展角色包（可选）** | [**`petpacks-v1`**](https://github.com/ToddHu621/pawkit/releases/tag/petpacks-v1)（暹罗猫 / 柴犬） | 软件已内置布偶猫与橘虎斑；其余角色推荐在 **设置 → 桌宠角色** 一键下载，也支持手动下载离线导入 |

> **系统要求**：Windows 10 / 11（64 位），静态链接零外部 C/C++ 运行库依赖。  
> **关于 Windows SmartScreen 提示**：本项目为个人开源免费软件，暂未购买商业代码签名证书。首次运行若弹出「Windows 已保护你的电脑」，点击 **「更多信息」→「仍要运行」** 即可；所有代码 100% 开源，也可直接拉取源码本地编译验证。

---

## ✨ 功能详解与实机展示

### 🐾 1. 活猫办公陪伴 & 多形态真宠舞台

- **办公模式（Office Mode）**：你敲键盘时，桌宠同步敲机械键盘陪你搬砖；停手片刻她比你先趴在键盘上秒睡（支持自定义办公桌与键鼠配色）。
- **窗沿攀爬与趴窗陪伴**：日常模式下，小猫会自动奔向桌面窗口——低窗从框外一跃上顶，高窗沿侧边灵巧爬上窗沿，在窗顶走一会儿后蜷身趴下陪伴，拖动窗口也会一路跟着走；窗口关闭或最小化时自然跳回桌面，全屏与番茄专注期间自动暂停（可在「设置 → 桌宠」精细控制允许上窗沿、打开窗口自动上窗与窗口移近自动上窗）。
- **日常 / 精简 / 贴边探头 & 百宝袋追玩**：闲着能在屏幕自由散步、吃喝玩毛线球；把百宝袋通过弹弓丢到桌面自由停留时，空闲的小猫还会主动跑过去追玩拍打；忙起来一键贴边暗中观察，绝不挡你干活。
- **零打扰原生透明合成**：基于 Rust + `eframe`/`egui` + Win32 分层窗口逐像素 Alpha 透明渲染，空白区域 `100%` 鼠标穿透；全屏游戏、视频、演示自动隐身避让，显卡驱动异常自动回退 Direct3D 12 兼容渲染。

<div align="center">
<img src="docs/assets/showcase-1-pet-modes.jpg" alt="小兜 Pawkit 桌宠多形态：办公敲键盘、停手趴键秒睡、屏幕自由漫步、贴边探头" width="100%" />
</div>

#### 🎬 四款官方真宠实录动图 & 自定义你家真实宠物

客户端与角色彻底解耦，默认内置布偶猫「进宝」并随包附带「橘虎斑」，「暹罗猫」与「柴犬」支持在「设置 → 桌宠角色」中按需一键下载（带 `SHA-256` 校验，零静默联网）：

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-jinbao.gif" alt="布偶猫进宝办公敲键盘实录动图" width="100%" /><br />
      <b>布偶猫 · 进宝（默认内置）</b>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-orange-tabby.gif" alt="橘虎斑办公敲键盘实录动图" width="100%" /><br />
      <b>橘虎斑（随包附带角色包）</b>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-siamese.gif" alt="暹罗猫办公敲键盘实录动图" width="100%" /><br />
      <b>暹罗猫（按需一键下载）</b>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-shiba.gif" alt="柴犬办公敲键盘实录动图" width="100%" /><br />
      <b>柴犬（按需一键下载）</b>
    </td>
  </tr>
</table>

> **🎨 用「桌宠制作 Skill」把你家真实毛孩子请上桌面**  
> 本仓库随附了完整的桌宠制作 AI Agent Skill —— [**`skills/pawkit-real-pet`**](skills/pawkit-real-pet/SKILL.md)（含角色定稿规范、步态/窗沿攀爬与追拍百宝袋/办公敲键盘/贴边眨眼制作手册，以及自动校验脚本 `check_petpack.py`）：
> 1. **导入 Skill 并提供照片**：将 [`skills/pawkit-real-pet`](skills/pawkit-real-pet/) 导入 Codex / Claude Code / Antigravity / Cursor 等 AI 工具，准备 **3～5 张自家毛孩子的清晰生活照**（正面、侧面与全身照最佳）；
> 2. **AI 引导生成专属 `.petpack`**：按 Skill 流程保留真实脸型、眼色、花纹与毛色分界，生成端坐、漫步、吃喝、窗沿攀爬/趴窗、办公打字与贴边探头素材，并自动运行 `export_petpack.py` 与 `check_petpack.py`（支持 `--perch-dir` 窗沿画格与标注预检）完成校验打包；
> 3. **放入角色目录即刻召唤**：打开小兜 **「设置 → 桌宠角色 → 打开角色目录」**，放进生成的 `.petpack` 并点 **「重新扫描」**，自家毛孩子就能立刻上桌陪你办公！

---

### 📈 2. 工位无痕盯盘（今日行情）

- **抬眼就能盯大盘**：收起态顶部胶囊常驻上证指数或你钉选的任意自选股涨跌幅（支持在设置中一键切换或取消常驻固定标的），不用来回切行情软件或浏览器标签页。
- **1 秒展开秒收**：悬停或点击展开黑底行情面板，完整支持 **三大指数、自选列表、日K / 周K / 月K、实时分时与十字光标查价**，以及**我的持仓成本与当日预估收益**；鼠标移开即刻隐身回工作界面。

<div align="center">
<img src="docs/assets/showcase-2-stocks.jpg" alt="小兜 Pawkit 今日行情四宫格：三大指数与自选列表、K线与成交量、分时与十字光标查价、持仓与当日收益" width="100%" />
</div>

---

### 🧲 3. 灵动岛停靠、皮肤与模块化插件开关

- **弹弓指哪弹哪**：按住百宝袋上的猫爪往下拉出弹弓瞄准线，松手即可弹射停靠到**屏幕顶部任意位置**，甚至直接**嵌进 Windows 任务栏空位**隐藏；支持悬浮胶囊、贴顶刘海、嵌入任务栏、跟随桌宠与桌面自由停留。
- **8 款全域质感皮肤 + 外部主题包**：极夜纯黑、奶油暖白、晴雪磨砂、深空磨砂、流光幻彩、初樱柔粉、液态玻璃、晨昏自动，并支持导入 `.pawtheme.json` 自定义主题包。
- **23 个内置插件按需开关**：涵盖 **17 项核心能力 + 6 款百宝袋独立小工具**，每一项均接入微内核插件注册表；在设置中心或小工具页按需安装/停用，关闭后**对应后台轮询立即停刷，绝不偷跑资源**。

<div align="center">
<img src="docs/assets/showcase-3-island-plugins.jpg" alt="小兜 Pawkit 灵动岛多主题胶囊、桌面歌词与设置中心插件按需开关" width="100%" />
</div>

---

### 🗓️ 4. AI 监控与个人时间管理

- **多平台 AI 额度与会话感知**：
  - **AI 额度监控**：本机只读监测 Codex / Claude / Antigravity / Kimi Code / Kiro / OpenCode / WorkBuddy / Cursor / DeepSeek / GLM / MiniMax / Moonshot / OpenRouter 等 17 个渠道的 Token 用量、套餐余量与余额；
  - **AI Coding 会话追踪**：自动监听 **Codex / Claude Code / Antigravity / WorkBuddy / Cursor / Kiro / OpenCode / Gemini CLI / Cline（含 Roo Code）/ Windsurf / Trae / Qwen Code** 等主流 AI 编程助手的运行、待审批、待提问与完成状态；支持零依赖只读 SQLite / 日志监听、Windows 通知中心兜底，以及设置页**一键接入/移除 Hook**（自动备份原配置，保留自定义 Hook）实现零延迟提醒、一键切回原工作窗口与前台窗口防打扰抑制。
- **日程、定时待办与番茄专注**：内置月历视图与滚轮时间选择器、临近会议提醒、与顶栏胶囊联动的番茄专注倒计时；待办清单支持 **7 天星期重复掩码、定时提醒（`HH:MM`）与未完成持续温和催办**，在百宝袋与设置中心同步管理。

<div align="center">
<img src="docs/assets/showcase-4-ai-schedule.jpg" alt="小兜 Pawkit AI 额度与时间管理四宫格：AI 额度与会话、日程安排、待办清单、番茄专注" width="100%" />
</div>

---

### 🧰 5. 桌面办公轻工具与内置工具箱

- **分类剪贴板**：自动按文本、常用、链接、代码、图片归类历史记录，并自动识别避开常见密码管理器窗口，不记录敏感密码。
- **临时置物架**：把高频用到的文档、提示词或素材拖进置物架暂存，单击直接打开、拖出即可发给微信或网页表单。
- **邮箱验证码**：支持 IMAP over TLS 只读收信，自动提取最新验证码并在 60 秒后防窥打码，凭证存于 Windows 凭据管理器，绝不落明文配置。

<div align="center">
<img src="docs/assets/showcase-5-desk-tools.jpg" alt="小兜 Pawkit 桌面轻工具三联图：分类剪贴板、临时置物架、邮箱验证码" width="100%" />
</div>

#### 🧩 百宝袋内置工具箱（6 款独立轻工具插件，100% 本地零联网）

全部以独立插件形式接入，可在小工具页或设置中心自由安装与移除：

| 小工具 | 顶部胶囊常驻 | 核心能力 |
| --- | :---: | --- |
| **应用音量混音** | — | 基于 Windows WASAPI 的单应用独立调音与静音、实时电平峰表、3 种步进算法（百分比 / `-40..0 dB` 对数刻度 / 固定 dB）、4 项调音自动解除静音开关及单设备/全局音量上限保护 |
| **精准秒表** | ✅ | 毫秒级高精度计时、无限计次、最快/最慢圈高亮与剪贴板导出，收起面板后台持续走表 |
| **便签随手记** | — | 最多 100 条多色标随手记便签、置顶与一键复制，崩溃安全原子落盘 |
| **纪念日与倒数** | ✅ | 每年循环纪念日（含 2 月 29 日闰年安全折算）与单次倒数日，自动推算已过天数与第 N 周年 |
| **实时每秒收入** | ✅ | 按月薪与上下班时间毫秒级滚动计算今日已赚金额、时薪与每秒收入 |
| **电子敲木鱼** | ✅ | 点击或空格积功德、自定义飘字预设、纯 Rust 合成清脆木鱼音效与自动挂机敲击 |

---

### 🎵 6. 影音控制与无线外设

- **音乐控制与桌面歌词**：联动网易云音乐与 Windows 本机媒体会话，展开可看专辑封面、实时歌词与快捷切歌；收起后自动在顶部灵动岛常驻歌词。
- **无线设备电量**：实时监测蓝牙耳机、无线键鼠等外设电量，电量偏低时在顶栏温和提醒。

<div align="center">
<img src="docs/assets/showcase-6-media-devices.jpg" alt="小兜 Pawkit 影音与外设双联图：音乐控制与无线设备电量" width="100%" />
</div>

---

### 🌤️ 7. 天气、健康提醒与真宠养护

- **双城天气**：实时温湿度、体感风速、日出日落时间与未来 7 天温度走势曲线，可同时关注两座城市。
- **喝水与久坐提醒**：可视化饮水进度杯与一键记一杯、久坐起身倒计时与今日起身次数统计，温和提醒不打断思路。
- **真宠养护 & 消息轻守护**：记录真实宠物的猫粮余量天数、剪甲、洗碗、换砂与驱虫周期；同步支持微信 / QQ / 企微 / 飞书 / 钉钉任务栏闪烁提醒（仅监听系统任务栏状态，绝不读取聊天内容）。

<div align="center">
<img src="docs/assets/showcase-7-life-care.jpg" alt="小兜 Pawkit 天气、健康提醒与真宠养护四宫格：双城天气、喝水提醒、久坐提醒、真宠养护" width="100%" />
</div>

---

## 🔒 隐私优先与网络边界

Pawkit 坚持 **本地优先、零遥测（Zero Telemetry）**，不收集任何使用统计、设备指纹或崩溃日志。完整的本地读写清单、联网域名明细与安全边界请查阅 [**隐私与数据透明白皮书 (`docs/privacy.md`)**](docs/privacy.md)。

| 能力 | 默认状态 | 数据与网络说明 |
| --- | --- | --- |
| 桌宠舞台（含窗沿攀爬/百宝袋追玩）、百宝袋工具箱（WASAPI 音量混音/秒表/便签/纪念日/每秒收入/敲木鱼）、饮水/久坐、待办、养宠、置物架、剪贴板、蓝牙电量、消息闪烁、诊断日志 | 本地运行 | **100% 本机处理，零网络请求** |
| 扩展角色包下载（暹罗猫 / 柴犬） | 按需触发 | 仅在「设置 → 桌宠角色」主动点击下载时拉取对应 `.pawpet.zip` 并执行 `SHA-256` 校验，零静默联网 |
| 本机 AI 会话 & 本地 Token 统计 | 本地只读 | 直连 Windows 内置 `winsqlite3.dll` 只读打开与日志尾读，不修改登录态；可选开启 Windows 通知中心元数据兜底或手动一键接入本地 Hook（仅向 `127.0.0.1` 上报事件，改写配置前自动备份并保留自定义 Hook） |
| 双城天气与城市定位 | 开启（可关） | 调用公开 HTTPS 天气与定位接口；可在设置中手动指定城市或关闭 |
| 在线歌词检索 | 开启（可关） | 本地缓存优先，可在「设置 → 歌词」中关闭联网检索 |
| 今日行情（Stock Watch） | 按需开关 | 仅在开启并配置自选时拉取公开行情接口，关闭即停刷 |
| 日程 ICS 订阅 | **默认关闭** | 仅在主动开启并填写订阅链接时发起请求 |
| 邮箱验证码（IMAP over TLS） | **默认关闭** | 授权码仅存于 Windows 凭据管理器（`Pawkit.Mail`），不落明文配置 |
| AI 额度 API / 中转站查询 | **默认关闭** | 仅针对主动配置的账号请求，密钥存于 Windows 凭据管理器（`Pawkit.AiQuota`） |
| 本机通知接口（Notice API） | **默认关闭** | 仅监听 `127.0.0.1` 回环地址并强制校验本地随机令牌 |

> **数据目录说明**：用户配置、记录、角色包、外部插件与主题包均保存在 `%APPDATA%\Pawkit`（老版本 `%APPDATA%\Peeko` 升级时自动无感迁移，支持环境变量 `PAWKIT_DATA_DIR` / `PEEKO_DATA_DIR` 覆盖，卸载程序不会删除你的个人数据）。

---

## 🛠️ 从源码构建与扩展

需要 **Rust 1.88.0+**（`x86_64-pc-windows-msvc`）与 **Windows 10/11 SDK**（提供 `rc.exe`）：

```powershell
# 运行全工作区单元测试与集成测试（810+ 用例）
cargo test --locked --workspace

# 编译 Release 可执行文件
cargo build --locked --release --bin pawkit --target x86_64-pc-windows-msvc

# 一键打包图形安装包（Setup.exe）+ 绿色便携包（.zip）+ SHA256SUMS.txt
powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\package.ps1

# 打包官方按需下载角色包（.pawpet.zip + SHA256SUMS.txt）
powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\package-petpacks.ps1
```

<details>
<summary><b>📂 仓库架构与插件扩展说明（点击展开）</b></summary>

- `apps/desktop/`：宿主桌面客户端（窗口壳层、透明舞台、窗沿攀爬与百宝袋追玩调度、百宝袋面板与 6 款内置轻工具、设置中心及系统托盘服务）
- `crates/`：`pawkit-core`（微内核 SDK）、`pawkit-pet`（桌宠动画/窗沿攀爬/追玩行为引擎）、`pawkit-ext`（外部插件与主题运行时）
- `plugins/`：10 个内置独立领域插件 Crate（连同宿主核心与 6 款百宝袋工具箱共 23 个独立内置插件，架构详见 [docs/plugin-architecture.md](docs/plugin-architecture.md)）
- `resources/`：品牌图标、默认桌宠素材（布偶猫「进宝」）与官方角色包资产（`resources/petpacks/`：随包附带「橘虎斑」，「暹罗猫」与「柴犬」通过 `package-petpacks.ps1` 打包为独立 `.pawpet.zip` 供按需下载）
- `samples/`：官方外部插件示例与 `.pawtheme.json` 主题包示例
- `skills/pawkit-real-pet/`：真实宠物桌宠制作 AI Agent Skill（含动作/办公/贴边规范与 `check_petpack.py` 质检脚本）
- `tooling/`：打包校验、NSIS 安装包脚本与美术导出工具
- `third_party/`：随工作区维护的少量开源依赖本地补丁（详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)）
- **双轨扩展**：支持在 `%APPDATA%\Pawkit\plugins\` 放置外部进程 JSON IPC 插件、在 `%APPDATA%\Pawkit\themes\` 放置 `.pawtheme.json` 主题包，或启用 `127.0.0.1` Notice API 让本地脚本/AI Agent 向小兜推送提醒。

</details>

---

## 👋 关于作者与开源协议

你好，我是 **ToddHu** —— 一名热衷用 AI 把脑洞做成真实好玩产品的独立造物者。  
如果你喜欢这只陪你敲键盘又帮你盯盘的小猫，欢迎点个 **⭐ Star** 支持，或在 [Issues](https://github.com/ToddHu621/pawkit/issues) 里许愿想要的新插件！

- **开源协议**：本项目代码采用 [MIT License](LICENSE) 开源（`Copyright (c) 2026 ToddHu621 and Pawkit Contributors`）。
- **更新日志与第三方声明**：详见 [CHANGELOG.md](CHANGELOG.md) 与 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
- **安全披露与贡献指南**：详见 [SECURITY.md](SECURITY.md) 与 [CONTRIBUTING.md](CONTRIBUTING.md)。
