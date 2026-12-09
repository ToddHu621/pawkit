//! 百宝袋待处理事件摘要、提醒生命周期同步与提醒页/收起态提醒浮卡渲染。

use super::*;
use crate::ui::i18n::{l, l_loc, AppLocale};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PawBagAction {
    OpenMessenger(Option<UnreadItem>),
    OpenTab(PawTab),
    DrinkWater,
    DoStretch,
    CopyOtp(String),
    OpenLocalPath(String),
    MarkCareDone(String),
    CompleteTodo(String),
    PluginAction {
        plugin_id: String,
        action_id: String,
        payload: Option<String>,
    },
    OpenAiSession {
        provider: String,
        thread_id: String,
    },
    ContextAction(crate::shell::context_actions::ContextAction),
    DismissOnly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PawBagPendingItem {
    pub key: String,
    pub icon: PawBagIcon,
    pub title: String,
    pub summary: String,
    pub action_label: String,
    pub action: PawBagAction,
    pub reminder_id: Option<String>,
    pub can_snooze_bubble: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PawBagSummary {
    pub icon: PawBagIcon,
    pub has_more_dot: bool,
    pub hover_tooltip: String,
    pub items: Vec<PawBagPendingItem>,
}

pub(super) fn is_quick_health_notice(item: &PawBagPendingItem) -> bool {
    matches!(item.action, PawBagAction::DrinkWater | PawBagAction::DoStretch)
}

pub(super) fn bag_item_matches_key(item: &PawBagPendingItem, key: &str) -> bool {
    item.key == key || item.reminder_id.as_deref() == Some(key)
}

impl PawBagSummary {
    pub fn entry_shows_dot(&self) -> bool {
        self.has_more_dot || !self.items.is_empty()
    }
}

fn messenger_short_title(client: MessengerClient, loc: AppLocale) -> &'static str {
    match client {
        MessengerClient::WeChat => l_loc(loc, "微信新消息", "WeChat message"),
        MessengerClient::Qq => l_loc(loc, "QQ 新消息", "QQ message"),
        MessengerClient::WeCom => l_loc(loc, "企业微信消息", "WeCom message"),
        MessengerClient::Feishu => l_loc(loc, "飞书新消息", "Feishu message"),
        MessengerClient::DingTalk => l_loc(loc, "钉钉新消息", "DingTalk message"),
    }
}

fn messenger_client_name(client: MessengerClient, loc: AppLocale) -> &'static str {
    if !loc.is_english() {
        return client.name();
    }
    match client {
        MessengerClient::WeChat => "WeChat",
        MessengerClient::Qq => "QQ",
        MessengerClient::WeCom => "WeCom",
        MessengerClient::Feishu => "Feishu",
        MessengerClient::DingTalk => "DingTalk",
    }
}

