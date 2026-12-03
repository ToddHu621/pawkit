//! 零隐私、零卡死通讯软件提醒与后台安全唤起引擎：
//! - 严苛校验发布者签名（腾讯 / 飞书字节 / 阿里钉钉）与主窗口类名样式，剔除 `WeChatAppEx.exe` 及阴影辅助窗；
//! - 绝不在 UI 主线程同步调用 `ShowWindow`，绝不对隐藏的微信 Qt/3.x 窗口或 QQ 辅助窗调用 `SW_SHOW`（彻底根治微信白屏卡死）；
//! - 唤起任务统一投递至单槽位有界后台通道 `MESSENGER_OPEN`：可见/最小化主窗走 `ShowWindowAsync(SW_RESTORE)`，
//!   缩入系统托盘的微信通过 `CUIAutomation8` 无障碍接口按压对应账号托盘图标（支持多开账号归属与自动隐藏/折叠区任务栏）；
//! - 按账号维护未读队列，用户手动切去对应聊天窗口（如 Alt+Tab）时自动消退提醒并重置闪烁合并器。

mod hotkey;
mod model;
#[cfg(windows)]
mod qq_toasts;
mod service;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win;

// 供 `qq_toasts.rs` 通过 `super::{trace_event, win_impl, MessengerClient}` 访问内部实现。
#[cfg(windows)]
use model::trace_event;
#[cfg(windows)]
use win as win_impl;

pub use hotkey::{parse_wechat_hotkey, WeChatHotkey};
pub use model::{
    normalized_path, plugin_meta, publisher_allowed_for, MessengerClient, MessengerTickOutcome,
    OpenError, TrackedTarget, UnreadItem,
};
pub use service::MessengerFlashService;
