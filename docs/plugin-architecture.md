# 小兜 · Pawkit 插件与主题扩展架构指南

小兜 · Pawkit 采用 **微内核 + 双轨插件（Microkernel + Dual-Track Plugins）** 架构，将透明桌宠光流舞台、百宝袋面板和设置中心维持为高帧率低内存的宿主微内核，同时把办公助手、状态卡片与外观皮肤解耦为可独立演进的内置 Crate 与外部扩展包。

---

## 1. 总体分层架构

```mermaid
flowchart TB
    Host["宿主应用门面 (apps/desktop)<br/>外壳窗口 · 百宝袋/设置/舞台模块化 UI · assist 门面"]
    Core["微内核 SDK 与基础运行时 (crates/pawkit-core)<br/>PawkitPlugin · PluginRegistry · WidgetTree · PawThemePack · PetTypes · Lane"]
    Pet["桌宠独立动画/行为引擎 (crates/pawkit-pet)<br/>五枢纽姿态状态机 · JB6 关键帧图集 · 触碰微形变 · 舞台评估器"]
    Ext["外部扩展运行时 (crates/pawkit-ext)<br/>插件扫描 · JSON IPC 沙箱执行 · 主题包扫描与色板映射"]
    Builtin["轨道一：10 个内置独立插件 Crate (plugins/*)<br/>ai-quota · ai-sessions · bluetooth · calendar · lyrics · mail-otp · messenger · safe-clipboard · stock-watch · weather"]
    External["轨道二：外部进程插件<br/>%APPDATA%\Pawkit\plugins\<id>\"]
    Themes["外部主题包<br/>%APPDATA%\Pawkit\themes\*.pawtheme.json"]

    Host --> Core
    Host --> Pet
    Host --> Ext
    Host --> Builtin
    Pet --> Core
    Builtin --> Core
    Ext --> Core
    Ext -. "stdin/stdout 单行 JSON" .-> External
    Ext -. "清单校验与解析" .-> Themes
```

### 各层职责边界（14-Crate 工作区）

