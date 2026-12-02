---
name: 小兜 · Pawkit
colors:
  background: '#F6F1E7'
  surface: '#F6F1E7'
  surface-container-low: '#E9E1D4'
  surface-container-high: '#FFFFFF'
  on-surface: '#2A231E'
  on-surface-variant: '#594D43'
  outline-variant: '#DDD3C5'
  primary: '#B55826'
  on-primary: '#FCFDFF'
  primary-container: '#F9ECE2'
  success: '#1E754A'
  info: '#1D65C1'
  error: '#C4343A'
  unread: '#FF3B30'
---

# 小兜 · Pawkit 设计规范（Design System 3.0）

以原生 Rust / egui 实现为基准。百宝袋（Paw Panel）与桌面顶部灵动胶囊 / 贴顶刘海态（Capsule & Notch）采用原生悬浮液态玻璃质感、精雕矢量图标、纯黑与高对比双轨选中体系，以及非对称阻尼弹簧动效。

## 1. 视觉材质与同心圆几何

- **全天候液态玻璃（Liquid Glass & Frosted Acrylic）**：浅色、深空磨砂与液态玻璃皮肤接入 Windows 11 实时亚克力模糊登记、背景亮度自适应采样（`backdrop_luma_adapt`）、顶部二次缓动光学折光渐变、内缘棱镜亮边与外缘轮廓描边；无硬件模糊环境自动收实底色以保障文字锐利。
- **纯净无水印面板基底**：保持面板底图纯净通透，确保音量百分比、行情折线与底部控件区域清晰可读。
- **百宝袋徽章忠实随色**：百宝袋左上角水晶猫爪徽章始终读取用户当前的百宝袋软垫颜色（`settings.effective_paw_color()`），在鼠尾草绿、奶油白、暖杏色、雾霾蓝、豆沙粉及任意自定义色下均忠实同步。
- **同心圆曲率体系**：外层面板 `R = 18pt`（边距 `10.5 × 7.5pt`），内层 Bento 卡片 `R = 10~11pt`，主胶囊与展翼导航滑块采用全圆角 `H / 2`。
- **零原生悬浮提示**：百宝袋全页面禁用 `.on_hover_text(...)` 原生气泡框，关键信息一律通过清晰的视觉层级内联呈现。

## 2. 八套桌面主题与双轨选中体系（Dual-Track Selection）

| 枚举变体 | 中文名 | 适用场景与视觉定位 |
| --- | --- | --- |
| `ClassicBlack` | 极夜纯黑 | 纯黑无界基底，高对比锐利信息呈现（默认） |
| `WarmPorcelain` | 奶油暖白 | 温润奶白纸面，日间柔和护眼 |
| `MistMica` | 晴雪磨砂 | 浅色冰晶磨砂玻璃，清爽透亮 |
| `MochaNight` | 深空磨砂 | 深色冷调烟熏磨砂，夜间沉静护眼 |
| `FluidCloud` | 流光幻彩 | 随音乐专辑封面取色呈现动态柔和渐变 |
| `SakuraMist` | 初樱柔粉 | 柔雾樱粉色板，轻甜清雅 |
| `LiquidGlass` | 液态玻璃 | 清透悬浮玻璃质感配实时背景亮度适配 |
| `FollowDaylight` | 晨昏自动 | 随本地日出日落时段与系统深浅主题自动流转 |

- **外部主题包扩展**：支持通过 `%APPDATA%\Pawkit\themes\*.pawtheme.json` 定义纸墨单轴色板与语义覆盖色，自动执行 WCAG AA 对比度校准。
- **双轨选中与高对比主按钮**：
  1. **Track A（容器滑块选中）**：导航顶栏、双城切换、周期与筛选胶囊在凹槽 `segmented_well` 内升起实体悬浮胶囊 `selected_pill`（浅色纯白浮起，深色冷岩灰 / 暗晶石浮起配柔和描边）。
  2. **Track B（语义条目选中）**：激活列表项与筛选胶囊采用主题色浸染 `selection_fill`。
  3. **实心主操作按钮（`primary_action_colors`）**：深色模式下文字强调色保持清亮高可读（`#63A4FF` / `#B497FF`），实心主按钮映射为饱满高对比宝石底色（`#2563EB` / `#7C3AED`）配 `#FCFDFF` 纯白字形，全皮肤满足 WCAG AA `>= 4.5:1`。

## 3. 光学排版与精雕矢量图标体系

- **字体栈**：首选随包分发或系统安装的四字重 `HarmonyOS Sans SC`（Light 300 / Regular 400 / Medium 500 / Bold 700），自动回退至 `Segoe UI` 与 `Microsoft YaHei UI`；验证码、令牌与代码采用 `Cascadia Mono / Consolas`；所有文字排版原点严格吸附物理整像素网格（`paint_crisp_galley`）。
- **顶栏与设置图标体系（`~1.4px` 统一光学线宽 + 微双色调内衬）**：
  - **顶栏设置齿轮（`paint_header_gear_icon`）**：平滑 8 齿渐开线斜切闭合轮廓 + 清晰中心轴孔。
  - **设置分类图标**：覆盖桌宠、百宝袋、提醒与专注、常用工具、消息与设备、外观、通用与扩展 7 大主分类。
  - **百宝袋 14 页签图标（`paint_tab_vector_icon`）**：`Music`（音乐）、`Todo`（待办）、`Water`（饮水）、`Focus`（专注）、`Sedentary`（久坐）、`Weather`（天气）、`Calendar`（日程）、`Shelf`（收纳）、`Clipboard`（剪贴板）、`Mail`（邮箱）、`AiQuota`（额度）、`Care`（养宠）、`Wireless`（无线设备）、`Stock`（今日行情）。
