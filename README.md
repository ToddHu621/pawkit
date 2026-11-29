<div align="center">

<img src="assets/pawkit-logo.png" alt="小兜 Pawkit Logo" width="88" height="88" />

# 小兜 · Pawkit

**把自家毛孩子写进桌面陪你办公，再塞进一只可藏进任务栏的灵动岛百宝袋。**  
*A native Windows desktop pet & dynamic island toolbox — built in Rust with zero telemetry.*

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows)](https://github.com/ToddHu621/pawkit/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-CE422B?style=flat-square&logo=rust)](Cargo.toml)
[![License: MIT](https://img.shields.io/badge/License-MIT-15805C?style=flat-square)](LICENSE)
[![Release](https://img.shields.io/github/v/release/ToddHu621/pawkit?style=flat-square&color=E3203A&label=Release)](https://github.com/ToddHu621/pawkit/releases/latest)
[![Zero Telemetry](https://img.shields.io/badge/Telemetry-Zero-2E8B57?style=flat-square)](#-隐私优先与网络边界)

[⬇️ 立即下载安装包](#-10-秒上手立即下载) · [🎬 真宠动图与定制](#-内置四款真宠动图与自定义制作) · [🖼️ 实机功能一览](#️-实机功能一览) · [✨ 核心亮点](#-核心亮点) · [🔒 隐私边界](#-隐私优先与网络边界) · [🛠️ 源码构建](#️-从源码构建与扩展)

</div>

---

## ⚡ 10 秒上手（立即下载）

普通用户**无需配置任何编程环境**，直接前往 [**Releases 最新版本页**](https://github.com/ToddHu621/pawkit/releases/latest) 下载：

| 版本 | 文件名 | 适用场景 |
| --- | --- | --- |
| **图形安装版（推荐）** | `Pawkit-Setup-v0.1.1-x64.exe` | 标准安装向导，自动创建桌面快捷方式，支持无缝覆盖升级 |
| **绿色便携版** | `Pawkit-v0.1.1-windows-x64.zip` | 免安装，解压后双击 `pawkit.exe` 即可运行 |

> **系统要求**：Windows 10 / 11（64 位），静态链接零外部 C/C++ 运行库依赖。  
> **关于 Windows SmartScreen 提示**：本项目为个人开源免费软件，暂未购买商业代码签名证书。首次运行若弹出「Windows 已保护你的电脑」，点击 **「更多信息」→「仍要运行」** 即可；所有代码 100% 开源，也可直接拉取源码本地编译验证。

---

## 🎬 内置四款真宠动图与自定义制作

开箱即内置 **4 款真实感猫狗办公桌宠**，在「设置 → 宠物角色」中一键切换，敲键盘时实时联动陪你搬砖：

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-jinbao.gif" alt="布偶猫进宝办公敲键盘实录动图" width="100%" /><br />
      <b>布偶猫 · 进宝（默认内置）</b>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-orange-tabby.gif" alt="橘虎斑办公敲键盘实录动图" width="100%" /><br />
      <b>橘虎斑（内置角色包）</b>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-siamese.gif" alt="暹罗猫办公敲键盘实录动图" width="100%" /><br />
      <b>暹罗猫（内置角色包）</b>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/pet-office-shiba.gif" alt="柴犬办公敲键盘实录动图" width="100%" /><br />
      <b>柴犬（内置角色包）</b>
    </td>
  </tr>
</table>

### 🎨 用「桌宠制作 Skill」把你家真实毛孩子请上桌面

想让**你自己养的猫猫狗狗**也住进电脑桌面？本仓库已经开源附带了完整的桌宠制作 AI Agent Skill —— [**`skills/pawkit-real-pet`**](skills/pawkit-real-pet/SKILL.md)（包含角色定稿规范、步态/办公敲键盘/贴边眨眼制作手册，以及自动质检脚本 `check_petpack.py`）：

1. **导入 Skill 并提供照片**：将仓库中的 [`skills/pawkit-real-pet`](skills/pawkit-real-pet/) 导入你常用的 AI Coding 工具（Codex / Claude Code / Antigravity / Cursor 等），并准备 **3～5 张自家毛孩子的清晰生活照**（正面、侧面与全身照效果最佳）；
2. **AI 引导生成专属角色包**：AI 会按 Skill 流程保留你家宠物的真实脸型、眼色、花纹与毛色分界，逐步生成端坐、漫步、吃喝、办公打字与贴边探头素材，并调用 `scripts/art/export_petpack.py` 与 `check_petpack.py` 完成打包与帧序/眼位校验；
3. **一键导入即刻陪伴**：打开小兜 **「设置 → 宠物角色 → 打开角色目录」**，把生成的 `.petpack` 角色包放进去并点击 **「重新扫描」**，就能把自家毛孩子请到桌面上陪你一起办公！

---

## 🖼️ 实机功能一览

### 🐾 桌宠多形态陪伴
<div align="center">
<img src="docs/assets/grid-1-pet-modes.jpg" alt="小兜 Pawkit 桌宠多形态：办公敲键盘、停手趴键秒睡、屏幕自由漫步、贴边探头" width="100%" />
</div>

### 📈 行情盯盘、AI 监控与灵动岛
<div align="center">
<img src="docs/assets/grid-2-market-ai.jpg" alt="小兜 Pawkit 行情与 AI 监控：大盘与自选列表、个股 K 线与分时图、AI 额度与会话监控、收起态灵动岛与桌面歌词" width="100%" />
</div>

### 🗓️ 日程、待办、专注与剪贴板
<div align="center">
<img src="docs/assets/grid-3-productivity.jpg" alt="小兜 Pawkit 效率工具：日程安排、待办清单、番茄专注、分类剪贴板" width="100%" />
</div>

### 🎧 文件中转、邮箱与影音外设
<div align="center">
<img src="docs/assets/grid-4-desk-media.jpg" alt="小兜 Pawkit 工位与影音工具：临时置物架、邮箱验证码、音乐控制、无线设备电量" width="100%" />
</div>

### 🌤️ 天气、健康提醒与真宠养护
<div align="center">
<img src="docs/assets/grid-5-life-care.jpg" alt="小兜 Pawkit 生活与养护工具：双城天气、喝水提醒、久坐提醒、真宠养护" width="100%" />
</div>

---

## ✨ 核心亮点

### 🐾 1. 活猫办公陪伴 & 多形态真宠舞台
- **办公模式（Office Mode）**：你敲键盘时，桌宠同步敲机械键盘陪你搬砖；停手片刻她比你先趴在键盘上秒睡（支持自定义办公桌与键鼠配色）。
- **日常 / 精简 / 贴边探头**：闲着能在屏幕自由散步、吃喝玩毛线球；忙起来一键贴边暗中观察，绝不挡你干活。
- **零打扰原生透明合成**：基于 Rust + `eframe`/`egui` + Win32 分层窗口逐像素 Alpha 透明渲染，空白区域 `100%` 鼠标穿透；全屏游戏、视频、演示自动隐身避让，显卡驱动异常自动回退 Direct3D 12 兼容渲染。
- **客户端与角色解耦**：海豹手套重点色布偶猫 **「进宝（Jinbao）」** 开箱即用，随包附带 **橘虎斑、暹罗猫、柴犬** 角色包，支持导入自定义 `.petpack` 角色包。

### 📈 2. 工位无痕盯盘（今日行情）
- **抬眼就能盯大盘**：收起态顶部胶囊常驻上证指数或你钉选的自选股涨跌幅，不用来回切同花顺或浏览器标签页。
- **1 秒展开秒收**：悬停或点击展开黑底行情卡片，内置三大指数、自选列表、**分时 / 日K / 周K / 月K**、十字光标查价，以及**我的持仓与当日预估收益**；鼠标移开即刻隐身回工作界面。

### 🧲 3. 弹弓交互 + 8 款全域质感皮肤
- **指哪弹哪**：按住百宝袋上的猫爪往下拉出弹弓瞄准线，松手即可弹射停靠到**屏幕顶部任意位置**，甚至直接**嵌进 Windows 任务栏空位**隐藏。
- **四大停靠形态**：支持 `屏幕顶部固定（悬浮胶囊态 / 贴顶刘海态）`、`嵌入任务栏`、`跟随桌宠`、`桌面自由停留`。
- **8 款内置皮肤 + 外部主题包**：极夜纯黑、奶油暖白、晴雪磨砂、深空磨砂、流光幻彩、初樱柔粉、液态玻璃、晨昏自动，支持导入 `.pawtheme.json` 自定义主题包。

### 🧩 4. 独立模块化插件，按需开关绝不臃肿
- **14 个独立功能页签 + 系统守护模块**全部做成独立插件；在「设置 → 常用工具 / 插件管理」中关闭不需要的功能后，**对应后台任务立即停刷，绝不偷跑资源**。

---

## 🎒 14 项百宝袋工具一览

| 分类 | 内置工具 | 实用场景 |
| --- | --- | --- |
| **盯盘与 AI 效率** | `今日行情` · `AI 额度` · `AI 会话` | 顶部盯盘 + K 线/分时/当日盈亏；本机只读监测 Codex / Claude / Kimi / Kiro / OpenCode / DeepSeek / GLM / MiniMax / OpenRouter 等用量，追踪 AI Coding 会话状态并一键切回原窗口 |
| **工位轻工具** | `日程` · `待办` · `专注` · `剪贴板` · `置物架` · `邮箱` | 月历与滚轮时间选择、临近会议提醒、番茄专注、分类剪贴板（自动避开密码管理器）、临时文件中转拖出、IMAP 只读提取邮箱验证码（60 秒自动防窥打码） |
| **音乐与外设** | `音乐` · `桌面歌词` · `无线设备` | 联动本机播放器与网易云音乐、收起态顶栏常驻歌词；实时监测蓝牙耳机 / 键鼠电量与低电量提醒 |
| **生活与养宠** | `天气` · `饮水` · `久坐` · `养宠` · `消息守护` | 双城 7 天天气与日出日落、喝水/久坐温和提醒、猫粮余量与驱虫换砂记录；微信/QQ/企微/飞书/钉钉仅监听任务栏闪烁提醒（绝不读聊天内容） |

---

## 🔒 隐私优先与网络边界

Pawkit 坚持 **本地优先、零遥测（Zero Telemetry）**，不收集任何使用统计、设备指纹或崩溃日志。

| 能力 | 默认状态 | 数据与网络说明 |
| --- | --- | --- |
| 桌宠舞台、饮水/久坐、待办、养宠、置物架、剪贴板、蓝牙电量、消息闪烁、诊断日志 | 本地运行 | **100% 本机处理，零网络请求** |
| 本机 AI 会话 & Claude / Codex 本地 Token 统计 | 本地只读 | 仅读取本机日志与缓存文件，不修改登录态 |
| 双城天气与城市定位 | 开启（可关） | 调用公开 HTTPS 天气与定位接口；可在设置中手动指定城市或关闭 |
| 在线歌词检索 | 开启（可关） | 本地缓存优先，可在「设置 → 歌词」中关闭联网检索 |
| 今日行情（Stock Watch） | 按需开关 | 仅在开启并配置自选时拉取公开行情接口，关闭即停刷 |
| 日程 ICS 订阅 | **默认关闭** | 仅在主动开启并填写订阅链接时发起请求 |
| 邮箱验证码（IMAP over TLS） | **默认关闭** | 授权码仅存于 Windows 凭据管理器（`Peeko.Mail`），不落明文配置 |
| AI 额度 API / 中转站查询 | **默认关闭** | 仅针对主动配置的账号请求，密钥存于 Windows 凭据管理器（`Peeko.AiQuota`） |
| 本机通知接口（Notice API） | **默认关闭** | 仅监听 `127.0.0.1` 回环地址并强制校验本地随机令牌 |

> **数据目录说明**：用户配置、记录、角色包、外部插件与主题包均保存在 `%APPDATA%\Peeko`（支持环境变量 `PEEKO_DATA_DIR` 覆盖，卸载程序不会删除你的个人数据）。

---

## 🛠️ 从源码构建与扩展

需要 **Rust 1.81+**（`x86_64-pc-windows-msvc`）与 **Windows 10/11 SDK**（提供 `rc.exe`）：

```powershell
# 运行全工作区单元测试与集成测试（670+ 用例）
cargo test --locked --workspace

# 编译 Release 可执行文件
cargo build --locked --release --bin pawkit --target x86_64-pc-windows-msvc

# 一键打包图形安装包（Setup.exe）+ 绿色便携包（.zip）+ SHA256SUMS.txt
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build\package.ps1
```

<details>
<summary><b>📂 仓库架构与插件扩展说明（点击展开）</b></summary>

- `src/`：宿主窗口、透明舞台、百宝袋面板、设置中心与 Windows 壳层/托盘服务
- `crates/`：`pawkit-core`（微内核 SDK）、`pawkit-pet`（桌宠动画引擎）、`pawkit-ext`（外部插件与主题运行时）
- `plugins/`：10 个内置独立领域插件 Crate（架构详见 [docs/plugin-architecture.md](docs/plugin-architecture.md)）
- `assets/petpacks/`：随包内置角色包（橘虎斑、暹罗猫、柴犬）
- `skills/pawkit-real-pet/`：真实宠物桌宠制作 AI Agent Skill（含动作/办公/贴边规范与 `check_petpack.py` 质检脚本）
- `scripts/`：打包校验、NSIS 安装包脚本与美术导出工具
- **双轨扩展**：支持在 `%APPDATA%\Peeko\plugins\` 放置外部进程 JSON IPC 插件、在 `%APPDATA%\Peeko\themes\` 放置 `.pawtheme.json` 主题包，或启用 `127.0.0.1` Notice API 让本地脚本/AI Agent 向小兜推送提醒。

</details>

---

## 👋 关于作者与开源协议

你好，我是 **ToddHu** —— 一名热衷用 AI 把脑洞做成真实好玩产品的独立造物者。  
**小兜 · Pawkit** 是我的 **AI 造物 `#01`** 作品，后续还会继续折腾更有意思的东西。如果你喜欢这只陪你敲键盘又帮你盯盘的小猫，欢迎点个 **⭐ Star** 支持，或在 [Issues](https://github.com/ToddHu621/pawkit/issues) 里许愿想要的新插件！

- **开源协议**：本项目代码采用 [MIT License](LICENSE) 开源（`Copyright (c) 2026 ToddHu621 and Pawkit Contributors`）。
- **第三方声明与许可**：详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
- **安全披露与贡献指南**：详见 [SECURITY.md](SECURITY.md) 与 [CONTRIBUTING.md](CONTRIBUTING.md)。
