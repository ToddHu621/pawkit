# 本地依赖补丁

这里的五个依赖通过根目录 Cargo.toml 的 [patch.crates-io] 使用。下表以 crates.io 发布的同版本源码为基准。升级前先比较对应文件，并按实际功能保留或移除补丁。

| 依赖 | 核对过的上游版本 | 本地改动 |
| --- | --- | --- |
| egui | 0.31.1 | src/context.rs 记录每个视口的输入法状态和本帧按键归属，保护拼音候选确认，并按像素密度缓存字体图集。src/ui.rs 增加保持禁用预览颜色的接口。对容易误判类型的浮点字面量补 _f32。 |
| eframe | 0.31.1 | src/lib.rs 和两个渲染后端支持主视口独立缩放并转换指针及 IME 坐标。Glow / WGPU 限制字体图集上限。Glow 复用当前视口的 WGL 上下文并处理 Windows 透明格式。src/native/winit_integration.rs 申请焦点时避开模拟 Alt 键。 |
| ureq | 2.12.1 | src/unit.rs 区分明文 HTTP 代理与 HTTPS CONNECT 隧道中的请求路径，避免将绝对地址传给隧道内的服务器。 |
| imap | 2.4.1 | src/client.rs 在请求失败或响应标签错位后隔离失步连接，避免 panic。src/extensions/idle.rs 只在服务端已接受 IDLE 时发送 DONE。SASL Base64 已与项目统一到 0.22。 |
| imap-proto | 0.10.2 | 接受 QQ 邮箱空邮件的 NIL 编码及腾讯企业邮箱响应结束前的空格，同时移除本地解析宏中多余的分号。 |

IMAP 解析器仍依赖旧版 nom 宏，当前 Rust 会报告宏尾部分号的未来兼容告警。升级时应以真实邮箱响应及既有解析用例核对，避免为压掉告警替换解析逻辑。图形、SVG 和 Windows API 的跨版本依赖由上游包约束，保留 Cargo.lock 中的已验证组合。
