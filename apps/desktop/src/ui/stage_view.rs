//! 进宝桌面透明舞台渲染器：
//! - 256×256 预乘 RGBA 姿态纹理实时上传 + 猫窝前缘贝塞尔遮罩（让进宝睡在猫窝里面）
//! - 奶油陶瓷水杯（动态水位与热气）+ 木质护理小挂牌 + 绿毛线球 OLE 拖入光环
//! - 无点击靠近时的暖色猫爪掌心光标 + 头顶提醒对话气泡 + 三大道具弹出式温馨小抽屉

mod bubble;
pub(crate) mod edge_blink;
mod drawers;
mod icons;
mod scene;
#[cfg(test)]
mod tests;

use bubble::BubbleRenderInput;
use drawers::DrawerRenderInput;
use icons::cat_texture_image;
use scene::{
    placed_prop_world_rects, EdgePeekSurface, PropAlphaInput, PropRects, StageCanvasInput,
    StageCanvasOutput, WaterBowlPlacement,
};
#[cfg(test)]
use scene::water_surface_rect;

use crate::assist::calendar::CalendarSnapshot;
use crate::assist::lyrics::LyricsSnapshot;
use crate::assist::mail_otp::MailStatusSnapshot;
use crate::assist::safe_clipboard::{ClipImage, SafeClipboardService};
use crate::assist::{BtDevice, UnreadItem};
use crate::care::{Pomodoro, WeatherPairSnapshot};
use crate::config::{
    Activity, DailyState, EdgeDock, PawTab, PetDisplayMode, Settings, SittingAction,
};
use crate::pet::behavior::{
    Phase, StageEvaluator, EAT_STATION_X, PLAY_BALL_DIAMETER, PLAY_BALL_MAX_OFFSET_X,
    PLAY_BALL_REST_OFFSET_X, WATER_STATION_X,
};
use crate::pet::jb6_book::{CroppedProp, EdgePeekSprite};
use crate::shell::env_sense::{MediaSnapshot, MediaTransport};
use crate::shell::native_stage::{
    rect_to_px, resolved_cat_screen_anchor, DesktopPawLayout, EdgeCarryPose, HitSnapshot,
    PropHitBox, StageViewport, COMPACT_STAGE_H, COMPACT_STAGE_W, COMPACT_X_OFFSET, FULL_STAGE_W,
    STAGE_Y_OFFSET,
};
use crate::shell::office_input::OfficeFrame;
use crate::ui::office::desk::{self as office_desk, OfficeDesk};
use crate::ui::paw_panel::{PawDesktopInput, PawPanelState};
use crate::ui::theme::{
    set_desktop_skin, stage_ui_scale, take_glass_blur_pieces, CARAMEL, CARAMEL_LIGHT, CORAL_LIGHT,
    CORAL_WARN, SAGE, SAGE_LIGHT, SAPPHIRE, SAPPHIRE_LIGHT,
};
use chrono::{DateTime, Local, Timelike};
use eframe::egui::{
    self, Color32, ColorImage, CursorIcon, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use std::sync::Arc;

#[inline]
pub(super) fn safe_clamp_f32(val: f32, lo: f32, hi: f32) -> f32 {
    let lo = if lo.is_finite() { lo } else { 0.0 };
    let hi = if hi.is_finite() { hi.max(lo) } else { lo };
    if val.is_finite() {
        val.clamp(lo, hi)
    } else {
        lo
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveDrawer {
    Bed,
    Bowl,
    Yarn,
}

#[derive(Clone, Debug)]
pub enum BubbleAction {
    DrinkWater,
    DoStretch,
    MarkCareTask(String),
    CompleteTodo(String),
    OpenDrawer(ActiveDrawer),
    OpenMessenger(Option<UnreadItem>),
    OpenCalendar(crate::assist::calendar::MeetingProvider),
    CopyOtp(String),
    OpenLocalPath(String),
    UndockFromEdge,
    PluginAction {
        plugin_id: String,
        action_id: String,
        payload: Option<String>,
    },
    OpenAiSession {
        provider: String,
        thread_id: String,
    },
    OpenAiQuota,
    ContextAction(crate::shell::context_actions::ContextAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleKind {
    Messenger,
    Hydration,
    Sedentary,
    Focus,
    Otp,
    Battery,
    Bluetooth,
    Volume,
    CapsLock,
    NumLock,
    ImeSwitch,
    PrivacyMic,
    PrivacyCam,
    Network,
    Power,
    AudioDevice,
    UsbDevice,
    DisplayChange,
    Care,
    Weather,
    Calendar,
    Todo,
    OffWork,
    AiSession,
    Companion,
}

impl BubbleKind {
    pub fn style(self) -> (Color32, Color32, &'static str) {
        match self {
            Self::Messenger => (SAGE, SAGE_LIGHT, "新消息"),
            Self::Hydration => (SAPPHIRE, SAPPHIRE_LIGHT, "饮水提醒"),
            Self::Sedentary => (CARAMEL, CARAMEL_LIGHT, "起身活动"),
            Self::Focus => (SAGE, SAGE_LIGHT, "专注"),
            Self::Otp => (CARAMEL, CARAMEL_LIGHT, "验证码"),
            Self::Battery => (CORAL_WARN, CORAL_LIGHT, "电量预警"),
            Self::Bluetooth => (SAPPHIRE, SAPPHIRE_LIGHT, "蓝牙"),
            Self::Volume => (SAPPHIRE, SAPPHIRE_LIGHT, "音量"),
            Self::CapsLock => (CARAMEL, CARAMEL_LIGHT, "大写锁定"),
            Self::NumLock => (CARAMEL, CARAMEL_LIGHT, "数字锁定"),
            Self::ImeSwitch => (SAPPHIRE, SAPPHIRE_LIGHT, "输入法"),
            Self::PrivacyMic => (Color32::from_rgb(235, 128, 24), CARAMEL_LIGHT, "麦克风"),
            Self::PrivacyCam => (SAGE, SAGE_LIGHT, "摄像头"),
            Self::Network => (SAPPHIRE, SAPPHIRE_LIGHT, "网络状态"),
            Self::Power => (SAGE, SAGE_LIGHT, "电源状态"),
            Self::AudioDevice => (SAPPHIRE, SAPPHIRE_LIGHT, "音频输出"),
            Self::UsbDevice => (CARAMEL, CARAMEL_LIGHT, "外部设备"),
            Self::DisplayChange => (SAPPHIRE, SAPPHIRE_LIGHT, "外接显示"),
            Self::Care => (CORAL_WARN, CORAL_LIGHT, "养宠管家"),
            Self::Weather => (SAPPHIRE, SAPPHIRE_LIGHT, "天气关怀"),
            Self::Calendar => (SAPPHIRE, SAPPHIRE_LIGHT, "日程提醒"),
            Self::Todo => (SAGE, SAGE_LIGHT, "待办提醒"),
            Self::OffWork => (SAGE, SAGE_LIGHT, "下班守护"),
            Self::AiSession => (SAGE, SAGE_LIGHT, "AI 会话"),
            Self::Companion => (CARAMEL, CARAMEL_LIGHT, "进宝陪伴"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SpeechBubble {
    pub title: String,
    pub body: String,
    pub action_label: Option<String>,
    pub action: Option<BubbleAction>,
    pub remaining_secs: f64,
    pub is_messenger_alert: bool,
}

impl SpeechBubble {
    pub fn pending_kind(&self) -> Option<BubbleKind> {
        let kind = self.visual_kind();
        match kind {
            BubbleKind::Hydration | BubbleKind::Sedentary | BubbleKind::Care | BubbleKind::Todo
                if self.action.is_none() =>
            {
                None
            }
            _ => Some(kind),
        }
    }
    /// 按动作意图与语义文案推导出通知卡片的视觉主题与分类标签，保持旧版字段 100% 兼容。
    pub fn visual_kind(&self) -> BubbleKind {
        if self.is_messenger_alert || matches!(self.action, Some(BubbleAction::OpenMessenger(_))) {
            return BubbleKind::Messenger;
        }
        if matches!(self.action, Some(BubbleAction::DrinkWater)) {
            return BubbleKind::Hydration;
        }
        if matches!(self.action, Some(BubbleAction::DoStretch)) {
            return BubbleKind::Sedentary;
        }
        if matches!(self.action, Some(BubbleAction::CopyOtp(_))) {
            return BubbleKind::Otp;
        }
        if matches!(
            self.action,
            Some(BubbleAction::MarkCareTask(_)) | Some(BubbleAction::OpenDrawer(ActiveDrawer::Bowl))
        ) {
            return BubbleKind::Care;
        }
        if matches!(self.action, Some(BubbleAction::OpenCalendar(_))) {
            return BubbleKind::Calendar;
        }
        if matches!(self.action, Some(BubbleAction::CompleteTodo(_))) {
            return BubbleKind::Todo;
        }
        if matches!(
            self.action,
            Some(BubbleAction::OpenAiSession { .. } | BubbleAction::OpenAiQuota)
        ) {
            return BubbleKind::AiSession;
        }
        let t = self.title.as_str();
        if matches!(t, "蓝牙已连接" | "蓝牙已断开") {
            BubbleKind::Bluetooth
        } else if matches!(
            t,
            "音量增大" | "音量减小" | "已静音" | "已恢复声音" | "蓝牙输出音量偏低"
        ) {
            BubbleKind::Volume
        } else if t == "大写锁定" {
            BubbleKind::CapsLock
        } else if t.contains("数字锁定") || t.contains("NumLock") {
            BubbleKind::NumLock
        } else if t.contains("输入法") || t.contains("中 · 中文") || t.contains("英 · 英文") {
            BubbleKind::ImeSwitch
        } else if t.contains("麦克风") {
            BubbleKind::PrivacyMic
        } else if t.contains("摄像头") {
            BubbleKind::PrivacyCam
        } else if t.contains("网络") {
            BubbleKind::Network
        } else if t.contains("音频输出") {
            BubbleKind::AudioDevice
        } else if t.contains("U 盘") || t.contains("外部存储") {
            BubbleKind::UsbDevice
        } else if t.contains("外接显示器") {
            BubbleKind::DisplayChange
        } else if t.contains("电量偏低") || t.contains("电量仅剩") || t.contains("低电量") {
            BubbleKind::Battery
        } else if t.contains("电量已充满") || t.contains("电源") || t.contains("电池供电") {
            BubbleKind::Power
        } else if t.contains("喝水") || t.contains("温水") || t.contains("饮水") {
            BubbleKind::Hydration
        } else if t.contains("久坐")
            || t.contains("伸懒腰")
            || t.contains("肩颈")
            || t.contains("连续办公")
        {
            BubbleKind::Sedentary
        } else if t.contains("验证码") {
            BubbleKind::Otp
        } else if t.contains("电量") || t.contains("充电") {
            BubbleKind::Battery
        } else if t.contains("专注") || t.contains("休息") || t.contains("小憩") {
            BubbleKind::Focus
        } else if t.contains("护理")
            || t.contains("口粮")
            || t.contains("余粮")
            || t.contains("新粮")
            || t.contains("猫粮")
            || t.contains("驱虫")
            || t.contains("疫苗")
            || t.contains("剪指甲")
        {
            BubbleKind::Care
        } else if t.contains("天气")
            || t.contains("高温")
            || t.contains("偏热")
            || t.contains("降温")
            || t.contains("寒潮")
            || t.contains("雷")
            || t.contains("雨")
            || t.contains("大风")
        {
            BubbleKind::Weather
        } else if t.contains("下班") || t.contains("欢迎回来") {
            BubbleKind::OffWork
        } else {
            BubbleKind::Companion
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewShowcase {
    Messenger,
    Hydration,
    Sedentary,
    FocusFinished,
    MailOtp,
    LowBattery,
    CareDue,
    WeatherAlert,
    OffWork,
}

#[derive(Clone, Debug)]
pub enum StageCommand {
    RequestActivity(Activity),
    RequestSittingAction(SittingAction),
    RequestWakeStrollShowcase,
    RequestStretch,
    RequestGroom,
    ResumeAutoSchedule,
    StartFocus(u32),
    StartBreak(u32),
    StopFocus,
    DrinkWater,
    MarkCareDone(String),
    CompleteTodo(String),
    ResetFoodBag,
    ToggleCompactMode,
    SetPetDisplayMode(PetDisplayMode),
    SetStageScalePercent(i32),
    ZoomPetAtPointer {
        percent: i32,
        offset_from_anchor: Vec2,
    },
    SetEdgeDock(Option<EdgeDock>),
    ToggleEdgeDock,
    OpenSettings(Option<usize>),
    OpenSettingsSection(crate::ui::settings_view::SettingsSection),
    OpenPluginSettings(String),
    OpenMessenger(Option<UnreadItem>),
    IgnoreMessenger(Option<UnreadItem>),
    PickShelfFiles,
    MediaControl(MediaTransport),
    SetMusicPinnedSource(Option<String>),
    ToggleMusicIgnoredSource(String),
    RefreshWeather,
    CopyOtp(String),
    GenerateShareCard,
    SwitchPetPack(String),
    TestMailConnection(String),
    PollMailNow,
    NotifyCopied(&'static str),
    PasteBackClipboard(String),
    RestoreClipboardImage {
        image: ClipImage,
        paste: bool,
    },
    TriggerPreview(PreviewShowcase),
    TogglePawPanel,
    TogglePureCapsuleMode,
    OpenPawPanel(Option<PawTab>),
    ClosePawPanel,
    SetPawTab(PawTab),
    SetPawEnabledTab {
        tab: PawTab,
        enabled: bool,
    },
    ApplyPawTabPreset(Vec<PawTab>),
    SetPawTopPosition {
        top_x: f32,
        monitor: Option<usize>,
    },
    SetLyricsOffsetMs(i32),
    RetryLyricsLookup,
    EnableOnlineLyricsAndRetry,
    RefreshCalendar,
    RefreshAiQuota,
    DiscoverAiQuotaAccounts,
    SelectAiQuotaAccount(String),
    SelectAiQuotaWindow {
        account_id: String,
        window_label: String,
    },
    ToggleAiQuotaDisplayMode,
    SeedAiQuotaVerified(
        crate::assist::ai_quota::AiAccount,
        crate::assist::ai_quota::AiAccountSnapshot,
    ),
    ReviewPetReminder(crate::ui::paw_panel::PawBagPendingItem),
    ResolveReminder {
        key: String,
        action: Box<StageCommand>,
    },
    SnoozeActiveBubble,
    DismissActiveReminder,
    SnoozeReminder {
        id: String,
        secs: i64,
    },
    AcknowledgeReminder {
        id: String,
    },
    DismissReminder {
        id: String,
    },
    TriggerCatStretchOnly,
    ConfirmUserStretched,
    RecordSedentaryStand,
    UndoSedentaryStand,
    ReturnPawToCat,
    SnapPawToTop,
    SnapPawToTaskbar,
    RegenerateNoticeApiToken,
    RegenerateScriptNotifyToken,
    RegenerateMcpToken,
    CreateNamedApiToken {
        name: String,
        allow_notify: bool,
        allow_calendar_create: bool,
        allow_todo_add: bool,
        allow_todo_manage: bool,
    },
    SetNamedApiTokenPaused {
        name: String,
        paused: bool,
    },
    UpdateNamedApiTokenCaps {
        name: String,
        allow_notify: bool,
        allow_calendar_create: bool,
        allow_todo_add: bool,
        allow_todo_manage: bool,
    },
    RegenerateNamedApiToken(String),
    RevokeNamedApiToken(String),
    TestMcpConnection,
    ExportConfigBackup,
    ImportConfigBackup,
    ExportDiagnosticsZip,
    CheckForUpdates,
    StartUpdateDownload,
    CancelUpdateDownload,
    InstallDownloadedUpdate,
    ToggleFocusPause,
    SetFocusDuration {
        is_break: bool,
        mins: u32,
    },
    OpenLocalPath(String),
    SetWaterEnabled(bool),
    SetSedentaryEnabled(bool),
    SetWeatherEnabled(bool),
    SetCalendarEnabled(bool),
    SetSafeClipboardEnabled(bool),
    UndoDrinkWater,
    UpsertLocalCalendarEvent {
        uid: Option<String>,
        title: String,
        start_unix: i64,
        end_unix: Option<i64>,
        all_day: bool,
        location: String,
        reminder_choice: crate::assist::calendar::CalendarReminderChoice,
    },
    RemoveLocalCalendarEvent(String),
    SetPluginEnabled {
        plugin_id: String,
        enabled: bool,
    },
    ReloadPlugins,
    OpenPluginPanel(String),
    InvokePluginAction {
        plugin_id: String,
        action_id: String,
        payload: Option<String>,
    },
    SelectThemePack(Option<String>),
    ReloadThemePacks,
    ExportSampleThemePack,
    ToggleWirelessPin(String),
    SetStockWatchEnabled(bool),
    RefreshStockWatch,
    RequestStockKline(crate::assist::stock_watch::SecurityId),
    RequestStockKlinePeriod(
        crate::assist::stock_watch::SecurityId,
        crate::assist::stock_watch::KlinePeriod,
    ),
    RequestStockIntraday(crate::assist::stock_watch::SecurityId),
    SearchStockSecurities(String),
    AddStockWatchlist(Vec<crate::assist::stock_watch::SecurityId>),
    RemoveStockWatchlist(crate::assist::stock_watch::SecurityId),
    UpsertStockHolding(crate::assist::stock_watch::StockHolding),
    RemoveStockHolding(crate::assist::stock_watch::SecurityId),
    MoveStockWatchlist {
        id: crate::assist::stock_watch::SecurityId,
        up: bool,
    },
    PinStockToCapsule(Option<crate::assist::stock_watch::SecurityId>),
    SetStockColorScheme(crate::assist::stock_watch::StockColorScheme),
    OpenAiSession {
        provider: String,
        thread_id: String,
    },
    RefreshAiSessions,
    CopyAiSessionId(String),
    SendTestAiReminder,
    UpdateToolboxConfig(Box<crate::config::ToolboxConfig>),
    AudioMixer(crate::assist::audio_mixer::AudioMixerCommand),
    StartScreenshot {
        mode: crate::assist::screenshot::ScreenshotTriggerMode,
        delay_ms: u32,
    },
    ManagePinWindows {
        unlock_and_flash: bool,
        close_all: bool,
    },
    WindowPinAction(crate::assist::window_pin::WindowPinCommand),
    ToggleGameMode,
    ExecuteContextAction(crate::shell::context_actions::ContextAction),
    DownloadOfflineTranslateModel,
    ClearOfflineTranslateModel,
    CyclePerfTrafficPeriod,
    TogglePerfShowRemaining,
    PreviewIslandSound,
    OpenSoundsFolder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LedgeAction {
    Rest(pawkit_pet::window_perch::PerchRest),
    Walk,
}

impl StageCommand {
    pub(crate) fn ledge_action(&self) -> Option<LedgeAction> {
        use pawkit_pet::window_perch::PerchRest;
        let rest = match self {
            Self::RequestActivity(Activity::FrontSit) => PerchRest::Sit,
            Self::RequestActivity(Activity::Crouch) => PerchRest::Crouch,
            Self::RequestActivity(Activity::GroundSleep) => PerchRest::Sleep,
            Self::RequestActivity(Activity::Roll) => PerchRest::Roll,
            Self::RequestGroom => PerchRest::Groom,
            Self::TriggerCatStretchOnly => PerchRest::Stretch,
            Self::RequestSittingAction(action) => match action {
                SittingAction::PetHead => PerchRest::PetHead,
                SittingAction::Blink => PerchRest::Blink,
                SittingAction::HeadTilt => PerchRest::HeadTilt,
                SittingAction::RaisePaw => PerchRest::RaisePaw,
            },
            Self::RequestActivity(Activity::Stroll) | Self::RequestWakeStrollShowcase => {
                return Some(LedgeAction::Walk);
            }
            _ => return None,
        };
        Some(LedgeAction::Rest(rest))
    }
}

pub struct StageRenderer {
    pub(crate) pet_reminder_key: Option<String>,
    pub(crate) pet_reminder_surfaces: Option<(bool, bool)>,
    cat_tex: Option<TextureHandle>,
    edge_peek_tex: Option<(Arc<EdgePeekSprite>, TextureHandle)>,
    edge_peek_surface: Option<EdgePeekSurface>,
    uploaded_revision: u64,
    uploaded_sharpened: bool,
    prop_tex: [Option<TextureHandle>; 3],
    prop_arcs: Option<[Arc<CroppedProp>; 3]>,
    water_bowl_tex: Option<TextureHandle>,
    water_bowl_arc: Option<Arc<CroppedProp>>,
    pub todo_draft: String,
    pub todo_repeat_daily: bool,
    pub clip_search: String,
    pub yarn_subtab: u8,
    pub viewport: Option<StageViewport>,
    pub peek_along_pt: Option<f32>,
    pub peek_lean: f32,
    peek_hover_grace: f32,
    pub(crate) stowing_ground_props: bool,
    pub bed_alpha: f32,
    pub bowl_alpha: f32,
    pub water_alpha: f32,
    pub yarn_alpha: f32,
    bowl_linger: f32,
    yarn_linger: f32,
    water_show_secs: f32,
    water_bowl_world: Option<WaterBowlPlacement>,
    prop_action_feedback: Option<(Activity, f32)>,
    last_dock_mode: Option<EdgeDock>,
    last_life_time: f64,
    drag_press_origin: Option<Pos2>,
    pub native_drag_button_down: Option<bool>,
    office_desk: OfficeDesk,
    dragging_window: bool,
    edge_carry: Option<EdgeCarryPose>,
    drawer_warmup_frames: u8,
    wheel_zoom_remainder: f32,
    wheel_zoom: Option<(i32, Vec2)>,
    zoom_hover_until: f64,
    dismiss_press_latch: bool,
    pub suppress_hover_ui: bool,
    pub paw_panel: PawPanelState,
    pub work_area_px: Option<(i32, i32, i32, i32)>,
    pub desktop_paw_layout: Option<DesktopPawLayout>,
    pub hide_beside_paw: bool,
    pub paw_gesture_owns_click: bool,
    pub bubble_can_snooze: bool,
    pub emphasis_timer_secs: f32,
    bubble_was_open: bool,
    bubble_spring_t: f32,
    bubble_spring_vel: f32,
    last_drawer_open: Option<ActiveDrawer>,
    drawer_spring_t: f32,
    drawer_spring_vel: f32,
}

impl Default for StageRenderer {
    fn default() -> Self {
        Self {
            cat_tex: None,
            edge_peek_tex: None,
            edge_peek_surface: None,
            uploaded_revision: 0,
            uploaded_sharpened: false,
            prop_tex: [None, None, None],
            prop_arcs: None,
            water_bowl_tex: None,
            water_bowl_arc: None,
            todo_draft: String::new(),
            todo_repeat_daily: true,
            clip_search: String::new(),
            yarn_subtab: 0,
            viewport: None,
            peek_along_pt: None,
            peek_lean: 0.0,
            peek_hover_grace: 0.0,
            stowing_ground_props: false,
            bed_alpha: 0.0,
            bowl_alpha: 0.0,
            water_alpha: 0.0,
            yarn_alpha: 0.0,
            bowl_linger: 0.0,
            yarn_linger: 0.0,
            pet_reminder_key: None,
            pet_reminder_surfaces: None,
            water_show_secs: 0.0,
            water_bowl_world: None,
            prop_action_feedback: None,
            last_dock_mode: None,
            last_life_time: 0.0,
            drag_press_origin: None,
            native_drag_button_down: None,
            office_desk: OfficeDesk::default(),
            dragging_window: false,
            edge_carry: None,
            drawer_warmup_frames: 0,
            wheel_zoom_remainder: 0.0,
            wheel_zoom: None,
            zoom_hover_until: 0.0,
            dismiss_press_latch: false,
            suppress_hover_ui: false,
            paw_panel: PawPanelState::default(),
            work_area_px: None,
            desktop_paw_layout: None,
            hide_beside_paw: false,
            paw_gesture_owns_click: false,
            bubble_can_snooze: false,
            emphasis_timer_secs: 0.0,
            bubble_was_open: false,
            bubble_spring_t: 1.0,
            bubble_spring_vel: 0.0,
            last_drawer_open: None,
            drawer_spring_t: 1.0,
            drawer_spring_vel: 0.0,
        }
    }
}

pub struct StageFrameOutput {
    pub hit_snapshot: HitSnapshot,
    pub commands: Vec<StageCommand>,
    pub editing_text: bool,
    pub dragging_window: bool,
    pub drag_started_this_frame: bool,
    pub drag_ended_this_frame: bool,
    pub edge_carry: Option<EdgeCarryPose>,
    pub peek_animating: bool,
    pub paw_press_center_win: Option<Pos2>,
    pub paw_press_kind: Option<crate::shell::paw_physics::PawPressKind>,
}

impl StageRenderer {
    pub(crate) fn wheel_delta(ctx: &egui::Context, scale: f32) -> f32 {
        ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| {
                    let egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                    } = event
                    else {
                        return None;
                    };
                    if modifiers.command || modifiers.alt || delta.y.abs() <= delta.x.abs() {
                        return None;
                    }
                    // A Windows line event already represents a detent. Point events are in scaled UI points.
                    Some(match unit {
                        egui::MouseWheelUnit::Point => delta.y * scale / 40.0,
                        _ => delta.y,
                    })
                })
                .sum()
        })
    }

    pub(crate) fn wheel_zoom_blocks_hover(&self, ctx: &egui::Context) -> bool {
        self.wheel_zoom.is_some() || ctx.input(|input| input.time) < self.zoom_hover_until
    }

    pub fn set_office_input_frame(&mut self, input: OfficeFrame) {
        self.office_desk.set_input(input);
    }

    pub(crate) fn office_head(
        &self,
        layout: office_desk::DeskLayout,
        stage: &StageEvaluator,
        settings: &Settings,
    ) -> office_desk::OfficeHead {
        self.office_desk.head(layout, stage, settings)
    }

    pub(crate) fn office_cat_stage_point(
        &self,
        layout: office_desk::DeskLayout,
        stage: &StageEvaluator,
        settings: &Settings,
        point: Pos2,
    ) -> Option<[f64; 2]> {
        let head = self.office_desk.head(layout, stage, settings);
        self.office_desk
            .hit_cat_stage_point(layout, &head, stage, point)
    }

    pub fn trigger_gentle_emphasis(&mut self) {
        self.emphasis_timer_secs = 1.65;
    }

    pub fn clear_hover_grace(&mut self) {
        self.peek_hover_grace = 0.0;
        self.paw_panel.clear_hover_state();
    }

    pub fn note_external_drawer_dismiss(&mut self) {
        self.clear_hover_grace();
        self.dismiss_press_latch = true;
    }

    pub fn invalidate_props(&mut self) {
        self.office_desk.invalidate_paw_texture();
        self.prop_arcs = None;
        self.edge_peek_tex = None;
        self.edge_peek_surface = None;
        self.water_bowl_arc = None;
        self.water_bowl_tex = None;
        self.uploaded_revision = 0;
    }

    pub(crate) fn edge_peek_petting_point(
        &self,
        stage: &StageEvaluator,
        dock: EdgeDock,
        cursor: Pos2,
    ) -> Option<[f64; 2]> {
        let surface = self
            .edge_peek_surface
            .as_ref()
            .filter(|surface| surface.dock == dock && surface.hit(cursor))?;
        let offset = cursor - surface.rect.center();
        Some([
            stage.behavior.x + f64::from(68.0 * offset.x / surface.rect.width()),
            stage.behavior.y - 154.0 + f64::from(58.0 * offset.y / surface.rect.height()),
        ])
    }

    /// 触发水杯柔和淡入展示若干秒（用于喝水提醒弹出或点击打卡喝水时）。
    pub fn trigger_water_cup(&mut self, secs: f32) {
        self.water_show_secs = self.water_show_secs.max(secs.max(0.5));
    }

    pub fn acknowledge_prop_action(&mut self, activity: Activity) {
        self.prop_action_feedback = match activity {
            Activity::Drink | Activity::Play => Some((activity, 0.0)),
            _ => None,
        };
    }

    fn ensure_textures(&mut self, ctx: &egui::Context, stage: &StageEvaluator) {
        let sharpen = ctx.pixels_per_point() > 1.0;
        if self.cat_tex.is_none()
            || self.uploaded_revision != stage.pixels_revision
            || self.uploaded_sharpened != sharpen
        {
            let img = cat_texture_image(stage.current_pixels.as_ref(), sharpen);
            match &mut self.cat_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    self.cat_tex =
                        Some(ctx.load_texture("jinbao_pose", img, TextureOptions::LINEAR));
                }
            }
            self.uploaded_revision = stage.pixels_revision;
            self.uploaded_sharpened = sharpen;
        }

        if self.prop_arcs.is_none() {
            let arcs = [
                Arc::new(stage.atlas.props[0].clone()),
                Arc::new(stage.atlas.props[1].clone()),
                Arc::new(stage.atlas.props[2].clone()),
            ];
            for (i, p) in arcs.iter().enumerate() {
                let p_img = ColorImage {
                    size: [p.width, p.height],
                    pixels: p
                        .rgba_premul
                        .as_chunks::<4>().0.iter()
                        .map(|px| Color32::from_rgba_premultiplied(px[0], px[1], px[2], px[3]))
                        .collect(),
                };
                self.prop_tex[i] = Some(ctx.load_texture(
                    format!("jinbao_prop_{i}"),
                    p_img,
                    TextureOptions::LINEAR,
                ));
            }
            self.prop_arcs = Some(arcs);
        }

        let need_wb_upload = match (&self.water_bowl_arc, &stage.atlas.water_bowl) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, Some(_)) => true,
            (Some(_), None) => {
                self.water_bowl_arc = None;
                self.water_bowl_tex = None;
                false
            }
            (None, None) => false,
        };
        if need_wb_upload {
            if let Some(wb) = &stage.atlas.water_bowl {
                let wb_img = ColorImage {
                    size: [wb.width, wb.height],
                    pixels: wb
                        .rgba_premul
                        .as_chunks::<4>().0.iter()
                        .map(|px| Color32::from_rgba_premultiplied(px[0], px[1], px[2], px[3]))
                        .collect(),
                };
                self.water_bowl_tex = Some(ctx.load_texture(
                    "jinbao_water_bowl",
                    wb_img,
                    TextureOptions::LINEAR,
                ));
                self.water_bowl_arc = Some(wb.clone());
            }
        }
    }

    pub(crate) fn visible_desktop_viewport(
        &self,
        stage: &StageEvaluator,
        compact: bool,
    ) -> Option<StageViewport> {
        let viewport = self.viewport?;
        // The rail supplies a physical anchor. Framing an ear that leaves the display
        // would move the whole cat away from the supporting window, including its hit mask.
        if self.dragging_window || stage.window_perch.is_some_and(|pet| pet.on_rail()) {
            return Some(viewport);
        }
        let Some((left, top, right, bottom)) = stage.current_mask.opaque_bounds_uv() else {
            return Some(viewport);
        };
        let [display_x, display_y] = stage.display_position();
        let x = display_x as f32 - 160.0 + if compact { COMPACT_X_OFFSET } else { 0.0 };
        let y = display_y as f32 - 300.0 + STAGE_Y_OFFSET;
        let bounds = Rect::from_min_max(
            Pos2::new(x + left * 320.0, y + top * 320.0),
            Pos2::new(x + right * 320.0, y + bottom * 320.0),
        );
        let bounds = self
            .nearby_prop_world_bounds(stage, compact)
            .map_or(bounds, |props| bounds.union(props));
        Some(viewport.keep_pet_visible(bounds))
    }

    pub(crate) fn prop_station_visibility(
        &self,
        stage: &StageEvaluator,
        compact: bool,
        horizontal: Option<(f32, f32)>,
    ) -> [bool; 3] {
        if self.stowing_ground_props && self.ground_props_stowed() {
            return [false; 3];
        }
        let (_, food, _, yarn) = placed_prop_world_rects(stage, compact);
        let on_screen = |rect: Rect| {
            horizontal.is_none_or(|(left, right)| rect.min.x < right && rect.max.x > left)
        };
        [
            self.bowl_alpha > 0.01 && on_screen(food),
            self.water_alpha > 0.01
                && self
                    .water_bowl_world
                    .is_some_and(|bowl| bowl.compact == compact && bowl.at_station && on_screen(bowl.world)),
            stage.play_ball_in_motion() || (self.yarn_alpha > 0.01 && on_screen(yarn)),
        ]
    }

    pub(crate) fn nearby_prop_world_bounds(
        &self,
        stage: &StageEvaluator,
        compact: bool,
    ) -> Option<Rect> {
        if self.stowing_ground_props && self.ground_props_stowed() {
            return None;
        }
        let (bed, food, water_station, yarn) = placed_prop_world_rects(stage, compact);
        let behavior = &stage.behavior;
        let uses = |activity| behavior.current == activity || behavior.desired == activity;
        let visible_water = self
            .water_bowl_world
            .filter(|bowl| bowl.compact == compact)
            .map_or(water_station, |bowl| bowl.world);
        let compact_offset = if compact { COMPACT_X_OFFSET } else { 0.0 };
        let yarn_extent = if stage.atlas.clips["play"].frame_count() == 8 {
            let home_x =
                (behavior.prop_station_x(Activity::Play) + PLAY_BALL_REST_OFFSET_X) as f32
                    + compact_offset;
            let home = yarn.translate(Vec2::new(home_x - yarn.center().x, 0.0));
            home.union(home.translate(Vec2::new(PLAY_BALL_MAX_OFFSET_X as f32, 0.0)))
        } else {
            yarn
        };
        let cat_x = behavior.x as f32 + compact_offset;
        let span = StageViewport::BESIDE_PAW_HALF_SPAN;
        [
            (self.bed_alpha > 0.01 || (behavior.use_bed_prop && uses(Activity::BedSleep)))
                .then_some(bed),
            (self.bowl_alpha > 0.01 || uses(Activity::Eat)).then_some(food),
            (uses(Activity::Drink) || behavior.drinking_active).then_some(water_station),
            (self.water_alpha > 0.01).then_some(visible_water),
            (self.yarn_alpha > 0.01 || uses(Activity::Play) || stage.play_ball_in_motion())
                .then_some(yarn_extent),
        ]
        .into_iter()
        .flatten()
        // Do not stretch the overlay across the screen for distant stations.
        .filter(|rect| rect.min.x >= cat_x - span && rect.max.x <= cat_x + span)
        .reduce(|bounds, rect| bounds.union(rect))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        ctx: &egui::Context,
        now: DateTime<Local>,
        stage: &StageEvaluator,
        settings: &Settings,
        daily: &mut DailyState,
        pomo: Pomodoro,
        sedentary_secs: f64,
        weather: &WeatherPairSnapshot,
        clip_svc: &SafeClipboardService,
        mail_snap: &MailStatusSnapshot,
        unreads: &[UnreadItem],
        media: Option<&MediaSnapshot>,
        bt_devices: &[BtDevice],
        lyrics: Option<&LyricsSnapshot>,
        calendar: Option<&CalendarSnapshot>,
        active_drawer: &mut Option<ActiveDrawer>,
        bubble: &mut Option<SpeechBubble>,
        cursor_in_window: Option<Pos2>,
    ) -> StageFrameOutput {
        let skin = crate::ui::theme::resolve_effective_desktop_skin(
            ctx,
            settings,
            (now.hour() * 60 + now.minute()) as u16,
            crate::ui::theme::system_prefers_dark(ctx),
        );
        set_desktop_skin(ctx, skin);
        self.ensure_textures(ctx, stage);
        self.paw_panel
            .prepare_frame(settings, media.is_some_and(|m| m.playing));
        let music_title = media.filter(|m| m.playing).map(|m| m.title.as_str());
        let ppp = ctx.pixels_per_point();
        let ui_s = stage_ui_scale(settings.stage_scale);
        let peek_s = ui_s.min(1.40);
        let docked = settings.edge_dock;
        let compact = settings.compact_mode;
        let is_narrow = compact || docked.is_some();
        let had_drawer_at_start = active_drawer.is_some();
        let base_ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
        let viewport = if docked.is_some() {
            self.viewport
        } else {
            self.visible_desktop_viewport(stage, compact)
        };
        let (stage_w, stage_h, ox, oy, cam_shift) = match (docked, viewport) {
            (Some(_), Some(vp)) => (vp.width, vp.height, base_ox, STAGE_Y_OFFSET, Vec2::ZERO),
            (None, Some(vp)) => (
                vp.width,
                vp.height,
                base_ox - vp.cam_x,
                STAGE_Y_OFFSET - vp.cam_y,
                Vec2::new(vp.cam_x, vp.cam_y),
            ),
            _ => (
                if is_narrow {
                    COMPACT_STAGE_W
                } else {
                    FULL_STAGE_W
                },
                COMPACT_STAGE_H,
                base_ox,
                STAGE_Y_OFFSET,
                Vec2::ZERO,
            ),
        };
        let dock_sprite = docked.and_then(|dock| stage.atlas.edge_peek_sprite(dock));
        if let Some(sprite) = dock_sprite {
            if self
                .edge_peek_tex
                .as_ref()
                .is_none_or(|(old, _)| !Arc::ptr_eq(old, sprite))
            {
                let pixels = &sprite.image;
                let color = ColorImage::from_rgba_premultiplied(
                    [pixels.width, pixels.height],
                    &pixels.rgba_premul,
                );
                self.edge_peek_tex = Some((
                    sprite.clone(),
                    ctx.load_texture("jinbao_edge_peek", color, TextureOptions::LINEAR),
                ));
            }
        }
        self.edge_peek_surface = None;

        let dt_anim = if self.last_life_time > 0.0 && stage.life_time >= self.last_life_time {
            (stage.life_time - self.last_life_time).clamp(0.001, 0.1) as f32
        } else {
            1.0 / 60.0
        };
        self.last_life_time = stage.life_time;

        if docked != self.last_dock_mode {
            self.last_dock_mode = docked;
            self.wheel_zoom_remainder = 0.0;
            self.wheel_zoom = None;
            self.zoom_hover_until = 0.0;
            self.peek_lean = 0.0;
            self.peek_hover_grace = 0.0;
        }

        let mut ui_rects_px: Vec<(i32, i32, i32, i32)> = Vec::new();
        let mut prop_hits: Vec<PropHitBox> = Vec::new();
        let mut commands: Vec<StageCommand> = Vec::new();
        let mut editing_text = false;
        let mut peek_animating = false;

        let hovered_files_count = ctx.input(|i| i.raw.hovered_files.len());
        let pointer_down = ctx.input(|i| i.pointer.primary_down());
        let pointer_pressed = ctx.input(|i| i.pointer.primary_pressed());
        let pointer_released = ctx.input(|i| i.pointer.primary_released());
        let secondary_clicked = ctx.input(|i| i.pointer.secondary_clicked());
        let drag_threshold_crossed = pointer_down
            && self
                .drag_press_origin
                .zip(cursor_in_window)
                .is_some_and(|(origin, cursor)| cursor.distance(origin) > 5.5);
        // The transparent shape can move out from under the cursor during a drag.
        // Use the native button state after the gesture has already started.
        let drag_button_down = if self.dragging_window && !pointer_released {
            self.native_drag_button_down.unwrap_or(pointer_down)
        } else {
            pointer_down
        };
        let dragging_now = drag_button_down && (self.dragging_window || drag_threshold_crossed);
        let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h));
        let edge_carry = if docked.is_some() && (self.dragging_window || dragging_now) {
            let pose = self.edge_carry.get_or_insert_with(|| {
                EdgeCarryPose::new(
                    stage_bounds,
                    &stage.current_mask,
                    stage.current_pose_face_u(),
                )
            });
            Some(*pose)
        } else {
            None
        };

        let [display_x, display_y] = stage.display_position();
        let mut sprite_origin = Pos2::new(
            display_x as f32 - 160.0 + ox,
            display_y as f32 - 300.0 + oy,
        );
        if stage.window_perch.is_some_and(|pet| pet.resting()) {
            // Translation of a resting sprite should keep fur on the same sampling grid.
            // Leave gait interpolation, the physical size and the texture filter intact.
            sprite_origin.x = (sprite_origin.x * ppp).round() / ppp;
            sprite_origin.y = (sprite_origin.y * ppp).round() / ppp;
        }
        let cat_rect = Rect::from_min_size(sprite_origin, Vec2::new(320.0, 320.0));
        let cat_win_x = display_x as f32 + ox;
        let is_water_bubble = bubble
            .as_ref()
            .is_some_and(|b| matches!(b.action, Some(BubbleAction::DrinkWater)));
        let PropRects {
            bed_rect,
            bowl_rect,
            water_bowl_rect,
            yarn_rect,
        } = self.update_prop_rects_and_alphas(
            PropAlphaInput {
                stage,
                settings,
                docked,
                compact,
                stage_w,
                oy,
                cam_shift,
                cat_win_x,
                dt_anim,
                active_drawer: *active_drawer,
                is_water_bubble,
            },
            &mut peek_animating,
        );

        let mut paw_avoid_rects: Vec<Rect> = Vec::new();
        if self.bowl_alpha > 0.15 {
            paw_avoid_rects.push(bowl_rect);
        }
        if self.water_alpha > 0.15 {
            paw_avoid_rects.push(water_bowl_rect);
        }
        if self.yarn_alpha > 0.15 {
            paw_avoid_rects.push(yarn_rect);
        }
        let ground_in_win_desktop = 286.0 + oy;
        let office_scene = office_desk::visible_layout(
            settings,
            stage,
            stage_bounds,
            cat_win_x,
            ground_in_win_desktop,
            hovered_files_count > 0,
        );
        if let Some(desk) = office_scene {
            self.office_desk.prepare_bow(ctx, stage, settings);
            if !dragging_now && !self.dragging_window {
                peek_animating |=
                    self.office_desk
                        .advance(desk, dt_anim, settings.paw_reduce_motion);
            }
        } else {
            self.office_desk.reset_motion();
        }
        let office_head = office_scene.map(|desk| self.office_head(desk, stage, settings));
        let office_head = office_head.as_ref();

        // 桌宠不再头顶常驻悬浮图标徽章；有新提醒时通过一句话气泡提醒，未读列表保留在百宝袋。
        let _ = unreads;
        let has_pet_items = false;

        // 1. 铺设完全透明的全画布底层，绘制进宝、按需道具、贴边探头与交互采集
        let StageCanvasOutput {
            hit_cat_rect,
            hit_cat_mask,
            visual_extra_rects_px,
            paw_cat_mask_rect,
            dock_paw_anchor,
            visible_cat_rect,
            clicked_prop,
            clicked_cat,
            double_clicked_cat,
            mut over_dock_or_prop,
            drawer_anchor_bar,
            near_cat_for_paw,
        } = self.render_stage_canvas(
            ctx,
            StageCanvasInput {
                stage,
                settings,
                daily: &*daily,
                pomo,
                skin: &skin,
                music_title,
                ppp,
                ui_s,
                peek_s,
                docked,
                compact,
                stage_w,
                stage_h,
                ox,
                oy,
                stage_bounds,
                dt_anim,
                hovered_files_count,
                pointer_released,
                secondary_clicked,
                edge_carry,
                dock_sprite,
                cat_rect,
                cat_win_x,
                bed_rect,
                bowl_rect,
                water_bowl_rect,
                yarn_rect,
                ground_in_win_desktop,
                office_scene,
                office_head,
                has_pet_items,
                has_active_drawer: active_drawer.is_some(),
                has_bubble: bubble.is_some(),
                cursor_in_window,
            },
            &mut ui_rects_px,
            &mut prop_hits,
            &mut paw_avoid_rects,
            &mut peek_animating,
        );

        // 1b. 猫爪软垫按钮、精简音乐栏与展开态多功能面板（严格登记命中矩形并屏蔽猫身误触）
        let paw_open_before = self.paw_panel.open;
        let rightward_travel = stage.behavior.remaining_rightward_travel();
        let approaching_right_edge = rightward_travel > 0.0
            && !is_narrow
            && self.work_area_px.is_some_and(|work_area| {
                let (cat_px, _) = resolved_cat_screen_anchor(
                    settings.full_pos,
                    stage.behavior.x as f32,
                    false,
                    ppp,
                    work_area,
                );
                let beside_room = StageViewport::BESIDE_PAW_HALF_SPAN;
                let room_left = (cat_px - work_area.0) as f32 / ppp;
                let room_right_at_destination =
                    (work_area.2 - cat_px) as f32 / ppp - rightward_travel;
                room_left >= beside_room && room_right_at_destination < beside_room
            });
        crate::ui::paw_panel::set_active_mail_status(ctx, mail_snap);
        crate::ui::paw_panel::set_active_bt_devices(ctx, bt_devices);
        let paw_out = self.paw_panel.render_desktop_paw(
            ctx,
            PawDesktopInput {
                now,
                settings,
                daily,
                pomo,
                sedentary_secs,
                weather,
                clip_svc,
                recent_otps: &mail_snap.recent_otps,
                media,
                lyrics,
                calendar,
                unreads,
                active_bubble_kind: bubble.as_ref().and_then(SpeechBubble::pending_kind),
                floating_owns_paw: self.hide_beside_paw || edge_carry.is_some(),
                gesture_owns_click: self.paw_gesture_owns_click,
                stage_bounds: Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h)),
                cat_win_x,
                cat_world_x: stage.behavior.x as f32 + base_ox,
                cam_shift,
                cat_rect,
                visible_cat_rect,
                cat_mask_rect: paw_cat_mask_rect,
                cat_mask: &hit_cat_mask,
                dock_paw_anchor,
                roll_clearance: stage.behavior.current == Activity::Roll
                    || stage.behavior.desired == Activity::Roll,
                cat_at_rest: stage.behavior.phase == Phase::Rest && !paw_open_before,
                ground_in_win: ground_in_win_desktop,
                docked,
                near_cat: near_cat_for_paw,
                paw_avoid_rects: &paw_avoid_rects,
                desktop_paw_layout: self.desktop_paw_layout,
                approaching_right_edge,
                work_area_px: self.work_area_px,
                ppp,
                cursor_in_window,
                pointer_pressed,
                pointer_down,
                hover_suppressed: self.suppress_hover_ui && active_drawer.is_none(),
                dt_anim,
                life_time: stage.life_time as f32,
                ui_s,
            },
        );
        for r in &paw_out.interactive_rects {
            if r.is_positive() {
                ui_rects_px.push(rect_to_px(*r, ppp));
            }
        }
        editing_text |= paw_out.editing_text;
        peek_animating |= paw_out.animating;
        self.dismiss_press_latch |= paw_out.dismiss_press_latch;
        commands.extend(paw_out.commands);
        if !paw_open_before && self.paw_panel.open {
            *active_drawer = None;
        }
        if paw_out.pointer_over_paw_ui {
            over_dock_or_prop = true;
        }
        let paw_press_center_win = paw_out.paw_pressed_center_win;
        let paw_press_kind = paw_out.paw_pressed_kind;

        let area_stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(stage_w, stage_h));
        let reminder_cat_rect = if bubble.is_some() {
            hit_cat_mask
                .opaque_bounds_uv()
                .map(|(left, top, right, bottom)| {
                    let point = |u, v| {
                        paw_cat_mask_rect.min
                            + Vec2::new(
                                u * paw_cat_mask_rect.width(),
                                v * paw_cat_mask_rect.height(),
                            )
                    };
                    Rect::from_min_max(point(left, top), point(right, bottom))
                        .intersect(area_stage_bounds)
                })
                .filter(|rect| rect.is_positive())
                .unwrap_or(visible_cat_rect)
        } else {
            visible_cat_rect
        };

        // 2. 头顶提醒对话气泡（非遮挡锚点布局、动画与动作分发）
        let _speech_rect = self.render_speech_bubble(
            ctx,
            BubbleRenderInput {
                stage,
                settings,
                daily: &*daily,
                skin: &skin,
                docked,
                stage_w,
                stage_h,
                cat_win_x,
                cam_shift,
                paw_cat_mask_rect,
                reminder_cat_rect,
                office_scene_active: office_scene.is_some(),
                edge_carry_active: edge_carry.is_some(),
                area_stage_bounds,
                ui_s,
                ppp,
                dt_anim,
            },
            bubble,
            active_drawer,
            &mut commands,
            &mut ui_rects_px,
            &mut peek_animating,
        );

        // 3. 三大弹出式温馨抽屉（桌宠互动 / 饮水与养宠管家 / 收纳与待办）
        self.render_active_drawer(
            ctx,
            DrawerRenderInput {
                now,
                stage,
                settings,
                weather,
                clip_svc,
                mail_snap,
                skin: &skin,
                docked,
                is_narrow,
                stage_w,
                stage_h,
                cat_win_x,
                visible_cat_rect,
                office_scene,
                drawer_anchor_bar,
                edge_carry_active: edge_carry.is_some(),
                over_dock_or_prop,
                pointer_pressed,
                cursor_in_window,
                ui_s,
                ppp,
                dt_anim,
            },
            daily,
            active_drawer,
            &mut commands,
            &mut ui_rects_px,
            &mut editing_text,
            &mut peek_animating,
        );

        // 处理道具点击切换抽屉与贴边探头点击互动（猫爪/面板交互区严格屏蔽猫身与道具误触）
        if !self.dismiss_press_latch
            && !paw_out.pointer_over_paw_ui
            && (self.hide_beside_paw || !self.paw_panel.open)
        {
            if let Some(d) = clicked_prop {
                self.paw_panel.close();
                *active_drawer = if *active_drawer == Some(d) {
                    None
                } else {
                    Some(d)
                };
            } else if double_clicked_cat && !had_drawer_at_start {
                if docked.is_some() {
                    commands.push(StageCommand::SetEdgeDock(None));
                } else {
                    commands.push(StageCommand::OpenSettings(None));
                }
            } else if clicked_cat
                && docked.is_none()
                && active_drawer.is_none()
                && !had_drawer_at_start
            {
                *bubble = Some(SpeechBubble {
                    title: "喵".into(),
                    body: String::new(),
                    action_label: Some("桌宠互动".into()),
                    action: Some(BubbleAction::OpenDrawer(ActiveDrawer::Bed)),
                    remaining_secs: 4.5,
                    is_messenger_alert: false,
                });
            }
        }

        // 4. 窗口左键按住拖拽判定（避开抽屉与气泡按钮，拖动超过 5pt 丝滑移动进宝舞台）
        let drag_started_this_frame = dragging_now && !self.dragging_window;
        let drag_ended_this_frame = !drag_button_down && self.dragging_window;
        let in_interactive_card = cursor_in_window.is_some_and(|cpos| {
            let px = (cpos.x * ppp).round() as i32;
            let py = (cpos.y * ppp).round() as i32;
            ui_rects_px
                .iter()
                .any(|&(l, t, r, b)| px >= l && px < r && py >= t && py < b)
        });

        if pointer_pressed && !in_interactive_card && !self.dismiss_press_latch {
            self.drag_press_origin = cursor_in_window.filter(|point| {
                office_scene.zip(office_head).is_none_or(|(desk, head)| {
                    self.office_desk
                        .contains_pet_or_desk(desk, head, stage, *point)
                })
            });
        }
        self.dragging_window = dragging_now;
        if dragging_now {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        if drag_ended_this_frame || (!pointer_down && !dragging_now) {
            self.drag_press_origin = None;
            self.edge_carry = None;
            self.dismiss_press_latch = false;
        }

        // 若外部正在拖拽文件到进宝上方，临时把进宝周身接收区扩展进非穿透区以确保 OLE 顺利投递
        if hovered_files_count > 0 {
            if let Some((l, t, r, b)) = hit_cat_mask.opaque_bounds_uv() {
                let cat_point = |x, y| {
                    hit_cat_rect.min
                        + Vec2::new(hit_cat_rect.width() * x, hit_cat_rect.height() * y)
                };
                let drop_target = Rect::from_min_max(cat_point(l, t), cat_point(r, b))
                    .expand(12.0)
                    .intersect(stage_bounds);
                if drop_target.is_positive() {
                    ui_rects_px.push(rect_to_px(drop_target, ppp));
                }
            }
        }

        let _ = reminder_cat_rect;

        let mut hit_cat_mask = hit_cat_mask;
        if let Some(desk) = office_scene {
            self.office_desk
                .stamp_paws_into_mask(desk, hit_cat_rect, &mut hit_cat_mask);
            if let Some((paw_rect, paw_mask)) = self.office_desk.paw_hit_box(desk) {
                if !hit_cat_rect.contains_rect(paw_rect) {
                    prop_hits.push(PropHitBox {
                        rect_px: rect_to_px(paw_rect, ppp),
                        prop: Some(paw_mask),
                    });
                }
            }
        }

        let hit_snapshot = HitSnapshot {
            hidden: false,
            ui_rects_px,
            visual_extra_rects_px,
            cat_rect_px: rect_to_px(hit_cat_rect, ppp),
            cat_mask: hit_cat_mask,
            caption_buttons_px: None,
            caption_yield: false,
            props: prop_hits,
            glass_blur_pieces: take_glass_blur_pieces(ctx),
            morphing: false,
        };

        let smooth_zoom = !settings.paw_reduce_motion;
        if !smooth_zoom || self.dragging_window {
            self.wheel_zoom = None;
        }
        let wheel_cursor = cursor_in_window
            .or_else(|| ctx.pointer_hover_pos())
            .filter(|p| {
                let x = (p.x * ppp).floor() as i32;
                let y = (p.y * ppp).floor() as i32;
                let over_zoom_target = match office_scene.zip(office_head) {
                    Some((desk, head)) => {
                        !hit_snapshot.contains_ui_px(x, y)
                            && (hit_snapshot.contains_cat_px(x, y, 0)
                                || self.office_desk.contains_pet_or_desk(desk, head, stage, *p))
                    }
                    None => {
                        hit_snapshot.contains_cat_px(x, y, 0)
                            && !hit_snapshot.contains_ui_or_prop_px(x, y)
                    }
                };
                !self.dragging_window
                    && edge_carry.is_none()
                    && !editing_text
                    && over_zoom_target
                    && !ctx.input(|input| input.pointer.any_down())
            });
        if let Some(cursor) = wheel_cursor {
            let delta = Self::wheel_delta(ctx, settings.stage_scale);
            if delta.is_finite() {
                self.wheel_zoom_remainder += delta;
                let steps = self.wheel_zoom_remainder.trunc() as i32;
                self.wheel_zoom_remainder = self.wheel_zoom_remainder.fract();
                let current = self.wheel_zoom.map_or_else(
                    || settings.stage_scale_percent(),
                    |(target, _)| target,
                );
                let range = Settings::STAGE_SCALE_RANGE;
                let max_steps = (*range.end() - *range.start()) / Settings::STAGE_SCALE_STEP;
                let target = (current
                    + steps.clamp(-max_steps, max_steps) * Settings::STAGE_SCALE_STEP)
                    .clamp(*range.start(), *range.end());
                if (target == *range.start() && delta < 0.0)
                    || (target == *range.end() && delta > 0.0)
                {
                    self.wheel_zoom_remainder = 0.0;
                }
                if target != current {
                    let anchor =
                        dock_paw_anchor.unwrap_or(Pos2::new(cat_win_x, ground_in_win_desktop));
                    let offset = self.wheel_zoom.map_or(cursor - anchor, |(_, pivot)| pivot);
                    self.zoom_hover_until = ctx.input(|input| input.time) + 0.18;
                    ctx.request_repaint_after(std::time::Duration::from_millis(180));
                    if smooth_zoom {
                        self.wheel_zoom = Some((target, offset));
                    } else {
                        commands.push(StageCommand::ZoomPetAtPointer {
                            percent: target,
                            offset_from_anchor: offset,
                        });
                    }
                }
            }
        } else {
            self.wheel_zoom_remainder = 0.0;
        }
        if let Some((target, offset_from_anchor)) = self.wheel_zoom {
            let current = settings.stage_scale_percent();
            // Keep one screen pivot while spreading wheel detents across small native frames.
            let next = current + (target - current).clamp(-2, 2);
            if next != current {
                commands.push(StageCommand::ZoomPetAtPointer {
                    percent: next,
                    offset_from_anchor,
                });
            }
            if next == target {
                self.wheel_zoom = None;
            } else {
                peek_animating = true;
            }
        }

        StageFrameOutput {
            hit_snapshot,
            commands,
            editing_text,
            dragging_window: self.dragging_window,
            drag_started_this_frame,
            drag_ended_this_frame,
            edge_carry,
            peek_animating,
            paw_press_center_win,
            paw_press_kind,
        }
    }
}

/// 计算独立静止物件（猫窝、食碗、爪印水碗、绿毛线球）的窗口逻辑坐标矩形。
/// 猫窝、食碗与水碗严格锚定在各自独立工位，猫咪在舞台上任意移动时物件坐标保持 `0.0px` 零漂移。
pub fn stationary_prop_rects(compact: bool, ball_x: f64) -> (Rect, Rect, Rect, Rect) {
    let stage_w = if compact {
        COMPACT_STAGE_W
    } else {
        FULL_STAGE_W
    };
    let ox = if compact { COMPACT_X_OFFSET } else { 0.0 };
    let oy = STAGE_Y_OFFSET;

    let bed_rect = Rect::from_min_size(Pos2::new(17.0, 186.0 + oy), Vec2::new(246.0, 100.0));

    let eat_station_win_x = if compact {
        140.0 + ox
    } else {
        EAT_STATION_X as f32 + ox
    };
    // 饭碗以猫嘴位置为准，碗口落在低头吃饭画格的前方。
    let bowl_min_x = (eat_station_win_x + 21.0).clamp(16.0, stage_w - 84.0);
    let bowl_rect =
        Rect::from_min_size(Pos2::new(bowl_min_x, 264.0 + oy), Vec2::new(72.0, 35.0));

    let water_station_win_x = if compact {
        140.0 + ox
    } else {
        WATER_STATION_X as f32 + ox
    };
    let wb_min_x = (water_station_win_x - 47.5).clamp(16.0, stage_w - 76.0);
    let water_bowl_rect =
        // Source-space origin (90, 221) puts the water under the lap at (113.5, 229).
        Rect::from_min_size(Pos2::new(wb_min_x, 262.25 + oy), Vec2::new(60.0, 35.0));

    let yarn_min_x = (ball_x as f32 + ox - PLAY_BALL_DIAMETER * 0.5)
        .clamp(12.0, stage_w - PLAY_BALL_DIAMETER - 12.0);
    let yarn_rect = Rect::from_min_size(
        Pos2::new(yarn_min_x, 286.0 + oy - PLAY_BALL_DIAMETER),
        Vec2::splat(PLAY_BALL_DIAMETER),
    );

    (bed_rect, bowl_rect, water_bowl_rect, yarn_rect)
}

/// 根据当前舞台活跃程度返回自适应帧间隔（兼顾 60fps 零抖动丝滑走动/顺毛与 <0.3% 静息 CPU）。
/// 返回 `Duration::ZERO` 表示需要立即连续推进 60Hz 动画帧（不走粗糙系统定时器等待）。
pub fn recommended_repaint_interval(
    stage: &StageEvaluator,
    has_bubble: bool,
    has_drawer: bool,
    pomo: Pomodoro,
    dragging: bool,
) -> std::time::Duration {
    use std::time::Duration;
    if dragging
        || stage.hand_visible
        || stage.touch_busy()
        || stage.gaze_busy()
        || stage.behavior.phase != Phase::Rest
        || stage.rest_clip_animating()
    {
        // 走路、转身、起身、伸懒腰、抚摸形变、眼神歪头跟随、拖拽窗口以及静息动态段：零定时器抖动满帧 60Hz/165Hz
        Duration::ZERO
    } else if has_drawer || has_bubble || pomo.is_running() {
        // 抽屉交互或番茄倒计时显示中：30fps
        Duration::from_millis(33)
    } else {
        match stage.behavior.rest_clip() {
            "crouch" => Duration::from_millis(160), // 5.6s 趴卧轻呼吸 ~6fps 丝滑且近乎零功耗
            "sleep" => Duration::from_millis(160),  // 4.8s 呼吸起伏 ~6fps 足够丝滑且超低功耗
            _ => Duration::from_millis(180),        // 静息保持段（即将进入动态窗口前 220ms 自动切回满帧）
        }
    }
}
