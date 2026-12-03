//! 通讯软件守护核心数据模型、发布者白名单与事件追踪辅助。

#[cfg(windows)]
use pawkit_core::fs_util::config_dir;
#[cfg(windows)]
use pawkit_core::runtime::append_log;
#[cfg(windows)]
use std::time::{Duration, Instant};

pub fn plugin_meta() -> pawkit_core::PluginMeta {
    pawkit_core::PluginMeta {
        id: "messenger".into(),
        name: "聊天消息守护".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        description: "微信、企业微信、飞书、钉钉与 QQ 未读消息闪烁感知与快捷唤起".into(),
        author: "Pawkit".into(),
        category: pawkit_core::PluginCategory::SystemGuard,
        origin: pawkit_core::PluginOrigin::Builtin,
        default_enabled: true,
        has_panel: false,
        has_capsule: false,
        has_settings: true,
        keywords: vec![
            "messenger".into(),
            "wechat".into(),
            "chat".into(),
            "微信".into(),
            "消息".into(),
            "聊天".into(),
        ],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessengerClient {
    WeChat,
    WeCom,
    Feishu,
    DingTalk,
    Qq,
}

impl MessengerClient {
    pub const ALL: [Self; 5] = [
        Self::WeChat,
        Self::WeCom,
        Self::Feishu,
        Self::DingTalk,
        Self::Qq,
    ];

    pub const OFFICE: [Self; 3] = [Self::WeCom, Self::Feishu, Self::DingTalk];

    pub fn id(self) -> &'static str {
        match self {
            Self::WeChat => "wechat",
            Self::WeCom => "wecom",
            Self::Feishu => "feishu",
            Self::DingTalk => "dingtalk",
            Self::Qq => "qq",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::WeChat => "微信",
            Self::WeCom => "企业微信",
            Self::Feishu => "飞书",
            Self::DingTalk => "钉钉",
            Self::Qq => "QQ",
        }
    }

    pub fn process_names(self) -> &'static [&'static str] {
        match self {
            // 严禁包含 WeChatAppEx.exe（小程序/内置浏览器渲染子进程），否则唤起会命中内部无边框容器导致卡死
            Self::WeChat => &["Weixin.exe", "WeChat.exe"],
            Self::WeCom => &["WXWork.exe"],
            Self::Feishu => &["Feishu.exe", "Lark.exe"],
            Self::DingTalk => &["DingTalk.exe"],
            Self::Qq => &["QQ.exe"],
        }
    }

    pub fn publishers(self) -> &'static [&'static str] {
        match self {
            Self::WeChat | Self::WeCom | Self::Qq => &["tencent"],
            Self::Feishu => &["beijing feishu technology", "bytedance", "lark"],
            Self::DingTalk => &["alibaba", "dingtalk"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UnreadItem {
    pub client: MessengerClient,
    pub pid: u32,
    pub window: isize,
}

impl UnreadItem {
    pub const fn unidentified(client: MessengerClient) -> Self {
        Self {
            client,
            pid: 0,
            window: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackedTarget {
    pub unread: UnreadItem,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    Busy,
    Exited,
    Unidentified,
    Unavailable,
    Failed(String),
}

impl OpenError {
    pub fn user_message(&self, client: MessengerClient) -> String {
        match self {
            Self::Busy => "正在打开消息窗口，请稍候~".into(),
            Self::Exited => format!("{}账号已退出", client.name()),
            Self::Unidentified => format!("多窗口并存，请从任务栏打开{}", client.name()),
            Self::Unavailable => format!("请从任务栏或托盘打开{}", client.name()),
            Self::Failed(msg) => msg.clone(),
        }
    }
}

/// 合并同一窗口 5 秒内的重复任务栏闪烁脉冲；确认查看后立即清除以便收起后新消息立刻响应。
#[cfg(windows)]
#[derive(Default)]
pub(crate) struct Burst {
    pub(crate) last: Option<Instant>,
    pub(crate) window: isize,
}

#[cfg(windows)]
impl Burst {
    pub(crate) fn attention(&mut self, now: Instant, window: isize) -> bool {
        let changed = self.window != window;
        self.window = window;
        self.last
            .replace(now)
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(5))
            || changed
    }
}

pub fn normalized_path(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .to_lowercase()
}

pub fn publisher_allowed_for(
    client: MessengerClient,
    file_name: &str,
    company: &str,
) -> bool {
    let company_lower = company.to_lowercase();
    client
        .process_names()
        .iter()
        .any(|n| n.eq_ignore_ascii_case(file_name))
        && client
            .publishers()
            .iter()
            .any(|pub_kw| company_lower.contains(pub_kw))
}

#[cfg(windows)]
pub(crate) fn trace_event(line: impl AsRef<str>) {
    append_log(
        &config_dir().join("diagnostics"),
        "messenger-events",
        line.as_ref(),
    );
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) fn trace_event(_line: impl AsRef<str>) {}

#[derive(Default, Debug)]
pub struct MessengerTickOutcome {
    pub newest_alert: Option<UnreadItem>,
    pub cleared_any: bool,
    pub open_error: Option<String>,
}
