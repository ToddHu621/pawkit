//! 顶部灵动胶囊与刘海形态单元测试套件。

use super::ai_widgets::*;
use super::layout::*;
use super::mini_widgets::*;
use super::surface_paint::*;
use super::super::*;
use super::*;
use crate::assist::bluetooth::BtDevice;

mod ai_capsule;
mod ai_notice_preview;
mod layout_notch;
mod notices_hud;
mod widgets;

fn count_capsule_red_dots(shapes: &[egui::epaint::ClippedShape]) -> usize {
    fn walk(shape: &egui::Shape) -> usize {
        match shape {
            egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48) => 1,
            egui::Shape::Vec(children) => children.iter().map(walk).sum(),
            _ => 0,
        }
    }
    shapes.iter().map(|cs| walk(&cs.shape)).sum()
}

fn has_small_filled_circle_with_color(
    shapes: &[egui::epaint::ClippedShape],
    color: Color32,
    max_radius: f32,
) -> bool {
    fn walk(shape: &egui::Shape, color: Color32, max_radius: f32) -> bool {
        match shape {
            egui::Shape::Circle(c) if c.fill == color && c.radius <= max_radius => true,
            egui::Shape::Vec(children) => {
                children.iter().any(|ch| walk(ch, color, max_radius))
            }
            _ => false,
        }
    }
    shapes
        .iter()
        .any(|cs| walk(&cs.shape, color, max_radius))
}

fn build_ai_quota_snapshot(
    account_id: &str,
    remaining_pct: f32,
    reset_at_ts: Option<i64>,
    updated_at_ts: i64,
) -> crate::assist::ai_quota::AiQuotaStateSnapshot {
    use crate::assist::ai_quota::{
        AiAccountSnapshot, AiAccountStatus, AiQuotaStateSnapshot, AiQuotaWindow,
    };
    let mut snap = AiQuotaStateSnapshot::default();
    snap.statuses.insert(
        account_id.to_owned(),
        AiAccountStatus::Live(AiAccountSnapshot {
            plan: "Pro".into(),
            updated_at_ts,
            windows: vec![AiQuotaWindow {
                label: "5h".into(),
                window_secs: Some(18_000),
                remaining_pct,
                reset_at_ts,
                count_detail: None,
            }],
            wallet: None,
            local_tokens: None,
        }),
    );
    snap
}

fn make_ai_quota_test_settings(account_id: &str, threshold_pct: u8, remind: bool) -> Settings {
    use crate::assist::ai_quota::{AiAccount, AiProvider};
    let mut settings = Settings {
        paw_anchor_mode: PawAnchorMode::TopFixed,
        paw_visibility: PawVisibility::Always,
        paw_reduce_motion: true,
        paw_treasure_bag_events: false,
        capsule_show_clock: true,
        capsule_show_ai_quota: true,
        capsule_show_wireless: false,
        capsule_show_weather: false,
        capsule_show_battery: false,
        capsule_show_stock: false,
        ..Settings::default()
    };
    settings.ai_quota.enabled = true;
    settings.ai_quota.low_quota_remind = remind;
    settings.ai_quota.low_quota_threshold_pct = threshold_pct;
    settings.ai_quota.selected_account_id = account_id.to_owned();
    settings.ai_quota.accounts = vec![AiAccount {
        id: account_id.to_owned(),
        provider: AiProvider::Codex,
        alias: "Codex".into(),
        ..AiAccount::default()
    }];
    settings
}

#[allow(clippy::too_many_arguments)]
fn run_ai_quota_top_frame(
    ctx: &egui::Context,
    panel: &mut PawPanelState,
    settings: &Settings,
    daily: &mut DailyState,
    now: DateTime<Local>,
    weather: &WeatherPairSnapshot,
    clip_svc: &SafeClipboardService,
    cursor: Option<Pos2>,
    pressed: Option<bool>,
    t: f64,
) -> (egui::FullOutput, PawFrameOutput) {
    use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
    let placement = resolve_top_paw_canvas(
        0.5,
        Some(0),
        &[MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }],
    );
    let screen = Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(placement.win_w_pt, placement.win_h_pt),
    );
    let mut events = Vec::new();
    if let Some(pos) = cursor {
        events.push(egui::Event::PointerMoved(pos));
        if let Some(is_down) = pressed {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: is_down,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    let mut paw_out = PawFrameOutput::default();
    let full = ctx.run(
        egui::RawInput {
            screen_rect: Some(screen),
            events,
            time: Some(t),
            ..Default::default()
        },
        |ctx| {
            paw_out = panel.render_top_fixed(
                ctx,
                TopFixedPawInput {
                    now,
                    settings,
                    daily,
                    pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0,
                    weather,
                    clip_svc,
                    recent_otps: &[],
                    media: None,
                    lyrics: None,
                    calendar: None,
                    unreads: &[],
                    active_bubble_kind: None,
                    gesture_owns_click: false,
                    is_top_fixed_mode: true,
                    top_presents: false,
                    placement,
                    cursor_in_window: cursor,
                    pointer_pressed: pressed == Some(true),
                    pointer_down: pressed == Some(true),
                    dt_anim: 0.05,
                    life_time: t as f32,
                },
            );
        },
    );
    (full, paw_out)
}