impl PawBagPendingItem {
    pub(super) fn system_status_duration(&self) -> Option<f32> {
        if let PawBagAction::ContextAction(ref act) = self.action {
            return Some(match act {
                crate::shell::context_actions::ContextAction::CopyText(_) => 9.0,
                _ => 7.5,
            });
        }
        if self.key.starts_with("ctx:") {
            return Some(3.2);
        }
        match self.icon {
            PawBagIcon::ImeSwitch => Some(1.8),
            PawBagIcon::Microphone | PawBagIcon::Camera => Some(2.8),
            PawBagIcon::Volume | PawBagIcon::CapsLock => Some(3.4),
            PawBagIcon::Network
            | PawBagIcon::Power
            | PawBagIcon::Usb
            | PawBagIcon::Display => Some(4.5),
            PawBagIcon::Bluetooth => Some(5.0),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn reminder_group(&self) -> crate::config::ReminderGroup {
        use crate::config::ReminderGroup;
        if self.is_messenger() {
            return ReminderGroup::Messages;
        }
        match self.icon {
            PawBagIcon::Water | PawBagIcon::Sedentary => ReminderGroup::Health,
            PawBagIcon::Calendar | PawBagIcon::TencentMeeting | PawBagIcon::Todo => {
                ReminderGroup::Calendar
            }
            _ => ReminderGroup::Other,
        }
    }

    pub fn is_messenger(&self) -> bool {
        matches!(
            self.icon,
            PawBagIcon::Message
                | PawBagIcon::WeChat
                | PawBagIcon::Qq
                | PawBagIcon::WeCom
                | PawBagIcon::Feishu
                | PawBagIcon::DingTalk
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactHudTone {
    Positive,
    Accent,
    Warning,
    Alert,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompactHudVisual {
    /// 音量调节 / 静音：左侧扬声器图标 + 中部圆角进度轨 + 右侧百分比或「静音」。
    Volume {
        muted: bool,
        percent: Option<u8>,
        low_warning: bool,
    },
    /// 蓝牙连接/断开：左侧蓝/灰圆标 + 中部设备名（可选副状态）+ 右侧电池图形读数或状态药丸。
    Bluetooth {
        connected: bool,
        device_name: String,
        battery: Option<u8>,
    },
    /// 电源 / 电量提醒：左侧电池或闪电图标 + 中部标签与可选迷你进度条 + 右侧百分比读数。
    Power {
        label: String,
        percent: Option<u8>,
        charging: bool,
        low: bool,
    },
    /// 单行状态分栏 HUD（大小写/数字锁定、输入法、网络、隐私设备、外接显示器、外部存储移除、音频切换等）。
    StatusPill {
        icon: PawBagIcon,
        title: String,
        pill: String,
        tone: CompactHudTone,
    },
}

fn parse_percent_in_str(text: &str) -> Option<u8> {
    for (pct_idx, _) in text.match_indices('%') {
        let before = text[..pct_idx].trim_end();
        let digits_start = before
            .bytes()
            .rposition(|b| !b.is_ascii_digit())
            .map_or(0, |i| i + 1);
        let digits = &before[digits_start..];
        if !digits.is_empty() {
            if let Ok(val) = digits.parse::<u16>() {
                return Some(val.min(100) as u8);
            }
        }
    }
    None
}

fn parse_first_uint(text: &str) -> Option<u32> {
    let mut acc: Option<u32> = None;
    for ch in text.chars() {
        if let Some(d) = ch.to_digit(10) {
            acc = Some(acc.unwrap_or(0).saturating_mul(10).saturating_add(d));
        } else if acc.is_some() {
            break;
        }
    }
    acc
}

impl CompactHudVisual {
    pub fn from_notice(notice: &PawBagPendingItem) -> Option<Self> {
        Self::from_notice_for(notice, AppLocale::ZhCn)
    }

    #[allow(dead_code)]
    pub fn from_notice_for(notice: &PawBagPendingItem, loc: AppLocale) -> Option<Self> {
        let eligible_icon = notice.system_status_duration().is_some()
            || notice.icon == PawBagIcon::Battery;
        if !eligible_icon
            || notice.action != PawBagAction::DismissOnly
            || notice.reminder_id.is_some()
            || notice.can_snooze_bubble
        {
            return None;
        }
        let title = notice.title.trim();
        let summary = notice.summary.trim();
        match notice.icon {
            PawBagIcon::Volume => {
                let muted = title.contains("静音") || title.contains("Muted");
                let percent =
                    parse_percent_in_str(summary).or_else(|| parse_percent_in_str(title));
                if muted || percent.is_some() {
                    let low_warning = title.contains("偏低")
                        || (!muted && percent.is_some_and(|p| p <= 10));
                    Some(Self::Volume {
                        muted,
                        percent,
                        low_warning,
                    })
                } else {
                    let label = if !summary.is_empty() && summary != title {
                        summary.to_owned()
                    } else {
                        l_loc(loc, "音频输出", "Audio Out").to_owned()
                    };
                    Some(Self::StatusPill {
                        icon: PawBagIcon::Volume,
                        title: label,
                        pill: l_loc(loc, "已切换", "Switched").to_owned(),
                        tone: CompactHudTone::Accent,
                    })
                }
            }
            PawBagIcon::Bluetooth => {
                let connected = !title.contains("断开") && !title.contains("Disconnected");
                let (raw_name, parsed_bat) = if let Some((left, right)) = summary.rsplit_once(" · ")
                {
                    if let Some(pct) = parse_percent_in_str(right) {
                        (left.trim(), Some(pct))
                    } else {
                        (summary, parse_percent_in_str(summary))
                    }
                } else {
                    (summary, parse_percent_in_str(summary))
                };
                let device_name = if raw_name.is_empty() {
                    if connected {
                        l_loc(loc, "蓝牙设备", "Bluetooth")
                    } else {
                        l_loc(loc, "蓝牙", "Bluetooth")
                    }
                    .to_owned()
                } else {
                    raw_name.to_owned()
                };
                Some(Self::Bluetooth {
                    connected,
                    device_name,
                    battery: connected.then_some(parsed_bat).flatten(),
                })
            }
            PawBagIcon::Power | PawBagIcon::Battery => {
                let percent =
                    parse_percent_in_str(summary).or_else(|| parse_percent_in_str(title));
                let full = title.contains("已充满") || title.contains("Fully Charged");
                let charging = full
                    || title.contains("电源已连接")
                    || title.contains("Power Connected")
                    || summary.contains("充电")
                    || summary.contains("Charging");
                let low = title.contains("偏低")
                    || title.contains("仅剩")
                    || title.contains("Low")
                    || summary.contains("低电量")
                    || (!charging && percent.is_some_and(|p| p <= 20));
                let label = if notice.icon == PawBagIcon::Battery {
                    if let Some(rest) = title.split_once('「').map(|(_, r)| r) {
                        if let Some((dev, _)) = rest.split_once('」') {
                            dev.trim().to_owned()
                        } else {
                            title.to_owned()
                        }
                    } else if let Some((dev, _)) = title.split_once(" · ") {
                        dev.trim().to_owned()
                    } else {
                        title.to_owned()
                    }
                } else if title.contains("电源已连接") {
                    l_loc(loc, "电源已连接", "Power Connected").to_owned()
                } else if title.contains("电池供电") {
                    l_loc(loc, "电池供电", "On Battery").to_owned()
                } else if full {
                    l_loc(loc, "电量已充满", "Fully Charged").to_owned()
                } else if title.contains("偏低") {
                    l_loc(loc, "电量偏低", "Low Battery").to_owned()
                } else {
                    title.to_owned()
                };
                Some(Self::Power {
                    label,
                    percent,
                    charging,
                    low,
                })
            }
            PawBagIcon::CapsLock => {
                let is_num = title.contains("数字")
                    || title.contains("Num")
                    || summary.contains("NumLock");
                let on = summary.contains("开启")
                    || title.contains("开启")
                    || summary.contains("On")
                    || title.contains("On");
                Some(Self::StatusPill {
                    icon: PawBagIcon::CapsLock,
                    title: if is_num {
                        l_loc(loc, "数字锁定", "Num Lock")
                    } else {
                        l_loc(loc, "大写锁定", "Caps Lock")
                    }
                    .to_owned(),
                    pill: if on {
                        l_loc(loc, "已开启", "On")
                    } else {
                        l_loc(loc, "已关闭", "Off")
                    }
                    .to_owned(),
                    tone: if on {
                        CompactHudTone::Positive
                    } else {
                        CompactHudTone::Muted
                    },
                })
            }
            PawBagIcon::ImeSwitch => {
                let (pill, tone) = if title.contains("中文") || title.starts_with('中') {
                    (l_loc(loc, "中文", "ZH").to_owned(), CompactHudTone::Accent)
                } else if title.contains("英文") || title.starts_with('英') {
                    (l_loc(loc, "英文", "EN").to_owned(), CompactHudTone::Muted)
                } else {
                    (
                        if title.is_empty() {
                            l_loc(loc, "已切换", "Switched").to_owned()
                        } else {
                            title.to_owned()
                        },
                        CompactHudTone::Accent,
                    )
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::ImeSwitch,
                    title: l_loc(loc, "输入法", "IME").to_owned(),
                    pill,
                    tone,
                })
            }
            PawBagIcon::Network => {
                let (label, pill, tone) = if title.contains("断开") || title.contains("Offline") {
                    (
                        l_loc(loc, "网络", "Network").to_owned(),
                        l_loc(loc, "已断开", "Offline").to_owned(),
                        CompactHudTone::Alert,
                    )
                } else if title.contains("受限") || title.contains("Limited") {
                    let net_kind = if summary.contains("Wi-Fi") {
                        "Wi-Fi"
                    } else if summary.contains("有线") || summary.contains("Ethernet") {
                        l_loc(loc, "以太网", "Ethernet")
                    } else {
                        l_loc(loc, "网络", "Network")
                    };
                    (
                        net_kind.to_owned(),
                        l_loc(loc, "受限", "Limited").to_owned(),
                        CompactHudTone::Warning,
                    )
                } else {
                    let cleaned = summary
                        .strip_suffix("已连接")
                        .or_else(|| summary.strip_suffix("Connected"))
                        .map(str::trim)
                        .unwrap_or(summary);
                    let label = if cleaned.is_empty() {
                        l_loc(loc, "网络", "Network")
                    } else {
                        cleaned
                    };
                    (
                        label.to_owned(),
                        l_loc(loc, "已连接", "Online").to_owned(),
                        CompactHudTone::Positive,
                    )
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::Network,
                    title: label,
                    pill,
                    tone,
                })
            }
            PawBagIcon::Microphone => {
                let apps = summary
                    .strip_suffix("正在使用麦克风")
                    .map(str::trim)
                    .unwrap_or("");
                let mic_lbl = l_loc(loc, "麦克风", "Mic");
                let label = if apps.is_empty() {
                    mic_lbl.to_owned()
                } else {
                    format!("{mic_lbl} · {apps}")
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::Microphone,
                    title: label,
                    pill: l_loc(loc, "使用中", "In Use").to_owned(),
                    tone: CompactHudTone::Warning,
                })
            }
            PawBagIcon::Camera => {
                let apps = summary
                    .strip_suffix("正在使用摄像头")
                    .map(str::trim)
                    .unwrap_or("");
                let cam_lbl = l_loc(loc, "摄像头", "Camera");
                let label = if apps.is_empty() {
                    cam_lbl.to_owned()
                } else {
                    format!("{cam_lbl} · {apps}")
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::Camera,
                    title: label,
                    pill: l_loc(loc, "使用中", "In Use").to_owned(),
                    tone: CompactHudTone::Positive,
                })
            }
            PawBagIcon::Display => {
                let disconnected = title.contains("断开") || title.contains("Unplugged");
                let pill = match parse_first_uint(summary) {
                    Some(n) => {
                        if loc.is_english() {
                            format!("{n} displays")
                        } else {
                            format!("共 {n} 屏")
                        }
                    }
                    None if disconnected => l_loc(loc, "已断开", "Unplugged").to_owned(),
                    None => l_loc(loc, "已连接", "Connected").to_owned(),
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::Display,
                    title: l_loc(loc, "外接显示器", "Display").to_owned(),
                    pill,
                    tone: if disconnected {
                        CompactHudTone::Muted
                    } else {
                        CompactHudTone::Positive
                    },
                })
            }
            PawBagIcon::Usb => {
                let drive = summary
                    .strip_suffix("已安全移除")
                    .map(str::trim)
                    .unwrap_or("");
                let label = if drive.is_empty() {
                    l_loc(loc, "外部存储", "USB Drive").to_owned()
                } else {
                    format!("{} {drive}", l_loc(loc, "外部存储", "USB"))
                };
                Some(Self::StatusPill {
                    icon: PawBagIcon::Usb,
                    title: label,
                    pill: l_loc(loc, "已移除", "Ejected").to_owned(),
                    tone: CompactHudTone::Muted,
                })
            }
            _ => None,
        }
    }
}

/// 根据当前可靠事件源解析猫爪百宝袋图标、非数字小圆点与零隐私脱敏提示。
///
/// 优先级：临近开始日程 > 最新到达的通讯软件提醒 > 饮水/久坐/邮箱验证码/养宠提醒 > 常态猫爪；
/// 绝不暴露消息正文、联系人、验证码数字、会议标题或伪造未读条数。
#[allow(clippy::too_many_arguments)]
pub fn resolve_paw_bag_summary(
    settings: &Settings,
    now: DateTime<Local>,
    sedentary_secs: f64,
    recent_otps: &[OtpDelivery],
    calendar: Option<&CalendarSnapshot>,
    unreads: &[UnreadItem],
    active_bubble_kind: Option<BubbleKind>,
    panel_open: bool,
    is_top_fixed: bool,
) -> PawBagSummary {
    let active_bubble_kind = active_bubble_kind.or_else(|| {
        if settings.sedentary_enabled && settings.sedentary_mins > 0
            && sedentary_secs >= f64::from(settings.sedentary_mins) * 60.0 {
            Some(BubbleKind::Sedentary)
        } else if settings.food.needs_restock(now.date_naive()) {
            Some(BubbleKind::Care)
        } else {
            None
        }
    });
    resolve_paw_bag_summary_with_reminders(
        settings,
        &[],
        now,
        sedentary_secs,
        recent_otps,
        calendar,
        unreads,
        active_bubble_kind,
        panel_open,
        is_top_fixed,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn resolve_paw_bag_summary_with_reminders(
    settings: &Settings,
    persisted_reminders: &[crate::config::PersistedReminder],
    now: DateTime<Local>,
    _sedentary_secs: f64,
    recent_otps: &[OtpDelivery],
    calendar: Option<&CalendarSnapshot>,
    unreads: &[UnreadItem],
    active_bubble_kind: Option<BubbleKind>,
    panel_open: bool,
    is_top_fixed: bool,
) -> PawBagSummary {
    resolve_pending_reminder_summary(
        settings, persisted_reminders, now, _sedentary_secs, recent_otps, calendar, unreads,
        active_bubble_kind, panel_open, is_top_fixed, true,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_pending_reminder_summary(
    settings: &Settings,
    persisted_reminders: &[crate::config::PersistedReminder],
    now: DateTime<Local>,
    _sedentary_secs: f64,
    recent_otps: &[OtpDelivery],
    calendar: Option<&CalendarSnapshot>,
    unreads: &[UnreadItem],
    active_bubble_kind: Option<BubbleKind>,
    panel_open: bool,
    is_top_fixed: bool,
    for_bag: bool,
) -> PawBagSummary {
    let loc = settings.locale;
    let default_tip = if panel_open {
        l_loc(loc, "收起小兜面板 (Esc)", "Hide Paw Panel (Esc)").to_string()
    } else if is_top_fixed {
        l_loc(
            loc,
            "单击展开面板 · 沿顶边拖动或向下拉出 · 右键菜单",
            "Click to open · Drag along top or pull down · Right-click menu",
        )
        .to_string()
    } else {
        l_loc(
            loc,
            "单击展开 · 拖动自由放/拖到顶部固定 · 按住或右键拖拉弹弓发射",
            "Click to open · Drag to move/dock · Hold or right-drag to sling",
        )
        .to_string()
    };

    if for_bag && !settings.paw_treasure_bag_events {
        return PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: default_tip,
            items: Vec::new(),
        };
    }

    let now_unix = now.timestamp();
    let mut items: Vec<PawBagPendingItem> = Vec::new();

    // 1. 临近日程（即将开始或进行中；已结束绝不伪装成准时提醒，不透传会议标题到桌面提示）
    let calendar_notice = if settings.calendar_enabled {
        calendar
            .map(|c| c.upcoming_events(now_unix, 5))
            .and_then(|evs| {
                evs.into_iter().find_map(|ev| {
                    if ev.all_day {
                        return None;
                    }
                    match CalendarEventPhase::classify(
                        now_unix,
                        ev.start_unix,
                        ev.end_unix,
                        ev.all_day,
                    ) {
                        CalendarEventPhase::Upcoming { mins_left } if mins_left <= 15 => {
                            Some((CalendarEventPhase::Upcoming { mins_left }, ev))
                        }
                        CalendarEventPhase::Ongoing { elapsed_mins } => {
                            Some((CalendarEventPhase::Ongoing { elapsed_mins }, ev))
                        }
                        _ => None,
                    }
                })
            })
    } else {
        None
    };
    if let Some((phase, event)) = calendar_notice {
        let icon: PawBagIcon = event.meeting_provider().into();
        let (title, summary) = match phase {
            CalendarEventPhase::Ongoing { elapsed_mins } => (
                l_loc(loc, "日程进行中", "Event Ongoing").to_string(),
                if loc.is_english() {
                    format!("Started {elapsed_mins}m ago · View")
                } else {
                    format!("已开始 {elapsed_mins} 分钟 · 点击查看日程")
                },
            ),
            CalendarEventPhase::Upcoming { mins_left } => (
                l_loc(loc, "近期日程提醒", "Upcoming Event").to_string(),
                if loc.is_english() {
                    format!("Starts in ~{mins_left}m")
                } else {
                    format!("约 {mins_left} 分钟后开始")
                },
            ),
            CalendarEventPhase::Expired => (
                l_loc(loc, "近期日程", "Event").to_string(),
                l_loc(loc, "日程已结束", "Event ended").to_string(),
            ),
        };
        items.push(PawBagPendingItem {
            key: format!("cal:{}|{}", event.uid, event.start_unix),
            icon,
            title: if icon == PawBagIcon::TencentMeeting {
                l_loc(loc, "腾讯会议提醒", "Tencent Meeting").to_string()
            } else {
                title
            },
            summary,
            action_label: l_loc(loc, "查看", "View").to_string(),
            action: PawBagAction::OpenTab(PawTab::Calendar),
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    // 2. 通讯软件新提醒按最近到达顺序排列，每个客户端至多保留 1 个图标，优先选择可识别窗口目标。
    let mut seen_clients: Vec<MessengerClient> = Vec::new();
    for u in unreads.iter().rev() {
        if seen_clients.contains(&u.client) {
            continue;
        }
        seen_clients.push(u.client);
        let client = u.client;
        let same: Vec<UnreadItem> = unreads
            .iter()
            .copied()
            .filter(|other| other.client == client)
            .collect();
        let count = same.len();
        let chosen = same
            .iter()
            .rev()
            .find(|item| item.pid != 0 && item.window != 0)
            .or_else(|| same.iter().rev().find(|item| item.pid != 0))
            .copied()
            .unwrap_or(*u);
        let title = messenger_short_title(client, loc);
        let summary = if count > 1 {
            if loc.is_english() {
                format!("{} · {count} windows", messenger_client_name(client, loc))
            } else {
                format!("{} · {count} 个窗口", client.name())
            }
        } else {
            title.to_owned()
        };
        items.push(PawBagPendingItem {
            key: format!("im-{:?}-{}-{}", chosen.client, chosen.pid, chosen.window),
            icon: chosen.client.into(),
            title: title.to_string(),
            summary,
            action_label: l_loc(loc, "查看", "View").to_string(),
            action: PawBagAction::OpenMessenger(Some(chosen)),
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    // 3. 持久化有效健康/护理提醒（不因短气泡超时消失）+ 即时态兜底
    let fake_daily = DailyState {
        reminders: persisted_reminders.to_vec(),
        ..Default::default()
    };
    let active_persisted = active_valid_reminders(&fake_daily, now_unix);
    let persisted_water = active_persisted
        .iter()
        .find(|r| r.kind == PersistedReminderKind::Water);
    let persisted_sedentary = active_persisted
        .iter()
        .find(|r| r.kind == PersistedReminderKind::Sedentary);
    let persisted_care = active_persisted
        .iter()
        .find(|r| r.kind == PersistedReminderKind::Care);

    for tr in active_persisted
        .iter()
        .filter(|r| r.kind == PersistedReminderKind::Todo)
    {
        let Some(todo_id) = tr
            .todo_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                tr.id
                    .strip_prefix("todo-due-")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
        else {
            continue;
        };
        let raw = tr.summary.trim();
        let due_fallback = l_loc(loc, "待办到期提醒", "Task due");
        let title_fallback = l_loc(loc, "待办提醒", "Task Due");
        let (title, summary) = if let Some((t, rt)) = raw.rsplit_once(" · ") {
            let t = t.trim();
            let rt = rt.trim();
            if !t.is_empty() && !rt.is_empty() {
                (
                    t.to_string(),
                    if loc.is_english() {
                        format!("Due {rt} · Pending")
                    } else {
                        format!("定时 {rt} · 未完成")
                    },
                )
            } else if !raw.is_empty() {
                (raw.to_string(), due_fallback.to_string())
            } else {
                (title_fallback.to_string(), due_fallback.to_string())
            }
        } else if !raw.is_empty() {
            (raw.to_string(), due_fallback.to_string())
        } else {
            (title_fallback.to_string(), due_fallback.to_string())
        };
        items.push(PawBagPendingItem {
            key: format!("rem-{}", tr.id),
            icon: PawBagIcon::Todo,
            title,
            summary,
            action_label: l_loc(loc, "已完成", "Done").into(),
            action: PawBagAction::CompleteTodo(todo_id.to_string()),
            reminder_id: Some(tr.id.clone()),
            can_snooze_bubble: false,
        });
    }

    let health_start = items.len();
    if let Some(w) = persisted_water {
        items.push(PawBagPendingItem {
            key: format!("rem-{}", w.id),
            icon: PawBagIcon::Water,
            title: l_loc(loc, "喝水时间到了", "Time to hydrate").to_string(),
            summary: w.summary.clone(),
            action_label: l_loc(loc, "喝一杯", "Drink").to_string(),
            action: PawBagAction::DrinkWater,
            reminder_id: Some(w.id.clone()),
            can_snooze_bubble: false,
        });
    } else if active_bubble_kind == Some(BubbleKind::Hydration) {
        items.push(PawBagPendingItem {
            key: "rem-water-bubble".to_string(),
            icon: PawBagIcon::Water,
            title: l_loc(loc, "喝水时间到了", "Time to hydrate").to_string(),
            summary: l_loc(loc, "喝口温水润润喉", "Take a sip of water").to_string(),
            action_label: l_loc(loc, "喝一杯", "Drink").to_string(),
            action: PawBagAction::DrinkWater,
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    if let Some(sr) = persisted_sedentary {
        items.push(PawBagPendingItem {
            key: format!("rem-{}", sr.id),
            icon: PawBagIcon::Sedentary,
            title: l_loc(loc, "久坐伸展提醒", "Time to stretch").to_string(),
            summary: sr.summary.clone(),
            action_label: l_loc(loc, "起身了", "Done").to_string(),
            action: PawBagAction::DoStretch,
            reminder_id: Some(sr.id.clone()),
            can_snooze_bubble: false,
        });
    } else if active_bubble_kind == Some(BubbleKind::Sedentary) {
        items.push(PawBagPendingItem {
            key: "rem-sedentary-due".to_string(),
            icon: PawBagIcon::Sedentary,
            title: l_loc(loc, "久坐伸展提醒", "Time to stretch").to_string(),
            summary: l_loc(loc, "起身活动一下肩颈", "Stand up & stretch").to_string(),
            action_label: l_loc(loc, "起身了", "Done").to_string(),
            action: PawBagAction::DoStretch,
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    // Keep the two health reminders in step with the pet, then prefer the latest due one.
    let health_items = &mut items[health_start..];
    if health_items.len() == 2 {
        let sedentary_first = match active_bubble_kind {
            Some(BubbleKind::Sedentary) => true,
            Some(BubbleKind::Hydration) => false,
            _ => persisted_sedentary.map(|r| r.created_unix) > persisted_water.map(|r| r.created_unix),
        };
        if sedentary_first {
            health_items.swap(0, 1);
        }
    }

    let fresh_otp = if settings.mail_otp.enabled {
        recent_otps
            .iter()
            .find(|o| !o.copied && o.arrived_at.elapsed() <= Duration::from_secs(60))
    } else {
        None
    };
    let otp_due = active_bubble_kind == Some(BubbleKind::Otp)
        || (settings.mail_otp.enabled
            && recent_otps
                .iter()
                .any(|o| !o.copied && o.arrived_at.elapsed() <= Duration::from_secs(600)));
    if let Some(otp) = fresh_otp {
        items.push(PawBagPendingItem {
            key: format!("otp-{}", otp.code),
            icon: PawBagIcon::Mail,
            title: format!("{} {}", l_loc(loc, "验证码", "Code"), otp.code),
            summary: l_loc(
                loc,
                "点击一键复制 · 60秒后防窥打码",
                "Click to copy · Masks in 60s",
            )
            .to_string(),
            action_label: l_loc(loc, "复制", "Copy").to_string(),
            action: PawBagAction::CopyOtp(otp.code.clone()),
            reminder_id: None,
            can_snooze_bubble: false,
        });
    } else if otp_due {
        items.push(PawBagPendingItem {
            key: "otp-masked".to_string(),
            icon: PawBagIcon::Mail,
            title: l_loc(loc, "邮箱新验证码", "New mail code").to_string(),
            summary: l_loc(loc, "点击去邮箱页查看并复制", "Open Mail to view & copy").to_string(),
            action_label: l_loc(loc, "去邮箱", "Mail").to_string(),
            action: PawBagAction::OpenTab(PawTab::Mail),
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    if let Some(cr) = persisted_care {
        items.push(PawBagPendingItem {
            key: format!("rem-{}", cr.id),
            icon: PawBagIcon::Care,
            title: l_loc(loc, "养宠护理提醒", "Pet Care Due").to_string(),
            summary: cr.summary.clone(),
            action_label: l_loc(loc, "去养宠", "Care").to_string(),
            action: PawBagAction::OpenTab(PawTab::Care),
            reminder_id: Some(cr.id.clone()),
            can_snooze_bubble: false,
        });
    } else if active_bubble_kind == Some(BubbleKind::Care) {
        items.push(PawBagPendingItem {
            key: "rem-care-food".to_string(),
            icon: PawBagIcon::Care,
            title: l_loc(loc, "养宠待办提醒", "Pet Care Due").to_string(),
            summary: l_loc(loc, "余粮预警或护理待办到期", "Food low or care task due").to_string(),
            action_label: l_loc(loc, "去养宠", "Care").to_string(),
            action: PawBagAction::OpenTab(PawTab::Care),
            reminder_id: None,
            can_snooze_bubble: false,
        });
    }

    if let Some(primary) = items.first() {
        let icon = primary.icon;
        let has_more_dot = items.len() > 1;
        let hover_tooltip = if panel_open {
            l_loc(loc, "收起小兜面板 (Esc)", "Hide Paw Panel (Esc)").to_string()
        } else if has_more_dot {
            if loc.is_english() {
                format!("{} (Click Paw Bag · more pending)", icon.safe_label_for(loc))
            } else {
                format!("{}（点击百宝袋查看 · 另有待处理提醒）", icon.safe_label())
            }
        } else if loc.is_english() {
            format!("{} (Click Paw Bag)", icon.safe_label_for(loc))
        } else {
            format!("{}（点击百宝袋查看）", icon.safe_label())
        };
        PawBagSummary {
            icon,
            has_more_dot,
            hover_tooltip,
            items,
        }
    } else {
        PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: default_tip,
            items,
        }
    }
}

impl PawPanelState {
    /// 同步主舞台活跃通知气泡（含预览提醒、外设低电量、专注完成、验证码等），供顶部灵动胶囊原地变形呈现。
    pub fn sync_active_bubble(
        &mut self,
        bubble: Option<&SpeechBubble>,
        can_snooze: bool,
        category: Option<crate::care::notify_queue::NotifyCategory>,
    ) {
        use crate::care::notify_queue::NotifyCategory;

        let previous = self.synced_bubble_notice.take();
        let Some(b) = bubble else { return };
        let pending_kind = match category {
            Some(NotifyCategory::Battery) => Some(BubbleKind::Battery),
            Some(NotifyCategory::Bluetooth) => Some(BubbleKind::Bluetooth),
            Some(NotifyCategory::SystemVolume) => Some(BubbleKind::Volume),
            Some(NotifyCategory::CapsLock) => Some(BubbleKind::CapsLock),
            Some(NotifyCategory::NumLock) => Some(BubbleKind::NumLock),
            Some(NotifyCategory::ImeSwitch) => Some(BubbleKind::ImeSwitch),
            Some(NotifyCategory::PrivacyMic) => Some(BubbleKind::PrivacyMic),
            Some(NotifyCategory::PrivacyCam) => Some(BubbleKind::PrivacyCam),
            Some(NotifyCategory::Network) => Some(BubbleKind::Network),
            Some(NotifyCategory::Power) => Some(BubbleKind::Power),
            Some(NotifyCategory::AudioDevice) => Some(BubbleKind::AudioDevice),
            Some(NotifyCategory::UsbDevice) => Some(BubbleKind::UsbDevice),
            Some(NotifyCategory::DisplayChange) => Some(BubbleKind::DisplayChange),
            Some(NotifyCategory::Focus) => Some(BubbleKind::Focus),
            Some(NotifyCategory::Weather) => Some(BubbleKind::Weather),
            Some(NotifyCategory::OffWork) => Some(BubbleKind::OffWork),
            Some(NotifyCategory::Todo) => Some(BubbleKind::Todo),
            Some(NotifyCategory::AiSession) => Some(BubbleKind::AiSession),
            Some(NotifyCategory::ContextSuggestion) => Some(BubbleKind::Companion),
            _ => b.pending_kind(),
        };
        let is_actionable_companion = matches!(
            category,
            Some(NotifyCategory::ContextSuggestion)
        ) || matches!(
            b.action,
            Some(BubbleAction::PluginAction { .. } | BubbleAction::ContextAction(_))
        );
        let Some(b_kind) = pending_kind
            .filter(|kind| *kind != BubbleKind::Companion || is_actionable_companion)
        else {
            return;
        };
        let icon = match b_kind {
            BubbleKind::Messenger => {
                if let Some(BubbleAction::OpenMessenger(Some(u))) = &b.action {
                    u.client.into()
                } else {
                    PawBagIcon::Message
                }
            }
            BubbleKind::Hydration => PawBagIcon::Water,
            BubbleKind::Sedentary => PawBagIcon::Sedentary,
            BubbleKind::Otp => PawBagIcon::Mail,
            BubbleKind::Calendar => match b.action {
                Some(BubbleAction::OpenCalendar(provider)) => provider.into(),
                _ => PawBagIcon::Calendar,
            },
            BubbleKind::Todo => PawBagIcon::Todo,
            BubbleKind::Care => PawBagIcon::Care,
            BubbleKind::Battery => PawBagIcon::Battery,
            BubbleKind::Bluetooth => PawBagIcon::Bluetooth,
            BubbleKind::Volume | BubbleKind::AudioDevice => PawBagIcon::Volume,
            BubbleKind::CapsLock | BubbleKind::NumLock => PawBagIcon::CapsLock,
            BubbleKind::ImeSwitch => PawBagIcon::ImeSwitch,
            BubbleKind::PrivacyMic => PawBagIcon::Microphone,
            BubbleKind::PrivacyCam => PawBagIcon::Camera,
            BubbleKind::Network => PawBagIcon::Network,
            BubbleKind::Power => PawBagIcon::Power,
            BubbleKind::UsbDevice => PawBagIcon::Usb,
            BubbleKind::DisplayChange => PawBagIcon::Display,
            BubbleKind::Focus => PawBagIcon::Focus,
            BubbleKind::Weather => PawBagIcon::Weather,
            BubbleKind::OffWork => PawBagIcon::OffWork,
            BubbleKind::AiSession => PawBagIcon::Ai,
            BubbleKind::Companion => PawBagIcon::Paw,
        };
        let (action_label, action) = match (&b.action_label, &b.action) {
            (Some(lbl), Some(BubbleAction::DrinkWater)) => {
                (lbl.clone(), PawBagAction::DrinkWater)
            }
            (Some(lbl), Some(BubbleAction::DoStretch)) => {
                (lbl.clone(), PawBagAction::DoStretch)
            }
            (Some(lbl), Some(BubbleAction::MarkCareTask(id))) => {
                (lbl.clone(), PawBagAction::MarkCareDone(id.clone()))
            }
            (lbl, Some(BubbleAction::CompleteTodo(id))) => (
                lbl.clone().unwrap_or_else(|| "已完成".to_string()),
                PawBagAction::CompleteTodo(id.clone()),
            ),
            (Some(lbl), Some(BubbleAction::OpenMessenger(u))) => {
                (lbl.clone(), PawBagAction::OpenMessenger(*u))
            }
            (Some(lbl), Some(BubbleAction::OpenCalendar(_))) => {
                (lbl.clone(), PawBagAction::OpenTab(PawTab::Calendar))
            }
            (Some(lbl), Some(BubbleAction::CopyOtp(code))) => {
                (lbl.clone(), PawBagAction::CopyOtp(code.clone()))
            }
            (Some(lbl), Some(BubbleAction::OpenLocalPath(path))) => {
                (lbl.clone(), PawBagAction::OpenLocalPath(path.clone()))
            }
            (
                lbl,
                Some(BubbleAction::PluginAction {
                    plugin_id,
                    action_id,
                    payload,
                }),
            ) => (
                lbl.clone().unwrap_or_else(|| "执行".to_string()),
                PawBagAction::PluginAction {
                    plugin_id: plugin_id.clone(),
                    action_id: action_id.clone(),
                    payload: payload.clone(),
                },
            ),
            (
                lbl,
                Some(BubbleAction::OpenAiSession {
                    provider,
                    thread_id,
                }),
            ) => (
                lbl.clone().unwrap_or_else(|| "回到会话".to_string()),
                PawBagAction::OpenAiSession {
                    provider: provider.clone(),
                    thread_id: thread_id.clone(),
                },
            ),
            (lbl, Some(BubbleAction::OpenAiQuota)) => (
                lbl.clone().unwrap_or_else(|| "查看 AI".to_string()),
                PawBagAction::OpenTab(PawTab::AiQuota),
            ),
            (lbl, Some(BubbleAction::ContextAction(act))) => (
                lbl.clone().unwrap_or_else(|| "执行".to_string()),
                PawBagAction::ContextAction(act.clone()),
            ),
            _ => (String::new(), PawBagAction::DismissOnly),
        };
        let notice = PawBagPendingItem {
            key: self.reminder_dispatch_key.clone().unwrap_or_else(|| format!("bubble-{}|{}", b.title, b.body)),
            icon,
            title: if icon == PawBagIcon::TencentMeeting {
                "腾讯会议提醒".to_string()
            } else {
                b.title.clone()
            },
            summary: if icon == PawBagIcon::TencentMeeting {
                "点击查看日程".to_string()
            } else {
                b.body.clone()
            },
            action_label,
            action,
            reminder_id: None,
            can_snooze_bubble: can_snooze,
        };
        if let Some(duration) = notice.system_status_duration() {
            if previous.as_ref().is_some_and(|old| old.key == notice.key && *old != notice) {
                if self.live_notice_key.as_deref() == Some(notice.key.as_str()) {
                    self.live_notice_remaining = duration;
                } else {
                    self.seen_notice_keys.retain(|key| key != &notice.key);
                }
            }
        } else if notice.is_messenger()
            && previous
                .as_ref()
                .is_some_and(|old| old.key == notice.key && *old != notice)
        {
            if self.live_notice_key.as_deref() == Some(notice.key.as_str()) {
                self.live_notice_remaining = 5.5;
            } else {
                self.seen_notice_keys.retain(|key| key != &notice.key);
            }
        }
        self.synced_bubble_notice = Some(notice);
    }

    pub(crate) fn update_routed_popover(&mut self, beside_or_floating: bool, stamp: Option<Instant>) {
        let notice = self.synced_bubble_notice.as_ref().filter(|_| self.bag_is_presenting);
        if let (Some(notice), Some(stamp)) = (notice, stamp) {
            if self.routed_popover_stamp != Some(stamp) {
                self.routed_popover_stamp = Some(stamp);
                let canonical_key = notice
                    .reminder_id
                    .as_deref()
                    .map(|id| format!("rem-{id}"))
                    .unwrap_or_else(|| notice.key.clone());
                self.seen_notice_keys
                    .retain(|key| key != &notice.key && key != &canonical_key);
                if beside_or_floating && !self.open && !self.notice_popover_open && !self.show_context_menu {
                    self.notice_popover_open = true;
                    self.notice_popover_item = Some(canonical_key);
                    self.routed_popover_open = true;
                }
            }
        } else if self.routed_popover_open {
            self.notice_popover_open = false;
            self.routed_popover_open = false;
        }
    }

    pub(crate) fn snooze_calendar(&mut self, key: &str, until: i64) {
        self.snoozed_calendar.retain(|(existing, _)| existing != key);
        self.snoozed_calendar.push((key.to_owned(), until));
    }

    pub(crate) fn calendar_reminder_hidden(&self, key: &str, now: i64) -> bool {
        self.calendar_was_handled(key) || self.snoozed_calendar.iter()
            .any(|(existing, until)| existing == key && *until > now)
    }

    pub(crate) fn calendar_was_handled(&self, key: &str) -> bool {
        self.handled_calendar.iter().any(|accepted| accepted == key)
    }

    pub(crate) fn acknowledge_calendar(&mut self, key: &str) -> bool {
        if self.calendar_was_handled(key) {
            return false;
        }
        if self.handled_calendar.len() >= 64 {
            self.handled_calendar.remove(0);
        }
        self.handled_calendar.push(key.to_owned());
        true
    }

    /// 消息、健康和日程各有自己的待处理来源。只为没有持久待处理状态的一次性提醒留一份当日入口。
    pub(crate) fn retain_one_shot_notice(&mut self, today: chrono::NaiveDate) {
        if self.retained_notice_day != Some(today) {
            self.retained_notice_day = Some(today);
            self.retained_notices.clear();
        }
        let Some(notice) = self.synced_bubble_notice.as_ref().filter(|notice| {
            matches!(notice.icon, PawBagIcon::Battery | PawBagIcon::Focus | PawBagIcon::Weather | PawBagIcon::OffWork)
                && notice.action == PawBagAction::DismissOnly
        }) else {
            return;
        };
        if let Some(existing) = self.retained_notices.iter_mut().find(|item| item.key == notice.key) {
            existing.title.clone_from(&notice.title);
            existing.summary.clone_from(&notice.title);
            return;
        }
        const MAX_RETAINED_NOTICES: usize = 8;
        if self.retained_notices.len() == MAX_RETAINED_NOTICES {
            self.retained_notices.remove(0);
        }
        let mut entry = notice.clone();
        entry.summary.clone_from(&notice.title);
        entry.action_label = "知道了".to_owned();
        entry.can_snooze_bubble = false;
        self.retained_notices.push(entry);
    }

    pub(crate) fn forget_retained_notice(&mut self, key: &str) {
        self.retained_notices.retain(|item| item.key != key);
    }

    pub(crate) fn clear_bluetooth_battery_notices(&mut self) {
        self.retained_notices.retain(|item| !item.key.starts_with("bt-low:"));
    }

    pub(super) fn add_pending_notices(&mut self, bag: &mut PawBagSummary, settings: &Settings, now: i64) {
        if !settings.paw_treasure_bag_events {
            return;
        }
        self.snoozed_calendar.retain(|(_, until)| *until > now);
        bag.items.retain(|item| !self.calendar_reminder_hidden(&item.key, now));
        let was_empty = bag.items.is_empty();
        bag.items.extend(self.retained_notices.iter().rev().cloned());

        if let Some(notice) = self.synced_bubble_notice.as_ref().filter(|notice| {
            !self.calendar_reminder_hidden(&notice.key, now)
                && (notice.system_status_duration().is_none() || !self.reminders_managed || self.bag_is_presenting)
        }) {
            if let Some(existing) = bag.items.iter_mut().find(|item| {
                bag_item_matches_key(item, &notice.key)
                    || (item.is_messenger() && notice.is_messenger() && item.icon == notice.icon)
                    || (item.action == notice.action
                        && ((!self.reminders_managed && item.icon == notice.icon)
                            || matches!(item.action, PawBagAction::CopyOtp(_))))
            }) {
                existing.can_snooze_bubble = notice.can_snooze_bubble;
                if self
                    .notice_popover_item
                    .as_deref()
                    .is_some_and(|key| key == notice.key || bag_item_matches_key(existing, key))
                {
                    self.notice_popover_item = Some(existing.key.clone());
                }
            } else {
                bag.items.push(notice.clone());
            }
        }

        if let Some(current_key) = self.notice_popover_item.as_deref() {
            if let Some(matched) = bag
                .items
                .iter()
                .find(|item| bag_item_matches_key(item, current_key))
            {
                if matched.key != current_key {
                    self.notice_popover_item = Some(matched.key.clone());
                }
            }
        }

        bag.icon = bag.items.first().map_or(PawBagIcon::Paw, |item| item.icon);
        bag.has_more_dot = bag.items.len() > 1;
        if was_empty && !bag.items.is_empty() && !self.open {
            let loc = settings.locale;
            bag.hover_tooltip = if loc.is_english() {
                format!("{} (Click Paw Bag)", bag.icon.safe_label_for(loc))
            } else {
                format!("{}（点击百宝袋查看）", bag.icon.safe_label())
            };
        }
    }

    pub(super) fn toggle_notice_popover(&mut self, item: Option<&str>) {
        self.show_context_menu = false;
        let same_item = match (self.notice_popover_item.as_deref(), item) {
            (Some(cur), Some(req)) => {
                cur == req
                    || cur.strip_prefix("rem-") == Some(req)
                    || req.strip_prefix("rem-") == Some(cur)
            }
            (None, None) => true,
            _ => false,
        };
        let open = !self.notice_popover_open || !same_item;
        self.notice_popover_open = open;
        self.notice_popover_item = if open { item.map(str::to_owned) } else { None };
        if open {
            self.ai_notices.popover = None;
        }
    }

    pub(super) fn step_notice_lifecycle(
        &mut self,
        ctx: &egui::Context,
        bag: &PawBagSummary,
        events_enabled: bool,
        dt: f32,
        hovered: bool,
        allow_live_banner: bool,
    ) -> (Option<PawBagPendingItem>, f32, bool) {
        if !self.notice_popover_open {
            self.notice_popover_item = None;
        }
        if !events_enabled {
            self.live_notice_key = None;
            self.live_notice_remaining = 0.0;
            self.notice_popover_open = false;
            return (None, 0.0, false);
        }

        let mut candidates = if self.reminders_managed { Vec::new() } else { bag.items.clone() };
        if let Some(sb) = self.synced_bubble_notice.as_ref().filter(|_| {
            !self.reminders_managed || self.bag_is_presenting
        }) {
            let mut notice = sb.clone();
            if self.reminders_managed {
                // 横幅跟随当前获准分发的事件，待处理列表里的其他事件继续被动驻留。
                if let Some(pending) = bag.items.iter().find(|item| {
                    item.reminder_id.as_deref() == Some(sb.key.as_str())
                }) {
                    notice.reminder_id.clone_from(&pending.reminder_id);
                }
            } else if let Some(i) = candidates.iter().position(|c| {
                c.icon != PawBagIcon::Paw
                    && c.icon == sb.icon
                    && (c.action == sb.action || (c.is_messenger() && sb.is_messenger()))
            }) {
                let pending = candidates.remove(i);
                notice.key = pending.key;
                notice.reminder_id = pending.reminder_id;
            }
            candidates.insert(0, notice);
        }

        if candidates.is_empty() {
            self.bell_swing_elapsed = 10.0;
            self.seen_notice_keys.clear();
            self.live_notice_key = None;
            self.live_notice_remaining = 0.0;
            if bag.items.is_empty() {
                self.notice_popover_open = false;
            }
            return (None, 0.0, false);
        }

        // 清理已消失的旧 key，使同一提醒消退后再次触发时仍能弹出到达横幅
        self.seen_notice_keys
            .retain(|k| candidates.iter().any(|c| &c.key == k));

        let mut newest_arrival: Option<PawBagPendingItem> = None;
        for c in &candidates {
            if !self.seen_notice_keys.contains(&c.key) {
                self.seen_notice_keys.push(c.key.clone());
                if newest_arrival.is_none() {
                    newest_arrival = Some(c.clone());
                }
            }
        }

        if !allow_live_banner {
            self.bell_swing_elapsed = 10.0;
            self.live_notice_key = None;
            self.live_notice_remaining = 0.0;
        } else if let Some(arrived) = newest_arrival {
            self.bell_swing_elapsed = 0.0;
            if !self.open {
                self.live_notice_remaining = arrived.system_status_duration().unwrap_or_else(|| {
                    if arrived.is_messenger() { 5.5 } else { 7.0 }
                });
                self.live_notice_key = Some(arrived.key);
                self.live_notice_elapsed = 0.0;
                self.notice_popover_open = false;
            }
        }

        if self.open {
            self.live_notice_key = None;
            self.live_notice_remaining = 0.0;
            self.notice_popover_open = false;
        }

        let mut anim = false;
        if self.bell_swing_elapsed < 2.25 {
            self.bell_swing_elapsed += dt.clamp(0.0, 0.1);
            if self.bell_swing_elapsed < 2.2 {
                anim = true;
            }
        }
        let swing = damped_bell_swing(self.bell_swing_elapsed);

        let active_live = if let Some(ref k) = self.live_notice_key {
            candidates.into_iter().find(|c| &c.key == k)
        } else {
            None
        };

        if let Some(item) = active_live {
            if self.live_notice_remaining > 0.0 && allow_live_banner && !self.open {
                self.live_notice_elapsed += dt.clamp(0.0, 0.1);
                if hovered {
                    self.live_notice_remaining = self.live_notice_remaining.max(2.2);
                } else {
                    self.live_notice_remaining = (self.live_notice_remaining - dt).max(0.0);
                    ctx.request_repaint_after(Duration::from_millis(240));
                }
                if self.live_notice_remaining <= 0.0 {
                    self.live_notice_key = None;
                    return (None, swing, anim);
                }
                return (Some(item), swing, anim);
            }
        }

        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        (None, swing, anim)
    }

    pub(super) fn execute_reminder_item(
        &mut self,
        item: PawBagPendingItem,
        default_tab: PawTab,
        close_panel_on_external: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        let start = out.commands.len();
        let key = self.reminder_action_key(&item).map(str::to_owned);
        let dismiss_only = item.action == PawBagAction::DismissOnly;
        self.execute_bag_action(item.action, default_tab, close_panel_on_external, close_now, out);
        if let Some(key) = key {
            if dismiss_only {
                out.commands.push(StageCommand::DismissReminder { id: key });
                return;
            }
            let actions = out.commands.split_off(start);
            out.commands.extend(actions.into_iter().map(|action| StageCommand::ResolveReminder {
                key: key.clone(), action: Box::new(action),
            }));
        }
    }

    pub(super) fn reminder_action_key<'a>(&self, item: &'a PawBagPendingItem) -> Option<&'a str> {
        if !self.reminders_managed {
            return None;
        }
        item.reminder_id.as_deref().or_else(|| {
            (self.reminder_dispatch_key.as_deref() == Some(item.key.as_str())
                || item.key.starts_with("cal:")
                || self.retained_notices.iter().any(|entry| entry.key == item.key))
                .then_some(item.key.as_str())
        })
    }

    pub(super) fn execute_ignore_messenger(
        &mut self,
        item: &PawBagPendingItem,
        out: &mut PawFrameOutput,
    ) {
        let PawBagAction::OpenMessenger(u) = &item.action else {
            return;
        };
        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        self.notice_popover_open = false;
        self.notice_popover_item = None;
        let cmd = StageCommand::IgnoreMessenger(*u);
        if let Some(key) = self.reminder_action_key(item) {
            out.commands.push(StageCommand::ResolveReminder {
                key: key.to_owned(),
                action: Box::new(cmd),
            });
        } else {
            out.commands.push(cmd);
        }
    }

    pub(super) fn execute_bag_action(
        &mut self,
        action: PawBagAction,
        default_tab: PawTab,
        close_panel_on_external: bool,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) {
        self.live_notice_key = None;
        self.live_notice_remaining = 0.0;
        self.notice_popover_open = false;
        self.notice_popover_item = None;
        match action {
            PawBagAction::OpenMessenger(u) => {
                out.commands.push(StageCommand::OpenMessenger(u));
                if close_panel_on_external {
                    *close_now = true;
                }
            }
            PawBagAction::DrinkWater => {
                out.commands.push(StageCommand::DrinkWater);
            }
            PawBagAction::DoStretch => {
                out.commands.push(StageCommand::ConfirmUserStretched);
            }
            PawBagAction::CopyOtp(code) => {
                out.commands.push(StageCommand::CopyOtp(code));
            }
            PawBagAction::OpenLocalPath(path) => {
                out.commands.push(StageCommand::OpenLocalPath(path));
                if close_panel_on_external {
                    *close_now = true;
                }
            }
            PawBagAction::ContextAction(action) => {
                out.commands.push(StageCommand::ExecuteContextAction(action));
                if close_panel_on_external {
                    *close_now = true;
                }
            }
            PawBagAction::MarkCareDone(id) => {
                out.commands.push(StageCommand::MarkCareDone(id));
            }
            PawBagAction::CompleteTodo(id) => {
                out.commands.push(StageCommand::CompleteTodo(id));
            }
            PawBagAction::OpenTab(tab) => {
                if self.open {
                    self.set_reminders_page(false);
                    self.active_plugin_id = None;
                    self.active_tab = tab;
                    self.temp_unlisted_tab = Some(tab);
                    self.opened_from_strip = false;
                    out.commands.push(StageCommand::SetPawTab(tab));
                } else {
                    self.open_with_tab(Some(tab), default_tab);
                    out.commands.push(StageCommand::SetPawTab(tab));
                }
            }
            PawBagAction::PluginAction {
                plugin_id,
                action_id,
                payload,
            } => {
                out.commands.push(StageCommand::InvokePluginAction {
                    plugin_id,
                    action_id,
                    payload,
                });
            }
            PawBagAction::OpenAiSession {
                provider,
                thread_id,
            } => {
                out.commands.push(StageCommand::OpenAiSession {
                    provider,
                    thread_id,
                });
                if close_panel_on_external {
                    *close_now = true;
                }
            }
            PawBagAction::DismissOnly => {}
        }
    }

    pub(super) fn render_reminders_page(
        &mut self,
        ui: &mut egui::Ui,
        bag: &PawBagSummary,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
        d_s: f32,
    ) {
        if bag.items.is_empty() {
            let skin = active_desktop_skin(ui.ctx());
            ui.add_space(5.0 * d_s);
            let text = egui::RichText::new(l(ui.ctx(), "没有待处理提醒", "No pending alerts"))
                .font(tfont(Surface::Panel, TypeRole::Callout, d_s))
                .color(skin.text_secondary);
            ui.add(egui::Label::new(text).truncate());
        } else {
            self.render_reminder_rows(ui, bag, None, self.active_tab, true, close_now, out);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_collapsed_notice_popover(
        &mut self,
        ctx: &egui::Context,
        stage_bounds: Rect,
        paw_rect: Rect,
        bag: &PawBagSummary,
        default_tab: PawTab,
        s: f32,
        close_now: &mut bool,
        out: &mut PawFrameOutput,
    ) -> Option<Rect> {
        if bag.items.is_empty() {
            return None;
        }
        let skin = active_desktop_skin(ctx);
        let selected = self
            .notice_popover_item
            .as_deref()
            .and_then(|key| bag.items.iter().find(|item| bag_item_matches_key(item, key)));
        if selected.is_none() {
            // 多条「待处理提醒」下拉清单已移除，收起态浮卡仅承载指定单条提醒。
            self.notice_popover_open = false;
            self.notice_popover_item = None;
            return None;
        }
        let quick = selected.is_some_and(is_quick_health_notice);
        let target_width = if quick { 260.0 } else { 300.0 };
        let card_w = (target_width * s).min(stage_bounds.width() - 8.0 * s);
        if card_w < 170.0 * s {
            return None;
        }
        let min_cx = stage_bounds.left() + card_w * 0.5 + 4.0 * s;
        let max_cx = (stage_bounds.max.x - card_w * 0.5 - 4.0 * s).max(min_cx);
        let anchor_x = paw_rect.center().x.clamp(min_cx, max_cx);
        let gap = 4.0 * s;
        let above = paw_rect.top() - gap;
        let below = paw_rect.bottom() + gap;
        let room_above = above - stage_bounds.top() - 2.0 * s;
        let room_below = stage_bounds.bottom() - below - 2.0 * s;
        let min_height = if quick { 45.0 } else { 64.0 };
        let preferred_height = if quick { 49.0 } else { 78.0 };
        let opens_upward = room_below < preferred_height * s && room_above > room_below;
        let (pivot, anchor_y, card_height) = if opens_upward {
            (egui::Align2::CENTER_BOTTOM, above, room_above)
        } else {
            (egui::Align2::CENTER_TOP, below, room_below)
        };
        // 悬浮视口打开的第一帧可能还只有猫爪高度，等布局留出完整的一行再显示。
        if card_height < min_height * s {
            return None;
        }
        set_active_drawer_scale(ctx, s);
        let area_resp = egui::Area::new(Id::new(("peeko_collapsed_notice_popover", quick)))
            .order(Order::Tooltip)
            .pivot(pivot)
            .fixed_pos(Pos2::new(anchor_x, anchor_y))
            .default_size(Vec2::new(card_w, (preferred_height * s).min(card_height)))
            .constrain_to(stage_bounds.shrink(2.0 * s))
            .fade_in(false)
            .show(ctx, |ui| {
                apply_base_text_styles(ui.style_mut(), s);
                ui.spacing_mut().interact_size *= s;
                let bg = ui.painter().clone();
                let shadow_slot = reserve_card_shadow(&bg);
                let rad = if quick { 10.0 * s } else { 12.0 * s };
                let pad_v = if quick { 5.0 * s } else { 7.0 * s };
                let popover_border = if skin.outer_border.a() == 255 {
                    skin.outer_border
                } else {
                    skin.stage_border
                };
                let frame = egui::Frame::NONE
                    .fill(skin.surface)
                    .stroke(Stroke::new((1.0_f32 * s).max(1.0_f32), popover_border))
                    .corner_radius(rad)
                    .inner_margin(egui::Margin::symmetric((10.0 * s) as i8, pad_v as i8));
                let inner = frame.show(ui, |ui| {
                    let margins = frame.total_margin().sum();
                    let inner_height = card_height - margins.y;
                    ui.set_width(card_w - margins.x);
                    ui.set_max_height(inner_height);
                    self.render_reminder_rows(
                        ui, bag, selected, default_tab, false, close_now, out,
                    );
                });
                commit_card_shadow(&bg, shadow_slot, inner.response.rect, rad);
            });
        set_active_drawer_scale(ctx, 1.0);
        let r = area_resp.response.rect.intersect(stage_bounds);
        r.is_positive().then_some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::care::notify_queue::NotifyCategory;
    use crate::config::{PersistedReminder, PersistedReminderState, ReminderGroup};

    #[test]
    fn persisted_todo_reminders_resolve_all_active_items_and_route_actions() {
        let now = Local::now();
        let now_unix = now.timestamp();
        let settings = Settings::default();
        let reminders = vec![
            PersistedReminder {
                id: "todo-due-t1".into(),
                kind: PersistedReminderKind::Todo,
                state: PersistedReminderState::Pending,
                summary: "上班打卡 · 09:00".into(),
                created_unix: now_unix - 60,
                expires_unix: now_unix + 3600,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: Some("t1".into()),
            },
            PersistedReminder {
                id: "todo-due-t2".into(),
                kind: PersistedReminderKind::Todo,
                state: PersistedReminderState::Presented,
                summary: "周五交周报 · 16:30".into(),
                created_unix: now_unix - 30,
                expires_unix: now_unix + 3600,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: None,
            },
            PersistedReminder {
                id: "todo-due-t3".into(),
                kind: PersistedReminderKind::Todo,
                state: PersistedReminderState::Dismissed,
                summary: "已忽略 · 10:00".into(),
                created_unix: now_unix - 30,
                expires_unix: now_unix + 3600,
                snooze_until_unix: None,
                care_task_id: None,
                todo_id: Some("t3".into()),
            },
        ];

        let summary = resolve_pending_reminder_summary(
            &settings,
            &reminders,
            now,
            0.0,
            &[],
            None,
            &[],
            None,
            false,
            true,
            true,
        );
        assert_eq!(summary.icon, PawBagIcon::Todo);
        assert!(summary.has_more_dot);
        assert_eq!(summary.items.len(), 2);

        assert_eq!(summary.items[0].key, "rem-todo-due-t1");
        assert_eq!(summary.items[0].title, "上班打卡");
        assert_eq!(summary.items[0].summary, "定时 09:00 · 未完成");
        assert_eq!(summary.items[0].action_label, "已完成");
        assert_eq!(summary.items[0].action, PawBagAction::CompleteTodo("t1".into()));
        assert_eq!(summary.items[0].reminder_id.as_deref(), Some("todo-due-t1"));
        assert!(!summary.items[0].can_snooze_bubble);
        assert_eq!(summary.items[0].reminder_group(), ReminderGroup::Calendar);

        assert_eq!(summary.items[1].key, "rem-todo-due-t2");
        assert_eq!(summary.items[1].title, "周五交周报");
        assert_eq!(summary.items[1].action, PawBagAction::CompleteTodo("t2".into()));

        // sync_active_bubble + execute_bag_action
        let mut panel = PawPanelState::default();
        let bubble = SpeechBubble {
            title: "上班打卡".into(),
            body: "定时 09:00 · 未完成".into(),
            action_label: Some("已完成".into()),
            action: Some(BubbleAction::CompleteTodo("t1".into())),
            remaining_secs: 20.0,
            is_messenger_alert: false,
        };
        panel.sync_active_bubble(Some(&bubble), true, Some(NotifyCategory::Todo));
        let synced = panel.synced_bubble_notice.as_ref().expect("synced todo notice");
        assert_eq!(synced.icon, PawBagIcon::Todo);
        assert_eq!(synced.action, PawBagAction::CompleteTodo("t1".into()));

        let mut out = PawFrameOutput::default();
        let mut close_now = false;
        panel.execute_bag_action(
            PawBagAction::CompleteTodo("t1".into()),
            PawTab::Todo,
            false,
            &mut close_now,
            &mut out,
        );
        assert!(matches!(
            out.commands.as_slice(),
            [StageCommand::CompleteTodo(id)] if id == "t1"
        ));
    }

    #[test]
    fn todo_popover_key_matching_inline_title_and_dismiss_contract() {
        let now = Local::now();
        let now_unix = now.timestamp();
        let settings = Settings::default();
        let reminders = vec![PersistedReminder {
            id: "todo-due-t1".into(),
            kind: PersistedReminderKind::Todo,
            state: PersistedReminderState::Presented,
            summary: "上班打卡 · 09:00".into(),
            created_unix: now_unix - 10,
            expires_unix: now_unix + 3600,
            snooze_until_unix: None,
            care_task_id: None,
            todo_id: Some("t1".into()),
        }];
        let mut summary = resolve_pending_reminder_summary(
            &settings,
            &reminders,
            now,
            0.0,
            &[],
            None,
            &[],
            None,
            false,
            false,
            true,
        );
        assert_eq!(summary.items.len(), 1);
        assert!(bag_item_matches_key(&summary.items[0], "rem-todo-due-t1"));
        assert!(bag_item_matches_key(&summary.items[0], "todo-due-t1"));
        assert!(!bag_item_matches_key(&summary.items[0], "todo-due-other"));

        // inline_quick_notice 同时支持未带前缀的 "todo-due-t1" 并拼接时刻 "上班打卡 · 09:00"
        let selected = super::notices::select_inline_quick_notice(&summary, Some("todo-due-t1"))
            .expect("select inline quick notice by reminder_id");
        assert_eq!(
            super::notices::inline_notice_title(selected).as_ref(),
            "上班打卡 · 09:00"
        );
        let mut already_with_time = selected.clone();
        already_with_time.title = "09:00 晨会".into();
        assert_eq!(
            super::notices::inline_notice_title(&already_with_time).as_ref(),
            "09:00 晨会"
        );

        // BesideCat / FreeStay 模式：routed popover 设置 "todo-due-t1" 后渲染不掉帧关闭
        let mut panel = PawPanelState {
            reminders_managed: true,
            bag_is_presenting: true,
            reminder_dispatch_key: Some("todo-due-t1".into()),
            ..Default::default()
        };
        let bubble = SpeechBubble {
            title: "到点待办 · 09:00".into(),
            body: "上班打卡".into(),
            action_label: Some("已完成".into()),
            action: Some(BubbleAction::CompleteTodo("t1".into())),
            remaining_secs: 20.0,
            is_messenger_alert: false,
        };
        panel.sync_active_bubble(Some(&bubble), true, Some(NotifyCategory::Todo));
        panel.update_routed_popover(true, Some(Instant::now()));
        assert!(panel.notice_popover_open);
        assert_eq!(panel.notice_popover_item.as_deref(), Some("todo-due-t1"));

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(420.0, 260.0));
        let paw_rect = Rect::from_center_size(Pos2::new(210.0, 40.0), Vec2::splat(36.0));
        let mut popover_rect = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(stage_bounds),
                ..Default::default()
            },
            |ctx| {
                let mut close_now = false;
                let mut out = PawFrameOutput::default();
                popover_rect = panel.render_collapsed_notice_popover(
                    ctx,
                    stage_bounds,
                    paw_rect,
                    &summary,
                    PawTab::Todo,
                    1.0,
                    &mut close_now,
                    &mut out,
                );
            },
        );
        assert!(popover_rect.is_some());
        assert!(panel.notice_popover_open, "routed todo popover must stay open");

        // add_pending_notices 亦会将 notice_popover_item 归一化为容器内规范 key
        panel.add_pending_notices(&mut summary, &settings, now_unix);
        assert_eq!(
            panel.notice_popover_item.as_deref(),
            Some("rem-todo-due-t1")
        );

        // execute_notice_dismiss 契约验证（持久化提醒 + 通讯未读）
        let mut dismiss_out = PawFrameOutput::default();
        panel.execute_notice_dismiss(&summary.items[0], &mut dismiss_out);
        assert!(matches!(
            dismiss_out.commands.as_slice(),
            [StageCommand::DismissReminder { id }] if id == "todo-due-t1"
        ));

        let mut standalone = PawPanelState::default();
        let unread = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 4242,
            window: 1001,
        };
        let im_item = PawBagPendingItem {
            key: "im-WeChat-4242-1001".into(),
            icon: PawBagIcon::WeChat,
            title: "微信新消息".into(),
            summary: "微信新消息".into(),
            action_label: "查看".into(),
            action: PawBagAction::OpenMessenger(Some(unread)),
            reminder_id: None,
            can_snooze_bubble: false,
        };
        let mut im_out = PawFrameOutput::default();
        standalone.execute_notice_dismiss(&im_item, &mut im_out);
        assert!(matches!(
            im_out.commands.as_slice(),
            [StageCommand::IgnoreMessenger(Some(u))] if *u == unread
        ));
    }
}