| 层级 | 路径 | 核心职责 |
| --- | --- | --- |
| **微内核 SDK** | `crates/pawkit-core` | 定义 `PawkitPlugin` Trait、`PluginRegistry` 生命周期调度器、声明式 `WidgetTree` / `WidgetNode` / `CapsuleSummary`、`PawThemePack` 清单校验、桌宠共享基础类型 `pet_types`、进程级并发通道 `Lane`（如 `PLUGIN_SCAN`、`PLUGIN_IPC`、`THEME_SCAN`）、原子落盘 `fs_util`、系统代理回退 `net` 与媒体 DTO `media` |
| **桌宠独立引擎** | `crates/pawkit-pet` | 纯 Rust 桌宠行为状态机 `behavior`、窗沿攀爬/趴窗 `window_perch`、百宝袋追玩 `bag_chase`、画格图集解码 `jb6_book`、特征点 `landmarks`、办公道具 `office`、抚摸互动 `petting` 与触碰形变 `touch_deform`，与宿主窗口/UI 零耦合 |
| **外部扩展运行时** | `crates/pawkit-ext` | 扫描 `%APPDATA%\Pawkit\plugins\` 与 `%APPDATA%\Pawkit\themes\`；通过 `PawkitPlugin` 适配器托管外部可执行程序，执行 Win32 Job Object 隔离、超时熔断与单行 JSON 协议编解码；校验并加载 `.pawtheme.json` 主题包 |
| **内置独立插件（10 个 Crate）** | `plugins/*` | 10 个独立领域 Rust Crate，仅依赖 `pawkit-core` 与各自必需协议库，零 UI 耦合、可独立运行单元测试 |
| **宿主门面** | `apps/desktop/src/`（含 `assist/`） | 装配桌宠引擎、23 项内置插件（17 项核心能力 + 6 款百宝袋独立小工具插件）与外部扩展，把 `PluginRegistrySnapshot` 零锁渲染到模块化百宝袋面板与桌面胶囊，并消费 `NoticeRequest` 与 `PetSignal` 驱动桌宠反馈 |

### 角色包与办公渲染

- `pawkit-core::PetProfile` 提供宿主与角色包共用的宠物档案。
- `pawkit-pet::petpack` 管理清单、校验、发现及动作素材加载，宿主 `apps/desktop/src/app/petpacks.rs` 负责设置入口、目录选择和后台调度。
- 办公渲染集中在 `apps/desktop/src/ui/office/`，分享卡片渲染位于 `apps/desktop/src/ui/share_card.rs`。
- 仓库中的 `resources/petpacks/` 随发行脚本部署到程序同级的 `petpacks/`。用户导入的角色使用原有用户资料目录。

### 10 个内置独立插件 Crate 清单

| Crate 目录 | 领域能力 | 典型分类（`PluginCategory`） |
| --- | --- | --- |
| `plugins/ai-quota` | AI 算力额度、账号与余额监控（内置独立 `assets/ai-icons/`） | `info` / `efficiency` |
| `plugins/ai-sessions` | 本机 AI Coding 代理会话状态（运行中 / 待审批 / 已完成）实时监控与一键跳转 | `efficiency` |
| `plugins/bluetooth` | 蓝牙耳机与无线外设电量守望 | `system_guard` |
| `plugins/calendar` | 日历日程同步与会前提醒 | `efficiency` |
| `plugins/lyrics` | 桌面歌词检索、本地缓存与时间轴同步 | `info` |
| `plugins/mail-otp` | IMAP over TLS 邮箱验证码只读提取与防窥打码 | `efficiency` |
| `plugins/messenger` | 微信/企微/飞书/钉钉/QQ 任务栏闪烁零侵入轻提醒 | `system_guard` |
| `plugins/safe-clipboard` | 防隐私敏感剪贴板历史与密码管理器过滤 | `system_guard` |
| `plugins/stock-watch` | A 股（沪/深）与三大指数自选行情、持仓盈亏及分时/K 线面板（默认关闭按需启用；港股/美股为后续规划市场） | `info` |
| `plugins/weather` | 双城实时天气、日出日落天象与空气质量监测 | `info` |

> 用户数据根目录默认位于 `%APPDATA%\Pawkit`（老版本 `%APPDATA%\Peeko` 升级时自动无感迁移），可通过环境变量 `PAWKIT_DATA_DIR`（向下兼容 `PEEKO_DATA_DIR` / `JINBAO_DATA_DIR`）覆盖。

---

## 2. 轨道一：编写内置 Rust 插件 Crate

内置插件适合需要高性能常驻轮询、直接调用 Win32/WinRT API 或复用到宿主核心数据流的场景。

### 2.1 创建 Crate 并依赖 `pawkit-core`

在 `plugins/<your-plugin>/Cargo.toml` 中引入 `pawkit-core`：

```toml
[package]
name = "pawkit-plugin-demo"
version = "0.1.0"
edition = "2021"

[dependencies]
pawkit-core = { path = "../../crates/pawkit-core" }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

### 2.2 实现 `PawkitPlugin` Trait

`pawkit_core::PawkitPlugin` 的生命周期方法均在调度线程调用，要求实现 `Send` 且**不得长时间阻塞**（慢速 I/O 应交由 `pawkit_core::runtime::Lane` 后台派发）：

```rust
use pawkit_core::{
    CapsuleSummary, NoticeRequest, PawkitPlugin, PetSignal, PluginCategory, PluginMeta,
    PluginOrigin, PluginRunState, PluginTickOutput, WidgetNode, WidgetTone, WidgetTree,
};

pub struct DemoPlugin {
    clicks: u32,
}

impl PawkitPlugin for DemoPlugin {
    fn meta(&self) -> PluginMeta {
        PluginMeta {
            id: "demo-counter".into(),
            name: "工位计数器".into(),
            version: "0.1.0".into(),
            description: "内置 Rust 插件最小示例".into(),
            author: "Pawkit".into(),
            category: PluginCategory::Efficiency,
            origin: PluginOrigin::Builtin,
            default_enabled: true,
            has_panel: true,
            has_capsule: true,
            has_settings: false,
            keywords: vec!["计数".into(), "demo".into()],
        }
    }

    fn on_load(&mut self, config: &serde_json::Value) {
        if let Some(init) = config.get("initial").and_then(|v| v.as_u64()) {
            self.clicks = init as u32;
        }
    }

    fn on_unload(&mut self) {
        // 清理句柄或停止后台任务
    }

    fn on_tick(&mut self, _now_unix: i64) -> PluginTickOutput {
        PluginTickOutput {
            status_text: Some(format!("已记录 {} 次", self.clicks)),
            capsule: self.current_capsule(),
            panel: self.current_panel(),
            ..Default::default()
        }
    }

    fn handle_action(&mut self, action_id: &str, _payload: Option<&str>) -> PluginTickOutput {
        if action_id == "inc" {
            self.clicks += 1;
            return PluginTickOutput {
                notices: vec![NoticeRequest {
                    plugin_id: "demo-counter".into(),
                    dedup_key: format!("demo-inc-{}", self.clicks),
                    title: "工位计数器".into(),
                    body: format!("累计打卡 {} 次", self.clicks),
                    urgent: false,
                    action_label: None,
                    action_id: None,
                    action_payload: None,
                    duration_secs: 6,
                }],
                pet_signals: vec![PetSignal::Celebrate],
                capsule: self.current_capsule(),
                panel: self.current_panel(),
                status_text: Some(format!("已记录 {} 次", self.clicks)),
            };
        }
        PluginTickOutput::default()
    }

    fn current_status(&self) -> (PluginRunState, String) {
        (PluginRunState::Active, format!("已记录 {} 次", self.clicks))
    }

    fn current_capsule(&self) -> Option<CapsuleSummary> {
        Some(CapsuleSummary {
            text: format!("计数 {}", self.clicks),
            tone: WidgetTone::Sage,
        })
    }

    fn current_panel(&self) -> Option<WidgetTree> {
        Some(WidgetTree {
            title: "工位计数器".into(),
            subtitle: Some("内置插件示例".into()),
            nodes: vec![
                WidgetNode::KeyValue {
                    label: "当前次数".into(),
                    value: self.clicks.to_string(),
                    tone: WidgetTone::Accent,
                },
                WidgetNode::Button {
                    label: "打卡 +1".into(),
                    action_id: "inc".into(),
                    payload: None,
                    tone: WidgetTone::Accent,
                },
            ],
        })
    }
}
```

### 2.3 注册与调度

宿主通过 `PluginRegistry` 确定性管理所有插件：
- `register` / `register_or_replace`：注册或原位热替换插件，自动衔接 `on_unload` 与 `on_load`。
- `sync_disabled_set` / `set_enabled`：启停切换并自动清理停用插件缓存。
- `sync_configs`：仅在配置实际变更时重新触发已启用插件的 `on_load`。
- `tick_all(now_unix)` / `dispatch_action(plugin_id, action_id, payload)`：推进逻辑并收集 `PluginTickOutput`。
- `snapshot()` / `search(query)`：生成零锁渲染快照与多关键词检索结果。

---

## 3. 轨道二：创建与安装外部插件

外部插件无需编译宿主，也不限制实现语言（PowerShell、Python、Node.js、Go、Rust 编译产物均可）。宿主机通过短生命周期子进程与**单行 UTF-8 JSON stdin/stdout 协议**与其通信。

### 3.1 目录布局与安装位置

将插件目录放置到：

```text
%APPDATA%\Pawkit\plugins\<plugin-id>\
├── plugin.json    # 必需：插件清单
└── run.ps1        # 入口脚本或可执行文件（由 plugin.json 的 entry/args 指定）
```

> 官方完整示例见 [samples/plugins/hello-status/](../samples/plugins/hello-status/)。

### 3.2 `plugin.json` 清单规范

```json
{
  "schema_version": 1,
  "id": "hello-status",
  "name": "工位状态示例",
  "version": "0.1.0",
  "description": "演示外部插件通过 JSON 协议输出声明式百宝袋卡片、顶部摘要与交互按钮",
  "author": "Pawkit",
  "category": "external",
  "entry": "powershell.exe",
  "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "run.ps1"],
  "poll_secs": 30,
  "timeout_ms": 4000,
  "has_panel": true,
  "has_capsule": true,
  "keywords": ["示例", "状态", "工位", "外部插件"],
  "permissions": ["notify"]
}
```

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `schema_version` | `u32` | 清单版本，当前固定为 `1` |
| `id` | `string` | 唯一标识 slug（小写字母/数字/`-`/`_`，建议与文件夹名一致） |
| `name` | `string` | 展示名称 |
| `version` | `string` | 语义化版本号 |
| `description` | `string` | 简短功能描述 |
| `author` | `string` | 作者或组织名 |
| `category` | `string` | 分类：`health` / `efficiency` / `info` / `pet_care` / `system_guard` / `external` |
| `entry` | `string` | 启动可执行文件名或相对插件目录的路径（如 `powershell.exe`、`python.exe`、`plugin.exe`） |
| `args` | `string[]` | 传给 `entry` 的参数列表（工作目录为当前插件文件夹） |
| `poll_secs` | `u64` | 定时轮询间隔（秒） |
| `timeout_ms` | `u64` | 单次子进程执行超时上限（毫秒），超时将中止并记录状态 |
| `has_panel` | `bool` | 是否在百宝袋渲染声明式面板 |
| `has_capsule` | `bool` | 是否输出顶部摘要胶囊 |
| `keywords` | `string[]` | 插件管理页搜索关键词 |
| `permissions` | `string[]` | 声明所需能力（如 `"notify"`） |

### 3.3 stdin / stdout JSON 行协议

每次触发定时轮询或用户点击声明式按钮时，宿主机都会在 `PLUGIN_IPC` 并发通道中启动子进程，向 **stdin 写入一行 UTF-8 JSON 并关闭 stdin**，随后从 **stdout 读取一行无 BOM 的 UTF-8 JSON**。

#### 请求报文（Host → Plugin stdin）

1. **定时轮询（`tick`）**：
   ```json
   {"op":"tick","plugin_id":"hello-status","config":{},"now_unix":1795600000}
   ```
2. **面板/通知按钮动作（`action`）**：
   ```json
   {"op":"action","plugin_id":"hello-status","action_id":"ping","payload":"ping","config":{},"now_unix":1795600000}
   ```

#### 响应报文（Plugin stdout → Host）

响应结构直接映射 `pawkit_core::PluginTickOutput`（所有顶层字段均可省略，缺省为空/无更新）：

```json
{
  "status_text": "已同步 19:11 · 开机 22.9 小时",
  "capsule": {
    "text": "19:11 · 22.9h",
    "tone": "sage"
  },
  "panel": {
    "title": "工位状态示例",
    "subtitle": "WORKSTATION · 19:11",
    "nodes": [
      { "kind": "banner", "text": "工位状态在线", "tone": "sage" },
      { "kind": "key_value", "label": "开机时长", "value": "22.9 小时", "tone": "sapphire" },
      { "kind": "progress_bar", "label": "今日时间进度", "fraction": 0.799, "detail": "19:11 · 80%", "tone": "accent" },
      { "kind": "button", "label": "向小兜打个招呼", "action_id": "ping", "payload": "ping", "tone": "accent" }
    ]
  },
  "notices": [
    {
      "plugin_id": "hello-status",
      "dedup_key": "hello-status-ping-1795600000",
      "title": "工位状态示例",
      "body": "收到来自工位的招呼",
      "urgent": false,
      "duration_secs": 6
    }
  ],
  "pet_signals": ["celebrate"]
}
```

#### `NoticeRequest` 与 `PetSignal` 说明

- `NoticeRequest` 字段：`plugin_id`、`dedup_key`、`title`、`body`（必需）；`urgent`（默认 `false`）、`action_label`、`action_id`、`action_payload`（均可选）、`duration_secs`（默认 `8`）。
- `PetSignal` 允许值（`snake_case`）：
  - `"alert_peek"`：轻探头提醒
  - `"celebrate"`：开心庆祝动作
  - `"stretch"`：伸懒腰舒展提示
  - `"warm_greet"`：温暖问候回应

### 3.4 声明式 `WidgetNode` 全量类型参考

`panel` 对应 `WidgetTree { title, subtitle?, nodes }`，每个节点均通过 `"kind"` 字段（`snake_case`）区分类型；所有 `tone` 字段默认 `"neutral"`，可选值为：`"neutral"` | `"accent"` | `"sage"` | `"sapphire"` | `"coral"` | `"muted"`。

| `kind` | 必需字段 | 可选字段（含默认值） | 展示效果 |
| --- | --- | --- | --- |
| `header` | `text: string` | `subtitle?: string` | 区块标题与副标题 |
| `banner` | `text: string` | `tone?: WidgetTone` | 带语义底色的状态横幅 |
| `key_value` | `label: string`, `value: string` | `tone?: WidgetTone` | 左右对齐的键值指标行 |
| `progress_bar` | `label: string`, `fraction: f32` (`0.0..=1.0`) | `detail?: string`, `tone?: WidgetTone` | 带标题与详情的线性进度条 |
| `metric_ring` | `label: string`, `value: string`, `fraction: f32` | `detail?: string`, `tone?: WidgetTone` | 环形进度指标卡 |
| `list_item` | `title: string` | `subtitle?: string`, `badge?: string`, `action_id?: string`, `action_label?: string`, `tone?: WidgetTone` | 列表条目，可选徽章与行内操作按钮 |
| `button` | `label: string`, `action_id: string` | `payload?: string`, `tone?: WidgetTone` | 触发 `op: "action"` 的交互按钮 |
| `spacer` | — | `height?: f32`（默认 `8.0`） | 垂直留白间距 |

### 3.5 Windows 编码与调试建议

- 始终输出**单行、无 UTF-8 BOM** 的紧凑 JSON，不要将日志打印到 stdout（诊断信息应写入 stderr）。
- 若使用 Windows PowerShell 5.1 编写含中文的 `.ps1` 脚本：脚本源码文件保存为 UTF-8 with BOM，stdout 使用 `New-Object System.Text.UTF8Encoding($false)`，stdin 使用 `StreamReader(..., UTF8, $true)` 读取并过滤 `U+FEFF`。
- 安装前可直接用管道自测：
  ```powershell
  echo '{"op":"tick","plugin_id":"hello-status","config":{},"now_unix":1795600000}' | powershell -NoProfile -ExecutionPolicy Bypass -File .\run.ps1
  ```

---

## 4. 外部主题包（`.pawtheme.json`）规范

Pawkit 支持通过纯声明式 JSON 文件扩展百宝袋与桌面胶囊的视觉皮肤，无需编写 Rust 代码。

### 4.1 安装位置与命名

将主题包文件放到：

```text
%APPDATA%\Pawkit\themes\<id>.pawtheme.json
```

> 官方暗色暖琥珀主题示例见 [samples/themes/midnight-amber.pawtheme.json](../samples/themes/midnight-amber.pawtheme.json)。

### 4.2 清单结构与校验规则（`PawThemePack`）

```json
{
  "schema_version": 1,
  "id": "midnight-amber",
  "name": "午夜琥珀",
  "author": "Pawkit",
  "version": "1.0.0",
  "description": "深邃暖曜石底色配柔和暖琥珀强调色，兼顾夜间护眼与高对比度阅读体验",
  "mode": "dark",
  "paper": "#161412",
  "ink": "#F7F2EA",
  "accent": "#E59843",
  "primary_button_fill": "#E59843",
  "glass_alpha": 244,
  "uses_backdrop_blur": false,
  "is_borderless_black": false,
  "overrides": {
    "sage": "#58C28B",
    "sapphire": "#6CB4FF"
  }
}
```

| 字段 | 类型 | 必需 | 默认值 | 说明与校验规则 |
| --- | --- | --- | --- | --- |
| `schema_version` | `u32` | 否 | `1` | 清单版本 |
| `id` | `string` | 是 | — | 唯一 slug：长度 `1..=64`，首字符为小写 ASCII 字母或数字，其余仅允许 `[a-z0-9_-]` |
| `name` | `string` | 是 | — | 主题展示名称（不可为空白） |
| `author` | `string` | 否 | `""` | 作者名称 |
| `version` | `string` | 否 | `""` | 主题版本 |
| `description` | `string` | 否 | `""` | 主题简介 |
| `mode` | `"dark" \| "light"` | 是 | — | 明暗基准模式，决定纸墨阶梯与默认对比度策略 |
| `paper` | `string` | 是 | — | 纸面基底色（支持 `#RGB`、`#RRGGBB`、`#RRGGBBAA`） |
| `ink` | `string` | 是 | — | 墨色主文字色（合法十六进制色值） |
| `accent` | `string` | 是 | — | 主题核心强调色（合法十六进制色值） |
| `primary_button_fill` | `string \| null` | 否 | `null` | 实心主操作按钮底色；缺省时由 `accent` 自动推导 |
| `glass_alpha` | `u8` | 否 | `228` | 面板玻璃基底不透明度（`0..=255`） |
| `uses_backdrop_blur` | `bool` | 否 | `false` | 是否启用 Windows 亚克力背景模糊 |
| `is_borderless_black` | `bool` | 否 | `false` | 是否采用无外框纯黑外观风格 |
| `overrides` | `map<string, string>` | 否 | `{}` | 可选语义色微调字典（如 `sage`、`sapphire`、`coral` 等），键名非空且值必须为合法十六进制色值 |

### 4.3 纸墨单轴派生机制

Pawkit 皮肤引擎以 `paper`（基底纸面）与 `ink`（主字墨色）为两端自动生成容器层次、凹槽轨道、选中胶囊、细描边与次级文字色阶，并对前景色执行 WCAG AA 对比度保底计算。因此创作者只需精心选定 `paper`、`ink`、`accent` 三个核心色值，即可获得整体协调且高可读的完整界面，再按需通过 `overrides` 精调特定语义强调色即可。
