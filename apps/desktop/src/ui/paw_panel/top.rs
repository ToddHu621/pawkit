//! 固定在屏幕顶部或自由悬浮的百宝袋视口。

use super::bag_events::{CompactHudTone, CompactHudVisual};
use super::*;
use crate::assist::ai_quota::{AiDisplayMode, AiProvider};
use crate::assist::bluetooth::BtDevice;
use crate::assist::stock_watch::{
    DataFreshness, QuoteStatus, SecurityId, StockColorScheme, StockStateSnapshot, TradingSession,
    DEFAULT_INDICES,
};
use crate::config::CapsuleWidget;
use crate::ui::island_paint;
use crate::ui::theme::{linear_premul, linear_scale_alpha, tfont_w};
use chrono::Datelike;
use pawkit_core::WidgetTone;
use std::f32::consts::{FRAC_PI_2, TAU};

const NOTICE_ICON_WIDTH: f32 = 26.0;
const NOTICE_GAP: f32 = 4.0;
const CAPSULE_EDGE_INSET: f32 = 11.0;
const COMPACT_HUD_MIN_WIDTH: f32 = 168.0;
const COMPACT_HUD_MAX_WIDTH: f32 = 268.0;
const COMPACT_VOLUME_HUD_WIDTH: f32 = 216.0;

struct CapsuleExtras<'a> {
    weather: &'a WeatherPairSnapshot,
    bt_devices: &'a [BtDevice],
    sys_bat: Option<(u8, bool)>,
    ai_quota_snapshot: Option<&'a crate::assist::ai_quota::AiQuotaStateSnapshot>,
    ai_low_quota_acked: Option<&'a std::collections::HashMap<String, Option<i64>>>,
    ai_selected_windows: Option<&'a std::collections::HashMap<String, String>>,
    ai_sessions_snapshot: Option<&'a crate::assist::ai_sessions::AgentSessionSnapshot>,
    ai_session_completed_acked: Option<&'a std::collections::HashMap<String, i64>>,
    stock_snapshot: Option<&'a StockStateSnapshot>,
    plugin_capsules: &'a [(String, pawkit_core::CapsuleSummary)],
}

const AI_SESSION_COMPLETED_RECENT_SECS: i64 = crate::assist::ai_sessions::COMPLETED_RECENT_SECS;
const AI_SESSION_MAX_VISIBLE_ORBS: usize = 2;
const MAX_CAPSULE_AI_QUOTA_RINGS: usize = 4;
const AI_QUOTA_RING_SLOT_W: f32 = 23.0;
const AI_QUOTA_RING_GAP: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum AiProviderOrbKind {
    Blocked = 0,
    Running = 1,
    Completed = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AiProviderCapsuleOrb {
    provider: crate::assist::ai_sessions::AgentProvider,
    kind: AiProviderOrbKind,
    active_count: usize,
    blocked_count: usize,
    unread_completed_count: usize,
    latest_ts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AiSessionCapsuleStrip {
    orbs: Vec<AiProviderCapsuleOrb>,
    overflow_providers: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AiSessionCapsuleLayout {
    /// 与顶部已展示的 AI 额度环同品牌的会话状态：分别直接挂载到各自品牌的额度圆环上（零重复图标、零额外占宽）。
    merged_on_quota: Vec<AiProviderCapsuleOrb>,
    /// 未在额度环展示的品牌（或未开启额度环时），在右侧以「品牌图标 + 活体波形」药丸形态独立呈现。
    standalone: Option<AiSessionCapsuleStrip>,
}

impl AiSessionCapsuleLayout {
    fn merged_for(&self, provider: AiProvider) -> Option<&AiProviderCapsuleOrb> {
        self.merged_on_quota
            .iter()
            .find(|orb| agent_provider_to_ai_provider(orb.provider) == Some(provider))
    }
}

fn agent_provider_to_ai_provider(
    provider: crate::assist::ai_sessions::AgentProvider,
) -> Option<crate::assist::AiProvider> {
    use crate::assist::ai_sessions::AgentProvider;
    match provider {
        AgentProvider::Codex => Some(crate::assist::AiProvider::Codex),
        AgentProvider::ClaudeCode => Some(crate::assist::AiProvider::Claude),
        AgentProvider::CursorAgent => Some(crate::assist::AiProvider::CursorGrok),
        AgentProvider::Custom => None,
    }
}

fn agent_provider_sort_rank(provider: crate::assist::ai_sessions::AgentProvider) -> u8 {
    use crate::assist::ai_sessions::AgentProvider;
    match provider {
        AgentProvider::Codex => 0,
        AgentProvider::ClaudeCode => 1,
        AgentProvider::CursorAgent => 2,
        AgentProvider::Custom => 3,
    }
}

fn resolve_ai_session_capsule_layout(
    settings: &Settings,
    snap: Option<&crate::assist::ai_sessions::AgentSessionSnapshot>,
    acked_completed: Option<&std::collections::HashMap<String, i64>>,
    shown_quota_providers: &[crate::assist::AiProvider],
    now_ts: i64,
) -> AiSessionCapsuleLayout {
    use crate::assist::ai_sessions::{AgentProvider, SessionPhase};

    let empty = AiSessionCapsuleLayout {
        merged_on_quota: Vec::new(),
        standalone: None,
    };
    if !super::ai_sessions_is_active(settings) || !settings.ai_sessions.show_capsule_indicator {
        return empty;
    }
    let Some(snap) = snap else {
        return empty;
    };
    let ref_ts = snap.last_scan_ts.map_or(now_ts, |scan| scan.max(now_ts));

    let mut buckets: Vec<AiProviderCapsuleOrb> = Vec::new();
    for session in &snap.sessions {
        let is_blocked = session.phase == SessionPhase::Blocked;
        let is_running = session.phase == SessionPhase::Running;
        let is_unread_completed = session.phase == SessionPhase::Completed
            && ref_ts.saturating_sub(session.updated_at_ts) <= AI_SESSION_COMPLETED_RECENT_SECS
            && !acked_completed.is_some_and(|map| {
                map.get(&session.key.canonical_id())
                    .is_some_and(|&seen_ts| seen_ts >= session.updated_at_ts)
            });
        if !is_blocked && !is_running && !is_unread_completed {
            continue;
        }
        let provider = session.key.provider;
        let entry = match buckets.iter_mut().find(|b| b.provider == provider) {
            Some(existing) => existing,
            None => {
                buckets.push(AiProviderCapsuleOrb {
                    provider,
                    kind: AiProviderOrbKind::Completed,
                    active_count: 0,
                    blocked_count: 0,
                    unread_completed_count: 0,
                    latest_ts: session.updated_at_ts,
                });
                buckets.last_mut().expect("just pushed")
            }
        };
        if is_blocked {
            entry.blocked_count += 1;
        }
        if is_running {
            entry.active_count += 1;
        }
        if is_unread_completed {
            entry.unread_completed_count += 1;
        }
        entry.latest_ts = entry.latest_ts.max(session.updated_at_ts);
    }

    // 兜底：若测试/外部快照仅填充计数而未附带明细列表，仍合成一枚默认品牌微标。
    if buckets.is_empty() && snap.sessions.is_empty() {
        let completed_recent = if snap
            .last_scan_ts
            .is_some_and(|scan| now_ts.saturating_sub(scan) > AI_SESSION_COMPLETED_RECENT_SECS)
        {
            0
        } else {
            snap.completed_recent_count
        };
        if snap.blocked_count > 0 || snap.active_count > 0 || completed_recent > 0 {
            buckets.push(AiProviderCapsuleOrb {
                provider: AgentProvider::Codex,
                kind: AiProviderOrbKind::Completed,
                active_count: snap.active_count,
                blocked_count: snap.blocked_count,
                unread_completed_count: completed_recent,
                latest_ts: ref_ts,
            });
        }
    }

    if buckets.is_empty() {
        return empty;
    }

    for entry in &mut buckets {
        entry.kind = if entry.blocked_count > 0 {
            AiProviderOrbKind::Blocked
        } else if entry.active_count > 0 {
            AiProviderOrbKind::Running
        } else {
            AiProviderOrbKind::Completed
        };
    }

    // 同品牌智能合一：凡胶囊已展示对应品牌的额度圆环，直接挂载到该品牌的额度环上，零重复图标；
    // 其余未配置额度环的品牌才在右侧独立渲染药丸。
    let mut merged_on_quota = Vec::new();
    let mut remaining = Vec::new();
    for bucket in buckets {
        let on_quota_ring = agent_provider_to_ai_provider(bucket.provider)
            .is_some_and(|p| shown_quota_providers.contains(&p));
        if on_quota_ring {
            merged_on_quota.push(bucket);
        } else {
            remaining.push(bucket);
        }
    }

    if remaining.is_empty() {
        return AiSessionCapsuleLayout {
            merged_on_quota,
            standalone: None,
        };
    }

    remaining.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| (b.unread_completed_count > 0).cmp(&(a.unread_completed_count > 0)))
            .then_with(|| b.latest_ts.cmp(&a.latest_ts))
            .then_with(|| agent_provider_sort_rank(a.provider).cmp(&agent_provider_sort_rank(b.provider)))
    });

    let total = remaining.len();
    let overflow_providers = total.saturating_sub(AI_SESSION_MAX_VISIBLE_ORBS);
    remaining.truncate(AI_SESSION_MAX_VISIBLE_ORBS);
    AiSessionCapsuleLayout {
        merged_on_quota,
        standalone: Some(AiSessionCapsuleStrip {
            orbs: remaining,
            overflow_providers,
        }),
    }
}

fn ai_session_pill_width(orb: &AiProviderCapsuleOrb, s: f32) -> f32 {
    let count_num = match orb.kind {
        AiProviderOrbKind::Blocked => orb.blocked_count,
        AiProviderOrbKind::Running => orb.active_count,
        AiProviderOrbKind::Completed => 0,
    };
    let base = match orb.kind {
        AiProviderOrbKind::Running => 32.0 * s,
        AiProviderOrbKind::Blocked | AiProviderOrbKind::Completed => 29.0 * s,
    };
    if count_num > 1 {
        base + 8.5 * s
    } else {
        base
    }
}

fn ai_session_capsule_strip_width(strip: &AiSessionCapsuleStrip, s: f32) -> f32 {
    if strip.orbs.is_empty() {
        return 0.0;
    }
    let gap = 4.0 * s;
    let mut w = strip
        .orbs
        .iter()
        .map(|o| ai_session_pill_width(o, s))
        .sum::<f32>()
        + strip.orbs.len().saturating_sub(1) as f32 * gap;
    if strip.overflow_providers > 0 {
        w += 3.5 * s + 16.0 * s;
    }
    w
}

/// 绘制 3 根迷你活体波形竖条（区别于圆形进度环，一眼识别「AI 正在干活」）。
fn paint_mini_ai_wave_bars(
    painter: &egui::Painter,
    center: Pos2,
    bar_w: f32,
    heights: [f32; 3],
    gap: f32,
    col: Color32,
) {
    let total_w = bar_w * 3.0 + gap * 2.0;
    let start_x = center.x - total_w * 0.5;
    for (idx, h) in heights.into_iter().enumerate() {
        let bx = start_x + idx as f32 * (bar_w + gap);
        let r = Rect::from_min_size(Pos2::new(bx, center.y - h * 0.5), Vec2::new(bar_w, h));
        painter.rect_filled(r, bar_w * 0.5, col);
    }
}

fn paint_mini_done_badge(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    cutout_col: Color32,
    done_blue: Color32,
    detail_alpha: f32,
    s: f32,
) {
    painter.circle_filled(center, r + 1.15 * s, cutout_col);
    painter.circle_filled(center, r, linear_scale_alpha(done_blue, detail_alpha));
    let mark_col = linear_scale_alpha(Color32::WHITE, detail_alpha);
    let sw = (1.3 * s).max(1.1);
    let p0 = center + Vec2::new(-1.85 * s, 0.1 * s);
    let p1 = center + Vec2::new(-0.35 * s, 1.6 * s);
    let p2 = center + Vec2::new(2.05 * s, -1.5 * s);
    painter.line_segment([p0, p1], Stroke::new(sw, mark_col));
    painter.line_segment([p1, p2], Stroke::new(sw, mark_col));
}

fn paint_mini_blocked_badge(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    cutout_col: Color32,
    coral: Color32,
    detail_alpha: f32,
    s: f32,
) {
    painter.circle_filled(center, r + 1.15 * s, cutout_col);
    painter.circle_filled(center, r, linear_scale_alpha(coral, detail_alpha));
    let mark_col = linear_scale_alpha(Color32::WHITE, detail_alpha);
    let sw = (1.35 * s).max(1.1);
    painter.line_segment(
        [
            center + Vec2::new(0.0, -2.05 * s),
            center + Vec2::new(0.0, 0.5 * s),
        ],
        Stroke::new(sw, mark_col),
    );
    painter.circle_filled(center + Vec2::new(0.0, 1.95 * s), (0.72 * s).max(0.65), mark_col);
}

/// 将同品牌的 AI 会话状态融合叠加到已有的 AI 额度圆环上（零重复图标）。
fn paint_ai_quota_session_overlay(
    painter: &egui::Painter,
    ring_c: Pos2,
    orb: &AiProviderCapsuleOrb,
    has_low_quota_dot: bool,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) {
    let cutout_col = linear_scale_alpha(skin.surface, detail_alpha);
    let done_blue = if skin.is_dark {
        Color32::from_rgb(0x38, 0x9B, 0xFF)
    } else {
        Color32::from_rgb(0x1D, 0x76, 0xE8)
    };
    let br_center = ring_c + Vec2::new(7.4 * s, 6.8 * s);
    let badge_r = 4.4 * s;

    match orb.kind {
        AiProviderOrbKind::Blocked => {
            if orb.blocked_count > 1 {
                let txt = if orb.blocked_count > 9 {
                    "!9+".to_owned()
                } else {
                    format!("!{}", orb.blocked_count)
                };
                let mut font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
                font.size = (8.0 * s).max(7.4);
                let g = painter.layout_no_wrap(txt, font, Color32::WHITE);
                let ph = 9.2 * s;
                let pw = (g.size().x + 4.4 * s).max(ph);
                let pr = Rect::from_center_size(br_center, Vec2::new(pw, ph));
                painter.rect_filled(pr.expand(1.0 * s), (ph + 2.0 * s) * 0.5, cutout_col);
                painter.rect_filled(pr, ph * 0.5, linear_scale_alpha(skin.coral, detail_alpha));
                paint_crisp_galley(
                    painter,
                    pr.center() - g.mesh_bounds.center().to_vec2(),
                    g,
                    linear_scale_alpha(Color32::WHITE, detail_alpha),
                );
            } else {
                paint_mini_blocked_badge(
                    painter,
                    br_center,
                    badge_r,
                    cutout_col,
                    skin.coral,
                    detail_alpha,
                    s,
                );
            }
        }
        AiProviderOrbKind::Running => {
            // 右下角：单会话画翡翠绿活体波形标；多会话画翡翠绿计数胶囊
            if orb.active_count > 1 {
                let txt = if orb.active_count > 9 {
                    "9+".to_owned()
                } else {
                    orb.active_count.to_string()
                };
                let mut font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
                font.size = (8.2 * s).max(7.6);
                let g = painter.layout_no_wrap(txt, font, Color32::WHITE);
                let ph = 9.2 * s;
                let pw = (g.size().x + 4.4 * s).max(ph);
                let pr = Rect::from_center_size(br_center, Vec2::new(pw, ph));
                painter.rect_filled(pr.expand(1.0 * s), (ph + 2.0 * s) * 0.5, cutout_col);
                painter.rect_filled(pr, ph * 0.5, linear_scale_alpha(skin.sage, detail_alpha));
                paint_crisp_galley(
                    painter,
                    pr.center() - g.mesh_bounds.center().to_vec2(),
                    g,
                    linear_scale_alpha(Color32::WHITE, detail_alpha),
                );
            } else {
                painter.circle_filled(br_center, badge_r + 1.15 * s, cutout_col);
                painter.circle_filled(
                    br_center,
                    badge_r,
                    linear_scale_alpha(skin.sage, detail_alpha),
                );
                paint_mini_ai_wave_bars(
                    painter,
                    br_center,
                    (1.15 * s).max(1.0),
                    [2.6 * s, 4.8 * s, 3.2 * s],
                    (0.95 * s).max(0.8),
                    linear_scale_alpha(Color32::WHITE, detail_alpha),
                );
            }
            // 同品牌「A 跑完、B 还在跑」：右上角（低额度红点占位时自动避让到左下角）挂蓝 ✓ 未读完成标
            if orb.unread_completed_count > 0 {
                let done_c = if has_low_quota_dot {
                    ring_c + Vec2::new(-7.4 * s, 6.8 * s)
                } else {
                    ring_c + Vec2::new(7.4 * s, -7.0 * s)
                };
                paint_mini_done_badge(
                    painter,
                    done_c,
                    4.1 * s,
                    cutout_col,
                    done_blue,
                    detail_alpha,
                    s,
                );
            }
        }
        AiProviderOrbKind::Completed => {
            paint_mini_done_badge(
                painter,
                br_center,
                badge_r,
                cutout_col,
                done_blue,
                detail_alpha,
                s,
            );
        }
    }
}

/// 异品牌或未开额度环时的独立右侧微标：圆角药丸 `[品牌图标 + 活体波形/状态标]`，与左侧进度圆环造型彻底区隔。
#[allow(clippy::too_many_arguments)]
fn paint_ai_session_capsule_strip(
    painter: &egui::Painter,
    strip: &AiSessionCapsuleStrip,
    right_limit: f32,
    content_start: f32,
    cy: f32,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
) -> Option<Rect> {
    let strip_w = ai_session_capsule_strip_width(strip, s);
    let pill_h = 19.5 * s;
    if strip_w <= 0.0 || right_limit - strip_w < content_start + 22.0 * s {
        return None;
    }

    let strip_r = Rect::from_min_size(
        Pos2::new(right_limit - strip_w, cy - pill_h * 0.5),
        Vec2::new(strip_w, pill_h),
    );
    let hov = interact_pos.is_some_and(|p| strip_r.expand(2.0).contains(p));
    let cutout_col = linear_scale_alpha(skin.surface, detail_alpha);
    let done_blue = if skin.is_dark {
        Color32::from_rgb(0x38, 0x9B, 0xFF)
    } else {
        Color32::from_rgb(0x1D, 0x76, 0xE8)
    };
    let gap = 4.0 * s;
    let logo_sz = 11.4 * s;
    let mut cursor_x = strip_r.left();

    for orb in &strip.orbs {
        let pw = ai_session_pill_width(orb, s);
        let pill_r = Rect::from_min_size(Pos2::new(cursor_x, cy - pill_h * 0.5), Vec2::new(pw, pill_h));
        let (accent, fill_a): (Color32, f32) = match orb.kind {
            AiProviderOrbKind::Blocked => (skin.coral, if skin.is_dark { 0.24 } else { 0.14 }),
            AiProviderOrbKind::Running => (skin.sage, if skin.is_dark { 0.20 } else { 0.12 }),
            AiProviderOrbKind::Completed => (done_blue, if skin.is_dark { 0.20 } else { 0.12 }),
        };
        let fill = linear_scale_alpha(
            linear_premul(accent, if hov { (fill_a + 0.08).min(0.40) } else { fill_a }),
            detail_alpha,
        );
        let border = linear_scale_alpha(
            mix_rgb(skin.surface, accent, if hov { 0.56 } else { 0.40 }),
            detail_alpha,
        );
        painter.rect_filled(pill_r, pill_h * 0.5, fill);
        painter.rect_stroke(
            pill_r,
            pill_h * 0.5,
            Stroke::new((1.0 * s).max(1.0), border),
            StrokeKind::Inside,
        );

        let logo_c = Pos2::new(pill_r.left() + 5.0 * s + logo_sz * 0.5, cy);
        let logo_painted = agent_provider_to_ai_provider(orb.provider).is_some_and(|ai_prov| {
            super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
                painter,
                painter.ctx(),
                logo_c,
                logo_sz,
                ai_prov,
                skin.text_primary,
                detail_alpha,
            )
        });
        if !logo_painted {
            super::tab_helpers::paint_sparkle_4pt(
                painter,
                logo_c,
                4.1 * s,
                linear_scale_alpha(skin.text_primary, detail_alpha),
            );
        }

        let indicator_x = logo_c.x + logo_sz * 0.5 + 3.5 * s;
        let accent_vis = linear_scale_alpha(
            ensure_contrast_over(accent, mix_rgb(skin.surface, accent, fill_a), 3.6),
            detail_alpha,
        );
        match orb.kind {
            AiProviderOrbKind::Running => {
                let wave_c = Pos2::new(indicator_x + 4.2 * s, cy);
                paint_mini_ai_wave_bars(
                    painter,
                    wave_c,
                    (1.6 * s).max(1.3),
                    [4.2 * s, 8.2 * s, 5.6 * s],
                    (1.3 * s).max(1.0),
                    accent_vis,
                );
                if orb.active_count > 1 {
                    let txt = if orb.active_count > 9 {
                        "9+".to_owned()
                    } else {
                        orb.active_count.to_string()
                    };
                    let mut font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
                    font.size = (9.2 * s).max(8.5);
                    let g = painter.layout_no_wrap(txt, font, accent_vis);
                    paint_crisp_galley(
                        painter,
                        Pos2::new(wave_c.x + 5.8 * s, cy - g.mesh_bounds.center().y),
                        g,
                        accent_vis,
                    );
                }
                // 同品牌「A 跑完、B 还在跑」：右上角挂蓝 ✓ 未读完成标
                if orb.unread_completed_count > 0 {
                    paint_mini_done_badge(
                        painter,
                        Pos2::new(pill_r.right() - 2.0 * s, pill_r.top() + 2.0 * s),
                        4.0 * s,
                        cutout_col,
                        done_blue,
                        detail_alpha,
                        s,
                    );
                }
            }
            AiProviderOrbKind::Blocked => {
                let mark_c = Pos2::new(indicator_x + 3.0 * s, cy);
                let sw = (1.6 * s).max(1.3);
                painter.line_segment(
                    [
                        mark_c + Vec2::new(0.0, -3.2 * s),
                        mark_c + Vec2::new(0.0, 0.7 * s),
                    ],
                    Stroke::new(sw, accent_vis),
                );
                painter.circle_filled(
                    mark_c + Vec2::new(0.0, 2.7 * s),
                    (0.9 * s).max(0.8),
                    accent_vis,
                );
                if orb.blocked_count > 1 {
                    let txt = if orb.blocked_count > 9 {
                        "9+".to_owned()
                    } else {
                        orb.blocked_count.to_string()
                    };
                    let mut font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
                    font.size = (9.2 * s).max(8.5);
                    let g = painter.layout_no_wrap(txt, font, accent_vis);
                    paint_crisp_galley(
                        painter,
                        Pos2::new(mark_c.x + 3.8 * s, cy - g.mesh_bounds.center().y),
                        g,
                        accent_vis,
                    );
                }
            }
            AiProviderOrbKind::Completed => {
                let mark_c = Pos2::new(indicator_x + 3.4 * s, cy);
                let sw = (1.55 * s).max(1.25);
                let p0 = mark_c + Vec2::new(-2.6 * s, 0.2 * s);
                let p1 = mark_c + Vec2::new(-0.5 * s, 2.3 * s);
                let p2 = mark_c + Vec2::new(2.8 * s, -2.1 * s);
                painter.line_segment([p0, p1], Stroke::new(sw, accent_vis));
                painter.line_segment([p1, p2], Stroke::new(sw, accent_vis));
            }
        }

        cursor_x += pw + gap;
    }

    if strip.overflow_providers > 0 {
        let more_txt = format!("+{}", strip.overflow_providers);
        let mut more_font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
        more_font.size = (9.0 * s).max(8.2);
        let fg = linear_scale_alpha(skin.text_secondary, detail_alpha);
        let mg = painter.layout_no_wrap(more_txt, more_font, fg);
        let more_r = Rect::from_min_size(
            Pos2::new(strip_r.right() - 16.0 * s, cy - 7.0 * s),
            Vec2::new(16.0 * s, 14.0 * s),
        );
        painter.rect_filled(
            more_r,
            7.0 * s,
            linear_scale_alpha(skin.neutral_chip, detail_alpha),
        );
        paint_crisp_galley(
            painter,
            more_r.center() - mg.mesh_bounds.center().to_vec2(),
            mg,
            fg,
        );
    }

    Some(strip_r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CapsuleStockDirection {
    Up,
    Down,
    Flat,
}

struct CapsuleStockPill {
    id: SecurityId,
    short_name: String,
    pct_text: String,
    direction: CapsuleStockDirection,
    color_scheme: StockColorScheme,
    is_stale_or_closed: bool,
}

impl CapsuleStockPill {
    fn pct_color(&self, skin: &DesktopSkinPalette) -> Color32 {
        let up_raw = if skin.is_dark {
            Color32::from_rgb(0xF8, 0x71, 0x71)
        } else {
            Color32::from_rgb(0xEF, 0x44, 0x44)
        };
        let down_raw = if skin.is_dark {
            Color32::from_rgb(0x34, 0xD3, 0x99)
        } else {
            Color32::from_rgb(0x16, 0xA3, 0x4A)
        };
        let raw = match (self.direction, self.color_scheme) {
            (CapsuleStockDirection::Up, StockColorScheme::RedUpGreenDown)
            | (CapsuleStockDirection::Down, StockColorScheme::GreenUpRedDown) => up_raw,
            (CapsuleStockDirection::Down, StockColorScheme::RedUpGreenDown)
            | (CapsuleStockDirection::Up, StockColorScheme::GreenUpRedDown) => down_raw,
            (CapsuleStockDirection::Flat, _) => skin.text_secondary,
        };
        ensure_contrast_over(raw, skin.surface, 4.5)
    }
}

fn truncate_capsule_stock_name(raw: &str, max_units: usize) -> String {
    let trimmed = raw.trim();
    let mut out = String::new();
    let mut used = 0usize;
    for ch in trimmed.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > max_units {
            break;
        }
        out.push(ch);
        used += w;
    }
    if out.is_empty() {
        trimmed.chars().take(1).collect()
    } else {
        out
    }
}

fn resolve_capsule_stock(
    settings: &Settings,
    snap: Option<&StockStateSnapshot>,
) -> Option<CapsuleStockPill> {
    if !settings.stock_watch.enabled || !settings.capsule_show_stock {
        return None;
    }
    let id = settings.stock_watch.pinned.as_ref()?;
    let quote = snap.and_then(|s| s.quotes.get(id));

    let raw_name = quote
        .map(|q| q.name.trim())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            DEFAULT_INDICES
                .iter()
                .find(|(m, c, _)| *m == id.market && *c == id.code)
                .map(|(_, _, name)| *name)
        })
        .or_else(|| id.known_name_hint())
        .unwrap_or(id.code.as_str());
    let short_name = truncate_capsule_stock_name(raw_name, 8);

    let (pct_text, direction) = if quote.is_some_and(|q| q.status == QuoteStatus::Suspended) {
        ("停牌".to_string(), CapsuleStockDirection::Flat)
    } else {
        let pct_val = quote.and_then(|q| q.pct_change).filter(|p| p.is_finite());
        match pct_val {
            Some(p) if p > 0.0005 => (format!("+{p:.2}%"), CapsuleStockDirection::Up),
            Some(p) if p < -0.0005 => (format!("{p:.2}%"), CapsuleStockDirection::Down),
            Some(_) => ("0.00%".to_string(), CapsuleStockDirection::Flat),
            None => ("—".to_string(), CapsuleStockDirection::Flat),
        }
    };

    let is_stale_or_closed = quote.is_none_or(|q| {
        q.freshness != DataFreshness::Live
            || matches!(
                q.session,
                TradingSession::Closed | TradingSession::Weekend | TradingSession::Holiday
            )
    });

    Some(CapsuleStockPill {
        id: id.clone(),
        short_name,
        pct_text,
        direction,
        color_scheme: settings.stock_watch.color_scheme,
        is_stale_or_closed,
    })
}

pub(crate) fn pick_capsule_wireless_devices<'a>(
    bt_devices: &'a [BtDevice],
    pinned: &[String],
    only_selected: bool,
) -> Vec<&'a BtDevice> {
    let eligible: Vec<&BtDevice> = bt_devices
        .iter()
        .filter(|d| d.connected && !d.is_receiver_24g)
        .collect();
    if eligible.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<&BtDevice> = Vec::with_capacity(2);
    for pin_id in pinned {
        if picked.len() >= 2 {
            break;
        }
        if let Some(&dev) = eligible.iter().find(|d| &d.id == pin_id) {
            if !picked.iter().any(|p| p.id == dev.id) {
                picked.push(dev);
            }
        }
    }
    if !only_selected && picked.len() < 2 {
        let mut rest: Vec<&BtDevice> = eligible
            .into_iter()
            .filter(|d| !picked.iter().any(|p| p.id == d.id))
            .collect();
        rest.sort_by(|a, b| {
            a.battery
                .unwrap_or(255)
                .cmp(&b.battery.unwrap_or(255))
                .then_with(|| a.name.cmp(&b.name))
        });
        for dev in rest {
            if picked.len() >= 2 {
                break;
            }
            picked.push(dev);
        }
    }
    picked
}

fn wireless_shows_pct(dev: &BtDevice, ring_only: bool) -> Option<u8> {
    let pct = dev.battery?;
    if ring_only && pct >= 20 && dev.charging != Some(true) {
        None
    } else {
        Some(pct)
    }
}

#[derive(Clone, Debug)]
struct CapsuleAiQuotaRing {
    account_id: String,
    frac: f32,
    arc_col: Color32,
    provider: AiProvider,
    show_alert_dot: bool,
    critical_low: bool,
}

fn pick_capsule_ai_quota_accounts<'a>(
    settings: &'a Settings,
) -> Vec<&'a crate::assist::ai_quota::AiAccount> {
    if !settings.capsule_show_ai_quota || !settings.ai_quota.enabled {
        return Vec::new();
    }
    let enabled = settings.ai_quota.enabled_accounts();
    if enabled.len() <= MAX_CAPSULE_AI_QUOTA_RINGS {
        return enabled;
    }
    let mut picked: Vec<&crate::assist::ai_quota::AiAccount> = enabled
        .iter()
        .copied()
        .take(MAX_CAPSULE_AI_QUOTA_RINGS)
        .collect();
    if !settings.ai_quota.selected_account_id.is_empty()
        && !picked
            .iter()
            .any(|a| a.id == settings.ai_quota.selected_account_id)
    {
        if let Some(selected) = enabled
            .iter()
            .copied()
            .find(|a| a.id == settings.ai_quota.selected_account_id)
        {
            if let Some(last) = picked.last_mut() {
                *last = selected;
            }
        }
    }
    picked
}

fn capsule_ai_quota_rings_width(count: usize, s: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    count as f32 * AI_QUOTA_RING_SLOT_W * s
        + count.saturating_sub(1) as f32 * AI_QUOTA_RING_GAP * s
}

fn capsule_ai_quota_rings(
    settings: &Settings,
    snap: Option<&crate::assist::ai_quota::AiQuotaStateSnapshot>,
    acked: Option<&std::collections::HashMap<String, Option<i64>>>,
    selected_windows: Option<&std::collections::HashMap<String, String>>,
    skin: &DesktopSkinPalette,
) -> Vec<CapsuleAiQuotaRing> {
    let thresh = settings.ai_quota.low_quota_threshold_pct as f32;
    pick_capsule_ai_quota_accounts(settings)
        .into_iter()
        .map(|acc| {
            let acc_snap = snap
                .and_then(|s| s.statuses.get(&acc.id))
                .and_then(|st| st.snapshot());
            let sel_lbl = selected_windows
                .and_then(|m| m.get(&acc.id))
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    let persisted = acc.selected_window_label.trim();
                    (!persisted.is_empty()).then_some(persisted)
                });
            let raw_rem_pct = acc_snap
                .and_then(|s| s.selected_remaining_pct(acc.target_balance, sel_lbl))
                .map(|p| p.clamp(0.0, 100.0));
            let rem_pct = raw_rem_pct.unwrap_or(100.0);
            let cur_reset_ts =
                acc_snap.and_then(|s| super::ai_account_selected_reset_ts(s, sel_lbl));
            let is_acked = acked.is_some_and(|map| {
                super::is_ai_low_quota_acked_in_map(map, &acc.id, cur_reset_ts)
            });
            let show_alert_dot = settings.ai_quota.low_quota_remind
                && !is_acked
                && raw_rem_pct.is_some_and(|rem| rem <= thresh);
            let used_pct = (100.0 - rem_pct).clamp(0.0, 100.0);
            let critical_low =
                raw_rem_pct.is_some_and(|rem| rem <= 10.0 || (100.0 - rem) >= 90.0);
            let frac = match settings.ai_quota.display_mode {
                AiDisplayMode::Remaining => rem_pct / 100.0,
                AiDisplayMode::Used => used_pct / 100.0,
            };
            let arc_col =
                super::ai_quota_tab::quota_semantic_color(used_pct, acc.effective_rgb(), skin);
            CapsuleAiQuotaRing {
                account_id: acc.id.clone(),
                frac: frac.clamp(0.0, 1.0),
                arc_col,
                provider: acc.provider,
                show_alert_dot,
                critical_low,
            }
        })
        .collect()
}

#[cfg(test)]
fn primary_ai_quota_ring(
    settings: &Settings,
    snap: Option<&crate::assist::ai_quota::AiQuotaStateSnapshot>,
    acked: Option<&std::collections::HashMap<String, Option<i64>>>,
    skin: &DesktopSkinPalette,
) -> Option<CapsuleAiQuotaRing> {
    let rings = capsule_ai_quota_rings(settings, snap, acked, None, skin);
    rings
        .iter()
        .find(|r| r.account_id == settings.ai_quota.selected_account_id)
        .cloned()
        .or_else(|| rings.into_iter().next())
}

fn paint_widget_alert_dot(
    painter: &egui::Painter,
    center: Pos2,
    skin: &DesktopSkinPalette,
    s: f32,
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let cutout = if skin.is_dark {
        skin.surface
    } else {
        skin.surface_elevated
    };
    painter.circle_filled(center, (3.3 * s).max(2.5), linear_scale_alpha(cutout, alpha));
    painter.circle_filled(
        center,
        (2.4 * s).max(1.8),
        linear_scale_alpha(Color32::from_rgb(255, 59, 48), alpha),
    );
}

fn system_battery_color(pct: u8, charging: bool, skin: &DesktopSkinPalette) -> Color32 {
    let raw = if charging {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    } else if pct < 20 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if pct < 40 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    };
    ensure_contrast_over(raw, skin.surface, 3.0)
}

fn paint_tiny_lightning(painter: &egui::Painter, center: Pos2, r: f32, color: Color32) {
    let top_tri = vec![
        Pos2::new(center.x + r * 0.16, center.y - r * 0.94),
        Pos2::new(center.x - r * 0.54, center.y + r * 0.10),
        Pos2::new(center.x + r * 0.12, center.y + r * 0.10),
    ];
    let bot_tri = vec![
        Pos2::new(center.x - r * 0.16, center.y + r * 0.94),
        Pos2::new(center.x + r * 0.54, center.y - r * 0.10),
        Pos2::new(center.x - r * 0.12, center.y - r * 0.10),
    ];
    painter.add(egui::Shape::convex_polygon(top_tri, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(bot_tri, color, Stroke::NONE));
}

fn paint_tiny_battery_glyph(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    pct: u8,
    color: Color32,
) {
    let body_w = r * 1.35;
    let body_h = r * 0.86;
    let body = Rect::from_center_size(
        Pos2::new(center.x - r * 0.08, center.y),
        Vec2::new(body_w, body_h),
    );
    painter.rect_stroke(
        body,
        (r * 0.22).max(1.0),
        Stroke::new((r * 0.20).max(1.0_f32), color),
        StrokeKind::Inside,
    );
    let nub = Rect::from_min_size(
        Pos2::new(body.right() + (r * 0.06).max(0.4), center.y - body_h * 0.24),
        Vec2::new((r * 0.20).max(0.9), body_h * 0.48),
    );
    painter.rect_filled(nub, 0.6, color);
    let inner = body.shrink((r * 0.24).max(1.1));
    if inner.width() > 0.5 && inner.height() > 0.5 {
        let fill_w = (inner.width() * (pct as f32 / 100.0).clamp(0.12, 1.0)).max(0.8);
        let fill_r = Rect::from_min_size(inner.min, Vec2::new(fill_w, inner.height()));
        painter.rect_filled(fill_r, 0.5, color);
    }
}

fn active_plugin_capsule<'a>(
    capsules: &'a [(String, pawkit_core::CapsuleSummary)],
) -> Option<(&'a str, &'a pawkit_core::CapsuleSummary)> {
    capsules
        .iter()
        .find(|(_, summary)| !summary.text.trim().is_empty())
        .map(|(id, summary)| (id.as_str(), summary))
}

fn plugin_capsule_colors(
    skin: &DesktopSkinPalette,
    tone: WidgetTone,
) -> (Color32, Color32) {
    let (accent, soft) = match tone {
        WidgetTone::Accent => (skin.caramel, skin.caramel_soft),
        WidgetTone::Sage => (skin.sage, skin.sage_soft),
        WidgetTone::Sapphire => (skin.sapphire, skin.sapphire_soft),
        WidgetTone::Coral => (skin.coral, skin.coral_soft),
        WidgetTone::Neutral | WidgetTone::Muted => (skin.text_secondary, skin.segmented_well),
    };
    let fg = ensure_contrast_over(accent, soft, 4.5);
    (fg, soft)
}

#[inline]
fn clock_has_extended_display(settings: &Settings) -> bool {
    settings.capsule_clock_show_seconds
        || settings.capsule_clock_show_date
        || settings.capsule_clock_show_lunar
        || settings.capsule_clock_show_tz
}

struct CapsuleClockLayout {
    time_str: String,
    date_line: Option<String>,
    lunar_line: Option<String>,
    has_side_block: bool,
}

fn format_capsule_clock(now: DateTime<Local>, settings: &Settings) -> CapsuleClockLayout {
    let time_str = if settings.capsule_clock_show_seconds {
        now.format("%H:%M:%S").to_string()
    } else {
        now.format("%H:%M").to_string()
    };
    let raw_date = settings.capsule_clock_show_date.then(|| {
        if settings.capsule_clock_show_year {
            format!("{}年{}月{}日", now.year(), now.month(), now.day())
        } else {
            format!("{}月{}日", now.month(), now.day())
        }
    });
    let raw_lunar = settings
        .capsule_clock_show_lunar
        .then(|| crate::care::lunar::format_lunar_month_day(now.date_naive()))
        .flatten();
    let tz_tag = settings
        .capsule_clock_show_tz
        .then(|| crate::shell::system_clock::format_utc_offset(*now.offset()));
    let (date_line, lunar_line) = match (raw_date, raw_lunar, tz_tag) {
        (Some(d), Some(l), Some(tz)) => (Some(d), Some(format!("{l} · {tz}"))),
        (Some(d), None, Some(tz)) => (Some(d), Some(tz)),
        (None, Some(l), Some(tz)) => (Some(l), Some(tz)),
        (None, None, Some(tz)) => (Some(tz), None),
        (d, l, None) => (d, l),
    };
    let has_side_block = date_line.is_some() || lunar_line.is_some();
    CapsuleClockLayout {
        time_str,
        date_line,
        lunar_line,
        has_side_block,
    }
}

#[inline]
fn capsule_clock_date_font(s: f32) -> FontId {
    tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s * 1.04)
}

#[inline]
fn capsule_clock_lunar_font(s: f32) -> FontId {
    tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Medium, s * 0.96)
}

/// 返回 `(time_visual_w, time_slot_w, total_clock_w)`，用于同时保持经典居中对称与多列扩展无抖动对齐。
fn measure_capsule_clock_parts(
    fonts: &egui::epaint::text::Fonts,
    layout: &CapsuleClockLayout,
    settings: &Settings,
    s: f32,
) -> (f32, f32, f32) {
    let time_visual_w = fonts
        .layout_no_wrap(
            layout.time_str.clone(),
            crate::ui::theme::compact_clock_font(s),
            Color32::WHITE,
        )
        .size()
        .x;
    let time_min_w = if settings.capsule_clock_show_seconds {
        56.0 * s
    } else {
        36.0 * s
    };
    let time_slot_w = time_visual_w.max(time_min_w);
    if !layout.has_side_block {
        return (time_visual_w, time_slot_w, time_slot_w);
    }
    let date_w = layout.date_line.as_ref().map_or(0.0_f32, |line| {
        fonts
            .layout_no_wrap(line.clone(), capsule_clock_date_font(s), Color32::WHITE)
            .size()
            .x
    });
    let lunar_w = layout.lunar_line.as_ref().map_or(0.0_f32, |line| {
        fonts
            .layout_no_wrap(line.clone(), capsule_clock_lunar_font(s), Color32::WHITE)
            .size()
            .x
    });
    let side_w = date_w.max(lunar_w);
    let total_w = time_slot_w + 5.5 * s + 1.0_f32 + 5.5 * s + side_w;
    (time_visual_w, time_slot_w, total_w)
}

fn measure_capsule_clock_width(
    fonts: &egui::epaint::text::Fonts,
    now: DateTime<Local>,
    settings: &Settings,
    s: f32,
) -> f32 {
    let layout = format_capsule_clock(now, settings);
    measure_capsule_clock_parts(fonts, &layout, settings, s).2
}

#[allow(clippy::too_many_arguments)]
fn paint_capsule_clock(
    painter: &egui::Painter,
    clock_x: f32,
    cy: f32,
    clock_layout: &CapsuleClockLayout,
    time_w: f32,
    skin: &DesktopSkinPalette,
    ink: Color32,
    detail_alpha: f32,
    reduce_motion: bool,
    s: f32,
) -> bool {
    let clock_font = crate::ui::theme::compact_clock_font(s);
    let (_, clock_anim) = paint_odometer_clock(
        painter.ctx(),
        painter,
        Id::new("peeko_top_capsule_clock"),
        Pos2::new(clock_x, cy),
        &clock_layout.time_str,
        clock_font,
        ink,
        reduce_motion,
    );

    if clock_layout.has_side_block {
        let sep_x = clock_x + time_w + 5.5 * s + 0.5_f32;
        let sep_col = Color32::from_rgba_unmultiplied(
            ink.r(),
            ink.g(),
            ink.b(),
            (76.0_f32 * detail_alpha.clamp(0.0, 1.0)).round() as u8,
        );
        painter.line_segment(
            [Pos2::new(sep_x, cy - 9.0 * s), Pos2::new(sep_x, cy + 9.0 * s)],
            Stroke::new(1.0_f32, sep_col),
        );

        let side_x = clock_x + time_w + 5.5 * s + 1.0_f32 + 5.5 * s;
        let date_col = ink;
        let lunar_col = {
            let c = skin.text_secondary;
            let a = ((c.a() as f32) * (detail_alpha * 0.92_f32).clamp(0.0, 1.0)).round() as u8;
            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
        };

        match (&clock_layout.date_line, &clock_layout.lunar_line) {
            (Some(date_text), Some(lunar_text)) => {
                let date_g = painter.layout_no_wrap(
                    date_text.clone(),
                    capsule_clock_date_font(s),
                    date_col,
                );
                let lunar_g = painter.layout_no_wrap(
                    lunar_text.clone(),
                    capsule_clock_lunar_font(s),
                    lunar_col,
                );
                let date_h = if date_g.mesh_bounds.is_positive() {
                    date_g.mesh_bounds.height().max(8.5 * s)
                } else {
                    date_g.size().y
                };
                let lunar_h = if lunar_g.mesh_bounds.is_positive() {
                    lunar_g.mesh_bounds.height().max(8.0 * s)
                } else {
                    lunar_g.size().y
                };
                let stack_gap = 2.2 * s;
                let total_h = date_h + stack_gap + lunar_h;
                let top_y = cy - total_h * 0.5;
                let date_y = if date_g.mesh_bounds.is_positive() {
                    top_y - date_g.mesh_bounds.min.y
                } else {
                    top_y
                };
                let lunar_y = if lunar_g.mesh_bounds.is_positive() {
                    top_y + date_h + stack_gap - lunar_g.mesh_bounds.min.y
                } else {
                    top_y + date_h + stack_gap
                };
                paint_crisp_galley(painter, Pos2::new(side_x, date_y), date_g, date_col);
                paint_crisp_galley(painter, Pos2::new(side_x, lunar_y), lunar_g, lunar_col);
            }
            (Some(date_text), None) => {
                let date_g = painter.layout_no_wrap(
                    date_text.clone(),
                    capsule_clock_date_font(s),
                    date_col,
                );
                let date_y = if date_g.mesh_bounds.is_positive() {
                    cy - date_g.mesh_bounds.center().y
                } else {
                    cy - date_g.size().y * 0.5
                };
                paint_crisp_galley(painter, Pos2::new(side_x, date_y), date_g, date_col);
            }
            (None, Some(lunar_text)) => {
                let lunar_g = painter.layout_no_wrap(
                    lunar_text.clone(),
                    capsule_clock_lunar_font(s),
                    lunar_col,
                );
                let lunar_y = if lunar_g.mesh_bounds.is_positive() {
                    cy - lunar_g.mesh_bounds.center().y
                } else {
                    cy - lunar_g.size().y * 0.5
                };
                paint_crisp_galley(painter, Pos2::new(side_x, lunar_y), lunar_g, lunar_col);
            }
            (None, None) => {}
        }
    }

    clock_anim
}

#[allow(clippy::too_many_arguments)]
fn compute_modular_capsule_width(
    ctx: &egui::Context,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media_playing: bool,
    lyrics_ready: bool,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    pure_capsule_mode: bool,
    s: f32,
) -> f32 {
    if pure_capsule_mode {
        if clock_has_extended_display(settings) {
            let clock_w = ctx.fonts(|fonts| measure_capsule_clock_width(fonts, now, settings, s));
            let total_w = CAPSULE_EDGE_INSET * 2.0 * s + 24.5 * s + 8.0 * s + clock_w + 4.0 * s;
            return total_w.clamp(96.0 * s, 1400.0 * s);
        }
        return (103.0 * s).clamp(96.0, 112.0);
    }
    let pomo_active = !matches!(pomo, Pomodoro::Idle);
    let weather_city = (settings.capsule_show_weather && settings.weather_enabled)
        .then(|| extras.weather.office.as_ref().or(extras.weather.home.as_ref()))
        .flatten();
    let sys_bat = settings.capsule_show_battery.then_some(extras.sys_bat).flatten();
    let ai_accounts = pick_capsule_ai_quota_accounts(settings);
    let shown_quota_providers: Vec<AiProvider> = ai_accounts.iter().map(|a| a.provider).collect();
    let ai_ring_count = ai_accounts.len();
    let ai_active = ai_ring_count > 0;
    let wireless_devs = if settings.capsule_show_wireless {
        pick_capsule_wireless_devices(extras.bt_devices, &settings.capsule_wireless_pinned, settings.capsule_wireless_only_selected)
    } else {
        Vec::new()
    };
    let plugin_cap = active_plugin_capsule(extras.plugin_capsules);
    let ai_session_layout = resolve_ai_session_capsule_layout(
        settings,
        extras.ai_sessions_snapshot,
        extras.ai_session_completed_acked,
        &shown_quota_providers,
        now.timestamp(),
    );
    let ai_session_strip = ai_session_layout.standalone.as_ref();
    let stock_pill = resolve_capsule_stock(settings, extras.stock_snapshot);
    let has_extra_widgets = sys_bat.is_some()
        || weather_city.is_some()
        || ai_active
        || !wireless_devs.is_empty()
        || stock_pill.is_some()
        || plugin_cap.is_some()
        || ai_session_strip.is_some();

    let privacy = super::active_privacy_usage(ctx);
    let has_mic = !privacy.mic_apps.is_empty();
    let has_cam = !privacy.cam_apps.is_empty();
    let privacy_dots_w = if has_mic && has_cam {
        18.0 * s
    } else if has_mic || has_cam {
        9.0 * s
    } else {
        0.0
    };
    let privacy_extra_w = if privacy_dots_w > 0.0 {
        5.0 * s + privacy_dots_w
    } else {
        0.0
    };

    // Classic fast-path dimensions when no extra modular widgets are active
    // and Clock is enabled without extended display (preserves exact compact dimensions for existing layouts).
    if settings.capsule_show_clock && !has_extra_widgets && !clock_has_extended_display(settings) {
        if media_playing && !pomo_active {
            // 始终保留最左侧猫爪百宝袋入口（25pt + 7.5pt 间距），防止播放音乐时百宝袋丢失
            let orb_reserve = 32.5 * s;
            let music_width = if lyrics_ready {
                (365.0 * s).clamp(324.0, 410.0)
            } else {
                (250.0 * s).clamp(216.0, 296.0)
            } + orb_reserve;
            let reminder_space = if bag.items.is_empty() {
                0.0
            } else {
                notice_strip_width(bag.items.len(), s) + 6.0 * s
            };
            return music_width + reminder_space + privacy_extra_w;
        }
        if !media_playing {
            if bag.items.len() > 1 {
                let context_width = if pomo_active { 186.5 } else { 120.5 };
                return notice_strip_width(bag.items.len(), s) + context_width * s + privacy_extra_w;
            }
            if pomo_active {
                return (196.0 * s).clamp(174.0, 218.0) + privacy_extra_w;
            }
            return (103.0 * s).clamp(96.0, 112.0) + privacy_extra_w;
        }
    }

    // 百宝袋猫爪球始终常驻胶囊最左侧，任何场景（包括播放音乐与多组件并存）都不隐藏
    let show_leading_orb = true;
    let show_right_notices =
        !bag.items.is_empty() && (bag.items.len() > 1 || media_playing || has_extra_widgets);

    let mut total_w = CAPSULE_EDGE_INSET * 2.0 * s;
    let mut item_count = 0usize;
    let gap = 7.5 * s;

    if show_leading_orb {
        total_w += 25.0 * s;
        item_count += 1;
    }

    ctx.fonts(|fonts| {
        for widget in settings.effective_capsule_order() {
            let w = match widget {
                CapsuleWidget::Battery => sys_bat.map(|(pct, charging)| {
                    let ring_w = 20.6 * s;
                    if !charging && pct < 25 {
                        let tw = fonts
                            .layout_no_wrap(
                                format!("{pct}%"),
                                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                Color32::WHITE,
                            )
                            .size()
                            .x;
                        ring_w + 4.0 * s + tw
                    } else {
                        ring_w
                    }
                }),
                CapsuleWidget::Clock => settings.capsule_show_clock.then(|| {
                    let cw = measure_capsule_clock_width(fonts, now, settings, s);
                    if clock_has_extended_display(settings) {
                        cw + 2.0 * s
                    } else {
                        cw.max(42.0 * s)
                    }
                }),
                CapsuleWidget::Weather => weather_city.map(|city| {
                    let tw = fonts
                        .layout_no_wrap(
                            format!("{:.0}°", city.temp_c),
                            tfont(Surface::Capsule, TypeRole::Headline, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    18.5 * s + 2.5 * s + tw + 4.0 * s
                }),
                CapsuleWidget::AiQuota => {
                    ai_active.then_some(capsule_ai_quota_rings_width(ai_ring_count, s))
                }
                CapsuleWidget::Wireless => (!wireless_devs.is_empty()).then(|| {
                    let mut ww = 0.0_f32;
                    for (i, dev) in wireless_devs.iter().enumerate() {
                        if i > 0 {
                            ww += 5.5 * s;
                        }
                        ww += 20.5 * s;
                        if let Some(pct) =
                            wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                        {
                            let tw = fonts
                                .layout_no_wrap(
                                    format!("{pct}%"),
                                    tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                    Color32::WHITE,
                                )
                                .size()
                                .x;
                            ww += 2.5 * s + tw;
                        }
                    }
                    ww + 2.0 * s
                }),
                CapsuleWidget::Music => media_playing.then(|| {
                    let caption_w = if lyrics_ready { 242.0 * s } else { 126.0 * s };
                    21.5 * s + 7.0 * s + caption_w + 8.0 * s + 17.0 * s
                }),
                CapsuleWidget::Focus => pomo_active.then(|| {
                    let rem_secs = pomo.remaining_seconds().unwrap_or(0);
                    let mut mmss = format_mmss(f64::from(rem_secs));
                    if pomo.is_paused() {
                        mmss.push_str(" 已暂停");
                    }
                    let tw = fonts
                        .layout_no_wrap(
                            mmss,
                            tfont(Surface::Capsule, TypeRole::Headline, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    19.0 * s + tw + 9.0 * s
                }),
                CapsuleWidget::Stock => stock_pill.as_ref().map(|st| {
                    let name_w = fonts
                        .layout_no_wrap(
                            st.short_name.clone(),
                            tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    let pct_w = fonts
                        .layout_no_wrap(
                            st.pct_text.clone(),
                            tfont(Surface::Capsule, TypeRole::Caption, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    name_w.max(pct_w) + 8.0 * s
                }),
            };
            if let Some(w) = w {
                if item_count > 0 {
                    total_w += gap;
                }
                total_w += w;
                item_count += 1;
            }
        }

        if let Some((_, summary)) = plugin_cap {
            let tw = fonts
                .layout_no_wrap(
                    summary.text.trim().to_owned(),
                    tfont(Surface::Capsule, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                .min(72.0 * s);
            if item_count > 0 {
                total_w += 6.0 * s;
            }
            total_w += tw + 12.0 * s;
            item_count += 1;
        }

        if let Some(strip) = ai_session_strip {
            if item_count > 0 {
                total_w += 6.0 * s;
            }
            total_w += ai_session_capsule_strip_width(strip, s);
            item_count += 1;
        }
    });

    if show_right_notices {
        if item_count > 0 {
            total_w += if item_count == 1 && show_leading_orb {
                8.0 * s
            } else {
                6.0 * s
            };
        }
        total_w += notice_strip_width(bag.items.len(), s);
    }

    if privacy_dots_w > 0.0 {
        if item_count > 0 || show_right_notices {
            total_w += 5.0 * s;
        }
        total_w += privacy_dots_w;
    }

    total_w.clamp(46.0 * s, 1400.0 * s)
}

fn compact_hud_tone_colors(
    tone: CompactHudTone,
    skin: &DesktopSkinPalette,
) -> (Color32, Color32, Option<Color32>) {
    match tone {
        CompactHudTone::Positive => {
            let accent = if skin.is_dark {
                Color32::from_rgb(0x34, 0xD3, 0x99)
            } else {
                Color32::from_rgb(0x16, 0xA3, 0x4A)
            };
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Accent => {
            let accent = skin.sapphire;
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Warning => {
            let accent = if skin.is_dark {
                Color32::from_rgb(0xFB, 0xBF, 0x24)
            } else {
                Color32::from_rgb(0xD9, 0x77, 0x06)
            };
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.15 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.34 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Alert => {
            let accent = skin.coral;
            let fill = mix_rgb(skin.surface, accent, if skin.is_dark { 0.24 } else { 0.14 });
            let fg = ensure_contrast_over(accent, fill, 4.5);
            let border = mix_rgb(skin.surface, accent, if skin.is_dark { 0.44 } else { 0.32 });
            (fill, fg, Some(border))
        }
        CompactHudTone::Muted => {
            let fill = skin.segmented_well;
            let fg = ensure_contrast_over(skin.text_secondary, fill, 4.5);
            (fill, fg, None)
        }
    }
}

fn compute_compact_hud_width(ctx: &egui::Context, hud: &CompactHudVisual, s: f32) -> f32 {
    match hud {
        CompactHudVisual::Volume { .. } => COMPACT_VOLUME_HUD_WIDTH * s,
        CompactHudVisual::Bluetooth {
            connected,
            device_name,
            battery,
        } => {
            let (name_w, right_w) = ctx.fonts(|fonts| {
                let nw = fonts
                    .layout_no_wrap(
                        device_name.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let rw = if let Some(pct) = *battery {
                    let pw = fonts
                        .layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    20.0 * s + 4.0 * s + pw
                } else {
                    let pill_txt = if *connected { "已连接" } else { "已断开" };
                    let pw = fonts
                        .layout_no_wrap(
                            pill_txt.to_owned(),
                            tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x;
                    (pw + 12.0 * s).max(40.0 * s)
                };
                (nw, rw)
            });
            (11.0 * s + 20.0 * s + 8.0 * s + name_w + 10.0 * s + right_w + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
        CompactHudVisual::Power { label, percent, .. } => {
            let (label_w, pct_w) = ctx.fonts(|fonts| {
                let lw = fonts
                    .layout_no_wrap(
                        label.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let pw = (*percent).map_or(0.0, |pct| {
                    fonts
                        .layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                            Color32::WHITE,
                        )
                        .size()
                        .x
                        .max(28.0 * s)
                });
                (lw, pw)
            });
            let bar_extra = if percent.is_some() {
                8.0 * s + 42.0 * s + 7.0 * s + pct_w
            } else {
                4.0 * s
            };
            (11.0 * s + 18.0 * s + 7.0 * s + label_w + bar_extra + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
        CompactHudVisual::StatusPill { title, pill, .. } => {
            let (title_w, pill_w) = ctx.fonts(|fonts| {
                let tw = fonts
                    .layout_no_wrap(
                        title.clone(),
                        tfont(Surface::Banner, TypeRole::Headline, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x;
                let pw = (fonts
                    .layout_no_wrap(
                        pill.clone(),
                        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
                        Color32::WHITE,
                    )
                    .size()
                    .x
                    + 12.0 * s)
                    .max(36.0 * s);
                (tw, pw)
            });
            (11.0 * s + 18.0 * s + 7.0 * s + title_w + 10.0 * s + pill_w + 11.0 * s)
                .clamp(COMPACT_HUD_MIN_WIDTH * s, COMPACT_HUD_MAX_WIDTH * s)
        }
    }
}

fn compact_notice_radius(_icon: PawBagIcon, slot_radius: f32, scale: f32) -> f32 {
    slot_radius.min(9.4 * scale)
}

fn notice_strip_width(item_count: usize, scale: f32) -> f32 {
    if item_count == 0 {
        return 0.0;
    }
    (item_count as f32 * NOTICE_ICON_WIDTH + item_count.saturating_sub(1) as f32 * NOTICE_GAP)
        * scale
}

fn is_compact_single_line_live_notice(notice: &PawBagPendingItem) -> bool {
    if CompactHudVisual::from_notice(notice).is_some()
        || matches!(notice.action, PawBagAction::CopyOtp(_))
    {
        return false;
    }
    if notice.is_messenger() {
        return true;
    }
    let summary = notice.summary.trim();
    summary.is_empty() || summary == notice.title.as_str()
}

fn compute_inline_quick_notice_width_ex(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    is_live_banner: bool,
    max_w: f32,
    s: f32,
) -> f32 {
    let title = notices::inline_notice_title(notice);
    let has_primary = !notice.action_label.is_empty()
        && (!is_live_banner || notice.action != PawBagAction::DismissOnly);
    let can_ignore =
        notice.is_messenger() && matches!(notice.action, PawBagAction::OpenMessenger(_));
    let (title_w, primary_w, snooze_w, ignore_w) = ctx.fonts(|fonts| {
        let tw = fonts
            .layout_no_wrap(
                title.into_owned(),
                tfont(Surface::Banner, TypeRole::Headline, s),
                Color32::WHITE,
            )
            .size()
            .x;
        let pw = if has_primary {
            (fonts
                .layout_no_wrap(
                    notice.action_label.clone(),
                    tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 16.0 * s)
                .max(42.0 * s)
        } else {
            0.0
        };
        let sw = if can_snooze {
            (fonts
                .layout_no_wrap(
                    "稍后".to_string(),
                    tfont(Surface::Banner, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 14.0 * s)
                .max(34.0 * s)
        } else {
            0.0
        };
        let iw = if can_ignore {
            (fonts
                .layout_no_wrap(
                    "忽略".to_string(),
                    tfont(Surface::Banner, TypeRole::Caption, s),
                    Color32::WHITE,
                )
                .size()
                .x
                + 14.0 * s)
                .max(34.0 * s)
        } else {
            0.0
        };
        (tw, pw, sw, iw)
    });

    let left_pad = (CAPSULE_EDGE_INSET + 20.0 + 7.0) * s;
    let mid_gap = 14.0 * s;
    let right_pad = 8.0 * s;
    let mut buttons_w = 0.0_f32;
    if has_primary {
        buttons_w += primary_w;
    }
    if can_snooze {
        if buttons_w > 0.0 {
            buttons_w += 5.0 * s;
        }
        buttons_w += snooze_w;
    }
    if can_ignore {
        if buttons_w > 0.0 {
            buttons_w += 5.0 * s;
        }
        buttons_w += ignore_w;
    }
    if !has_primary && !can_snooze && !can_ignore {
        buttons_w += 18.0 * s;
    }
    (left_pad + title_w + mid_gap + buttons_w + right_pad).clamp(196.0 * s, max_w * s)
}

fn compute_inline_quick_notice_width(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    s: f32,
) -> f32 {
    compute_inline_quick_notice_width_ex(ctx, notice, can_snooze, false, 392.0, s)
}

fn compute_compact_live_notice_width(
    ctx: &egui::Context,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    s: f32,
) -> f32 {
    compute_inline_quick_notice_width_ex(ctx, notice, can_snooze, true, 290.0, s)
}

impl PawPanelState {
    fn open_ai_quota_from_capsule_hit(
        &mut self,
        settings: &Settings,
        arg: Option<&str>,
        commands: &mut Vec<StageCommand>,
    ) {
        if let Some(arg) = arg {
            if let Some(acc_id) = arg.strip_prefix("sessions:") {
                if !acc_id.is_empty() && settings.ai_quota.selected_account_id != acc_id {
                    commands.push(StageCommand::SelectAiQuotaAccount(acc_id.to_owned()));
                }
                self.open_ai_sessions_tab();
            } else if arg == "sessions" {
                self.open_ai_sessions_tab();
            } else {
                if let Some(acc_id) = arg.strip_prefix("quota:") {
                    if !acc_id.is_empty() && settings.ai_quota.selected_account_id != acc_id {
                        commands.push(StageCommand::SelectAiQuotaAccount(acc_id.to_owned()));
                    }
                }
                self.open_ai_quota_tab();
            }
        } else {
            self.open_ai_quota_tab();
        }
        commands.push(StageCommand::SetPawTab(PawTab::AiQuota));
    }

    /// 在独立顶部透明视口（`TopFixed` / `FreeStay` 模式 `"PawkitTopPaw"`）中渲染灵动胶囊、避让细线与展开面板。
    pub fn render_top_fixed(
        &mut self,
        ctx: &egui::Context,
        input: TopFixedPawInput<'_>,
    ) -> PawFrameOutput {
        let mut out = PawFrameOutput::default();
        let now_min = (input.now.hour() * 60 + input.now.minute()) as u16;
        let skin = resolve_effective_desktop_skin(
            ctx,
            input.settings,
            now_min,
            system_prefers_dark(ctx),
        );
        set_desktop_skin(ctx, skin);

        let p = input.placement;
        let stage_bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(p.win_w_pt, p.win_h_pt));
        let reduce_motion = input.settings.paw_reduce_motion;
        let ui_s = stage_ui_scale(input.settings.stage_scale);
        let style = PawCushionStyle::from_preset(
            input.settings.paw_preset,
            input.settings.paw_custom_color,
        );

        let cur_track_key = input.media.map(|m| m.track_key()).unwrap_or_default();
        if cur_track_key != self.last_track_key {
            self.last_track_key = cur_track_key;
            self.lyrics_manual_scroll = false;
            self.music_seek_preview = None;
        }
        let mut bag = resolve_paw_bag_summary_with_reminders(
            input.settings,
            &input.daily.reminders,
            input.now,
            input.sedentary_secs,
            input.recent_otps,
            input.calendar,
            input.unreads,
            input.active_bubble_kind,
            self.open,
            input.is_top_fixed_mode,
        );
        self.add_pending_notices(&mut bag, input.settings, input.now.timestamp());
        self.prune_ai_low_quota_acks(input.settings);

        let morph_t = self
            .top_capsule_morph_t
            .unwrap_or(if input.is_top_fixed_mode { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        // 仅在固定于屏幕顶边或任务栏且未被拉离时才呈现灵动胶囊；一经拉离立即恢复纯净圆球
        let is_top_capsule = input.is_top_fixed_mode && morph_t > 0.80;
        let is_notch = is_top_capsule
            && !p.panel_opens_upward
            && input.settings.paw_top_shape == PawTopShape::Notch;
        let (hovering_files, dropped_files) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                !i.raw.dropped_files.is_empty(),
            )
        });
        let drag_restore_id = Id::new("pawkit_capsule_file_drag_restore");
        if dropped_files {
            ctx.data_mut(|d| {
                d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, None);
            });
            if !self.open || self.active_tab != PawTab::Shelf {
                self.open_with_tab(Some(PawTab::Shelf), input.settings.paw_default_tab);
                out.animating = true;
            }
            self.opened_by_hover = false;
            self.pointer_entered_open_panel = false;
        } else if hovering_files {
            let has_restore = ctx
                .data(|d| {
                    d.get_temp::<Option<(bool, PawTab)>>(drag_restore_id)
                        .flatten()
                })
                .is_some();
            if !has_restore && (!self.open || self.active_tab != PawTab::Shelf) {
                let prev = (self.open, self.active_tab);
                ctx.data_mut(|d| {
                    d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, Some(prev));
                });
                self.open_with_tab(Some(PawTab::Shelf), input.settings.paw_default_tab);
                self.opened_by_hover = false;
                out.animating = true;
            }
        } else if let Some((prev_open, prev_tab)) = ctx.data_mut(|d| {
            let v = d
                .get_temp::<Option<(bool, PawTab)>>(drag_restore_id)
                .flatten();
            if v.is_some() {
                d.insert_temp::<Option<(bool, PawTab)>>(drag_restore_id, None);
            }
            v
        }) {
            self.active_tab = prev_tab;
            if self.temp_unlisted_tab == Some(PawTab::Shelf) {
                self.temp_unlisted_tab = None;
            }
            if !prev_open {
                self.open = false;
                self.opened_by_hover = false;
                self.pointer_entered_open_panel = false;
            }
            self.measured_tab_panel_h = None;
            self.refresh_panel_size_hint_for_active_page();
            out.animating = true;
        }
        let was_open = self.open;
        let show_collapsed_capsule = is_top_capsule && !was_open;
        if is_top_capsule {
            out.animating |= self.step_panel_reveal(input.dt_anim, reduce_motion);
        }
        let progress = self.panel_t.clamp(0.0, 1.0);
        let showing_top_panel = is_top_capsule && (was_open || progress > 0.004);
        let cap_s = ui_s.min(1.06);
        let multiple_notices = bag.items.len() > 1;

        // Step 2：最大化/前倾窗口遮挡顶栏时的智能自动避让（仅顶部停靠启用，自动缩成极低存在感细线，鼠标贴近即平滑唤回完整胶囊）
        let cursor_wakes_top = input.cursor_in_window.is_some_and(|pt| {
            let wake_half_w = if self.top_avoid_slim_t > 0.45 {
                68.0 * cap_s
            } else {
                (self.capsule_anim_w * 0.5 + 10.0).max(76.0 * cap_s)
            };
            let wake_bottom = if self.top_avoid_slim_t > 0.45 {
                stage_bounds.min.y + 18.0 * cap_s
            } else {
                stage_bounds.min.y + 44.0 * cap_s
            };
            let anchor_x = p
                .paw_center_x_in_win
                .clamp(wake_half_w + 2.0, (p.win_w_pt - wake_half_w - 2.0).max(wake_half_w + 2.0));
            pt.y >= stage_bounds.top() - 4.0
                && pt.y <= wake_bottom
                && (pt.x - anchor_x).abs() <= wake_half_w
        });
        let live_banner_wakes_top = show_collapsed_capsule
            && !self.pure_capsule_mode
            && input.top_presents
            && input.settings.paw_treasure_bag_events
            && !self.notice_popover_open
            && !self.show_context_menu
            && self.bag_is_presenting
            && self.synced_bubble_notice.as_ref().is_some_and(|sb| {
                let key = if !self.reminders_managed {
                    bag.items
                        .iter()
                        .find(|c| {
                            c.icon != PawBagIcon::Paw
                                && c.icon == sb.icon
                                && (c.action == sb.action || (c.is_messenger() && sb.is_messenger()))
                        })
                        .map_or(sb.key.as_str(), |c| c.key.as_str())
                } else {
                    sb.key.as_str()
                };
                !self.seen_notice_keys.iter().any(|k| k.as_str() == key)
                    || (self.live_notice_key.as_deref() == Some(key)
                        && self.live_notice_remaining > 0.0)
            });
        let want_top_slim = show_collapsed_capsule
            && !input.settings.paw_anchor_mode.is_taskbar()
            && input.settings.paw_top_auto_avoid
            && self.top_avoid_overlap
            && !self.notice_popover_open
            && !self.show_context_menu
            && !self.dragging_top_paw
            && !cursor_wakes_top
            && !hovering_files
            && !live_banner_wakes_top;
        out.animating |= step_spring_1d(
            &mut self.top_avoid_slim_t,
            &mut self.top_avoid_slim_vel,
            if want_top_slim { 1.0 } else { 0.0 },
            input.dt_anim,
            if want_top_slim {
                SpringPreset::SNAPPY_EXIT
            } else {
                SpringPreset::ISLAND_MORPH
            },
            0.004,
            reduce_motion,
        );
        let slim_t = if show_collapsed_capsule {
            self.top_avoid_slim_t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if slim_t > 0.12 {
            self.slim_wake_hover_cooldown = 0.50;
        } else if self.slim_wake_hover_cooldown > 0.0 {
            self.slim_wake_hover_cooldown = (self.slim_wake_hover_cooldown - input.dt_anim).max(0.0);
        }

        let allow_live_banner = input.top_presents
            && is_top_capsule
            && (slim_t < 0.35 || live_banner_wakes_top)
            && !self.notice_popover_open
            && !self.show_context_menu
            && (self.reminders_managed
                || !multiple_notices
                || self.synced_bubble_notice.as_ref().is_some_and(|n| {
                    matches!(n.icon, PawBagIcon::Calendar | PawBagIcon::TencentMeeting)
                        || n.is_messenger()
                }));
        let (live_notice, _, bell_anim) = self.step_notice_lifecycle(
            ctx,
            &bag,
            input.settings.paw_treasure_bag_events,
            input.dt_anim,
            self.top_hover_t > 0.1 || self.notice_popover_open,
            allow_live_banner,
        );
        out.animating |= bell_anim;
        if live_banner_wakes_top && live_notice.is_none() {
            out.animating = true;
            ctx.request_repaint();
        }

        if self.notice_popover_open {
            if let Some(ref key) = self.notice_popover_item {
                if !bag.items.iter().any(|item| item.key == *key) {
                    self.notice_popover_open = false;
                    self.notice_popover_item = None;
                }
            }
        }
        let inline_quick_notice: Option<(PawBagPendingItem, bool)> = if show_collapsed_capsule
            && slim_t < 0.35
            && !self.pure_capsule_mode
            && self.notice_popover_open
            && !bag.items.is_empty()
            && live_notice.is_none()
        {
            notices::select_inline_quick_notice(&bag, self.notice_popover_item.as_deref())
                .map(|item| (item.clone(), self.notice_can_snooze(item)))
        } else {
            None
        };

        let bt_devices = super::active_bt_devices(ctx);
        let sys_bat = super::active_system_battery(ctx);

        let media_playing = input.media.is_some_and(|m| m.playing)
            && input.settings.paw_music_bar_mode != PawMusicBarMode::Hidden;

        let compact_hud = live_notice.as_ref().and_then(CompactHudVisual::from_notice);
        let compact_single_line_live = live_notice
            .as_ref()
            .filter(|_| compact_hud.is_none())
            .filter(|n| is_compact_single_line_live_notice(n));
        let has_compact_single_line_live = compact_single_line_live.is_some();
        let full_capsule_h = if let Some(hud) = compact_hud.as_ref().filter(|_| show_collapsed_capsule) {
            match hud {
                CompactHudVisual::Bluetooth {
                    connected: true,
                    battery: Some(_),
                    ..
                } => (35.0 * cap_s).clamp(32.0, 38.0),
                _ => (33.0 * cap_s).clamp(30.0, 36.0),
            }
        } else if has_compact_single_line_live && show_collapsed_capsule {
            (35.0 * cap_s).clamp(33.0, 38.0)
        } else if live_notice.is_some() && show_collapsed_capsule {
            (38.0 * cap_s).clamp(34.0, 42.0)
        } else if inline_quick_notice.is_some() && show_collapsed_capsule {
            (35.0 * cap_s).clamp(33.0, 38.0)
        } else {
            (33.0 * cap_s).clamp(30.0, 36.0)
        };
        let slim_capsule_h = (8.5 * cap_s).clamp(7.0, 10.0);
        let capsule_h = full_capsule_h + (slim_capsule_h - full_capsule_h) * slim_t;
        // 只随显示模式或播放状态变宽，换句时保留时钟和提醒的命中位置。
        let lyrics_ready = input.settings.lyrics_enabled
            && input.lyrics.zip(input.media).is_some_and(|(lyrics, media)| {
                lyrics.effective_sync_state(Some(media)) == SyncState::Synced
            });
        let desired_full_w = if let Some(ref hud) = compact_hud {
            compute_compact_hud_width(ctx, hud, cap_s)
        } else if let Some(notice) = compact_single_line_live {
            let can_snooze = notice.reminder_id.is_some() || notice.can_snooze_bubble;
            compute_compact_live_notice_width(ctx, notice, can_snooze, cap_s)
        } else if live_notice.is_some() {
            (348.0 * cap_s).clamp(260.0, 372.0)
        } else if let Some((ref notice, can_snooze)) = inline_quick_notice {
            compute_inline_quick_notice_width(ctx, notice, can_snooze, cap_s)
        } else {
            let extras = CapsuleExtras {
                weather: input.weather,
                bt_devices: &bt_devices,
                sys_bat,
                ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                ai_selected_windows: Some(&self.ai_selected_window_by_account),
                ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                stock_snapshot: self.stock_snapshot.as_deref(),
                plugin_capsules: &self.plugin_capsules,
            };
            compute_modular_capsule_width(
                ctx,
                input.now,
                input.settings,
                input.pomo,
                media_playing,
                lyrics_ready,
                &bag,
                &extras,
                self.pure_capsule_mode,
                cap_s,
            )
        };
        self.last_desired_capsule_w_pt = desired_full_w;

        if self.capsule_anim_w <= 1.0 || !is_top_capsule {
            self.capsule_anim_w = desired_full_w;
            self.capsule_anim_w_vel = 0.0;
        } else {
            out.animating |= step_spring_1d(
                &mut self.capsule_anim_w,
                &mut self.capsule_anim_w_vel,
                desired_full_w,
                input.dt_anim,
                SpringPreset::ISLAND_MORPH,
                0.22,
                reduce_motion,
            );
        }

        let notch_slim_fade = (1.0 - (slim_t / 0.45).clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let collapsed_notch_flare = if is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE * notch_slim_fade
        } else {
            0.0
        };
        let collapsed_notch_flare_h = if is_notch {
            crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE_H * notch_slim_fade
        } else {
            0.0
        };
        let cap_h_margin = if is_notch {
            collapsed_notch_flare + 6.0
        } else {
            3.0
        };
        let max_cap_w = self
            .taskbar_capsule_max_w_pt
            .map_or(p.win_w_pt - cap_h_margin * 2.0, |m| {
                (m - cap_h_margin * 2.0).min(p.win_w_pt - cap_h_margin * 2.0)
            })
            .max(capsule_h);
        let slim_w = (112.0 * cap_s).min(max_cap_w);
        let unslim_w = self.capsule_anim_w.min(max_cap_w).max(full_capsule_h);
        let full_capsule_w = unslim_w + (slim_w - unslim_w) * slim_t;
        let capsule_w = (capsule_h + (full_capsule_w - capsule_h) * morph_t)
            .min(max_cap_w)
            .max(capsule_h);
        let effective_capsule_h = if is_top_capsule && p.panel_opens_upward {
            capsule_h.min((p.win_h_pt - 2.0).max(24.0))
        } else {
            capsule_h
        };
        let cap_top_pad = if is_notch {
            0.0
        } else {
            3.0 * (1.0 - slim_t) + 1.5 * slim_t
        };
        let paw_size = (38.0 * ui_s.min(1.12)).clamp(34.0, 42.0);
        let paw_center = Pos2::new(
            p.paw_center_x_in_win
                .clamp(22.0, (p.win_w_pt - 22.0).max(22.0)),
            if is_top_capsule && !p.panel_opens_upward {
                (stage_bounds.min.y + cap_top_pad + effective_capsule_h * 0.5)
                    .clamp(4.0, (p.win_h_pt - 4.0).max(4.0))
            } else if is_top_capsule && p.panel_opens_upward {
                let half_h = (effective_capsule_h * 0.5).max(12.0);
                p.paw_center_y_in_win
                    .clamp(half_h, (p.win_h_pt - half_h).max(half_h))
            } else {
                p.paw_center_y_in_win
                    .clamp(22.0, (p.win_h_pt - 22.0).max(22.0))
            },
        );
        let paw_rect = if is_top_capsule {
            let min_cx = capsule_w * 0.5 + cap_h_margin;
            let max_cx = (p.win_w_pt - capsule_w * 0.5 - cap_h_margin).max(min_cx);
            let cx = paw_center.x.clamp(min_cx, max_cx);
            let cap_cy = if p.panel_opens_upward {
                let min_cy = effective_capsule_h * 0.5 + 1.0;
                let max_cy = (p.win_h_pt - effective_capsule_h * 0.5 - 1.0).max(min_cy);
                paw_center.y.clamp(min_cy, max_cy)
            } else {
                stage_bounds.min.y + cap_top_pad + effective_capsule_h * 0.5
            };
            Rect::from_center_size(Pos2::new(cx, cap_cy), Vec2::new(capsule_w, effective_capsule_h))
        } else {
            Rect::from_center_size(paw_center, Vec2::splat(paw_size + 4.0))
        };

        let paw_visible = match input.settings.paw_visibility {
            PawVisibility::Always => true,
            PawVisibility::NearHover => {
                self.open
                    || self.notice_popover_open
                    || self.bag_is_presenting
                    || !bag.items.is_empty()
                    || live_notice.is_some()
                    || hovering_files
                    || input
                        .cursor_in_window
                        .is_some_and(|pt| paw_rect.expand(9.0).contains(pt))
            }
            PawVisibility::Hidden => false,
        };
        if input.settings.paw_visibility == PawVisibility::Hidden {
            self.top_paw_alpha = 0.0;
            self.top_last_visibility = Some(PawVisibility::Hidden);
        } else if self.top_last_visibility != Some(input.settings.paw_visibility) {
            self.top_paw_alpha = if paw_visible { 1.0 } else { 0.0 };
            self.top_last_visibility = Some(input.settings.paw_visibility);
        } else {
            out.animating |= step_anim(
                &mut self.top_paw_alpha,
                if paw_visible { 1.0 } else { 0.0 },
                input.dt_anim,
                12.0,
                reduce_motion,
            );
        }

        let bridge_rect = if p.panel_opens_upward && show_collapsed_capsule && morph_t > 0.80 {
            Some(Rect::from_min_max(
                paw_rect.min,
                Pos2::new(paw_rect.max.x, stage_bounds.max.y),
            ))
        } else {
            top_capsule_hover_bridge_rect(
                stage_bounds.min.y,
                paw_rect,
                show_collapsed_capsule,
                morph_t,
            )
        };

        let cover_tex = if media_playing
            && is_top_capsule
            && slim_t <= 0.45
            && live_notice.is_none()
            && inline_quick_notice.is_none()
        {
            self.ensure_cover_texture(ctx, input.media)
        } else {
            None
        };

        let mut close_now = false;
        if self.top_paw_alpha > 0.02 && !showing_top_panel {
            let bridge_hovered = bridge_rect
                .zip(input.cursor_in_window)
                .is_some_and(|(r, pt)| r.contains(pt));
            let cursor_inside_stage = input
                .cursor_in_window
                .is_some_and(|pt| stage_bounds.expand(2.0).contains(pt));
            let interact_pos = input
                .cursor_in_window
                .or_else(|| ctx.input(|i| i.pointer.interact_pos()));
            let area = egui::Area::new(Id::new("peeko_top_paw_btn"))
                .order(Order::Middle)
                .fixed_pos(paw_rect.min)
                .default_size(paw_rect.size())
                .constrain_to(stage_bounds)
                .fade_in(false)
                .show(ctx, |ui| {
                    let (alloc_r, resp) =
                        ui.allocate_exact_size(paw_rect.size(), Sense::click_and_drag());
                    let hovered = cursor_inside_stage && (resp.hovered() || bridge_hovered);
                    out.animating |= step_anim(
                        &mut self.top_hover_t,
                        if hovered { 1.0 } else { 0.0 },
                        input.dt_anim,
                        14.0,
                        reduce_motion,
                    );
                    let mut zones = TopCapsuleZones::default();
                    if show_collapsed_capsule && morph_t > 0.14 {
                        let extras = CapsuleExtras {
                            weather: input.weather,
                            bt_devices: &bt_devices,
                            sys_bat,
                            ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                            ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                            ai_selected_windows: Some(&self.ai_selected_window_by_account),
                            ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                            ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                            stock_snapshot: self.stock_snapshot.as_deref(),
                            plugin_capsules: &self.plugin_capsules,
                        };
                        let surface_painter = if is_notch {
                            ctx.layer_painter(ui.layer_id()).with_clip_rect(stage_bounds)
                        } else {
                            ui.painter().clone()
                        };
                        let notch_cfg =
                            is_notch.then_some((collapsed_notch_flare, collapsed_notch_flare_h));
                        zones = paint_top_island_capsule_with_surface(
                            ui.painter(),
                            &surface_painter,
                            alloc_r,
                            &style,
                            &skin,
                            self.top_hover_t,
                            self.top_paw_alpha,
                            true,
                            morph_t,
                            slim_t,
                            notch_cfg,
                            input.now,
                            input.settings,
                            input.pomo,
                            input.media,
                            cover_tex.as_ref(),
                            input.lyrics,
                            &bag,
                            &extras,
                            live_notice.as_ref(),
                            inline_quick_notice
                                .as_ref()
                                .map(|(item, snooze)| (item, *snooze)),
                            self.live_notice_elapsed,
                            interact_pos,
                            input.life_time,
                            self.pure_capsule_mode,
                            cap_s,
                        );
                        out.animating |= zones.marquee_animating;
                    } else {
                        let (mag_off, mag_anim) = magnetic_pull_offset(
                            ctx,
                            Id::new("peeko_mag_top_sphere"),
                            alloc_r.center(),
                            interact_pos,
                            paw_size * 0.92,
                            2.8,
                            reduce_motion,
                        );
                        out.animating |= mag_anim;
                        let draw_center = alloc_r.center() + mag_off;
                        let (focus_frac, music_playing, pending_accent, bag_icon, bag_dot) =
                            sphere_ambient_params(input.pomo, input.media, input.settings, &bag);
                        paint_sphere_ambient_status(
                            ui.painter(),
                            draw_center,
                            paw_size,
                            focus_frac,
                            music_playing,
                            input.life_time,
                            pending_accent,
                            self.top_paw_alpha,
                        );
                        if music_playing && !reduce_motion {
                            out.animating = true;
                        }
                        paint_treasure_bag_cushion_rotated(
                            ui.painter(),
                            draw_center,
                            paw_size,
                            &style,
                            self.top_hover_t,
                            self.open,
                            self.top_paw_alpha,
                            bag_icon,
                            bag_dot,
                            self.sphere_spin_rad,
                        );
                        if self.pending_charge_ratio.is_some()
                            || self.aiming_ring_active
                            || self.near_cat_return_glow
                        {
                            paint_sphere_charge_ring(
                                ui.painter(),
                                draw_center,
                                paw_size,
                                self.pending_charge_ratio.unwrap_or(1.0),
                                self.aiming_ring_active || self.near_cat_return_glow,
                                self.top_paw_alpha,
                            );
                        }
                    }

                    if hovering_files {
                        let drag_col = skin.caramel.gamma_multiply(self.top_paw_alpha);
                        if is_notch && show_collapsed_capsule && morph_t > 0.14 {
                            let drag_painter =
                                ctx.layer_painter(ui.layer_id()).with_clip_rect(stage_bounds);
                            let notch_rad = crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS
                                .min(alloc_r.height() * 0.5);
                            let pts = crate::ui::notch_shape::notch_outline(
                                alloc_r,
                                collapsed_notch_flare,
                                collapsed_notch_flare_h,
                                notch_rad,
                            );
                            if pts.len() >= 2 {
                                drag_painter.add(egui::Shape::line(
                                    pts,
                                    Stroke::new(1.8 * cap_s, drag_col),
                                ));
                            }
                        } else {
                            let ring_radius = alloc_r.height().min(alloc_r.width()) * 0.5;
                            ui.painter().rect_stroke(
                                alloc_r,
                                ring_radius,
                                Stroke::new(1.8 * cap_s, drag_col),
                                StrokeKind::Outside,
                            );
                        }
                        let drop_hit = alloc_r.expand(4.0).intersect(stage_bounds);
                        if drop_hit.is_positive() {
                            out.interactive_rects.push(drop_hit);
                        }
                    }

                    let over_music = interact_pos.is_some_and(|cur| zones.is_music_at(cur));
                    let over_inline_btn = interact_pos.is_some_and(|cur| {
                        zones
                            .live_action
                            .as_ref()
                            .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                            || zones
                                .live_snooze
                                .as_ref()
                                .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                            || zones
                                .live_ignore
                                .as_ref()
                                .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                            || zones
                                .live_dismiss
                                .is_some_and(|r| r.expand(3.0).contains(cur))
                            || zones
                                .inline_close_icon
                                .is_some_and(|r| r.expand(3.0).contains(cur))
                    });
                    if hovered || self.dragging_top_paw {
                        let over_caption = interact_pos.is_some_and(|cur| {
                            zones.music_caption.is_some_and(|r| r.contains(cur))
                        });
                        let over_orb_cursor = show_collapsed_capsule
                            && morph_t > 0.14
                            && interact_pos.is_some_and(|cur| {
                                zones.paw_orb.is_some_and(|r| r.expand(3.0).contains(cur))
                            });
                        let over_messenger_icon = interact_pos.is_some_and(|cur| {
                            zones.event_icon.is_some_and(|r| r.expand(2.0).contains(cur))
                        });
                        ctx.set_cursor_icon(if self.dragging_top_paw {
                            CursorIcon::Grabbing
                        } else if inline_quick_notice.is_some() || has_compact_single_line_live {
                            if over_inline_btn || over_messenger_icon {
                                CursorIcon::PointingHand
                            } else {
                                CursorIcon::Default
                            }
                        } else if over_orb_cursor {
                            CursorIcon::Grab
                        } else if over_caption {
                            CursorIcon::Default
                        } else {
                            CursorIcon::PointingHand
                        });
                    }

                    let hover_probe = interact_pos.map(|p| {
                        if alloc_r.contains(p) {
                            p
                        } else {
                            Pos2::new(p.x, alloc_r.center().y)
                        }
                    });
                    let notice_hit_at = |pos: Pos2| {
                        zones.notice_slots.iter().any(|r| r.expand(3.0).contains(pos))
                            || zones.notice_at(pos).is_some()
                            || zones.more_notices.is_some_and(|r| r.expand(2.0).contains(pos))
                            || zones.event_icon.is_some_and(|r| r.expand(2.0).contains(pos))
                    };
                    let over_notice_or_inline = inline_quick_notice.is_some()
                        || over_inline_btn
                        || interact_pos.is_some_and(&notice_hit_at)
                        || (hovered && hover_probe.is_some_and(&notice_hit_at));
                    let over_sub_btn = over_notice_or_inline
                        || interact_pos.is_some_and(|cur| {
                            zones
                                .slot_pill
                                .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                                || zones.widget_at(cur).is_some()
                                || zones
                                    .plugin_hit
                                    .as_ref()
                                    .is_some_and(|(r, _)| r.expand(2.0).contains(cur))
                                || zones
                                    .ai_session_hit
                                    .is_some_and(|r| r.expand(2.0).contains(cur))
                        });

                    // 顶栏/任务栏灵动胶囊鼠标放上自动展开并直达对应组件页（留出 180ms 从容起手窗口，细条刚唤醒后预留 500ms 冷却，按下/拖拽/悬停在未读提醒上绝不抢手展开）
                    if show_collapsed_capsule
                        && !self.pure_capsule_mode
                        && input.settings.paw_capsule_hover_expand
                        && slim_t <= 0.12
                        && self.slim_wake_hover_cooldown <= 0.0
                        && morph_t > 0.80
                        && hovered
                        && !over_notice_or_inline
                        && live_notice.is_none()
                        && !self.notice_popover_open
                        && !self.show_context_menu
                        && !self.dragging_top_paw
                        && !input.gesture_owns_click
                        && !input.pointer_down
                        && !self.hover_rearm_needed
                        && !self.has_pending_paw_orb_double_click()
                    {
                        self.top_hover_dwell += input.dt_anim;
                        out.animating = true;
                        if self.top_hover_dwell >= 0.18 {
                            let mut opened_target = false;
                            if let Some(probe) = hover_probe {
                                if let Some((r, pid)) = zones.plugin_hit.as_ref() {
                                    if r.expand(2.0).contains(probe) {
                                        self.open_plugin_panel(pid.clone());
                                        opened_target = true;
                                    }
                                }
                                if !opened_target {
                                    if let Some(r) = zones.ai_session_hit {
                                        if r.expand(2.0).contains(probe) {
                                            self.open_ai_sessions_tab();
                                            out.commands
                                                .push(StageCommand::SetPawTab(PawTab::AiQuota));
                                            opened_target = true;
                                        }
                                    }
                                }
                                if !opened_target {
                                    if let Some((_, tab, target_arg)) = zones.widget_at(probe) {
                                        let target_tab = *tab;
                                        let arg_clone = target_arg.clone();
                                        if target_tab == PawTab::Stock {
                                            if let Some(sec_id) = arg_clone
                                                .as_deref()
                                                .and_then(SecurityId::parse_prefixed)
                                            {
                                                self.open_stock_detail(sec_id.clone());
                                                self.stock_state.pending_kline_request = None;
                                                out.commands
                                                    .push(StageCommand::RequestStockKline(sec_id));
                                                out.commands
                                                    .push(StageCommand::SetPawTab(PawTab::Stock));
                                            } else {
                                                self.open_with_tab(
                                                    Some(PawTab::Stock),
                                                    input.settings.paw_default_tab,
                                                );
                                                out.commands
                                                    .push(StageCommand::SetPawTab(PawTab::Stock));
                                            }
                                        } else if target_tab == PawTab::AiQuota {
                                            self.open_ai_quota_from_capsule_hit(
                                                input.settings,
                                                arg_clone.as_deref(),
                                                &mut out.commands,
                                            );
                                        } else {
                                            self.open_with_tab(
                                                Some(target_tab),
                                                input.settings.paw_default_tab,
                                            );
                                            if target_tab == PawTab::Wireless {
                                                if let Some(dev_id) = arg_clone {
                                                    self.wireless_focus_id = Some(dev_id);
                                                }
                                            }
                                            out.commands
                                                .push(StageCommand::SetPawTab(target_tab));
                                        }
                                        opened_target = true;
                                    }
                                }
                                if !opened_target {
                                    if let Some((r, tab)) = zones.slot_pill {
                                        if r.expand(2.0).contains(probe) {
                                            self.open_with_tab(
                                                Some(tab),
                                                input.settings.paw_default_tab,
                                            );
                                            out.commands.push(StageCommand::SetPawTab(tab));
                                            opened_target = true;
                                        }
                                    }
                                }
                                if !opened_target && (over_music || zones.is_music_at(probe)) {
                                    self.open_with_tab(
                                        Some(PawTab::Music),
                                        input.settings.paw_default_tab,
                                    );
                                    opened_target = true;
                                }
                            } else if over_music {
                                self.open_with_tab(
                                    Some(PawTab::Music),
                                    input.settings.paw_default_tab,
                                );
                                opened_target = true;
                            }
                            if !opened_target {
                                let slot_tab = self.pending_capsule_slot_tab.take();
                                self.open_with_tab(slot_tab, input.settings.paw_default_tab);
                            }
                            self.opened_by_hover = true;
                            self.hover_leave_grace = 0.24;
                            self.top_hover_dwell = 0.0;
                            ctx.request_repaint();
                        }
                    } else {
                        self.top_hover_dwell = 0.0;
                        if !hovered {
                            self.hover_rearm_needed = false;
                        }
                    }

                    let (pri_pressed, sec_pressed) = ctx.input(|i| {
                        (
                            i.pointer.button_pressed(egui::PointerButton::Primary),
                            i.pointer.button_pressed(egui::PointerButton::Secondary),
                        )
                    });
                    let over_paw_orb = interact_pos.is_some_and(|cur| {
                        if show_collapsed_capsule && morph_t > 0.14 {
                            zones.paw_orb.is_some_and(|r| r.expand(3.0).contains(cur))
                        } else {
                            alloc_r.expand(2.0).contains(cur)
                        }
                    });
                    if pri_pressed {
                        self.note_paw_orb_press(over_paw_orb);
                    }
                    if hovered || resp.is_pointer_button_down_on() {
                        let allow_capsule_drag = if show_collapsed_capsule && morph_t > 0.14 {
                            over_paw_orb
                        } else {
                            true
                        };
                        if pri_pressed && allow_capsule_drag && !over_sub_btn {
                            self.show_context_menu = false;
                            out.paw_pressed_center_win = Some(alloc_r.center());
                            out.paw_pressed_kind = Some(PawPressKind::Primary);
                        } else if sec_pressed && allow_capsule_drag {
                            out.paw_pressed_center_win = Some(alloc_r.center());
                            out.paw_pressed_kind = Some(PawPressKind::Secondary);
                        }
                    }

                    let selected_notice = interact_pos.and_then(|pos| {
                        if let Some(live) = live_notice.as_ref() {
                            if zones.event_icon.is_some_and(|rect| rect.expand(2.0).contains(pos)) {
                                return Some(live);
                            }
                        }
                        let index = zones.notice_at(pos).or_else(|| {
                            zones.event_icon
                                .filter(|rect| rect.expand(2.0).contains(pos))
                                .map(|_| 0)
                        })?;
                        bag.items.get(index)
                    });
                    let pressed_notice_id = Id::new("peeko_top_pressed_notice_key");
                    let pri_released = ctx.input(|i| {
                        i.pointer.button_released(egui::PointerButton::Primary)
                    });
                    if pri_pressed {
                        self.pressed_top_messenger = selected_notice
                            .map(|item| &item.action)
                            .filter(|action| matches!(action, PawBagAction::OpenMessenger(_)))
                            .cloned();
                        let non_msg_key = selected_notice
                            .filter(|item| !matches!(item.action, PawBagAction::OpenMessenger(_)))
                            .map(|item| item.key.clone());
                        ctx.data_mut(|d| d.insert_temp(pressed_notice_id, non_msg_key));
                    }
                    let fallback_notice_click = if pri_released {
                        let prev: Option<String> = ctx
                            .data_mut(|d| {
                                let v = d.get_temp::<Option<String>>(pressed_notice_id).flatten();
                                d.insert_temp::<Option<String>>(pressed_notice_id, None);
                                v
                            });
                        prev.is_some()
                            && selected_notice
                                .is_some_and(|item| Some(item.key.as_str()) == prev.as_deref())
                    } else {
                        false
                    };

                    // 消息在按下时选中目标，松开时确认仍是同一个入口。
                    let mut handled_sub_click = false;
                    if (resp.clicked() || fallback_notice_click)
                        && !resp.dragged()
                        && !self.dragging_top_paw
                    {
                        if let Some(action) = self.pressed_top_messenger.take() {
                            if let Some(item) = selected_notice.filter(|item| item.action == action) {
                                self.show_context_menu = false;
                                if live_notice.is_some() {
                                    self.execute_reminder_item(
                                        item.clone(),
                                        input.settings.paw_default_tab,
                                        false,
                                        &mut close_now,
                                        &mut out,
                                    );
                                } else {
                                    self.execute_bag_action(
                                        action,
                                        input.settings.paw_default_tab,
                                        false,
                                        &mut close_now,
                                        &mut out,
                                    );
                                }
                            }
                            handled_sub_click = true;
                        }
                        if let Some(cur) = interact_pos.filter(|_| !handled_sub_click) {
                            if let Some((r, ref act)) = zones.live_action {
                                if r.expand(2.5).contains(cur) {
                                    self.execute_reminder_item(
                                        act.clone(),
                                        input.settings.paw_default_tab,
                                        false,
                                        &mut close_now,
                                        &mut out,
                                    );
                                    self.hover_rearm_needed = true;
                                    out.animating = true;
                                    handled_sub_click = true;
                                }
                            }
                            if !handled_sub_click {
                                if let Some((r, ref item)) = zones.live_snooze {
                                    if r.expand(2.5).contains(cur) {
                                        self.execute_notice_snooze(item, &mut out);
                                        self.live_notice_key = None;
                                        self.live_notice_remaining = 0.0;
                                        self.notice_popover_open = false;
                                        self.notice_popover_item = None;
                                        self.hover_rearm_needed = true;
                                        out.animating = true;
                                        handled_sub_click = true;
                                    }
                                }
                            }
                            if !handled_sub_click {
                                if let Some((r, ref item)) = zones.live_ignore {
                                    if r.expand(2.5).contains(cur) {
                                        self.execute_ignore_messenger(item, &mut out);
                                        self.hover_rearm_needed = true;
                                        out.animating = true;
                                        handled_sub_click = true;
                                    }
                                }
                            }
                            if !handled_sub_click {
                                let hit_dismiss = zones
                                    .live_dismiss
                                    .is_some_and(|r| r.expand(3.5).contains(cur))
                                    || zones
                                        .inline_close_icon
                                        .is_some_and(|r| r.expand(3.0).contains(cur));
                                if hit_dismiss {
                                    self.live_notice_key = None;
                                    self.live_notice_remaining = 0.0;
                                    self.notice_popover_open = false;
                                    self.notice_popover_item = None;
                                    self.hover_rearm_needed = true;
                                    out.animating = true;
                                    handled_sub_click = true;
                                }
                            }
                            if !handled_sub_click
                                && (inline_quick_notice.is_some() || live_notice.is_some())
                            {
                                handled_sub_click = true;
                            }
                            if !handled_sub_click {
                                if let Some(item) = selected_notice {
                                    match &item.action {
                                        PawBagAction::OpenMessenger(_) => {}
                                        PawBagAction::OpenTab(_)
                                        | PawBagAction::OpenAiSession { .. }
                                        | PawBagAction::OpenLocalPath(_)
                                        | PawBagAction::PluginAction { .. } => {
                                            self.execute_reminder_item(
                                                item.clone(),
                                                input.settings.paw_default_tab,
                                                false,
                                                &mut close_now,
                                                &mut out,
                                            );
                                        }
                                        PawBagAction::DrinkWater
                                        | PawBagAction::DoStretch
                                        | PawBagAction::CopyOtp(_)
                                        | PawBagAction::MarkCareDone(_)
                                        | PawBagAction::DismissOnly => {
                                            self.toggle_notice_popover(Some(&item.key));
                                        }
                                    }
                                    handled_sub_click = true;
                                }
                            }
                            if !handled_sub_click && zones.more_notices.is_some_and(|r| r.contains(cur)) {
                                self.open_with_tab(None, input.settings.paw_default_tab);
                                handled_sub_click = true;
                            }
                            if !handled_sub_click {
                                if let Some((r, pid)) = zones.plugin_hit.as_ref() {
                                    if r.expand(2.5).contains(cur) {
                                        self.open_plugin_panel(pid.clone());
                                        handled_sub_click = true;
                                    }
                                }
                            }
                            if !handled_sub_click {
                                if let Some(r) = zones.ai_session_hit {
                                    if r.expand(2.5).contains(cur) {
                                        self.open_ai_sessions_tab();
                                        out.commands
                                            .push(StageCommand::SetPawTab(PawTab::AiQuota));
                                        handled_sub_click = true;
                                    }
                                }
                            }
                            if !handled_sub_click {
                                if let Some((_, tab, focus_id)) = zones.widget_at(cur) {
                                    let target_tab = *tab;
                                    let focus_clone = focus_id.clone();
                                    if target_tab == PawTab::Stock {
                                        if let Some(sec_id) = focus_clone
                                            .as_deref()
                                            .and_then(SecurityId::parse_prefixed)
                                        {
                                            self.open_stock_detail(sec_id.clone());
                                            self.stock_state.pending_kline_request = None;
                                            out.commands
                                                .push(StageCommand::RequestStockKline(sec_id));
                                            out.commands.push(StageCommand::SetPawTab(PawTab::Stock));
                                        } else {
                                            self.open_with_tab(
                                                Some(PawTab::Stock),
                                                input.settings.paw_default_tab,
                                            );
                                            out.commands.push(StageCommand::SetPawTab(PawTab::Stock));
                                        }
                                    } else if target_tab == PawTab::AiQuota {
                                        self.open_ai_quota_from_capsule_hit(
                                            input.settings,
                                            focus_clone.as_deref(),
                                            &mut out.commands,
                                        );
                                    } else {
                                        self.open_with_tab(
                                            Some(target_tab),
                                            input.settings.paw_default_tab,
                                        );
                                        if let Some(fid) = focus_clone {
                                            self.wireless_focus_id = Some(fid);
                                        }
                                        out.commands.push(StageCommand::SetPawTab(target_tab));
                                    }
                                    handled_sub_click = true;
                                }
                            }
                            if !handled_sub_click {
                                if let Some((r, tab)) = zones.slot_pill {
                                    if r.expand(2.5).contains(cur) {
                                        self.open_with_tab(
                                            Some(tab),
                                            input.settings.paw_default_tab,
                                        );
                                        out.commands.push(StageCommand::SetPawTab(tab));
                                        handled_sub_click = true;
                                    }
                                }
                            }
                            if !handled_sub_click && zones.is_music_at(cur) {
                                self.open_with_tab(
                                    Some(PawTab::Music),
                                    input.settings.paw_default_tab,
                                );
                                out.commands.push(StageCommand::SetPawTab(PawTab::Music));
                                handled_sub_click = true;
                            }
                        }
                    }

                    // 独立运行且尚未由外层统一手势引擎接管时：仅允许按住百宝袋球拖动，双击百宝袋球切换纯胶囊隐藏桌宠（单击不开关面板）
                    if !input.gesture_owns_click {
                        let was_dragging_top_paw = self.dragging_top_paw;
                        let allow_standalone_drag = if show_collapsed_capsule && morph_t > 0.14 {
                            self.last_press_was_paw_orb
                        } else {
                            true
                        };
                        if resp.drag_started() && allow_standalone_drag && !over_sub_btn && !self.dragging_top_paw {
                            if let Some(cur) = input.cursor_in_window {
                                self.dragging_top_paw = true;
                                self.top_drag_grab_offset_x = cur.x - paw_center.x;
                            }
                        } else if self.dragging_top_paw && input.pointer_down {
                            if let Some(cur) = input.cursor_in_window {
                                let wa_w_px = (p.work_area.2 - p.work_area.0).max(1) as f32;
                                let wa_left_pt = p.work_area.0 as f32 / p.monitor_ppp;
                                let wa_w_pt = wa_w_px / p.monitor_ppp;
                                let win_left_pt = p.win_x_px as f32 / p.monitor_ppp;
                                let target_center_screen_pt =
                                    win_left_pt + cur.x - self.top_drag_grab_offset_x;
                                let new_ratio = ((target_center_screen_pt - wa_left_pt) / wa_w_pt)
                                    .clamp(0.03, 0.97);
                                out.commands.push(StageCommand::SetPawTopPosition {
                                    top_x: new_ratio,
                                    monitor: Some(p.resolved_monitor),
                                });
                            }
                        } else if self.dragging_top_paw && !input.pointer_down {
                            self.dragging_top_paw = false;
                        }

                        if (resp.clicked() || (pri_released && self.last_press_was_paw_orb))
                            && !was_dragging_top_paw
                            && !self.dragging_top_paw
                            && !handled_sub_click
                        {
                            self.show_context_menu = false;
                            if over_paw_orb
                                && out.paw_pressed_center_win.is_none()
                                && self.consume_paw_orb_double_click()
                            {
                                out.commands.push(StageCommand::TogglePureCapsuleMode);
                            }
                        }
                    } else {
                        self.dragging_top_paw = false;
                    }
                    if !input.gesture_owns_click && resp.secondary_clicked() {
                        self.show_context_menu = !self.show_context_menu;
                    }
                });
            let mut drawn = area.response.rect.intersect(stage_bounds);
            if drawn.is_positive() {
                self.top_last_paw_rect = Some(drawn);
                if is_notch
                    && show_collapsed_capsule
                    && morph_t > 0.14
                    && collapsed_notch_flare > 0.05
                {
                    let ear_rect = crate::ui::notch_shape::notch_ear_visual_rect(
                        drawn,
                        collapsed_notch_flare,
                        collapsed_notch_flare_h,
                    )
                    .intersect(stage_bounds);
                    if ear_rect.is_positive() {
                        out.visual_extra_rects.push(ear_rect);
                    }
                }
                if slim_t <= 0.45 {
                    if let Some(br) = bridge_rect {
                        let bridge_hit = br.intersect(stage_bounds);
                        if bridge_hit.is_positive() {
                            drawn = drawn.union(bridge_hit);
                        }
                    }
                }
                out.interactive_rects.push(drawn);
            }

            // 轻量提醒详情浮卡：支持多条提醒清单与自由悬浮球（FreeStay）；
            // 顶部/任务栏收起态单条轻提醒已原地变形融入胶囊本体，不再在下方叠加第二张独立浮卡。
            let wants_inline_popover_now = show_collapsed_capsule
                && slim_t < 0.35
                && !self.pure_capsule_mode
                && self.notice_popover_open
                && !bag.items.is_empty()
                && live_notice.is_none()
                && notices::select_inline_quick_notice(&bag, self.notice_popover_item.as_deref())
                    .is_some();
            if wants_inline_popover_now && inline_quick_notice.is_none() {
                out.animating = true;
                ctx.request_repaint();
            }
            if !self.open
                && slim_t < 0.35
                && self.notice_popover_open
                && !bag.items.is_empty()
                && !wants_inline_popover_now
            {
                self.top_last_popover_rect = self.render_collapsed_notice_popover(
                    ctx,
                    stage_bounds,
                    paw_rect,
                    &bag,
                    input.settings.paw_default_tab,
                    cap_s,
                    &mut close_now,
                    &mut out,
                );
                if let Some(pr) = self.top_last_popover_rect {
                    out.interactive_rects.push(pr);
                }
            } else {
                self.top_last_popover_rect = None;
            }
        } else {
            self.top_last_paw_rect = None;
            self.top_last_popover_rect = None;
            self.top_hover_t = 0.0;
        }

        // 非屏幕顶端模式绝不挂载外围音乐/歌词简栏
        self.top_last_bar_rect = None;

        if !is_top_capsule {
            out.animating |= self.step_panel_reveal(input.dt_anim, reduce_motion);
        }
        out.animating |= was_open != self.open;

        let enabled_tabs = input.settings.effective_paw_enabled_tabs();
        if showing_top_panel || (!is_top_capsule && self.open) {
            if !enabled_tabs.contains(&self.active_tab)
                && !(self.opened_from_strip && self.active_tab == PawTab::Music)
                && self.temp_unlisted_tab != Some(self.active_tab)
            {
                self.active_tab = enabled_tabs[0];
            }
            let panel_sz = self.compute_adaptive_panel_size_for_bag_pt(
                input.settings,
                input.daily,
                input.now,
                input.pomo,
                input.weather,
                input.clip_svc,
                input.recent_otps,
                input.media,
                input.lyrics,
                input.calendar,
                bag.items.len(),
            );
            self.current_panel_size_pt = Some(panel_sz);
            let panel_h_margin = if is_notch {
                crate::ui::notch_shape::NOTCH_EXPANDED_FLARE + 6.0
            } else {
                4.0
            };
            let panel_w = if is_top_capsule {
                panel_sz.x.min((p.win_w_pt - panel_h_margin * 2.0).max(256.0))
            } else {
                panel_sz.x.min((p.win_w_pt - 8.0).max(240.0))
            };
            let panel_h = if is_top_capsule && p.panel_opens_upward {
                panel_sz.y.min((paw_rect.top() - 8.0).max(104.0))
            } else if is_top_capsule {
                panel_sz.y.min((p.win_h_pt - 8.0).max(104.0))
            } else if p.panel_opens_upward {
                panel_sz.y.min((paw_rect.top() - 8.0).max(104.0))
            } else {
                panel_sz.y.min((p.win_h_pt - paw_rect.bottom() - 8.0).max(104.0))
            };
            let cx = paw_center.x.clamp(
                panel_w * 0.5 + panel_h_margin,
                (p.win_w_pt - panel_w * 0.5 - panel_h_margin).max(panel_w * 0.5 + panel_h_margin),
            );
            let (anchor, pivot) = if is_top_capsule && p.panel_opens_upward {
                (
                    Pos2::new(cx, (paw_rect.top() - 6.0).max(4.0)),
                    egui::Align2::CENTER_BOTTOM,
                )
            } else if is_top_capsule {
                let top_y = if is_notch {
                    stage_bounds.min.y
                } else {
                    stage_bounds.min.y + 3.0
                };
                (Pos2::new(cx, top_y), egui::Align2::CENTER_TOP)
            } else if p.panel_opens_upward {
                (
                    Pos2::new(cx, (paw_rect.top() - 6.0).max(4.0)),
                    egui::Align2::CENTER_BOTTOM,
                )
            } else {
                (
                    Pos2::new(cx, paw_rect.bottom() + 6.0),
                    egui::Align2::CENTER_TOP,
                )
            };
            let notch_flare = if is_notch {
                egui::lerp(
                    crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE
                        ..=crate::ui::notch_shape::NOTCH_EXPANDED_FLARE,
                    progress,
                )
            } else {
                0.0
            };
            let notch_flare_h = if is_notch {
                egui::lerp(
                    crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE_H
                        ..=crate::ui::notch_shape::NOTCH_EXPANDED_FLARE_H,
                    progress,
                )
            } else {
                0.0
            };
            let body = PawPanelBodyData {
                now: input.now,
                settings: input.settings,
                daily: input.daily,
                pomo: input.pomo,
                sedentary_secs: input.sedentary_secs,
                weather: input.weather,
                clip_svc: input.clip_svc,
                recent_otps: input.recent_otps,
                media: input.media,
                lyrics: input.lyrics,
                calendar: input.calendar,
                bag: &bag,
                unreads_count: input.unreads.len(),
            };
            let panel_rect = self.render_panel_area(
                ctx,
                stage_bounds,
                anchor,
                pivot,
                panel_w,
                panel_h,
                input.settings.stage_scale,
                &style,
                is_top_capsule.then_some(TopPanelReveal {
                    capsule: paw_rect,
                    progress,
                    is_notch,
                    notch_flare,
                    notch_flare_h,
                }),
                is_top_capsule.then_some(paw_center),
                input.gesture_owns_click,
                body,
                &mut close_now,
                &mut out,
                None,
            );
            self.top_last_panel_rect = Some(panel_rect);
            // Only the visible portion is clickable, not the reserved transparent canvas.
            let hit_rect = if self.open { panel_rect } else { paw_rect };
            let hit_expand = if hovering_files { 4.0 } else { 2.0 };
            out.interactive_rects
                .push(hit_rect.expand(hit_expand).intersect(stage_bounds));
            if hovering_files {
                let drop_hit = paw_rect.expand(4.0).intersect(stage_bounds);
                if drop_hit.is_positive() {
                    out.interactive_rects.push(drop_hit);
                }
            }
            let compact_alpha = (1.0 - progress / 0.54).clamp(0.0, 1.0) * self.top_paw_alpha;
            if is_top_capsule && compact_alpha > 0.02 {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("peeko_paw_main_panel"),
                ));
                let extras = CapsuleExtras {
                    weather: input.weather,
                    bt_devices: &bt_devices,
                    sys_bat,
                    ai_quota_snapshot: self.ai_quota_snapshot.as_ref(),
                    ai_low_quota_acked: Some(&self.ai_low_quota_acked),
                    ai_selected_windows: Some(&self.ai_selected_window_by_account),
                    ai_sessions_snapshot: self.ai_sessions_snapshot.as_deref(),
                    ai_session_completed_acked: Some(&self.ai_session_completed_acked),
                    stock_snapshot: self.stock_snapshot.as_deref(),
                    plugin_capsules: &self.plugin_capsules,
                };
                let surface_painter = painter.with_clip_rect(stage_bounds);
                let notch_cfg =
                    is_notch.then_some((collapsed_notch_flare, collapsed_notch_flare_h));
                paint_top_island_capsule_with_surface(
                    &painter,
                    &surface_painter,
                    paw_rect,
                    &style,
                    &skin,
                    0.0,
                    compact_alpha,
                    false,
                    morph_t,
                    slim_t,
                    notch_cfg,
                    input.now,
                    input.settings,
                    input.pomo,
                    input.media,
                    cover_tex.as_ref(),
                    input.lyrics,
                    &bag,
                    &extras,
                    live_notice.as_ref(),
                    None,
                    self.live_notice_elapsed,
                    None,
                    input.life_time,
                    self.pure_capsule_mode,
                    cap_s,
                );
                if hovering_files {
                    let drag_col = skin.caramel.gamma_multiply(compact_alpha);
                    if is_notch {
                        let drag_painter = painter.with_clip_rect(stage_bounds);
                        let notch_rad = crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS
                            .min(paw_rect.height() * 0.5);
                        let pts = crate::ui::notch_shape::notch_outline(
                            paw_rect,
                            collapsed_notch_flare,
                            collapsed_notch_flare_h,
                            notch_rad,
                        );
                        if pts.len() >= 2 {
                            drag_painter.add(egui::Shape::line(
                                pts,
                                Stroke::new(1.8 * cap_s, drag_col),
                            ));
                        }
                    } else {
                        let ring_radius = paw_rect.height().min(paw_rect.width()) * 0.5;
                        painter.rect_stroke(
                            paw_rect,
                            ring_radius,
                            Stroke::new(1.8 * cap_s, drag_col),
                            StrokeKind::Outside,
                        );
                    }
                }
            }

            let temp_for_vp = self
                .temp_unlisted_tab
                .or_else(|| self.opened_from_strip.then_some(PawTab::Music));
            let visual_pages = build_visual_pages(&enabled_tabs, temp_for_vp, self.active_tab);
            let total_pages = visual_pages.len() + self.plugin_panels.len();
            let ime_active_nav = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
            if self.open
                && !self.reminders_page_open
                && !out.editing_text
                && !ime_active_nav
                && total_pages > 1
            {
                if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                    self.step_workbench_page(&enabled_tabs, false, &mut out);
                } else if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                    self.step_workbench_page(&enabled_tabs, true, &mut out);
                }
            }
        } else {
            self.top_last_panel_rect = None;
        }

        if self.show_context_menu && self.top_paw_alpha > 0.02 {
            let ctx_anchor = if let (true, Some(pr)) = (self.open, self.top_last_panel_rect) {
                Rect::from_min_size(Pos2::new(pr.min.x + 8.0, pr.min.y + 4.0), Vec2::new(36.0, 22.0))
            } else {
                paw_rect
            };
            self.top_last_ctx_menu_rect = self.render_paw_context_menu(
                ctx,
                stage_bounds,
                ctx_anchor,
                true,
                input.is_top_fixed_mode,
                bag.items.len(),
                input.settings.paw_default_tab,
                &mut out,
            );
            if let Some(menu_r) = self.top_last_ctx_menu_rect {
                out.interactive_rects.push(menu_r);
            }
        } else {
            self.top_last_ctx_menu_rect = None;
        }

        let ime_active = ctx.viewport(|v| v.ime_owns_keys || v.ime_composing);
        if self.open {
            if close_now || (!ime_active && ctx.input(|i| i.key_pressed(Key::Escape))) {
                self.close();
            } else if input.pointer_pressed {
                if let Some(cpos) = input.cursor_in_window {
                    let in_panel = self
                        .top_last_panel_rect
                        .is_some_and(|r| r.expand(8.0).contains(cpos));
                    let in_paw = self
                        .top_last_paw_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_bar = self
                        .top_last_bar_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_menu = self
                        .top_last_ctx_menu_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    if !self.pinned_open
                        && !ime_active
                        && !in_panel
                        && !in_paw
                        && !in_bar
                        && !in_menu
                    {
                        self.close();
                        out.dismiss_press_latch = true;
                    } else if self.show_context_menu && !in_menu && !ctx.input(|i| i.pointer.secondary_pressed()) {
                        self.show_context_menu = false;
                    }
                }
            } else if is_top_capsule {
                let cur_panel_rect = self.top_last_panel_rect;
                if let (Some(cur), Some(prev)) = (cur_panel_rect, self.prev_open_panel_rect) {
                    let shrank = if p.panel_opens_upward {
                        cur.top() > prev.top() + 0.8
                    } else {
                        cur.bottom() < prev.bottom() - 0.8
                    };
                    if shrank {
                        self.hover_shrink_guard_rect = Some(match self.hover_shrink_guard_rect {
                            Some(existing) => existing.union(prev),
                            None => prev,
                        });
                        self.panel_shrink_guard_age = 0.0;
                    }
                }
                let height_shrinking = cur_panel_rect
                    .zip(self.prev_open_panel_rect)
                    .is_some_and(|(cur, prev)| {
                        if p.panel_opens_upward {
                            (cur.top() - prev.top()).abs() > 0.5
                        } else {
                            (cur.bottom() - prev.bottom()).abs() > 0.5
                        }
                    });
                self.prev_open_panel_rect = cur_panel_rect;
                if self.hover_shrink_guard_rect.is_some() {
                    self.panel_shrink_guard_age += input.dt_anim;
                }

                let in_live_panel = input.cursor_in_window.is_some_and(|cpos| {
                    cur_panel_rect.is_some_and(|r| r.expand(14.0).contains(cpos))
                        || paw_rect.expand(10.0).contains(cpos)
                });
                let in_shrink_guard = input.cursor_in_window.is_some_and(|cpos| {
                    self.hover_shrink_guard_rect
                        .is_some_and(|g| g.expand(14.0).contains(cpos))
                });

                if self.hover_shrink_guard_rect.is_some() {
                    if !in_shrink_guard && !in_live_panel {
                        // 用户主动将鼠标移出了原有高水位包络区：立即解除保护并恢复常规收起
                        self.hover_shrink_guard_rect = None;
                    } else if !height_shrinking
                        && self.panel_shrink_guard_age > 0.25
                        && input.cursor_in_window.is_some_and(|cpos| {
                            cur_panel_rect.is_some_and(|r| {
                                if p.panel_opens_upward {
                                    cpos.x >= r.left() - 6.0
                                        && cpos.x <= r.right() + 6.0
                                        && cpos.y >= r.top() + 4.0
                                        && cpos.y <= r.bottom() + 6.0
                                } else {
                                    cpos.x >= r.left() - 6.0
                                        && cpos.x <= r.right() + 6.0
                                        && cpos.y >= r.top() - 6.0
                                        && cpos.y <= r.bottom() - 4.0
                                }
                            })
                        })
                    {
                        // 面板高度收缩稳定且鼠标主动回到了新面板内：平滑释放高水位保护
                        self.hover_shrink_guard_rect = None;
                    }
                }

                let cursor_inside = in_live_panel || in_shrink_guard;
                if cursor_inside {
                    self.pointer_entered_open_panel = true;
                    self.hover_leave_grace = 0.22;
                } else if !self.pinned_open && (self.opened_by_hover || self.pointer_entered_open_panel) {
                    if out.editing_text
                        || ime_active
                        || input.pointer_down
                        || self.show_context_menu
                        || hovering_files
                        || dropped_files
                    {
                        self.hover_leave_grace = 0.22;
                    } else {
                        self.hover_leave_grace -= input.dt_anim;
                        out.animating = true;
                        if self.hover_leave_grace <= 0.0 {
                            self.close();
                        }
                    }
                }
            }
        } else if self.notice_popover_open {
            if !ime_active && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.notice_popover_open = false;
                self.notice_popover_item = None;
                out.animating = true;
            } else if input.pointer_pressed {
                if let Some(cpos) = input.cursor_in_window {
                    let in_pop = self
                        .top_last_popover_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    let in_paw = self
                        .top_last_paw_rect
                        .is_some_and(|r| r.expand(6.0).contains(cpos));
                    if !in_pop && !in_paw {
                        self.notice_popover_open = false;
                        self.notice_popover_item = None;
                        out.animating = true;
                    }
                }
            }
        }
        if !input.pointer_down || !is_top_capsule {
            self.pressed_top_messenger = None;
        }
        out.pointer_over_paw_ui = input.cursor_in_window.is_some_and(|cpos| {
            out.interactive_rects
                .iter()
                .any(|r| r.expand(3.0).contains(cpos))
        });

        out
    }

    fn step_panel_reveal(&mut self, dt: f32, reduce_motion: bool) -> bool {
        step_spring_1d(
            &mut self.panel_t,
            &mut self.panel_vel,
            if self.open { 1.0 } else { 0.0 },
            dt,
            if self.open {
                SpringPreset::PANEL_OPEN
            } else {
                SpringPreset::SNAPPY_EXIT
            },
            0.004,
            reduce_motion,
        )
    }
}

#[derive(Default)]
struct TopCapsuleZones {
    paw_orb: Option<Rect>,
    live_action: Option<(Rect, PawBagPendingItem)>,
    live_snooze: Option<(Rect, PawBagPendingItem)>,
    live_ignore: Option<(Rect, PawBagPendingItem)>,
    live_dismiss: Option<Rect>,
    inline_close_icon: Option<Rect>,
    event_icon: Option<Rect>,
    notice_slots: Vec<Rect>,
    more_notices: Option<Rect>,
    slot_pill: Option<(Rect, PawTab)>,
    widget_hits: Vec<(Rect, PawTab, Option<String>)>,
    plugin_hit: Option<(Rect, String)>,
    ai_session_hit: Option<Rect>,
    music_cover: Option<Rect>,
    music_caption: Option<Rect>,
    marquee_animating: bool,
}

impl TopCapsuleZones {
    fn notice_at(&self, pos: Pos2) -> Option<usize> {
        self.notice_slots.iter().position(|r| r.expand(1.0).contains(pos))
    }

    fn widget_at(&self, pos: Pos2) -> Option<&(Rect, PawTab, Option<String>)> {
        self.widget_hits
            .iter()
            .find(|(r, _, _)| r.expand(2.0).contains(pos))
    }

    fn is_music_at(&self, pos: Pos2) -> bool {
        [self.music_cover, self.music_caption].into_iter().flatten().any(|r| r.contains(pos))
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_notice_strip(
    painter: &egui::Painter,
    bag: &PawBagSummary,
    bounds: Rect,
    pointer: Option<Pos2>,
    skin: &DesktopSkinPalette,
    scale: f32,
    alpha: f32,
    zones: &mut TopCapsuleZones,
) {
    let count = bag.items.len();
    if count == 0 {
        return;
    }
    let gap = NOTICE_GAP * scale;
    let icon_budget = bounds.width() - gap * count.saturating_sub(1) as f32;
    let icon_width = (icon_budget / count as f32).clamp(1.0, NOTICE_ICON_WIDTH * scale);
    let mut x = bounds.left();
    zones.notice_slots.clear();
    zones.more_notices = None;
    for item in &bag.items {
        let cell = Rect::from_min_size(Pos2::new(x, bounds.top()), Vec2::new(icon_width, bounds.height()));
        if pointer.is_some_and(|p| cell.contains(p)) {
            painter.rect_filled(cell, bounds.height() * 0.5, skin.hover_fill.gamma_multiply(alpha));
        }
        let radius = (9.4 * scale).min(bounds.height() * 0.44).min(icon_width * 0.43);
        paint_semantic_event_badge(
            painter,
            cell.center(),
            compact_notice_radius(item.icon, radius, scale),
            item.icon,
            alpha,
            true,
        );
        zones.notice_slots.push(cell);
        x += icon_width + gap;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_inline_quick_notice(
    painter: &egui::Painter,
    rect: Rect,
    skin: &DesktopSkinPalette,
    notice: &PawBagPendingItem,
    can_snooze: bool,
    is_live_banner: bool,
    interact_pos: Option<Pos2>,
    morph_t: f32,
    alpha: f32,
    s: f32,
    zones: &mut TopCapsuleZones,
) {
    let cy = rect.center().y;
    let detail_alpha = ((morph_t - 0.50) / 0.50).clamp(0.0, 1.0) * alpha;
    let badge_c = Pos2::new(rect.left() + (CAPSULE_EDGE_INSET + 10.0) * s, cy);
    let badge_r = Rect::from_center_size(badge_c, Vec2::splat(22.0 * s));
    if interact_pos.is_some_and(|p| badge_r.contains(p)) {
        painter.circle_filled(badge_c, 10.5 * s, linear_scale_alpha(skin.hover_fill, alpha));
    }
    paint_semantic_event_badge(
        painter,
        badge_c,
        compact_notice_radius(notice.icon, 9.6 * s, s),
        notice.icon,
        alpha,
        true,
    );
    if is_live_banner && notice.is_messenger() {
        zones.event_icon = Some(Rect::from_center_size(badge_c, Vec2::splat(24.0 * s)));
    } else {
        zones.inline_close_icon = Some(badge_r);
    }

    if morph_t <= 0.65 || detail_alpha <= 0.05 {
        return;
    }

    let content_alpha = ((rect.width() - 120.0 * s) / (48.0 * s)).clamp(0.0, 1.0) * detail_alpha;
    if content_alpha <= 0.04 {
        return;
    }

    let inner_clip = rect.shrink2(Vec2::new(4.0 * s, 1.0 * s));
    let clipped_root = painter.with_clip_rect(inner_clip);
    let accent = skin.reminder_accent(notice.icon);
    let mut right_edge = rect.max.x - 8.0 * s;
    let has_primary = !notice.action_label.is_empty()
        && (!is_live_banner || notice.action != PawBagAction::DismissOnly);

    // 右侧主操作胶囊按钮（如 `喝一杯` / `起身了` / `复制` / `去养宠` / `知道了`）
    if has_primary {
        let (button_fill, on_btn) = skin.primary_action_colors(accent);
        let btn_g = clipped_root.layout_no_wrap(
            notice.action_label.clone(),
            tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
            linear_scale_alpha(on_btn, content_alpha),
        );
        let btn_w = (btn_g.size().x + 16.0 * s).max(42.0 * s);
        let btn_h = (rect.height() - 12.0 * s).clamp(21.5 * s, 23.5 * s);
        if right_edge - btn_w >= rect.min.x + 64.0 * s {
            let btn_r = Rect::from_min_size(
                Pos2::new(right_edge - btn_w, cy - btn_h * 0.5),
                Vec2::new(btn_w, btn_h),
            );
            let btn_hov = interact_pos.is_some_and(|p| btn_r.expand(1.5).contains(p));
            let fill = if btn_hov {
                mix_rgb(button_fill, on_btn, 0.12)
            } else {
                button_fill
            };
            clipped_root.rect_filled(btn_r, btn_h * 0.5, linear_scale_alpha(fill, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                btn_r.center() - btn_g.mesh_bounds.center().to_vec2(),
                btn_g,
                linear_scale_alpha(on_btn, content_alpha),
            );
            zones.live_action = Some((btn_r, notice.clone()));
            right_edge = btn_r.min.x - 5.0 * s;
        }
    }

    // 可选次级「稍后」胶囊按钮
    if can_snooze {
        let snz_g = clipped_root.layout_no_wrap(
            "稍后".to_string(),
            tfont(Surface::Banner, TypeRole::Caption, s),
            linear_scale_alpha(skin.text_secondary, content_alpha),
        );
        let snz_w = (snz_g.size().x + 14.0 * s).max(34.0 * s);
        let snz_h = (rect.height() - 13.0 * s).clamp(20.5 * s, 22.5 * s);
        if right_edge - snz_w >= rect.min.x + 68.0 * s {
            let snz_r = Rect::from_min_size(
                Pos2::new(right_edge - snz_w, cy - snz_h * 0.5),
                Vec2::new(snz_w, snz_h),
            );
            let snz_hov = interact_pos.is_some_and(|p| snz_r.expand(1.5).contains(p));
            let bg = if snz_hov {
                if skin.is_dark {
                    skin.surface_elevated
                } else {
                    skin.hover_fill
                }
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(
                if snz_hov {
                    skin.text_primary
                } else {
                    skin.text_secondary
                },
                bg,
                4.5,
            );
            clipped_root.rect_filled(snz_r, snz_h * 0.5, linear_scale_alpha(bg, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                snz_r.center() - snz_g.mesh_bounds.center().to_vec2(),
                snz_g,
                linear_scale_alpha(fg, content_alpha),
            );
            zones.live_snooze = Some((snz_r, notice.clone()));
            right_edge = snz_r.min.x - 6.0 * s;
        }
    }

    // 聊天消息次级「忽略」胶囊按钮（位于「查看」左侧，直接消退未读且不唤起客户端）
    let can_ignore =
        notice.is_messenger() && matches!(notice.action, PawBagAction::OpenMessenger(_));
    if can_ignore {
        let ign_g = clipped_root.layout_no_wrap(
            "忽略".to_string(),
            tfont(Surface::Banner, TypeRole::Caption, s),
            linear_scale_alpha(skin.text_secondary, content_alpha),
        );
        let ign_w = (ign_g.size().x + 14.0 * s).max(34.0 * s);
        let ign_h = (rect.height() - 13.0 * s).clamp(20.5 * s, 22.5 * s);
        if right_edge - ign_w >= rect.min.x + 68.0 * s {
            let ign_r = Rect::from_min_size(
                Pos2::new(right_edge - ign_w, cy - ign_h * 0.5),
                Vec2::new(ign_w, ign_h),
            );
            let ign_hov = interact_pos.is_some_and(|p| ign_r.expand(1.5).contains(p));
            let bg = if ign_hov {
                if skin.is_dark {
                    skin.surface_elevated
                } else {
                    skin.hover_fill
                }
            } else {
                skin.segmented_well
            };
            let fg = ensure_contrast_over(
                if ign_hov {
                    skin.text_primary
                } else {
                    skin.text_secondary
                },
                bg,
                4.5,
            );
            clipped_root.rect_filled(ign_r, ign_h * 0.5, linear_scale_alpha(bg, content_alpha));
            paint_crisp_galley(
                &clipped_root,
                ign_r.center() - ign_g.mesh_bounds.center().to_vec2(),
                ign_g,
                linear_scale_alpha(fg, content_alpha),
            );
            zones.live_ignore = Some((ign_r, notice.clone()));
            right_edge = ign_r.min.x - 6.0 * s;
        }
    }

    // 无操作按钮时保底展示紧凑关闭钮 `×`
    if !has_primary && !can_snooze && !can_ignore {
        let close_sz = 18.0 * s;
        let close_r = Rect::from_center_size(
            Pos2::new(right_edge - close_sz * 0.5, cy),
            Vec2::splat(close_sz),
        );
        let close_hov = interact_pos.is_some_and(|p| close_r.expand(2.0).contains(p));
        if close_hov {
            let fill = if skin.is_dark {
                skin.hover_fill
            } else {
                skin.coral_soft
            };
            clipped_root.circle_filled(close_r.center(), 8.5 * s, linear_scale_alpha(fill, content_alpha));
        }
        let x_col = linear_scale_alpha(
            if close_hov {
                skin.workbench_accent(skin.coral)
            } else {
                skin.text_secondary
            },
            content_alpha,
        );
        let d = 2.8 * s;
        let x_st = Stroke::new(1.35 * s, x_col);
        clipped_root.line_segment(
            [close_r.center() - Vec2::splat(d), close_r.center() + Vec2::splat(d)],
            x_st,
        );
        clipped_root.line_segment(
            [
                Pos2::new(close_r.center().x - d, close_r.center().y + d),
                Pos2::new(close_r.center().x + d, close_r.center().y - d),
            ],
            x_st,
        );
        zones.live_dismiss = Some(close_r);
        right_edge = close_r.min.x - 6.0 * s;
    }

    // 中部单行粗体标题（垂直居中，自动省略防越界）
    let text_left = rect.left() + (CAPSULE_EDGE_INSET + 20.0 + 7.0) * s;
    let avail_w = (right_edge - text_left - 4.0 * s).max(16.0 * s);
    let title = notices::inline_notice_title(notice);
    let title_col = linear_scale_alpha(skin.text_primary, content_alpha);
    let tg = super::tab_helpers::fit_single_line_galley(
        &clipped_root,
        title.as_ref(),
        tfont(Surface::Banner, TypeRole::Headline, s),
        title_col,
        avail_w,
    );
    let text_clip = Rect::from_min_size(
        Pos2::new(text_left, rect.top() + 2.0 * s),
        Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
    )
    .intersect(inner_clip);
    let clipped_text = clipped_root.with_clip_rect(text_clip);
    paint_crisp_galley(
        &clipped_text,
        Pos2::new(text_left, cy - tg.size().y * 0.5),
        tg,
        title_col,
    );
}

fn paint_hud_speaker_glyph(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    muted: bool,
    percent: u8,
    color: Color32,
) {
    let sw = (r * 0.19).max(1.2);
    let st = Stroke::new(sw, color);
    let body = Rect::from_min_max(
        center + Vec2::new(-0.68 * r, -0.26 * r),
        center + Vec2::new(-0.30 * r, 0.26 * r),
    );
    painter.rect_filled(body, (r * 0.10).max(0.8), color);
    painter.add(egui::Shape::convex_polygon(
        vec![
            center + Vec2::new(-0.34 * r, -0.26 * r),
            center + Vec2::new(0.10 * r, -0.60 * r),
            center + Vec2::new(0.10 * r, 0.60 * r),
            center + Vec2::new(-0.34 * r, 0.26 * r),
        ],
        color,
        Stroke::NONE,
    ));
    if muted || percent == 0 {
        painter.line_segment(
            [
                center + Vec2::new(0.30 * r, -0.26 * r),
                center + Vec2::new(0.76 * r, 0.26 * r),
            ],
            st,
        );
        painter.line_segment(
            [
                center + Vec2::new(0.30 * r, 0.26 * r),
                center + Vec2::new(0.76 * r, -0.26 * r),
            ],
            st,
        );
    } else {
        let origin = center + Vec2::new(0.06 * r, 0.0);
        let draw_arc = |arc_r: f32| {
            let mut pts = Vec::with_capacity(7);
            let span = 0.76_f32;
            for i in 0..=6 {
                let a = -span + (2.0 * span) * (i as f32 / 6.0);
                pts.push(origin + Vec2::new(a.cos() * arc_r, a.sin() * arc_r));
            }
            painter.add(egui::Shape::line(pts, st));
        };
        draw_arc(0.40 * r);
        if percent > 45 {
            draw_arc(0.68 * r);
        }
    }
}

fn paint_hud_bluetooth_badge(
    painter: &egui::Painter,
    center: Pos2,
    r: f32,
    connected: bool,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
) {
    let bg = if connected {
        Color32::from_rgb(0x25, 0x7A, 0xFF)
    } else if skin.is_dark {
        Color32::from_rgb(76, 82, 94)
    } else {
        Color32::from_rgb(148, 156, 168)
    };
    painter.circle_filled(center, r, linear_scale_alpha(bg, detail_alpha));
    let at = |x: f32, y: f32| center + Vec2::new(x, y) * (r * 0.64);
    painter.add(egui::Shape::line(
        vec![
            at(-0.38, -0.36),
            at(0.38, 0.34),
            at(0.0, 0.72),
            at(0.0, -0.72),
            at(0.38, -0.34),
            at(-0.38, 0.36),
        ],
        Stroke::new(
            (r * 0.145).max(1.15),
            linear_scale_alpha(Color32::WHITE, detail_alpha),
        ),
    ));
}

fn paint_hud_battery_meter(
    painter: &egui::Painter,
    right_x: f32,
    cy: f32,
    pct: u8,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) -> f32 {
    let raw_col = if pct <= 20 {
        Color32::from_rgb(0xEF, 0x44, 0x44)
    } else if pct <= 40 {
        Color32::from_rgb(0xF5, 0x9E, 0x0B)
    } else {
        Color32::from_rgb(0x34, 0xC7, 0x59)
    };
    let fill_col = ensure_contrast_over(raw_col, skin.surface, 3.0);
    let txt_col = ensure_contrast_over(raw_col, skin.surface, 4.5);
    let outline_col = mix_rgb(skin.surface, skin.text_secondary, 0.78);

    let pct_g = painter.layout_no_wrap(
        format!("{pct}%"),
        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
        linear_scale_alpha(txt_col, detail_alpha),
    );
    let pct_x = right_x - pct_g.size().x;
    paint_crisp_galley(
        painter,
        Pos2::new(pct_x, cy - pct_g.size().y * 0.5),
        pct_g,
        linear_scale_alpha(txt_col, detail_alpha),
    );

    let nub_w = (1.8 * s).max(1.5);
    let nub_h = 4.2 * s;
    let body_w = 17.5 * s;
    let body_h = 9.6 * s;
    let nub_r = Rect::from_min_size(
        Pos2::new(pct_x - 4.0 * s - nub_w, cy - nub_h * 0.5),
        Vec2::new(nub_w, nub_h),
    );
    let body_r = Rect::from_min_size(
        Pos2::new(nub_r.left() - 0.8 * s - body_w, cy - body_h * 0.5),
        Vec2::new(body_w, body_h),
    );
    painter.rect_stroke(
        body_r,
        2.2 * s,
        Stroke::new(
            (1.0 * s).max(1.0),
            linear_scale_alpha(outline_col, detail_alpha),
        ),
        StrokeKind::Inside,
    );
    painter.rect_filled(nub_r, 0.8 * s, linear_scale_alpha(outline_col, detail_alpha));
    let inner = body_r.shrink(1.8 * s);
    if inner.width() > 1.0 && inner.height() > 1.0 && pct > 0 {
        let fw = (inner.width() * (pct as f32 / 100.0)).clamp(2.0 * s, inner.width());
        painter.rect_filled(
            Rect::from_min_size(inner.min, Vec2::new(fw, inner.height())),
            1.0 * s,
            linear_scale_alpha(fill_col, detail_alpha),
        );
    }
    body_r.left()
}

#[allow(clippy::too_many_arguments)]
fn paint_hud_status_pill(
    painter: &egui::Painter,
    right_x: f32,
    cy: f32,
    rect_h: f32,
    text: &str,
    tone: CompactHudTone,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) -> f32 {
    let (pill_bg, pill_fg, pill_border) = compact_hud_tone_colors(tone, skin);
    let pg = painter.layout_no_wrap(
        text.to_owned(),
        tfont_w(Surface::Banner, TypeRole::Caption, Weight::Medium, s),
        linear_scale_alpha(pill_fg, detail_alpha),
    );
    let pill_w = (pg.size().x + 12.0 * s).max(36.0 * s);
    let pill_h = (rect_h - 12.0 * s).clamp(19.0 * s, 21.5 * s);
    let pill_r = Rect::from_min_size(
        Pos2::new(right_x - pill_w, cy - pill_h * 0.5),
        Vec2::new(pill_w, pill_h),
    );
    painter.rect_filled(pill_r, pill_h * 0.5, linear_scale_alpha(pill_bg, detail_alpha));
    if let Some(border) = pill_border {
        painter.rect_stroke(
            pill_r,
            pill_h * 0.5,
            Stroke::new(
                (1.0 * s).max(1.0),
                linear_scale_alpha(border, detail_alpha),
            ),
            StrokeKind::Inside,
        );
    }
    paint_crisp_galley(
        painter,
        pill_r.center() - pg.mesh_bounds.center().to_vec2(),
        pg,
        linear_scale_alpha(pill_fg, detail_alpha),
    );
    pill_r.left()
}

/// 瞬态系统状态整胶囊视觉 HUD（音量进度条、蓝牙电量仪、电源充电条、状态分栏药丸）：
/// 独享整个胶囊本体，无冗余图标与 `×` 关闭钮，到期自动优雅消退。
fn paint_compact_system_hud(
    painter: &egui::Painter,
    rect: Rect,
    hud: &CompactHudVisual,
    skin: &DesktopSkinPalette,
    detail_alpha: f32,
    s: f32,
) {
    let inner_clip = rect.shrink2(Vec2::new(4.0 * s, 1.0 * s));
    let p = painter.with_clip_rect(inner_clip);
    let cy = rect.center().y;

    let layout_single_elided = |text: &str, font: FontId, col: Color32, max_w: f32| {
        let mut job = LayoutJob::simple(text.to_owned(), font, col, max_w.max(12.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };

    match hud {
        CompactHudVisual::Volume {
            muted,
            percent,
            low_warning,
        } => {
            let pct = (*percent).unwrap_or(0).min(100);
            let alert = *muted || *low_warning;
            let glyph_col = if alert {
                ensure_contrast_over(skin.coral, skin.surface, 3.2)
            } else {
                ensure_contrast_over(skin.text_primary, skin.surface, 4.5)
            };
            let speaker_c = Pos2::new(rect.left() + 12.0 * s + 8.0 * s, cy);
            paint_hud_speaker_glyph(
                &p,
                speaker_c,
                7.8 * s,
                *muted,
                pct,
                linear_scale_alpha(glyph_col, detail_alpha),
            );

            let readout_text = if *muted {
                "静音".to_owned()
            } else {
                format!("{pct}%")
            };
            let readout_col = if alert {
                ensure_contrast_over(skin.coral, skin.surface, 4.5)
            } else {
                skin.text_primary
            };
            let rg = p.layout_no_wrap(
                readout_text,
                tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                linear_scale_alpha(readout_col, detail_alpha),
            );
            let readout_slot = rg.size().x.max(30.0 * s);
            let readout_x = rect.right() - 12.0 * s - rg.size().x;
            paint_crisp_galley(
                &p,
                Pos2::new(readout_x, cy - rg.size().y * 0.5),
                rg,
                linear_scale_alpha(readout_col, detail_alpha),
            );

            let track_left = speaker_c.x + 8.5 * s + 8.0 * s;
            let track_right =
                (rect.right() - 12.0 * s - readout_slot - 9.0 * s).max(track_left + 16.0 * s);
            let track_h = 5.0 * s;
            let track_r = Rect::from_min_max(
                Pos2::new(track_left, cy - track_h * 0.5),
                Pos2::new(track_right, cy + track_h * 0.5),
            );
            let track_bg = if skin.is_dark {
                linear_premul(Color32::WHITE, 0.18)
            } else {
                linear_premul(Color32::BLACK, 0.12)
            };
            p.rect_filled(track_r, track_h * 0.5, linear_scale_alpha(track_bg, detail_alpha));
            if !*muted && pct > 0 {
                let fill_w = (track_r.width() * (pct as f32 / 100.0)).clamp(track_h, track_r.width());
                let fill_col = if *low_warning {
                    ensure_contrast_over(skin.coral, skin.surface, 3.2)
                } else if skin.is_dark {
                    Color32::from_rgb(245, 247, 250)
                } else {
                    skin.text_primary
                };
                p.rect_filled(
                    Rect::from_min_size(track_r.min, Vec2::new(fill_w, track_h)),
                    track_h * 0.5,
                    linear_scale_alpha(fill_col, detail_alpha),
                );
            }
        }
        CompactHudVisual::Bluetooth {
            connected,
            device_name,
            battery,
        } => {
            let badge_c = Pos2::new(rect.left() + 11.0 * s + 10.0 * s, cy);
            paint_hud_bluetooth_badge(&p, badge_c, 9.8 * s, *connected, skin, detail_alpha);

            let right_x = rect.right() - 11.0 * s;
            let right_left = if let Some(pct) = (*battery).filter(|_| *connected) {
                paint_hud_battery_meter(&p, right_x, cy, pct, skin, detail_alpha, s)
            } else {
                paint_hud_status_pill(
                    &p,
                    right_x,
                    cy,
                    rect.height(),
                    if *connected { "已连接" } else { "已断开" },
                    if *connected {
                        CompactHudTone::Accent
                    } else {
                        CompactHudTone::Muted
                    },
                    skin,
                    detail_alpha,
                    s,
                )
            };

            let text_left = badge_c.x + 10.0 * s + 8.0 * s;
            let avail_w = (right_left - text_left - 8.0 * s).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            if battery.is_some() && *connected {
                let top_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy - 14.5 * s),
                    Vec2::new(avail_w, 15.5 * s),
                )
                .intersect(inner_clip);
                let ng = layout_single_elided(
                    device_name,
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                    avail_w,
                );
                let tp = p.with_clip_rect(top_clip);
                paint_crisp_galley(
                    &tp,
                    Pos2::new(text_left, top_clip.center().y - ng.size().y * 0.5),
                    ng,
                    title_col,
                );

                let sub_col = linear_scale_alpha(skin.text_secondary, detail_alpha);
                let sg = p.layout_no_wrap(
                    "已连接".to_owned(),
                    tfont(Surface::Banner, TypeRole::Axis, s),
                    sub_col,
                );
                let bot_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy + 0.5 * s),
                    Vec2::new(avail_w, 13.0 * s),
                )
                .intersect(inner_clip);
                let sp = p.with_clip_rect(bot_clip);
                paint_crisp_galley(
                    &sp,
                    Pos2::new(text_left, bot_clip.center().y - sg.size().y * 0.5),
                    sg,
                    sub_col,
                );
            } else {
                let text_clip = Rect::from_min_size(
                    Pos2::new(text_left, rect.top() + 2.0 * s),
                    Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
                )
                .intersect(inner_clip);
                let ng = layout_single_elided(
                    device_name,
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                    avail_w,
                );
                let tp = p.with_clip_rect(text_clip);
                paint_crisp_galley(
                    &tp,
                    Pos2::new(text_left, cy - ng.size().y * 0.5),
                    ng,
                    title_col,
                );
            }
        }
        CompactHudVisual::Power {
            label,
            percent,
            charging,
            low,
        } => {
            let raw_accent = if *charging {
                Color32::from_rgb(0x34, 0xC7, 0x59)
            } else if *low {
                Color32::from_rgb(0xEF, 0x44, 0x44)
            } else {
                skin.text_primary
            };
            let glyph_col = ensure_contrast_over(raw_accent, skin.surface, 3.0);
            let glyph_c = Pos2::new(rect.left() + 11.0 * s + 9.0 * s, cy);
            if *charging {
                paint_tiny_lightning(
                    &p,
                    glyph_c,
                    6.8 * s,
                    linear_scale_alpha(glyph_col, detail_alpha),
                );
            } else {
                paint_tiny_battery_glyph(
                    &p,
                    glyph_c,
                    7.6 * s,
                    (*percent).unwrap_or(50),
                    linear_scale_alpha(glyph_col, detail_alpha),
                );
            }

            let mut right_edge = rect.right() - 11.0 * s;
            if let Some(pct) = *percent {
                let pct_col = ensure_contrast_over(raw_accent, skin.surface, 4.5);
                let pg = p.layout_no_wrap(
                    format!("{pct}%"),
                    tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                    linear_scale_alpha(pct_col, detail_alpha),
                );
                let px = right_edge - pg.size().x;
                paint_crisp_galley(
                    &p,
                    Pos2::new(px, cy - pg.size().y * 0.5),
                    pg,
                    linear_scale_alpha(pct_col, detail_alpha),
                );
                right_edge = px - 7.0 * s;

                let bar_w = 42.0 * s;
                let bar_h = 4.5 * s;
                if right_edge - bar_w >= glyph_c.x + 48.0 * s {
                    let bar_r = Rect::from_min_size(
                        Pos2::new(right_edge - bar_w, cy - bar_h * 0.5),
                        Vec2::new(bar_w, bar_h),
                    );
                    let track_bg = if skin.is_dark {
                        linear_premul(Color32::WHITE, 0.18)
                    } else {
                        linear_premul(Color32::BLACK, 0.12)
                    };
                    p.rect_filled(bar_r, bar_h * 0.5, linear_scale_alpha(track_bg, detail_alpha));
                    if pct > 0 {
                        let fw = (bar_w * (pct as f32 / 100.0)).clamp(bar_h, bar_w);
                        p.rect_filled(
                            Rect::from_min_size(bar_r.min, Vec2::new(fw, bar_h)),
                            bar_h * 0.5,
                            linear_scale_alpha(glyph_col, detail_alpha),
                        );
                    }
                    right_edge = bar_r.left() - 8.0 * s;
                }
            }

            let text_left = glyph_c.x + 9.0 * s + 7.0 * s;
            let avail_w = (right_edge - text_left).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            let tg = layout_single_elided(
                label,
                tfont(Surface::Banner, TypeRole::Headline, s),
                title_col,
                avail_w,
            );
            let text_clip = Rect::from_min_size(
                Pos2::new(text_left, rect.top() + 2.0 * s),
                Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
            )
            .intersect(inner_clip);
            let tp = p.with_clip_rect(text_clip);
            paint_crisp_galley(
                &tp,
                Pos2::new(text_left, cy - tg.size().y * 0.5),
                tg,
                title_col,
            );
        }
        CompactHudVisual::StatusPill {
            icon,
            title,
            pill,
            tone,
        } => {
            let badge_c = Pos2::new(rect.left() + 11.0 * s + 9.0 * s, cy);
            paint_semantic_event_badge(&p, badge_c, 8.6 * s, *icon, detail_alpha, false);

            let pill_left = paint_hud_status_pill(
                &p,
                rect.right() - 10.0 * s,
                cy,
                rect.height(),
                pill,
                *tone,
                skin,
                detail_alpha,
                s,
            );
            let text_left = badge_c.x + 9.0 * s + 7.0 * s;
            let avail_w = (pill_left - text_left - 8.0 * s).max(16.0 * s);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            let tg = layout_single_elided(
                title,
                tfont(Surface::Banner, TypeRole::Headline, s),
                title_col,
                avail_w,
            );
            let text_clip = Rect::from_min_size(
                Pos2::new(text_left, rect.top() + 2.0 * s),
                Vec2::new(avail_w, (rect.height() - 4.0 * s).max(12.0 * s)),
            )
            .intersect(inner_clip);
            let tp = p.with_clip_rect(text_clip);
            paint_crisp_galley(
                &tp,
                Pos2::new(text_left, cy - tg.size().y * 0.5),
                tg,
                title_col,
            );
        }
    }
}

/// 顶边停靠收起态的三态分层灵动胶囊：
/// 1. 到达态（0~7s 原地变形横幅）：`[语义图标] [双层标题 + 跑马灯详情] [稍后] [一键主操作胶囊] [×]`
/// 2. 单条快捷提醒展开态（点击图标原地变形）：`[语义图标] [单行标题] [稍后] [一键主操作胶囊]`
/// 3. 待处理态：消息图标直达对应窗口；多条提醒打开待处理列表。
/// 4. 播放时以歌曲封面起头，待处理提醒另外占位，歌词与声波共享右侧。
#[allow(clippy::too_many_arguments, dead_code)]
fn paint_top_island_capsule(
    painter: &egui::Painter,
    rect: Rect,
    style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    hover_t: f32,
    alpha: f32,
    draw_surface: bool,
    morph_t: f32,
    slim_t: f32,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    live_notice: Option<&PawBagPendingItem>,
    inline_notice: Option<(&PawBagPendingItem, bool)>,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    life_time: f32,
    pure_capsule_mode: bool,
    s: f32,
) -> TopCapsuleZones {
    paint_top_island_capsule_with_surface(
        painter,
        painter,
        rect,
        style,
        skin,
        hover_t,
        alpha,
        draw_surface,
        morph_t,
        slim_t,
        None,
        now,
        settings,
        pomo,
        media,
        cover_tex,
        lyrics,
        bag,
        extras,
        live_notice,
        inline_notice,
        live_elapsed,
        interact_pos,
        life_time,
        pure_capsule_mode,
        s,
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_top_island_capsule_with_surface(
    painter: &egui::Painter,
    surface_painter: &egui::Painter,
    rect: Rect,
    style: &PawCushionStyle,
    skin: &DesktopSkinPalette,
    hover_t: f32,
    alpha: f32,
    draw_surface: bool,
    morph_t: f32,
    slim_t: f32,
    notch: Option<(f32, f32)>,
    now: DateTime<Local>,
    settings: &Settings,
    pomo: Pomodoro,
    media: Option<&MediaSnapshot>,
    cover_tex: Option<&TextureHandle>,
    lyrics: Option<&LyricsSnapshot>,
    bag: &PawBagSummary,
    extras: &CapsuleExtras<'_>,
    live_notice: Option<&PawBagPendingItem>,
    inline_notice: Option<(&PawBagPendingItem, bool)>,
    live_elapsed: f32,
    interact_pos: Option<Pos2>,
    life_time: f32,
    pure_capsule_mode: bool,
    s: f32,
) -> TopCapsuleZones {
    let live_notice = if pure_capsule_mode { None } else { live_notice };
    let inline_notice = if pure_capsule_mode { None } else { inline_notice };
    let mut zones = TopCapsuleZones::default();
    let alpha = alpha.clamp(0.0, 1.0);
    let morph_t = morph_t.clamp(0.0, 1.0);
    let slim_t = slim_t.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return zones;
    }
    let rad = rect.height() * 0.5;

    // Step 2：前景窗口最大化/顶部遮挡时的自动避让超窄顶线（不挡标签栏/标题栏，有待处理提醒仅在横条内缀单颗红点，悬停瞬间唤回）
    if slim_t > 0.45 && inline_notice.is_none() {
        let slim_vis = ((slim_t - 0.45) / 0.55).clamp(0.0, 1.0) * alpha;
        if notch.is_some() {
            // 刘海避让细条：零外翻凹肩、贴顶齐平、底部圆角
            let ppp = surface_painter.ctx().pixels_per_point().max(0.5);
            let fill = linear_scale_alpha(skin.slim_bar_bg, slim_vis);
            let mesh = crate::ui::notch_shape::notch_fill_mesh(
                rect, 0.0, 0.5, rad, fill, fill, ppp,
            );
            if !mesh.vertices.is_empty() {
                surface_painter.add(egui::Shape::mesh(mesh));
            }
            if skin.slim_bar_border.a() > 0 {
                let pts = crate::ui::notch_shape::notch_outline(rect, 0.0, 0.5, rad);
                if pts.len() >= 2 {
                    surface_painter.add(egui::Shape::line(
                        pts,
                        Stroke::new((1.0 * s).max(1.0), linear_scale_alpha(skin.slim_bar_border, slim_vis)),
                    ));
                }
            }
        } else {
            painter.rect_filled(rect, rad, linear_scale_alpha(skin.slim_bar_bg, slim_vis));
            painter.rect_stroke(
                rect,
                rad,
                Stroke::new((1.0 * s).max(1.0), linear_scale_alpha(skin.slim_bar_border, slim_vis)),
                StrokeKind::Inside,
            );
        }
        let cy = rect.center().y;
        let has_pending = !bag.items.is_empty();
        let is_music = media.is_some_and(|m| m.playing && settings.paw_music_bar_mode != PawMusicBarMode::Hidden);
        let is_focus = !matches!(pomo, Pomodoro::Idle);
        let bar_col = if is_focus {
            if pomo.is_break() {
                skin.sage
            } else {
                skin.caramel
            }
        } else if is_music {
            skin.caramel
        } else {
            skin.text_muted
        };
        let core_w = (rect.width() * 0.42).clamp(24.0 * s, 54.0 * s);
        let core_center = if has_pending {
            Pos2::new(rect.center().x - 3.0 * s, cy)
        } else {
            rect.center()
        };
        let core_r = Rect::from_center_size(core_center, Vec2::new(core_w, (2.8 * s).max(2.2)));
        painter.rect_filled(core_r, core_r.height() * 0.5, linear_scale_alpha(bar_col, 0.72 * slim_vis));
        if has_pending {
            let dot_r = (2.6 * s).max(2.2);
            let dot_x = (core_r.right() + 6.0 * s).min(rect.right() - dot_r - 4.0 * s);
            painter.circle_filled(
                Pos2::new(dot_x, cy),
                dot_r,
                linear_scale_alpha(Color32::from_rgb(255, 59, 48), slim_vis),
            );
        } else if is_music || is_focus {
            let pulse = if settings.paw_reduce_motion {
                0.85
            } else {
                0.65 + 0.35 * (life_time * 3.4).sin().abs()
            };
            painter.circle_filled(
                Pos2::new(rect.min.x + 11.0 * s, cy),
                (2.3 * s).max(1.8),
                linear_scale_alpha(bar_col, pulse * slim_vis),
            );
        }
        return zones;
    }

    if draw_surface {
        if let Some((flare, flare_h)) = notch {
            let notch_rad =
                crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS.min(rect.height() * 0.5);
            let ctx = surface_painter.ctx();
            if skin.is_fluid_cloud {
                if skin.uses_backdrop_blur && alpha > 0.15 {
                    crate::ui::theme::record_notch_glass_blur_pieces(
                        ctx, rect, flare, flare_h, notch_rad,
                    );
                }
                let live_blur =
                    skin.uses_backdrop_blur && crate::ui::theme::has_live_glass_blur(ctx);
                let now_time = ctx.input(|i| i.time);
                let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
                let local_cursor = interact_pos
                    .filter(|p| rect.contains(*p))
                    .map(|p| (p.x - rect.min.x, p.y - rect.min.y));
                let tint_rgb = super::resolve_fluid_cloud_tint(ctx, media, false);
                if !skin.is_borderless_black && skin.shadow_rgba.a() > 0 {
                    let strength = (skin.shadow_rgba.a() as f32 / 52.0).clamp(0.35, 1.0) * alpha;
                    surface_painter.extend(crate::ui::notch_shape::notch_shadow_shapes(
                        rect,
                        flare,
                        flare_h,
                        notch_rad,
                        strength,
                        ctx.pixels_per_point(),
                    ));
                }
                let (mesh_shape, fc_anim) =
                    crate::ui::island_paint::with_active_fluid_cloud(ctx, |fc| {
                        fc.set_tint(tint_rgb);
                        fc.set_cursor(local_cursor);
                        fc.set_seek(None, 0.0);
                        fc.advance(now_time, dt);
                        let anim = fc.animating();
                        let shape = fc.build_shaded_notch_mesh_ex(
                            rect,
                            flare,
                            flare_h,
                            notch_rad,
                            0.0,
                            alpha,
                            ctx.pixels_per_point(),
                            live_blur,
                        );
                        (shape, anim)
                    });
                surface_painter.add(mesh_shape);
                if !settings.paw_reduce_motion {
                    zones.marquee_animating |= fc_anim;
                }
            } else if skin.is_liquid_glass {
                let pressed_here = interact_pos.is_some_and(|p| rect.contains(p))
                    && ctx.input(|i| i.pointer.primary_down());
                let notice_shine = live_notice.is_some() && live_elapsed < 0.06;
                let (light, lg_anim) = crate::ui::theme::step_liquid_glass_dynamics(
                    ctx,
                    "top_capsule",
                    rect,
                    interact_pos,
                    pressed_here,
                    notice_shine,
                    settings.paw_reduce_motion,
                );
                let jelly_delta = if settings.paw_reduce_motion {
                    0.0
                } else {
                    (0.55 * hover_t - 0.65 * light.press) * s
                };
                // 保持顶边严格贴顶，仅横向与向下轻微弹性微动
                let draw_rect = Rect::from_min_max(
                    Pos2::new(rect.min.x - jelly_delta, rect.min.y),
                    Pos2::new(rect.max.x + jelly_delta, rect.max.y + jelly_delta),
                );
                let draw_rad = (notch_rad + jelly_delta).max(2.0);
                crate::ui::theme::paint_top_notch_shell_with_light(
                    surface_painter,
                    draw_rect,
                    flare,
                    flare_h,
                    draw_rad,
                    skin,
                    alpha,
                    s,
                    light,
                );
                if !settings.paw_reduce_motion {
                    zones.marquee_animating |= lg_anim;
                }
            } else {
                crate::ui::theme::paint_top_notch_shell(
                    surface_painter,
                    rect,
                    flare,
                    flare_h,
                    notch_rad,
                    skin,
                    alpha,
                    s,
                );
            }
        } else if skin.is_fluid_cloud {
            let ctx = painter.ctx();
            if skin.uses_backdrop_blur && alpha > 0.15 {
                crate::ui::theme::record_glass_blur_piece(ctx, rect, rad);
            }
            let live_blur =
                skin.uses_backdrop_blur && crate::ui::theme::has_live_glass_blur(ctx);
            let now_time = ctx.input(|i| i.time);
            let dt = ctx.input(|i| i.predicted_dt).clamp(1.0 / 240.0, 0.05);
            let local_cursor = interact_pos
                .filter(|p| rect.contains(*p))
                .map(|p| (p.x - rect.min.x, p.y - rect.min.y));
            let tint_rgb = super::resolve_fluid_cloud_tint(ctx, media, false);
            if skin.shadow_rgba.a() > 0 {
                let sh = linear_scale_alpha(skin.shadow_rgba, alpha);
                painter.rect_filled(rect.translate(Vec2::new(0.0, 1.4 * s)), rad, sh);
            }
            let (mesh_shape, fc_anim) =
                crate::ui::island_paint::with_active_fluid_cloud(ctx, |fc| {
                    fc.set_tint(tint_rgb);
                    fc.set_cursor(local_cursor);
                    fc.set_seek(None, 0.0);
                    fc.set_opacity_override(
                        (skin.custom_opacity || !skin.uses_backdrop_blur)
                            .then(|| f32::from(skin.surface_glass.a()) / 255.0),
                    );
                    fc.advance(now_time, dt);
                    let anim = fc.animating();
                    let shape = fc.build_shaded_shell_mesh_ex(
                        rect,
                        rad,
                        0.0,
                        alpha,
                        ctx.pixels_per_point(),
                        live_blur,
                    );
                    (shape, anim)
                });
            painter.add(mesh_shape);
            if !settings.paw_reduce_motion {
                zones.marquee_animating |= fc_anim;
            }
        } else if skin.is_liquid_glass {
            let ctx = painter.ctx();
            let pressed_here = interact_pos.is_some_and(|p| rect.contains(p))
                && ctx.input(|i| i.pointer.primary_down());
            let notice_shine = live_notice.is_some() && live_elapsed < 0.06;
            let (light, lg_anim) = crate::ui::theme::step_liquid_glass_dynamics(
                ctx,
                "top_capsule",
                rect,
                interact_pos,
                pressed_here,
                notice_shine,
                settings.paw_reduce_motion,
            );
            // iOS 26 液态触感微形变：悬停轻微光学膨起 + 按下弹性微收
            let jelly_delta = if settings.paw_reduce_motion {
                0.0
            } else {
                (0.55 * hover_t - 0.65 * light.press) * s
            };
            let draw_rect = rect.expand(jelly_delta);
            let draw_rad = (rad + jelly_delta).max(2.0);
            crate::ui::theme::paint_top_island_shell_with_light(
                painter, draw_rect, draw_rad, skin, s, alpha, light,
            );
            if !settings.paw_reduce_motion {
                zones.marquee_animating |= lg_anim;
            }
        } else {
            crate::ui::theme::paint_top_island_shell(painter, rect, rad, skin, s, alpha);
        }
    }
    if let Some(n) = live_notice {
        if !settings.paw_reduce_motion && live_elapsed < 1.15 {
            let acc = skin.reminder_accent(n.icon);
            if let Some((flare, flare_h)) = notch {
                let notch_rad =
                    crate::ui::notch_shape::NOTCH_COLLAPSED_RADIUS.min(rect.height() * 0.5);
                let pts = crate::ui::notch_shape::notch_outline(rect, flare, flare_h, notch_rad);
                if pts.len() >= 2 {
                    let p = (live_elapsed / 1.15).clamp(0.0, 1.0);
                    let env = (1.0 - (p - 0.5).abs() * 2.0).clamp(0.0, 1.0);
                    surface_painter.add(egui::Shape::line(
                        pts,
                        Stroke::new(1.65 * s, linear_scale_alpha(acc, alpha * env)),
                    ));
                }
            } else {
                paint_border_beam(
                    painter,
                    rect,
                    rad,
                    live_elapsed / 1.15,
                    linear_scale_alpha(acc, alpha),
                    1.65 * s,
                );
            }
            zones.marquee_animating = true;
        }
    }

    let cy = rect.center().y;
    let detail_alpha = ((morph_t - 0.50) / 0.50).clamp(0.0, 1.0) * alpha;

    // 分支 A：新消息 / 新提醒到达态 —— 原地变形接管整行
    if let Some(notice) = live_notice {
        if let Some(hud) = CompactHudVisual::from_notice(notice) {
            if morph_t > 0.65 && rect.width() >= 112.0 * s && detail_alpha > 0.05 {
                paint_compact_system_hud(painter, rect, &hud, skin, detail_alpha, s);
            }
            return zones;
        }
        if is_compact_single_line_live_notice(notice) {
            let can_snooze = notice.reminder_id.is_some() || notice.can_snooze_bubble;
            paint_inline_quick_notice(
                painter,
                rect,
                skin,
                notice,
                can_snooze,
                true,
                interact_pos,
                morph_t,
                alpha,
                s,
                &mut zones,
            );
            return zones;
        }
        if morph_t > 0.65 && rect.width() >= 215.0 * s && detail_alpha > 0.05 {
            let accent = skin.reminder_accent(notice.icon);
            let badge_c = Pos2::new(rect.left() + (CAPSULE_EDGE_INSET + 11.2) * s, cy);
            paint_semantic_event_badge(
                painter,
                badge_c,
                compact_notice_radius(notice.icon, 11.2 * s, s),
                notice.icon,
                detail_alpha,
                true,
            );
            if notice.is_messenger() {
                zones.event_icon = Some(Rect::from_center_size(badge_c, Vec2::splat(24.0 * s)));
            }

            let mut right_edge = rect.max.x - 7.5 * s;
            // 右侧关闭按钮 `×`
            let close_sz = 18.0 * s;
            let close_r = Rect::from_center_size(
                Pos2::new(right_edge - close_sz * 0.5, cy),
                Vec2::splat(close_sz),
            );
            let close_hov = interact_pos.is_some_and(|p| close_r.expand(2.0).contains(p));
            if close_hov {
                let fill = if skin.is_dark { skin.hover_fill } else { skin.coral_soft };
                painter.circle_filled(close_r.center(), 8.5 * s, linear_scale_alpha(fill, detail_alpha));
            }
            let x_col = linear_scale_alpha(
                if close_hov { skin.workbench_accent(skin.coral) } else { skin.text_secondary },
                detail_alpha,
            );
            let d = 2.8 * s;
            let x_st = Stroke::new(1.35 * s, x_col);
            painter.line_segment(
                [close_r.center() - Vec2::splat(d), close_r.center() + Vec2::splat(d)],
                x_st,
            );
            painter.line_segment(
                [
                    Pos2::new(close_r.center().x - d, close_r.center().y + d),
                    Pos2::new(close_r.center().x + d, close_r.center().y - d),
                ],
                x_st,
            );
            zones.live_dismiss = Some(close_r);
            right_edge = close_r.min.x - 4.0 * s;

            // 主操作胶囊按钮（如 `查看` / `喝一杯` / `起身了` / `去养宠` / `复制`）
            if !notice.action_label.is_empty() && notice.action != PawBagAction::DismissOnly {
                let (button_fill, on_btn) = skin.primary_action_colors(accent);
                let btn_g = painter.layout_no_wrap(
                    notice.action_label.clone(),
                    tfont_w(Surface::Banner, TypeRole::Callout, Weight::Medium, s),
                    linear_scale_alpha(on_btn, detail_alpha),
                );
                let btn_w = (btn_g.size().x + 15.0 * s).max(40.0 * s);
                let btn_h = 22.5 * s;
                if right_edge - btn_w >= rect.min.x + 108.0 * s {
                    let btn_r = Rect::from_min_size(
                        Pos2::new(right_edge - btn_w, cy - btn_h * 0.5),
                        Vec2::new(btn_w, btn_h),
                    );
                    let btn_hov = interact_pos.is_some_and(|p| btn_r.expand(1.5).contains(p));
                    let fill = if btn_hov {
                        Color32::from_rgb(
                            button_fill.r().saturating_add(14),
                            button_fill.g().saturating_add(14),
                            button_fill.b().saturating_add(14),
                        )
                    } else {
                        button_fill
                    };
                    painter.rect_filled(btn_r, btn_h * 0.5, linear_scale_alpha(fill, detail_alpha));
                    paint_crisp_galley(
                        painter,
                        btn_r.center() - btn_g.mesh_bounds.center().to_vec2(),
                        btn_g,
                        linear_scale_alpha(on_btn, detail_alpha),
                    );
                    zones.live_action = Some((btn_r, notice.clone()));
                    right_edge = btn_r.min.x - 4.0 * s;
                }
            }

            // 可选「稍后」轻量次级胶囊
            if notice.reminder_id.is_some() || notice.can_snooze_bubble {
                let snz_g = painter.layout_no_wrap(
                    "稍后".to_string(),
                    tfont(Surface::Banner, TypeRole::Caption, s),
                    linear_scale_alpha(skin.text_secondary, detail_alpha),
                );
                let snz_w = snz_g.size().x + 11.0 * s;
                let snz_h = 21.5 * s;
                if right_edge - snz_w >= rect.min.x + 118.0 * s {
                    let snz_r = Rect::from_min_size(
                        Pos2::new(right_edge - snz_w, cy - snz_h * 0.5),
                        Vec2::new(snz_w, snz_h),
                    );
                    let snz_hov = interact_pos.is_some_and(|p| snz_r.expand(1.5).contains(p));
                    let hov_fill = if skin.is_dark {
                        skin.surface_elevated
                    } else {
                        linear_premul(accent, 0.14)
                    };
                    painter.rect_filled(
                        snz_r,
                        snz_h * 0.5,
                        linear_scale_alpha(if snz_hov { hov_fill } else { skin.segmented_well }, detail_alpha),
                    );
                    paint_crisp_galley(
                        painter,
                        snz_r.center() - snz_g.mesh_bounds.center().to_vec2(),
                        snz_g,
                        linear_scale_alpha(if snz_hov { ensure_contrast_over(accent, skin.surface, 3.2) } else { skin.text_secondary }, detail_alpha),
                    );
                    zones.live_snooze = Some((snz_r, notice.clone()));
                    right_edge = snz_r.min.x - 5.0 * s;
                }
            }

            // 中部标题 + 副文（长摘要支持首屏停顿后的单向平滑跑马灯动效）
            let text_left = rect.min.x + 36.5 * s;
            let avail_w = (right_edge - text_left).max(24.0);
            let title_col = linear_scale_alpha(skin.text_primary, detail_alpha);
            let sub_col = linear_scale_alpha(skin.text_secondary, detail_alpha);
            let (title, detail) = if matches!(notice.action, PawBagAction::CopyOtp(_)) {
                ("收到新登录验证码", Some("点击一键复制 · 自动防窥保护"))
            } else {
                let has_detail = !notice.summary.trim().is_empty() && notice.summary != notice.title;
                (notice.title.as_str(), has_detail.then_some(notice.summary.as_str()))
            };

            if let Some(detail) = detail {
                let title_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy - 15.5 * s),
                    Vec2::new(avail_w, 15.5 * s),
                );
                let tg = painter.layout_no_wrap(
                    title.to_owned(),
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                );
                let clipped_p = painter.with_clip_rect(title_clip);
                paint_crisp_galley(
                    &clipped_p,
                    Pos2::new(text_left, title_clip.center().y - tg.size().y * 0.5),
                    tg,
                    title_col,
                );

                let sub_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy),
                    Vec2::new(avail_w, 15.5 * s),
                );
                let sg = painter.layout_no_wrap(
                    detail.to_owned(),
                    tfont(Surface::Banner, TypeRole::Body, s),
                    sub_col,
                );
                let overflow = (sg.size().x - avail_w).max(0.0);
                let offset_x = if overflow > 1.5 && !settings.paw_reduce_motion {
                    zones.marquee_animating = live_elapsed < 6.2;
                    let glide_t = ((live_elapsed - 1.1).max(0.0) * 26.0 * s).min(overflow);
                    glide_t
                } else {
                    0.0
                };
                let clipped_s = painter.with_clip_rect(sub_clip);
                paint_crisp_galley(
                    &clipped_s,
                    Pos2::new(text_left - offset_x, sub_clip.center().y - sg.size().y * 0.5),
                    sg,
                    sub_col,
                );
                if overflow > 1.5 {
                    paint_horizontal_edge_fade(
                        &clipped_s,
                        sub_clip,
                        8.5 * s,
                        linear_scale_alpha(skin.surface_glass, detail_alpha),
                        offset_x > 1.0,
                        offset_x < overflow - 1.0,
                    );
                }
            } else {
                let single_clip = Rect::from_min_size(
                    Pos2::new(text_left, cy - 9.0 * s),
                    Vec2::new(avail_w, 18.0 * s),
                );
                let tg = painter.layout_no_wrap(
                    title.to_owned(),
                    tfont(Surface::Banner, TypeRole::Headline, s),
                    title_col,
                );
                let clipped_p = painter.with_clip_rect(single_clip);
                paint_crisp_galley(
                    &clipped_p,
                    Pos2::new(text_left, cy - tg.size().y * 0.5),
                    tg,
                    title_col,
                );
            }
            return zones;
        }
    }

    // 分支 A2：点击单条轻提醒图标后的原地单行变形胶囊（零叠加第二浮卡）
    if let Some((notice, can_snooze)) = inline_notice {
        paint_inline_quick_notice(
            painter,
            rect,
            skin,
            notice,
            can_snooze,
            false,
            interact_pos,
            morph_t,
            alpha,
            s,
            &mut zones,
        );
        return zones;
    }

    let playing_media = if pure_capsule_mode {
        None
    } else {
        media.filter(|m| {
            m.playing && settings.paw_music_bar_mode != PawMusicBarMode::Hidden
        })
    };
    let focusing = !pure_capsule_mode && !matches!(pomo, Pomodoro::Idle);
    let sys_bat = (!pure_capsule_mode && settings.capsule_show_battery)
        .then_some(extras.sys_bat)
        .flatten();
    let weather_city = (!pure_capsule_mode && settings.capsule_show_weather && settings.weather_enabled)
        .then(|| extras.weather.office.as_ref().or(extras.weather.home.as_ref()))
        .flatten();
    let ai_rings = if pure_capsule_mode {
        Vec::new()
    } else {
        capsule_ai_quota_rings(
            settings,
            extras.ai_quota_snapshot,
            extras.ai_low_quota_acked,
            extras.ai_selected_windows,
            skin,
        )
    };
    let shown_quota_providers: Vec<AiProvider> = ai_rings.iter().map(|r| r.provider).collect();
    let wireless_devs = if !pure_capsule_mode && settings.capsule_show_wireless {
        pick_capsule_wireless_devices(extras.bt_devices, &settings.capsule_wireless_pinned, settings.capsule_wireless_only_selected)
    } else {
        Vec::new()
    };
    let plugin_cap = if pure_capsule_mode {
        None
    } else {
        active_plugin_capsule(extras.plugin_capsules)
    };
    let ai_session_layout = if pure_capsule_mode {
        AiSessionCapsuleLayout {
            merged_on_quota: Vec::new(),
            standalone: None,
        }
    } else {
        resolve_ai_session_capsule_layout(
            settings,
            extras.ai_sessions_snapshot,
            extras.ai_session_completed_acked,
            &shown_quota_providers,
            now.timestamp(),
        )
    };
    let ai_session_strip = ai_session_layout.standalone.as_ref();
    let stock_pill = if pure_capsule_mode {
        None
    } else {
        resolve_capsule_stock(settings, extras.stock_snapshot)
    };
    let has_extra_widgets = sys_bat.is_some()
        || weather_city.is_some()
        || !ai_rings.is_empty()
        || !wireless_devs.is_empty()
        || stock_pill.is_some()
        || plugin_cap.is_some()
        || ai_session_strip.is_some();

    let edge_inset = CAPSULE_EDGE_INSET * s;
    let leading_left = rect.left() + edge_inset;
    let mut right_limit = rect.right() - edge_inset;

    // 百宝袋猫爪球始终常驻胶囊最左侧，即使正在播放音乐并同时展示多个模块化组件也绝不丢失
    let show_leading_orb = true;
    let single_leading_event = !pure_capsule_mode
        && show_leading_orb
        && playing_media.is_none()
        && bag.items.len() == 1
        && !has_extra_widgets
        && bag.icon != PawBagIcon::Paw;
    let show_right_notices = !pure_capsule_mode && !bag.items.is_empty() && !single_leading_event;

    let mut leading_right = leading_left;
    if show_leading_orb {
        let orb_sz = (24.5 * s).min(rect.height() - 5.0 * s).max(20.0 * s);
        let docked_orb_x = leading_left + orb_sz * 0.5;
        let orb_slide = ((morph_t - 0.22) / 0.78).clamp(0.0, 1.0);
        let orb_x = rect.center().x + (docked_orb_x - rect.center().x) * orb_slide;
        let orb_base_c = Pos2::new(orb_x, cy);
        let (orb_mag, orb_mag_anim) = magnetic_pull_offset(
            painter.ctx(),
            Id::new("peeko_mag_capsule_orb"),
            orb_base_c,
            interact_pos,
            orb_sz * 1.15,
            1.8 * s,
            settings.paw_reduce_motion,
        );
        zones.marquee_animating |= orb_mag_anim;
        let orb_c = orb_base_c + orb_mag;

        if single_leading_event {
            paint_semantic_event_badge(
                painter,
                orb_c,
                compact_notice_radius(bag.icon, orb_sz * 0.48, s),
                bag.icon,
                alpha,
                bag.entry_shows_dot(),
            );
            zones.event_icon = Some(Rect::from_center_size(orb_c, Vec2::splat(orb_sz)));
        } else {
            paint_treasure_bag_cushion(
                painter,
                orb_c,
                orb_sz,
                style,
                hover_t,
                false,
                alpha,
                PawBagIcon::Paw,
                false,
            );
            zones.paw_orb = Some(Rect::from_center_size(orb_c, Vec2::splat(orb_sz)));
        }
        leading_right = docked_orb_x + orb_sz * 0.5;
    }

    if detail_alpha <= 0.03 || rect.width() < 46.0 * s {
        return zones;
    }

    let content_start = if show_leading_orb {
        leading_right + 8.0 * s
    } else {
        leading_left
    };

    // 右侧常驻区：隐私指示灯（橙=麦克风、绿=摄像头）+ 未读提醒图标条 + 外部插件胶囊微章
    if morph_t > 0.72 {
        let privacy = super::active_privacy_usage(painter.ctx());
        let has_mic = !privacy.mic_apps.is_empty();
        let has_cam = !privacy.cam_apps.is_empty();
        if has_mic || has_cam {
            let dot_r = 3.4 * s;
            let dot_gap = 8.5 * s;
            let dots_w = if has_mic && has_cam { 18.0 * s } else { 9.0 * s };
            if right_limit - dots_w >= content_start + 16.0 * s {
                let dots_rect = Rect::from_min_size(
                    Pos2::new(right_limit - dots_w, cy - 8.0 * s),
                    Vec2::new(dots_w, 16.0 * s),
                );
                let mut dx = dots_rect.right() - dot_r - 1.0 * s;
                if has_cam {
                    let cam_col = Color32::from_rgb(48, 209, 88);
                    painter.circle_filled(Pos2::new(dx, cy), dot_r + 1.4 * s, linear_scale_alpha(cam_col, detail_alpha * 0.28));
                    painter.circle_filled(Pos2::new(dx, cy), dot_r, linear_scale_alpha(cam_col, detail_alpha));
                    dx -= dot_gap;
                }
                if has_mic {
                    let mic_col = Color32::from_rgb(255, 149, 0);
                    painter.circle_filled(Pos2::new(dx, cy), dot_r + 1.4 * s, linear_scale_alpha(mic_col, detail_alpha * 0.28));
                    painter.circle_filled(Pos2::new(dx, cy), dot_r, linear_scale_alpha(mic_col, detail_alpha));
                }
                right_limit = dots_rect.min.x - 5.0 * s;
            }
        }
        if show_right_notices {
            let strip_w = notice_strip_width(bag.items.len(), s);
            let has_center_widget = settings.capsule_show_clock
                || playing_media.is_some()
                || focusing
                || sys_bat.is_some()
                || weather_city.is_some()
                || !ai_rings.is_empty()
                || !wireless_devs.is_empty()
                || stock_pill.is_some();
            let min_mid = if has_center_widget { 20.0 * s } else { -2.0 * s };
            if right_limit - strip_w >= content_start + min_mid {
                let strip = Rect::from_min_size(
                    Pos2::new(right_limit - strip_w, cy - 11.5 * s),
                    Vec2::new(strip_w, 23.0 * s),
                );
                paint_notice_strip(
                    painter,
                    bag,
                    strip,
                    interact_pos,
                    skin,
                    s,
                    detail_alpha,
                    &mut zones,
                );
                right_limit = strip.min.x - 6.0 * s;
            }
        }
        if let Some((pid, summary)) = plugin_cap {
            let (fg_base, bg_base) = plugin_capsule_colors(skin, summary.tone);
            let galley = super::tab_helpers::fit_single_line_galley(
                painter,
                summary.text.trim(),
                tfont(Surface::Capsule, TypeRole::Caption, s),
                linear_scale_alpha(fg_base, detail_alpha),
                72.0 * s,
            );
            let pill_w = (galley.size().x + 12.0 * s).min(86.0 * s);
            let pill_h = (rect.height() - 9.5 * s).clamp(19.0 * s, 21.5 * s);
            if right_limit - pill_w >= content_start + 24.0 * s {
                let pill_r = Rect::from_min_size(
                    Pos2::new(right_limit - pill_w, cy - pill_h * 0.5),
                    Vec2::new(pill_w, pill_h),
                );
                let hov = interact_pos.is_some_and(|p| pill_r.expand(1.5).contains(p));
                let fill = if hov {
                    mix_rgb(bg_base, fg_base, 0.16)
                } else {
                    bg_base
                };
                painter.rect_filled(pill_r, pill_h * 0.5, linear_scale_alpha(fill, detail_alpha));
                paint_crisp_galley(
                    painter,
                    pill_r.center() - galley.mesh_bounds.center().to_vec2(),
                    galley,
                    linear_scale_alpha(fg_base, detail_alpha),
                );
                zones.plugin_hit = Some((pill_r, pid.to_owned()));
                right_limit = pill_r.min.x - 6.0 * s;
            }
        }
        if let Some(strip) = ai_session_strip {
            if let Some(strip_r) = paint_ai_session_capsule_strip(
                painter,
                strip,
                right_limit,
                content_start,
                cy,
                skin,
                interact_pos,
                detail_alpha,
                s,
            ) {
                zones.ai_session_hit = Some(strip_r);
                right_limit = strip_r.min.x - 6.0 * s;
            }
        }
    }

    // 收集当前处于激活态的模块化组件（按用户自定义顺序排列）
    let active_widgets: Vec<CapsuleWidget> = if pure_capsule_mode {
        vec![CapsuleWidget::Clock]
    } else {
        settings
            .effective_capsule_order()
            .into_iter()
            .filter(|w| match w {
                CapsuleWidget::Battery => sys_bat.is_some(),
                CapsuleWidget::Clock => settings.capsule_show_clock,
                CapsuleWidget::Weather => weather_city.is_some(),
                CapsuleWidget::AiQuota => !ai_rings.is_empty(),
                CapsuleWidget::Wireless => !wireless_devs.is_empty(),
                CapsuleWidget::Music => playing_media.is_some(),
                CapsuleWidget::Focus => focusing,
                CapsuleWidget::Stock => stock_pill.is_some(),
            })
            .collect()
    };

    if active_widgets.is_empty() {
        return zones;
    }

    let ink = linear_scale_alpha(skin.text_primary, detail_alpha);
    let clock_layout = format_capsule_clock(now, settings);
    let (clock_time_visual_w, clock_time_slot_w, clock_slot) = painter
        .ctx()
        .fonts(|fonts| measure_capsule_clock_parts(fonts, &clock_layout, settings, s));

    // 经典极简态（仅时钟 + 左侧猫爪球，无其他激活项与右侧条）：保持居中对称时钟（兼容秒数/公历/农历扩展块）
    if active_widgets.as_slice() == [CapsuleWidget::Clock]
        && show_leading_orb
        && !show_right_notices
        && zones.plugin_hit.is_none()
        && zones.ai_session_hit.is_none()
    {
        let visual_w = if clock_layout.has_side_block {
            clock_slot
        } else {
            clock_time_visual_w
        };
        let clock_x =
            content_start + ((right_limit - content_start - visual_w) * 0.5).max(0.0);
        let clock_anim = paint_capsule_clock(
            painter,
            clock_x,
            cy,
            &clock_layout,
            clock_time_slot_w,
            skin,
            ink,
            detail_alpha,
            settings.paw_reduce_motion,
            s,
        );
        zones.marquee_animating |= clock_anim;
        return zones;
    }

    // 预计算每个非音乐组件的固定宽度，剩余宽度全部分配给音乐模块（歌词/歌名 + 音波）；空间紧凑时优先收缩间距与音乐弹性宽度，避免丢弃右侧组件
    let base_gap = 7.5 * s;
    let min_gap = 4.0 * s;
    let ring_r = 9.8 * s;
    let ring_d = ring_r * 2.0;
    let stock_stacked_w = stock_pill.as_ref().map(|st| {
        let name_w = painter
            .layout_no_wrap(
                st.short_name.clone(),
                tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                ink,
            )
            .size()
            .x;
        let pct_w = painter
            .layout_no_wrap(
                st.pct_text.clone(),
                tfont(Surface::Capsule, TypeRole::Caption, s),
                ink,
            )
            .size()
            .x;
        name_w.max(pct_w) + 8.0 * s
    });

    let measure_fixed = |w: CapsuleWidget| -> f32 {
        match w {
            CapsuleWidget::Battery => {
                if let Some((pct, charging)) = sys_bat {
                    if !charging && pct < 25 {
                        let g = painter.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        ring_d + 3.0 * s + g.size().x + 2.0 * s
                    } else {
                        ring_d + 1.0 * s
                    }
                } else {
                    0.0
                }
            }
            CapsuleWidget::Clock => clock_slot,
            CapsuleWidget::Weather => {
                if let Some(city) = weather_city {
                    let g = painter.layout_no_wrap(
                        format!("{:.0}°", city.temp_c),
                        tfont(Surface::Capsule, TypeRole::Headline, s),
                        ink,
                    );
                    18.5 * s + 2.5 * s + g.size().x + 4.0 * s
                } else {
                    0.0
                }
            }
            CapsuleWidget::AiQuota => capsule_ai_quota_rings_width(ai_rings.len(), s),
            CapsuleWidget::Wireless => {
                let mut total = 0.0_f32;
                for (i, dev) in wireless_devs.iter().enumerate() {
                    if i > 0 {
                        total += 5.5 * s;
                    }
                    total += ring_d + 0.5 * s;
                    if let Some(pct) = wireless_shows_pct(dev, settings.capsule_wireless_ring_only)
                    {
                        let g = painter.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        );
                        total += 2.5 * s + g.size().x;
                    }
                }
                total + 2.0 * s
            }
            CapsuleWidget::Focus => {
                let rem_secs = pomo.remaining_seconds().unwrap_or(0);
                let mut mmss = format_mmss(f64::from(rem_secs));
                if pomo.is_paused() {
                    mmss.push_str(" 已暂停");
                }
                let g = painter.layout_no_wrap(
                    mmss,
                    tfont(Surface::Capsule, TypeRole::Headline, s),
                    ink,
                );
                19.0 * s + g.size().x + 9.0 * s
            }
            CapsuleWidget::Stock => stock_stacked_w.unwrap_or(0.0),
            CapsuleWidget::Music => 0.0,
        }
    };

    let fixed_widths: Vec<f32> = active_widgets.iter().map(|&w| measure_fixed(w)).collect();
    let gap_count = active_widgets.len().saturating_sub(1) as f32;
    let fixed_sum: f32 = fixed_widths.iter().sum();
    let avail_span = (right_limit - content_start).max(0.0_f32);
    let has_music = active_widgets.contains(&CapsuleWidget::Music);
    let lyrics_ready = settings.lyrics_enabled
        && lyrics.zip(playing_media).is_some_and(|(l, m)| {
            l.effective_sync_state(Some(m)) == SyncState::Synced
        });
    let music_desired_w = if has_music {
        let caption_w = if lyrics_ready { 242.0 * s } else { 126.0 * s };
        21.5 * s + 7.0 * s + caption_w + 8.0 * s + 17.0 * s
    } else {
        0.0_f32
    };
    let min_music_w = if has_music { 52.0 * s } else { 0.0_f32 };
    let total_base_gaps = base_gap * gap_count;
    let eff_gap = if gap_count > 0.0_f32 && fixed_sum + min_music_w + total_base_gaps > avail_span {
        ((avail_span - fixed_sum - min_music_w) / gap_count).clamp(min_gap, base_gap)
    } else {
        base_gap
    };
    let total_gaps = eff_gap * gap_count;
    let rem_for_music = avail_span - fixed_sum - total_gaps;
    let music_alloc_w = if has_music {
        if rem_for_music < music_desired_w {
            music_desired_w.min(rem_for_music).max(52.0 * s)
        } else {
            rem_for_music
        }
    } else {
        0.0_f32
    };

    let mut x = content_start;
    for (idx, (&widget, &fixed_w)) in active_widgets.iter().zip(fixed_widths.iter()).enumerate() {
        if idx > 0 {
            x += eff_gap;
        }
        if x >= right_limit - 8.0 * s {
            break;
        }
        let slot_w = if widget == CapsuleWidget::Music {
            music_alloc_w.min((right_limit - x).max(0.0))
        } else {
            fixed_w.min((right_limit - x).max(0.0))
        };
        if slot_w < 12.0 * s {
            continue;
        }

        match widget {
            CapsuleWidget::Battery => {
                if let Some((pct, charging)) = sys_bat {
                    let hit_r = Rect::from_min_size(
                        Pos2::new(x, cy - 11.0 * s),
                        Vec2::new(slot_w, 22.0 * s),
                    );
                    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
                        painter.rect_filled(
                            hit_r,
                            hit_r.height() * 0.5,
                            linear_scale_alpha(skin.hover_fill, detail_alpha),
                        );
                    }
                    let arc_col = system_battery_color(pct, charging, skin);
                    let track_col = if skin.is_dark {
                        linear_premul(Color32::WHITE, 0.16)
                    } else {
                        linear_premul(Color32::BLACK, 0.10)
                    };
                    let ring_c = Pos2::new(x + ring_r + 0.5 * s, cy);
                    island_paint::paint_progress_ring(
                        painter,
                        ring_c,
                        9.4 * s,
                        1.85 * s,
                        -FRAC_PI_2,
                        TAU,
                        f32::from(pct) / 100.0,
                        linear_scale_alpha(track_col, detail_alpha),
                        linear_scale_alpha(arc_col, detail_alpha),
                        linear_scale_alpha(arc_col, detail_alpha),
                        0.0,
                    );
                    if charging {
                        paint_tiny_lightning(painter, ring_c, 5.4 * s, linear_scale_alpha(arc_col, detail_alpha));
                    } else {
                        paint_tiny_battery_glyph(
                            painter,
                            ring_c,
                            5.2 * s,
                            pct,
                            linear_scale_alpha(arc_col, detail_alpha),
                        );
                        if pct < 25 {
                            let pct_g = painter.layout_no_wrap(
                                format!("{pct}%"),
                                tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                                linear_scale_alpha(arc_col, detail_alpha),
                            );
                            paint_crisp_galley(
                                painter,
                                Pos2::new(
                                    ring_c.x + ring_r + 2.5 * s,
                                    cy - pct_g.size().y * 0.5,
                                ),
                                pct_g,
                                linear_scale_alpha(arc_col, detail_alpha),
                            );
                        }
                    }
                    zones.widget_hits.push((hit_r, PawTab::Wireless, None));
                }
            }
            CapsuleWidget::Clock => {
                let clock_anim = if clock_slot > slot_w + 1.0_f32 {
                    let clip_r = Rect::from_min_max(
                        Pos2::new(x, rect.top()),
                        Pos2::new(right_limit, rect.bottom()),
                    );
                    let clipped = painter.with_clip_rect(clip_r);
                    paint_capsule_clock(
                        &clipped,
                        x,
                        cy,
                        &clock_layout,
                        clock_time_slot_w,
                        skin,
                        ink,
                        detail_alpha,
                        settings.paw_reduce_motion,
                        s,
                    )
                } else {
                    paint_capsule_clock(
                        painter,
                        x,
                        cy,
                        &clock_layout,
                        clock_time_slot_w,
                        skin,
                        ink,
                        detail_alpha,
                        settings.paw_reduce_motion,
                        s,
                    )
                };
                zones.marquee_animating |= clock_anim;
            }
            CapsuleWidget::Weather => {
                if let Some(city) = weather_city {
                    let hit_r = Rect::from_min_size(
                        Pos2::new(x, cy - 12.0 * s),
                        Vec2::new(slot_w, 24.0 * s),
                    );
                    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
                        painter.rect_filled(
                            hit_r,
                            hit_r.height() * 0.5,
                            linear_scale_alpha(skin.hover_fill, detail_alpha),
                        );
                    }
                    let is_day = city.is_day.unwrap_or_else(|| {
                        city.effective_sun_times(now)
                            .progress(now.timestamp())
                            .is_some()
                    });
                    let glyph_c = Pos2::new(x + 9.8 * s, cy);
                    island_paint::paint_weather_illustration(
                        painter,
                        glyph_c,
                        18.5 * s,
                        city.wmo_code,
                        is_day,
                        !skin.is_dark,
                    );
                    let temp_g = painter.layout_no_wrap(
                        format!("{:.0}°", city.temp_c),
                        tfont(Surface::Capsule, TypeRole::Headline, s),
                        ink,
                    );
                    paint_crisp_galley(
                        painter,
                        Pos2::new(x + 21.0 * s, cy - temp_g.size().y * 0.5),
                        temp_g,
                        ink,
                    );
                    zones.widget_hits.push((hit_r, PawTab::Weather, None));
                }
            }
            CapsuleWidget::AiQuota => {
                let mut dx = x;
                let ring_slot_w = AI_QUOTA_RING_SLOT_W * s;
                let ring_gap = AI_QUOTA_RING_GAP * s;
                let mut attached_providers: Vec<AiProvider> = Vec::new();
                for (ri, ring) in ai_rings.iter().enumerate() {
                    if ri > 0 {
                        dx += ring_gap;
                    }
                    if dx + ring_slot_w > right_limit + 1.0 {
                        break;
                    }
                    let hit_r = Rect::from_min_size(
                        Pos2::new(dx, cy - 12.0 * s),
                        Vec2::new(ring_slot_w, 24.0 * s),
                    );
                    let ring_c = hit_r.center();
                    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
                        painter.circle_filled(
                            ring_c,
                            ring_r + 1.5 * s,
                            linear_scale_alpha(skin.hover_fill, detail_alpha),
                        );
                    }
                    let track_col = if ring.critical_low {
                        linear_premul(ring.arc_col, if skin.is_dark { 0.28 } else { 0.22 })
                    } else if skin.is_dark {
                        linear_premul(Color32::WHITE, 0.16)
                    } else {
                        linear_premul(Color32::BLACK, 0.10)
                    };
                    let draw_frac = if ring.frac > 0.0 && ring.frac < 0.035 {
                        0.0
                    } else {
                        ring.frac
                    };
                    // 同品牌存在多个账号时，优先把该品牌的实时会话角标挂到选中账号，否则挂到第一枚，绝不重复挂两份。
                    let merged_orb = if attached_providers.contains(&ring.provider) {
                        None
                    } else {
                        let prefer_later_selected =
                            ring.account_id != settings.ai_quota.selected_account_id
                                && ai_rings.iter().skip(ri + 1).any(|other| {
                                    other.provider == ring.provider
                                        && other.account_id == settings.ai_quota.selected_account_id
                                });
                        if prefer_later_selected {
                            None
                        } else {
                            let found = ai_session_layout.merged_for(ring.provider);
                            if found.is_some() {
                                attached_providers.push(ring.provider);
                            }
                            found
                        }
                    };
                    if let Some(merged_orb) = merged_orb {
                        let aura_col = match merged_orb.kind {
                            AiProviderOrbKind::Blocked => skin.coral,
                            AiProviderOrbKind::Running => skin.sage,
                            AiProviderOrbKind::Completed => {
                                if skin.is_dark {
                                    Color32::from_rgb(0x38, 0x9B, 0xFF)
                                } else {
                                    Color32::from_rgb(0x1D, 0x76, 0xE8)
                                }
                            }
                        };
                        painter.circle_filled(
                            ring_c,
                            10.6 * s,
                            linear_scale_alpha(
                                linear_premul(aura_col, if skin.is_dark { 0.14 } else { 0.09 }),
                                detail_alpha,
                            ),
                        );
                    }
                    island_paint::paint_progress_ring(
                        painter,
                        ring_c,
                        10.2 * s,
                        1.65 * s,
                        -FRAC_PI_2,
                        TAU,
                        draw_frac,
                        linear_scale_alpha(track_col, detail_alpha),
                        linear_scale_alpha(ring.arc_col, detail_alpha),
                        linear_scale_alpha(ring.arc_col, detail_alpha),
                        0.0,
                    );
                    let logo_sz = 12.2 * s;
                    if !super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
                        painter,
                        painter.ctx(),
                        ring_c,
                        logo_sz,
                        ring.provider,
                        skin.text_primary,
                        detail_alpha,
                    ) {
                        super::tab_helpers::paint_sparkle_4pt(
                            painter,
                            ring_c,
                            4.4 * s,
                            linear_scale_alpha(ring.arc_col, detail_alpha),
                        );
                    }
                    if ring.show_alert_dot {
                        paint_widget_alert_dot(
                            painter,
                            ring_c + Vec2::new(7.4 * s, -7.4 * s),
                            skin,
                            s,
                            detail_alpha,
                        );
                    }
                    if let Some(merged_orb) = merged_orb {
                        paint_ai_quota_session_overlay(
                            painter,
                            ring_c,
                            merged_orb,
                            ring.show_alert_dot,
                            skin,
                            detail_alpha,
                            s,
                        );
                    }
                    let hit_arg = if merged_orb.is_some() {
                        format!("sessions:{}", ring.account_id)
                    } else {
                        format!("quota:{}", ring.account_id)
                    };
                    zones
                        .widget_hits
                        .push((hit_r, PawTab::AiQuota, Some(hit_arg)));
                    dx += ring_slot_w;
                }
            }
            CapsuleWidget::Wireless => {
                let mut dx = x;
                for (di, dev) in wireless_devs.iter().enumerate() {
                    if di > 0 {
                        dx += 5.5 * s;
                    }
                    let pct_opt = wireless_shows_pct(dev, settings.capsule_wireless_ring_only);
                    let pct_g = pct_opt.map(|pct| {
                        painter.layout_no_wrap(
                            format!("{pct}%"),
                            tfont_w(Surface::Capsule, TypeRole::Callout, Weight::Medium, s),
                            ink,
                        )
                    });
                    let item_w = ring_d
                        + 1.0 * s
                        + pct_g.as_ref().map_or(0.0, |g| 2.5 * s + g.size().x);
                    if dx + item_w > right_limit + 1.0 {
                        break;
                    }
                    let dev_r = Rect::from_min_size(
                        Pos2::new(dx, cy - 12.0 * s),
                        Vec2::new(item_w, 24.0 * s),
                    );
                    if interact_pos.is_some_and(|p| dev_r.contains(p)) {
                        painter.rect_filled(
                            dev_r,
                            dev_r.height() * 0.5,
                            linear_scale_alpha(skin.hover_fill, detail_alpha),
                        );
                    }
                    let arc_col = super::wireless_tab::wireless_battery_color(
                        dev.battery,
                        dev.is_receiver_24g,
                        skin,
                    );
                    let track_col = if skin.is_dark {
                        linear_premul(Color32::WHITE, 0.16)
                    } else {
                        linear_premul(Color32::BLACK, 0.10)
                    };
                    let ring_c = Pos2::new(dx + ring_r + 0.5 * s, cy);
                    super::wireless_tab::paint_battery_ring(
                        painter,
                        ring_c,
                        ring_r - 0.4 * s,
                        1.85 * s,
                        dev.battery,
                        linear_scale_alpha(track_col, detail_alpha),
                        linear_scale_alpha(arc_col, detail_alpha),
                    );
                    let glyph_col = if dev.battery.is_some_and(|b| b < 20) {
                        arc_col
                    } else {
                        skin.text_primary
                    };
                    island_paint::paint_wireless_device_glyph(
                        painter,
                        ring_c,
                        6.5 * s,
                        dev.kind,
                        linear_scale_alpha(glyph_col, detail_alpha),
                    );
                    if dev.battery.is_some_and(|b| b <= 20) && dev.charging != Some(true) {
                        paint_widget_alert_dot(
                            painter,
                            ring_c + Vec2::new(ring_r * 0.70, -ring_r * 0.70),
                            skin,
                            s,
                            detail_alpha,
                        );
                    }
                    if let Some(g) = pct_g {
                        let lbl_col = if dev.battery.is_some_and(|b| b < 20)
                            || dev.charging == Some(true)
                        {
                            linear_scale_alpha(arc_col, detail_alpha)
                        } else {
                            ink
                        };
                        paint_crisp_galley(
                            painter,
                            Pos2::new(ring_c.x + ring_r + 2.5 * s, cy - g.size().y * 0.5),
                            g,
                            lbl_col,
                        );
                    }
                    zones
                        .widget_hits
                        .push((dev_r, PawTab::Wireless, Some(dev.id.clone())));
                    dx += item_w;
                }
            }
            CapsuleWidget::Music => {
                if let Some(m) = playing_media {
                    let cover_size = (21.5 * s).min(rect.height() - 6.0 * s);
                    let cover = Rect::from_min_size(
                        Pos2::new(x, cy - cover_size * 0.5),
                        Vec2::splat(cover_size),
                    );
                    let radius = (4.5 * s).round() as u8;
                    let cover_ink = linear_scale_alpha(skin.caramel, detail_alpha);
                    if let Some(texture) = cover_tex {
                        let size = texture.size_vec2();
                        let uv = Rect::from_center_size(
                            Pos2::new(0.5, 0.5),
                            Vec2::splat(size.x.min(size.y)) / size,
                        );
                        painter.add(
                            egui::epaint::RectShape::filled(
                                cover,
                                CornerRadius::same(radius),
                                Color32::WHITE.gamma_multiply(detail_alpha),
                            )
                            .with_texture(texture.id(), uv),
                        );
                    } else {
                        painter.rect_filled(cover, radius, linear_scale_alpha(skin.segmented_well, detail_alpha));
                        paint_beamed_note_glyph(painter, cover.center(), 12.5 * s, cover_ink);
                    }
                    painter.rect_stroke(
                        cover,
                        radius,
                        Stroke::new(
                            (1.0_f32 * s).max(1.0_f32),
                            linear_scale_alpha(skin.stage_border, detail_alpha),
                        ),
                        StrokeKind::Inside,
                    );
                    zones.music_cover = Some(cover);

                    let cap_left = cover.right() + 7.0 * s;
                    let cap_right = x + slot_w;
                    if cap_right - cap_left >= 28.0 * s && morph_t >= 0.68 {
                        let chip_h = (rect.height() - 9.0 * s).clamp(20.0 * s, 24.5 * s);
                        let chip_r = Rect::from_min_max(
                            Pos2::new(cap_left, cy - chip_h * 0.5),
                            Pos2::new(cap_right, cy + chip_h * 0.5),
                        );
                        let wave = Rect::from_center_size(
                            Pos2::new(chip_r.right() - 8.5 * s, cy),
                            Vec2::new(17.0 * s, 14.0 * s),
                        );
                        super::music_tab::paint_music_wave(
                            painter,
                            wave,
                            linear_scale_alpha(skin.caramel, detail_alpha),
                            life_time,
                            settings.paw_reduce_motion,
                        );
                        zones.marquee_animating |= !settings.paw_reduce_motion;
                        let text_right = (wave.left() - 8.0 * s).max(chip_r.left());
                        let text_rect = Rect::from_min_max(
                            chip_r.left_top(),
                            Pos2::new(text_right, chip_r.bottom()),
                        );
                        zones.marquee_animating |= super::music_tab::paint_capsule_caption(
                            painter,
                            Id::new("peeko_capsule_music_caption"),
                            text_rect,
                            m,
                            lyrics,
                            settings,
                            crate::ui::theme::compact_music_font(s),
                            linear_scale_alpha(skin.text_primary, detail_alpha),
                        );
                        zones.music_caption = Some(chip_r);
                    }
                }
            }
            CapsuleWidget::Focus => {
                if focusing && morph_t >= 0.68 {
                    let chip_h = (rect.height() - 9.0 * s).clamp(20.0 * s, 23.5 * s);
                    let chip_r = Rect::from_min_size(
                        Pos2::new(x, cy - chip_h * 0.5),
                        Vec2::new(slot_w, chip_h),
                    );
                    let rem_secs = pomo.remaining_seconds().unwrap_or(0);
                    let is_break = pomo.is_break();
                    let accent = if is_break { skin.sage } else { skin.caramel };
                    let soft = if is_break { skin.sage_soft } else { skin.caramel_soft };
                    let hov = interact_pos.is_some_and(|p| chip_r.expand(1.5).contains(p));
                    let fill = if hov { mix_rgb(soft, accent, 0.14) } else { soft };
                    painter.rect_filled(chip_r, chip_h * 0.5, linear_scale_alpha(fill, detail_alpha));
                    paint_stopwatch_glyph(
                        painter,
                        Pos2::new(chip_r.min.x + 10.5 * s, cy),
                        9.4 * s,
                        linear_scale_alpha(accent, detail_alpha),
                    );
                    let mut mmss = format_mmss(f64::from(rem_secs));
                    if pomo.is_paused() {
                        mmss.push_str(" 已暂停");
                    }
                    let fg_g = super::tab_helpers::fit_single_line_galley(
                        painter,
                        &mmss,
                        tfont(Surface::Capsule, TypeRole::Headline, s),
                        linear_scale_alpha(accent, detail_alpha),
                        (chip_r.width() - 22.0 * s).max(16.0 * s),
                    );
                    paint_crisp_galley(
                        painter,
                        Pos2::new(chip_r.min.x + 19.0 * s, cy - fg_g.size().y * 0.5),
                        fg_g,
                        linear_scale_alpha(accent, detail_alpha),
                    );
                    zones.slot_pill = Some((chip_r, PawTab::Focus));
                    zones.widget_hits.push((chip_r, PawTab::Focus, None));
                }
            }
            CapsuleWidget::Stock => {
                if let Some(st) = stock_pill.as_ref() {
                    let hit_h = (rect.height() - 3.0 * s).clamp(27.0 * s, 31.0 * s);
                    let hit_r = Rect::from_min_size(
                        Pos2::new(x, cy - hit_h * 0.5),
                        Vec2::new(slot_w, hit_h),
                    );
                    if interact_pos.is_some_and(|p| hit_r.contains(p)) {
                        painter.rect_filled(
                            hit_r,
                            6.5 * s,
                            linear_scale_alpha(skin.hover_fill, detail_alpha),
                        );
                    }
                    let clipped = painter.with_clip_rect(hit_r);
                    let name_col = linear_scale_alpha(
                        if st.is_stale_or_closed {
                            skin.text_secondary
                        } else {
                            skin.text_primary
                        },
                        detail_alpha,
                    );
                    let name_g = clipped.layout_no_wrap(
                        st.short_name.clone(),
                        tfont_w(Surface::Capsule, TypeRole::Caption, Weight::Regular, s),
                        name_col,
                    );
                    let pct_col = linear_scale_alpha(st.pct_color(skin), detail_alpha);
                    let pct_g = clipped.layout_no_wrap(
                        st.pct_text.clone(),
                        tfont(Surface::Capsule, TypeRole::Caption, s),
                        pct_col,
                    );
                    let name_sz = name_g.size();
                    let pct_sz = pct_g.size();
                    let name_h = if name_g.mesh_bounds.is_positive() {
                        name_g.mesh_bounds.height().max(10.0 * s)
                    } else {
                        name_sz.y
                    };
                    let pct_h = if pct_g.mesh_bounds.is_positive() {
                        pct_g.mesh_bounds.height().max(9.0 * s)
                    } else {
                        pct_sz.y
                    };
                    let stack_gap = 2.0 * s;
                    let total_h = name_h + stack_gap + pct_h;
                    let top_y = cy - total_h * 0.5;
                    let name_y = if name_g.mesh_bounds.is_positive() {
                        top_y - name_g.mesh_bounds.min.y
                    } else {
                        top_y
                    };
                    let pct_y = if pct_g.mesh_bounds.is_positive() {
                        top_y + name_h + stack_gap - pct_g.mesh_bounds.min.y
                    } else {
                        top_y + name_h + stack_gap
                    };
                    let cx = hit_r.center().x;
                    paint_crisp_galley(
                        &clipped,
                        Pos2::new((cx - name_sz.x * 0.5).max(hit_r.left() + 2.0 * s), name_y),
                        name_g,
                        name_col,
                    );
                    paint_crisp_galley(
                        &clipped,
                        Pos2::new((cx - pct_sz.x * 0.5).max(hit_r.left() + 2.0 * s), pct_y),
                        pct_g,
                        pct_col,
                    );

                    zones
                        .widget_hits
                        .push((hit_r, PawTab::Stock, Some(st.id.canonical())));
                }
            }
        }

        x += slot_w;
    }

    zones
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn chosen_wireless_devices_do_not_fill_with_unselected_devices_when_disconnected() {
        use crate::assist::bluetooth::{BatterySource, BtDeviceKind};

        let device = |id: &str, connected: bool, battery| BtDevice {
            id: id.into(), name: id.into(), battery, kind: BtDeviceKind::Mouse, charging: None,
            connected, source: BatterySource::default(), is_receiver_24g: false, updated_unix: 0,
        };
        let pins = vec!["headphones".into()];
        let mut devices = vec![device("headphones", false, None), device("mouse", true, Some(0))];
        assert!(pick_capsule_wireless_devices(&devices, &pins, true).is_empty());
        let automatic = pick_capsule_wireless_devices(&devices, &pins, false);
        assert_eq!(automatic[0].battery, Some(0));
        devices[0].connected = true;
        let chosen = pick_capsule_wireless_devices(&devices, &pins, true);
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].id, "headphones");
        assert_eq!(chosen[0].battery, None);
    }

    #[test]
    fn panel_pin_keeps_the_top_panel_open_outside_and_can_be_released() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let mut panel = PawPanelState::default();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip = SafeClipboardService::start(false, || {});
        let now = Local::now();
        let mut render = |panel: &mut PawPanelState, cursor: Option<Pos2>, pressed: Option<bool>, dt: f32| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ctx| {
                panel.render_top_fixed(ctx, TopFixedPawInput {
                    now, settings: &settings, daily: &mut daily, pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0, weather: &weather, clip_svc: &clip,
                    recent_otps: &[], media: None, lyrics: None, calendar: None,
                    unreads: &[], active_bubble_kind: None, gesture_owns_click: false,
                    is_top_fixed_mode: true, top_presents: false, placement,
                    cursor_in_window: cursor, pointer_pressed: pressed == Some(true),
                    pointer_down: pressed == Some(true), dt_anim: dt, life_time: 3.0,
                });
            })
        };

        panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);
        let mut frame = render(&mut panel, None, None, 0.05);
        for _ in 0..4 {
            frame = render(&mut panel, None, None, 0.05);
        }
        let gear = frame.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "⚙" => Some(text.visual_bounding_rect().center()),
            _ => None,
        }).expect("expanded header should contain settings");
        let scale = stage_ui_scale(settings.stage_scale).min(1.08);
        let pin = gear - Vec2::new(23.0 * scale, 0.0);
        for pressed in [true, false] {
            render(&mut panel, Some(pin), Some(pressed), 0.05);
        }
        assert!(panel.stays_open_on_dismiss(), "the button beside settings must pin the panel");

        let outside = Pos2::new(4.0, screen.bottom() - 4.0);
        for _ in 0..5 {
            render(&mut panel, Some(outside), None, 0.1);
        }
        render(&mut panel, Some(outside), Some(true), 0.1);
        render(&mut panel, Some(outside), Some(false), 0.1);
        assert!(panel.stays_open_on_dismiss(), "using an area outside must preserve the pinned panel");

        for pressed in [true, false] {
            render(&mut panel, Some(pin), Some(pressed), 0.05);
        }
        assert!(!panel.stays_open_on_dismiss());
        for _ in 0..5 {
            render(&mut panel, Some(outside), None, 0.1);
        }
        assert!(!panel.open, "unpinning should restore automatic collapse");
    }

    #[test]
    fn compact_lyrics_hover_opens_music_with_an_arrow_cursor() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_default_tab: PawTab::Water,
            paw_visibility: PawVisibility::Always,
            paw_music_bar_mode: PawMusicBarMode::LyricOrTitle,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let mut panel = PawPanelState::default();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let media = MediaSnapshot { title: "测试歌词".into(), playing: true, ..Default::default() };
        let now = Local::now();
        let cursor = Pos2::new(placement.paw_center_x_in_win + 27.0, 18.0);
        let mut saw_caption_hover = false;

        for frame in 0..14 {
            let pointer = (frame > 0).then_some(cursor);
            let output = ctx.run(egui::RawInput {
                screen_rect: Some(bounds), time: Some(frame as f64 * 0.024),
                events: pointer.map(egui::Event::PointerMoved).into_iter().collect(),
                ..Default::default()
            }, |ctx| {
                let out = panel.render_top_fixed(ctx, TopFixedPawInput {
                    now, settings: &settings, daily: &mut daily, pomo: Pomodoro::Idle,
                    sedentary_secs: 0.0, weather: &weather, clip_svc: &clip_svc,
                    recent_otps: &[], media: Some(&media), lyrics: None, calendar: None,
                    unreads: &[], active_bubble_kind: None, gesture_owns_click: false,
                    is_top_fixed_mode: true, top_presents: true, placement,
                    cursor_in_window: pointer, pointer_pressed: false, pointer_down: false,
                    dt_anim: 0.024, life_time: frame as f32 * 0.024,
                });
                assert!(out.interactive_rects.iter().all(|r| !r.contains(Pos2::new(4.0, bounds.bottom() - 1.0))));
            });
            if frame > 2 && !panel.open {
                assert_eq!(output.platform_output.cursor_icon, CursorIcon::Default);
                saw_caption_hover = true;
            }
            if panel.open { break; }
        }

        assert!(saw_caption_hover && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::Music);
    }

    #[test]
    fn compact_system_banners_fit_caps_lock_and_long_bluetooth_names() {
        use crate::care::notify_queue::NotifyCategory;

        let settings = Settings {
            stage_scale: 1.0,
            paw_reduce_motion: true,
            paw_visibility: PawVisibility::Always,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let long_bt_name = "Professional Bluetooth Headphones with a very long model name";
        let long_bt_body = format!("{long_bt_name} · 电量 80%");
        for (category, title, summary, expected_primary, expected_secondary, max_width, expect_elided) in
            [
                (
                    NotifyCategory::CapsLock,
                    "大写锁定",
                    "已开启",
                    "大写锁定",
                    "已开启",
                    210.0,
                    false,
                ),
                (
                    NotifyCategory::CapsLock,
                    "大写锁定",
                    "已关闭",
                    "大写锁定",
                    "已关闭",
                    210.0,
                    false,
                ),
                (
                    NotifyCategory::Bluetooth,
                    "蓝牙已连接",
                    long_bt_body.as_str(),
                    long_bt_name,
                    "80%",
                    270.0,
                    true,
                ),
                (
                    NotifyCategory::Bluetooth,
                    "蓝牙已断开",
                    "通勤耳机",
                    "通勤耳机",
                    "已断开",
                    210.0,
                    false,
                ),
                (
                    NotifyCategory::SystemVolume,
                    "音量增大",
                    "系统音量 36%",
                    "36%",
                    "36%",
                    220.0,
                    false,
                ),
                (
                    NotifyCategory::SystemVolume,
                    "已静音",
                    "系统音量",
                    "静音",
                    "静音",
                    220.0,
                    false,
                ),
                (
                    NotifyCategory::Power,
                    "电源已连接",
                    "正在充电 · 当前电量 84%",
                    "电源已连接",
                    "84%",
                    270.0,
                    false,
                ),
            ]
        {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let mut panel = PawPanelState::default();
            let bubble = SpeechBubble {
                title: title.into(),
                body: summary.into(),
                action_label: None,
                action: None,
                remaining_secs: 4.0,
                is_messenger_alert: false,
            };
            panel.sync_active_bubble(Some(&bubble), false, Some(category));
            let mut width = 0.0;
            let mut output = egui::FullOutput::default();
            for i in 0..3 {
                output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        time: Some(i as f64 / 60.0),
                        ..Default::default()
                    },
                    |ctx| {
                        let frame = panel.render_top_fixed(
                            ctx,
                            TopFixedPawInput {
                                now: Local::now(),
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                unreads: &[],
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: true,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 1.0 / 60.0,
                                life_time: i as f32 / 60.0,
                            },
                        );
                        width = frame.interactive_rects[0].width();
                    },
                );
            }
            assert!(
                width >= 165.0 && width <= max_width,
                "{expected_primary}/{expected_secondary} HUD width out of range: {width}"
            );
            let labels = output
                .shapes
                .iter()
                .filter_map(|item| match &item.shape {
                    egui::Shape::Text(text) => Some(&text.galley),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert!(
                labels.iter().any(|label| label.text() == expected_primary),
                "expected HUD label {expected_primary:?}, got {:?}",
                labels.iter().map(|g| g.text()).collect::<Vec<_>>()
            );
            assert!(
                labels.iter().any(|label| label.text() == expected_secondary),
                "expected HUD secondary label {expected_secondary:?}, got {:?}",
                labels.iter().map(|g| g.text()).collect::<Vec<_>>()
            );
            if expect_elided {
                assert!(
                    labels
                        .iter()
                        .any(|label| label.text() == expected_primary && label.elided),
                    "long Bluetooth device name must elide cleanly"
                );
            }
        }
    }

    #[test]
    fn compact_top_capsule_has_no_straight_specular_highlight() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_reduce_motion: true,
            ..Default::default()
        };
        let rect = Rect::from_min_size(Pos2::new(8.0, 3.0), Vec2::new(110.0, 30.0));
        let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let weather = WeatherPairSnapshot::default();
        let extras = CapsuleExtras {
            weather: &weather,
            bt_devices: &[],
            sys_bat: None,
            ai_quota_snapshot: None,
            ai_low_quota_acked: None,
            ai_selected_windows: None,
            ai_sessions_snapshot: None,
            ai_session_completed_acked: None,
            stock_snapshot: None,
            plugin_capsules: &[],
        };
        for skin in [DesktopSkinPalette::mocha_night(), DesktopSkinPalette::mist_mica()] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_top_island_capsule(
                    &painter, rect, &style, &skin, 0.0, 1.0, true, 1.0, 0.0,
                    Local::now(), &settings, Pomodoro::Idle, None, None, None, &bag, &extras,
                    None, None, 0.0, None, 0.0, false, 1.0,
                );
            });
            assert!(output.shapes.iter().any(|shape| matches!(shape.shape, egui::Shape::Text(_))));
            assert!(!output.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::LineSegment { points: [start, end], .. } => {
                    start.y < rect.top() + 3.0
                        && (end.y - start.y).abs() < 0.1
                        && (end.x - start.x).abs() > rect.width() * 0.5
                }
                _ => false,
            }));
        }
    }

    #[test]
    fn top_fixed_panel_stays_open_on_escape_and_outside_click_during_ime() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_anchor_mode: crate::config::PawAnchorMode::TopFixed,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(
            0.5,
            None,
            &[crate::shell::native_stage::MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        let bounds = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.open_with_tab(Some(PawTab::Todo), PawTab::Todo);

        let key_press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut run = |events, cursor, pointer_pressed| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now: Local::now(),
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed,
                            pointer_down: pointer_pressed,
                            dt_anim: 1.0 / 60.0,
                            life_time: 1.0,
                        },
                    );
                },
            );
            panel.open
        };

        assert!(run(vec![], None, false));
        assert!(
            run(
                vec![
                    egui::Event::Ime(egui::ImeEvent::Enabled),
                    egui::Event::Ime(egui::ImeEvent::Preedit("zhong".into())),
                    key_press(Key::Escape),
                ],
                None,
                false,
            ),
            "Escape during IME preedit must not close TopFixed panel"
        );
        assert!(
            run(vec![], Some(Pos2::new(2.0, 2.0)), true),
            "Outside click during IME composition must not close TopFixed panel"
        );
        assert!(
            run(
                vec![
                    egui::Event::Ime(egui::ImeEvent::Disabled),
                    key_press(Key::Escape),
                ],
                None,
                false,
            ),
            "Escape on IME closing frame must not close TopFixed panel"
        );
        assert!(
            !run(vec![key_press(Key::Escape)], None, false),
            "Plain Escape after IME finishes should close TopFixed panel"
        );
    }

    #[test]
    fn collapsed_capsule_file_drag_hover_opens_shelf_and_cancel_restores() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_default_tab: PawTab::Todo,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Todo;
        let now = Local::now();

        let mut step = |panel: &mut PawPanelState,
                        hovered_files: Vec<egui::HoveredFile>,
                        dropped_files: Vec<egui::DroppedFile>,
                        t: f64| {
            let mut hit_count = 0usize;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(t),
                    hovered_files,
                    dropped_files,
                    ..Default::default()
                },
                |ctx| {
                    let frame = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                    hit_count = frame.interactive_rects.len();
                },
            );
            hit_count
        };

        assert!(
            step(&mut panel, vec![], vec![], 0.0) > 0,
            "collapsed capsule must expose hit rect"
        );
        assert!(!panel.open);
        assert_eq!(panel.active_tab, PawTab::Todo);

        let hovered = vec![egui::HoveredFile {
            path: Some(std::path::PathBuf::from("C:/tmp/notes.pdf")),
            ..Default::default()
        }];
        assert!(step(&mut panel, hovered.clone(), vec![], 0.05) > 0);
        assert!(panel.open, "hovering OS files over collapsed capsule must open panel");
        assert_eq!(panel.active_tab, PawTab::Shelf);
        assert!(!panel.opened_by_hover);

        // Stay open while still hovering files
        assert!(step(&mut panel, hovered, vec![], 0.10) > 0);
        assert!(panel.open);
        assert_eq!(panel.active_tab, PawTab::Shelf);

        // Dragging away without dropping quietly collapses and restores previous tab
        assert!(step(&mut panel, vec![], vec![], 0.15) > 0);
        assert!(!panel.open, "cancelling file drag outside should collapse panel back");
        assert_eq!(panel.active_tab, PawTab::Todo);
    }

    #[test]
    fn collapsed_capsule_file_drop_keeps_shelf_open() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_default_tab: PawTab::Todo,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.active_tab = PawTab::Todo;
        let now = Local::now();

        let mut step = |panel: &mut PawPanelState,
                        hovered_files: Vec<egui::HoveredFile>,
                        dropped_files: Vec<egui::DroppedFile>,
                        t: f64| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(t),
                    hovered_files,
                    dropped_files,
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                },
            );
        };

        step(
            &mut panel,
            vec![egui::HoveredFile {
                path: Some(std::path::PathBuf::from("C:/tmp/report.docx")),
                ..Default::default()
            }],
            vec![],
            0.05,
        );
        assert!(panel.open);
        assert_eq!(panel.active_tab, PawTab::Shelf);

        step(
            &mut panel,
            vec![],
            vec![egui::DroppedFile {
                path: Some(std::path::PathBuf::from("C:/tmp/report.docx")),
                ..Default::default()
            }],
            0.10,
        );
        assert!(panel.open);
        assert_eq!(panel.active_tab, PawTab::Shelf);

        // Subsequent idle frames after drop must keep Shelf open
        for i in 1..=4 {
            step(&mut panel, vec![], vec![], 0.10 + i as f64 * 0.1);
            assert!(panel.open, "Shelf must stay open after file drop");
            assert_eq!(panel.active_tab, PawTab::Shelf);
        }
    }

    #[test]
    fn collapsed_capsule_pinned_stock_renders_clicks_into_detail_and_reclaims_when_unpinned() {
        use crate::assist::stock_watch::{
            DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
            StockStateSnapshot, TradingSession,
        };
        use std::sync::Arc;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let id = SecurityId::new(Market::Sh, "600519");
        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_default_tab: PawTab::Todo,
            paw_reduce_motion: true,
            capsule_show_stock: true,
            ..Default::default()
        };
        settings.stock_watch.enabled = true;
        settings.stock_watch.add_security(id.clone());
        settings.stock_watch.set_pinned(Some(id.clone()));

        let mut snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Morning,
            ..Default::default()
        };
        snap.quotes.insert(
            id.clone(),
            QuoteSnapshot {
                id: id.clone(),
                name: "贵州茅台".to_string(),
                kind: SecurityKind::Stock,
                price: Some(1528.60),
                pre_close: Some(1509.73),
                open: Some(1512.00),
                high: Some(1532.00),
                low: Some(1510.00),
                pct_change: Some(1.25),
                volume_lots: Some(12345.0),
                amount_yuan: Some(1.88e9),
                market_time: Some("2026-11-26 10:30:00".to_string()),
                fetched_at_unix: 1_795_660_200,
                source: "tencent".to_string(),
                delayed: false,
                session: TradingSession::Morning,
                freshness: DataFreshness::Live,
                status: QuoteStatus::Normal,
                error: None,
            },
        );

        let placement = crate::shell::native_stage::resolve_top_paw_canvas(0.5, None, &[]);
        let bounds =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.set_stock_snapshot(Arc::new(snap));
        let now = Local::now();

        let mut run_frame = |panel: &mut PawPanelState,
                         settings: &Settings,
                         cursor: Option<Pos2>,
                         pressed: Option<bool>,
                         t: f64| {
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
                    screen_rect: Some(bounds),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed: pressed == Some(true),
                            pointer_down: pressed == Some(true),
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, paw_out)
        };

        let mut last_full = egui::FullOutput::default();
        let mut pinned_width = 0.0_f32;
        for i in 0..3 {
            let (full, out) = run_frame(&mut panel, &settings, None, None, i as f64 * 0.05);
            pinned_width = out.interactive_rects[0].width();
            last_full = full;
        }

        let mut name_center = None;
        let mut saw_price = false;
        let mut pct_center = None;
        for clipped in &last_full.shapes {
            if let egui::Shape::Text(text) = &clipped.shape {
                let s = text.galley.text();
                if s == "贵州茅台" {
                    name_center = Some(text.visual_bounding_rect().center());
                } else if s == "1528.60" {
                    saw_price = true;
                } else if s == "+1.25%" {
                    pct_center = Some(text.visual_bounding_rect().center());
                }
            }
        }
        let name_pt = name_center.expect("pinned stock pill must render short name");
        assert!(!saw_price, "stacked stock pill should omit price to stay compact");
        let click_pos = pct_center.expect("pinned stock pill must render signed pct");
        assert!(
            click_pos.y > name_pt.y + 4.0,
            "stock pct must stack below stock name: name={name_pt:?}, pct={click_pos:?}"
        );

        let mut emitted = Vec::new();
        for (step_idx, pressed) in [Some(true), Some(false)].into_iter().enumerate() {
            let (_, out) = run_frame(
                &mut panel,
                &settings,
                Some(click_pos),
                pressed,
                0.25 + step_idx as f64 * 0.03,
            );
            emitted.extend(out.commands);
        }

        assert!(panel.open, "clicking pinned stock must open Paw panel");
        assert_eq!(panel.active_tab, PawTab::Stock);
        assert_eq!(
            panel.stock_state.subview,
            stock_tab::StockSubview::Detail(id.clone()),
            "clicking pinned stock must open directly into Daily K-line Detail"
        );
        assert!(
            emitted
                .iter()
                .any(|c| matches!(c, StageCommand::RequestStockKline(req_id) if req_id == &id)),
            "clicking pinned stock must emit StageCommand::RequestStockKline(id)"
        );
        assert!(
            emitted
                .iter()
                .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::Stock))),
            "clicking pinned stock must emit StageCommand::SetPawTab(PawTab::Stock)"
        );

        // Unpinning must reclaim capsule width and stop rendering stock text
        panel.close();
        settings.stock_watch.set_pinned(None);
        let mut unpinned_width = 0.0_f32;
        let mut unpinned_full = egui::FullOutput::default();
        for i in 0..4 {
            let (full, out) = run_frame(&mut panel, &settings, None, None, 0.5 + i as f64 * 0.05);
            unpinned_width = out.interactive_rects[0].width();
            unpinned_full = full;
        }
        assert!(
            unpinned_width + 20.0 < pinned_width,
            "unpinning stock must reclaim capsule width: pinned={pinned_width}, unpinned={unpinned_width}"
        );
        assert!(
            !unpinned_full.shapes.iter().any(|s| match &s.shape {
                egui::Shape::Text(t) => matches!(t.galley.text(), "贵州茅台" | "1528.60" | "+1.25%"),
                _ => false,
            }),
            "unpinned capsule must not render stock pill text"
        );
    }

    #[test]
    fn shrink_hover_guard_prevents_accidental_close_on_tall_to_short_tab_switch() {
        use crate::assist::safe_clipboard::SafeClipboardService;
        use crate::config::{PawAnchorMode, PawTab};
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.stock_watch.enabled = true;
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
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
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.open_with_tab(Some(PawTab::Stock), PawTab::Stock);
        panel.opened_by_hover = true;

        let mut step = |panel: &mut PawPanelState, cursor: Option<Pos2>, t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.025,
                            life_time: t as f32,
                        },
                    );
                },
            );
        };

        // 稳定展开股市页（高页面 ~256pt）
        let init_pos = Pos2::new(placement.paw_center_x_in_win, 120.0);
        for i in 0..8 {
            step(&mut panel, Some(init_pos), i as f64 * 0.025);
        }
        let tall_rect = panel.top_last_panel_rect.expect("stock panel rect");
        assert!(tall_rect.height() > 220.0, "tall stock rect={tall_rect:?}");

        // 鼠标停留在底部 Dock 位置，点击切换到较矮的音乐页（~158pt）
        let dock_pos = Pos2::new(tall_rect.center().x, tall_rect.bottom() - 12.0);
        step(&mut panel, Some(dock_pos), 0.25);
        let mut dummy_out = PawFrameOutput::default();
        panel.select_workbench_tab(PawTab::Music, &mut dummy_out);

        // 面板变矮后，鼠标静止在原底部位置 0.55 秒，不应误触自动收起
        for i in 0..22 {
            step(&mut panel, Some(dock_pos), 0.30 + i as f64 * 0.025);
        }
        let short_rect = panel.top_last_panel_rect.expect("music panel rect");
        assert!(
            short_rect.bottom() + 40.0 < tall_rect.bottom(),
            "music should be shorter than stock: short={short_rect:?}, tall={tall_rect:?}"
        );
        assert!(
            panel.open,
            "switching from tall tab to short tab must NOT auto-close while cursor stays in previous bottom Dock area"
        );

        // 主动将鼠标移出原高水位包络下方后，应正常自动收起
        let outside_pos = Pos2::new(tall_rect.center().x, tall_rect.bottom() + 40.0);
        for i in 0..20 {
            step(&mut panel, Some(outside_pos), 0.90 + i as f64 * 0.025);
        }
        assert!(
            !panel.open,
            "moving cursor outside high-water shrink guard must auto-close panel"
        );
    }

    #[test]
    fn slim_messenger_notice_shows_hairline_red_dot_and_hover_wakes_capsule() {
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::assist::safe_clipboard::SafeClipboardService;
        use crate::config::{PawAnchorMode, PawTab};
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        fn count_red_dots(output: &egui::FullOutput) -> usize {
            output
                .shapes
                .iter()
                .filter(|cs| {
                    matches!(
                        &cs.shape,
                        egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
                    )
                })
                .count()
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_reduce_motion = true;
        settings.paw_top_auto_avoid = true;
        settings.paw_capsule_hover_expand = true;
        settings.paw_treasure_bag_events = true;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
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
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let wechat = [UnreadItem::unidentified(MessengerClient::WeChat)];

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_top_avoid_overlap(true);

        let mut run = |panel: &mut PawPanelState, cursor: Option<Pos2>, pressed: Option<bool>, t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(p) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: p,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut out_ret = PawFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    out_ret = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &wechat,
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed: pressed == Some(true),
                            pointer_down: pressed == Some(true),
                            dt_anim: 0.025,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, out_ret)
        };

        // 1. 进入细条避让态 + 微信未读：保持极窄细条（<= 12pt）并在横条内缀 1 颗红点，不塞缩小图标
        let mut slim_rect = Rect::NOTHING;
        let mut slim_full = egui::FullOutput::default();
        for i in 0..6 {
            let (full, out) = run(&mut panel, None, None, i as f64 * 0.025);
            slim_rect = out.interactive_rects[0];
            slim_full = full;
        }
        assert!(panel.is_top_avoid_slim(), "must enter slim mode with WeChat unread");
        assert!(
            slim_rect.height() <= 12.0,
            "slim hairline with pending reminder must stay thin (<= 12pt), got {}",
            slim_rect.height()
        );
        assert_eq!(
            count_red_dots(&slim_full),
            1,
            "slim hairline with pending reminder must render a single red dot"
        );

        // 2. 鼠标悬停细条：平滑唤回完整胶囊，且因冷却保护不瞬间抢展大面板
        let hover_pt = slim_rect.center();
        let mut woken_rect = Rect::NOTHING;
        for i in 0..6 {
            let (_, out) = run(&mut panel, Some(hover_pt), None, 0.20 + i as f64 * 0.025);
            woken_rect = out.interactive_rects[0];
        }
        assert!(
            !panel.is_top_avoid_slim(),
            "hovering slim hairline with pending reminder must wake the full capsule"
        );
        assert!(
            woken_rect.height() >= 30.0,
            "woken capsule should restore full capsule height: {woken_rect:?}"
        );
        assert!(
            !panel.open,
            "waking from slim hairline must NOT immediately hover-expand into big panel"
        );

        // 3. 点击唤回后的微信图标，应派发 OpenMessenger(WeChat)
        let wechat_pt = Pos2::new(woken_rect.left() + 22.0, woken_rect.center().y);
        let mut cmds = Vec::new();
        for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
            let (_, out) = run(&mut panel, Some(wechat_pt), p, 0.50 + idx as f64 * 0.025);
            cmds.extend(out.commands);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                StageCommand::OpenMessenger(Some(u)) if u.client == MessengerClient::WeChat
            )),
            "clicking woken WeChat reminder icon must open WeChat: {cmds:?}"
        );
    }

    #[test]
    fn collapsed_capsule_drags_strictly_from_paw_orb_and_disables_orb_click() {
        use crate::config::{PawAnchorMode, PawTab, PawVisibility};
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;
        settings.paw_capsule_hover_expand = false;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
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
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let mut run = |panel: &mut PawPanelState,
                       cursor: Option<Pos2>,
                       button: Option<(egui::PointerButton, bool)>,
                       t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some((btn, pressed)) = button {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: btn,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut out = PawFrameOutput::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            pointer_pressed: matches!(button, Some((egui::PointerButton::Primary, true))),
                            pointer_down: matches!(button, Some((egui::PointerButton::Primary, true))),
                            dt_anim: 0.025,
                            life_time: t as f32,
                        },
                    );
                },
            );
            out
        };

        let init = run(&mut panel, None, None, 0.0);
        let cap = init.interactive_rects[0];
        let orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);
        let clock_pt = Pos2::new(cap.right() - 24.0, cap.center().y);

        // 1. 按压时钟/空白区不得触发胶囊拖动或右键弹弓
        let clock_pri = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Primary, true)), 0.05);
        assert!(
            clock_pri.paw_pressed_center_win.is_none(),
            "pressing clock area must NOT trigger capsule drag"
        );
        let _ = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Primary, false)), 0.08);
        assert!(!panel.open, "clicking collapsed capsule blank/clock area must NOT toggle panel");

        let clock_sec = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Secondary, true)), 0.12);
        assert!(
            clock_sec.paw_pressed_center_win.is_none(),
            "secondary pressing clock area must NOT trigger slingshot drag"
        );
        let _ = run(&mut panel, Some(clock_pt), Some((egui::PointerButton::Secondary, false)), 0.15);
        assert!(panel.show_context_menu, "right-clicking capsule outside orb still toggles context menu");
        panel.show_context_menu = false;

        // 2. 按压左侧百宝袋球必须正常发出拖动/弹弓信号
        let orb_pri = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Primary, true)), 0.20);
        assert!(orb_pri.paw_pressed_center_win.is_some());
        assert_eq!(orb_pri.paw_pressed_kind, Some(PawPressKind::Primary));
        let orb_rel = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Primary, false)), 0.23);
        assert!(!panel.open, "clicking paw orb must NOT toggle/open panel");
        assert!(
            !orb_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
            "clicking paw orb must NOT emit TogglePureCapsuleMode"
        );

        let orb_sec = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Secondary, true)), 0.28);
        assert!(orb_sec.paw_pressed_center_win.is_some());
        assert_eq!(orb_sec.paw_pressed_kind, Some(PawPressKind::Secondary));
        let _ = run(&mut panel, Some(orb_pt), Some((egui::PointerButton::Secondary, false)), 0.31);
    }

    #[test]
    fn expanded_panel_drags_strictly_from_paw_orb_and_double_click_toggles_pure_mode() {
        use crate::config::{PawAnchorMode, PawTab, PawVisibility};
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;
        settings.paw_capsule_hover_expand = true;
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        let mut daily = DailyState::default();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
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
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let mut run = |panel: &mut PawPanelState,
                       cursor: Option<Pos2>,
                       button: Option<(egui::PointerButton, bool)>,
                       pointer_down: bool,
                       gesture_owns_click: bool,
                       t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some((btn, pressed)) = button {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: btn,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut out = PawFrameOutput::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &[],
                            active_bubble_kind: None,
                            gesture_owns_click,
                            is_top_fixed_mode: true,
                            top_presents: false,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed: matches!(button, Some((egui::PointerButton::Primary, true))),
                            pointer_down,
                            dt_anim: 0.025,
                            life_time: t as f32,
                        },
                    );
                },
            );
            out
        };

        // 1. 收起态双击左侧百宝袋球触发 TogglePureCapsuleMode（单击不触发）
        let init = run(&mut panel, None, None, false, false, 0.0);
        let cap = init.interactive_rects[0];
        let cap_orb_pt = Pos2::new(cap.left() + 23.0, cap.center().y);
        let c1_press = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, 0.05);
        assert!(
            c1_press.paw_pressed_center_win.is_some(),
            "first press on collapsed paw orb at {cap_orb_pt:?} (cap={cap:?}, last_press_was_paw_orb={}) must register orb press",
            panel.last_press_was_paw_orb
        );
        let c1_rel = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, 0.08);
        assert!(
            !c1_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
            "first click on collapsed paw orb must NOT emit TogglePureCapsuleMode"
        );
        assert!(
            panel.last_paw_orb_click_at.is_some(),
            "first click release on collapsed paw orb must arm double-click timestamp (open={}, last_press_was_paw_orb={}, dragging_top_paw={}, cap={cap:?})",
            panel.open,
            panel.last_press_was_paw_orb,
            panel.dragging_top_paw
        );
        let c2_press = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, 0.14);
        assert!(
            c2_press.paw_pressed_center_win.is_some(),
            "second press on collapsed paw orb must register orb press (open={}, last_paw_orb_click_at={:?})",
            panel.open,
            panel.last_paw_orb_click_at
        );
        let c2_rel = run(&mut panel, Some(cap_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, 0.17);
        assert!(
            c2_rel.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
            "second click on collapsed paw orb within 500ms must emit TogglePureCapsuleMode (open={}, last_paw_orb_click_at={:?}, cmds={:?})",
            panel.open,
            panel.last_paw_orb_click_at,
            c2_rel.commands
        );

        // 2. 展开态：非百宝袋区（顶栏空白、底部 Dock/页码条、卡片正文）均不得触发拖动；仅左上角百宝袋球触发拖动
        panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
        panel.panel_t = 1.0;
        let _ = run(&mut panel, None, None, false, false, 0.25);
        let open_rect = panel.top_last_panel_rect.expect("expanded panel rect");

        let non_orb_points = [
            ("top blank header", Pos2::new(open_rect.center().x, open_rect.top() + 8.0), Vec2::new(0.0, 18.0)),
            ("card body", open_rect.center(), Vec2::new(16.0, 14.0)),
            ("bottom dock strip", Pos2::new(open_rect.center().x, open_rect.bottom() - 10.0), Vec2::new(18.0, -4.0)),
            ("bottom dock corner", Pos2::new(open_rect.left() + 36.0, open_rect.bottom() - 8.0), Vec2::new(18.0, -4.0)),
        ];
        let mut t = 0.30;
        for (label, pt, delta) in non_orb_points {
            let press_out = run(&mut panel, Some(pt), Some((egui::PointerButton::Primary, true)), true, false, t);
            t += 0.03;
            assert!(
                press_out.paw_pressed_center_win.is_none(),
                "pressing {label} on expanded panel must NOT initiate drag"
            );
            let drag_pt = pt + delta;
            let drag_out = run(&mut panel, Some(drag_pt), None, true, false, t);
            t += 0.03;
            assert!(
                drag_out.paw_pressed_center_win.is_none(),
                "dragging {label} on expanded panel must NOT initiate drag"
            );
            let _ = run(&mut panel, Some(drag_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
            t += 0.03;
        }
        assert!(panel.open, "panel must stay open across non-orb drag probes");

        // 3. 展开态按压左上角百宝袋球触发拖动，连续双击触发 TogglePureCapsuleMode
        let open_orb_pt = Pos2::new(open_rect.left() + 24.0, open_rect.top() + 19.0);
        let orb_p1 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, t);
        t += 0.03;
        assert!(orb_p1.paw_pressed_center_win.is_some());
        assert_eq!(orb_p1.paw_pressed_kind, Some(PawPressKind::Primary));
        let orb_r1 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
        t += 0.05;
        assert!(
            !orb_r1.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
            "single click on expanded paw orb must NOT emit TogglePureCapsuleMode"
        );
        let orb_p2 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, true)), true, false, t);
        t += 0.03;
        assert!(orb_p2.paw_pressed_center_win.is_some());
        let orb_r2 = run(&mut panel, Some(open_orb_pt), Some((egui::PointerButton::Primary, false)), false, false, t);
        assert!(
            orb_r2.commands.iter().any(|c| matches!(c, StageCommand::TogglePureCapsuleMode)),
            "double click on expanded paw orb must emit TogglePureCapsuleMode"
        );

        // 4. 外层手势引擎路径 consume_paw_orb_double_click + collapse_for_pure_mode 防悬停秒重开
        let mut state = PawPanelState::default();
        state.open = true;
        state.opened_by_hover = true;
        state.note_paw_orb_press(true);
        assert!(!state.consume_paw_orb_double_click(), "first click records timestamp");
        state.note_paw_orb_press(false);
        state.note_paw_orb_press(true);
        assert!(
            !state.consume_paw_orb_double_click(),
            "non-orb press between clicks must reset double-click chain"
        );
        state.note_paw_orb_press(true);
        assert!(
            state.consume_paw_orb_double_click(),
            "second paw-orb click within 500ms must trigger double click"
        );
        state.collapse_for_pure_mode();
        assert!(!state.open);
        assert!(!state.opened_by_hover);
        assert!(
            state.hover_rearm_needed,
            "collapse_for_pure_mode must arm hover_rearm_needed so stationary cursor does not immediately reopen"
        );
    }

    #[test]
    fn collapsed_capsule_icons_share_water_radius_and_show_red_dots_on_reminders_and_alerts() {
        use crate::assist::ai_quota::{
            AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
            AiQuotaWindow,
        };
        use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
        use crate::config::{
            PawAnchorMode, PawVisibility, PersistedReminder, PersistedReminderKind,
            PersistedReminderState,
        };
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        // 1. QQ/微信/企微/飞书/钉钉/腾讯会议在收起态与喝水图标保持一致尺寸
        for icon in [
            PawBagIcon::Qq,
            PawBagIcon::WeChat,
            PawBagIcon::WeCom,
            PawBagIcon::Feishu,
            PawBagIcon::DingTalk,
            PawBagIcon::TencentMeeting,
        ] {
            assert_eq!(
                compact_notice_radius(icon, 10.0, 1.0),
                compact_notice_radius(PawBagIcon::Water, 10.0, 1.0),
                "{icon:?} compact radius must match Water"
            );
        }

        // 2. 喝水提醒 + 低电量无线设备 + 低额度 AI 额度均展示右上角红点
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            capsule_show_clock: true,
            capsule_show_wireless: true,
            capsule_show_ai_quota: true,
            ..Settings::default()
        };
        settings.ai_quota.enabled = true;
        settings.ai_quota.low_quota_threshold_pct = 20;
        settings.ai_quota.selected_account_id = "acc-low".into();
        settings.ai_quota.accounts = vec![AiAccount {
            id: "acc-low".into(),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            ..AiAccount::default()
        }];

        let mut ai_state = AiQuotaStateSnapshot::default();
        ai_state.statuses.insert(
            "acc-low".into(),
            AiAccountStatus::Live(AiAccountSnapshot {
                plan: "Pro".into(),
                updated_at_ts: now.timestamp(),
                windows: vec![AiQuotaWindow {
                    label: "5h".into(),
                    window_secs: Some(18000),
                    remaining_pct: 12.0,
                    reset_at_ts: None,
                    count_detail: None,
                }],
                wallet: None,
                local_tokens: None,
            }),
        );

        let bt_devices = vec![BtDevice {
            id: "dev-low".into(),
            name: "低电耳机".into(),
            battery: Some(15),
            kind: BtDeviceKind::Headphones,
            charging: Some(false),
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
        }];
        super::set_active_bt_devices(&ctx, &bt_devices);

        let mut daily = DailyState::default();
        daily.reminders.push(PersistedReminder {
            id: "water-dot".into(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: "喝口温水".into(),
            created_unix: now.timestamp(),
            expires_unix: now.timestamp() + 3600,
            snooze_until_unix: None,
            care_task_id: None,
        });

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
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.ai_quota_snapshot = Some(ai_state);

        let mut full = egui::FullOutput::default();
        for i in 0..3 {
            full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(i as f64 * 0.05),
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.05,
                            life_time: i as f32 * 0.05,
                        },
                    );
                },
            );
        }
        let red_dots = full
            .shapes
            .iter()
            .filter(|cs| {
                matches!(
                    &cs.shape,
                    egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
                )
            })
            .count();
        assert_eq!(
            red_dots, 3,
            "Water reminder + low-battery Wireless + low-quota AI Quota should render 3 red dots"
        );
    }

    #[test]
    fn inline_quick_notice_morphs_single_top_capsule_without_detached_popover() {
        use crate::assist::mail_otp::OtpDelivery;
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::config::{
            PawAnchorMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
        };
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let now_unix = now.timestamp();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;
        settings.paw_capsule_hover_expand = true;
        settings.paw_treasure_bag_events = true;
        settings.mail_otp.enabled = true;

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
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});

        let water_reminder = PersistedReminder {
            id: "water-due".into(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: "喝口温水润润喉".into(),
            created_unix: now_unix,
            expires_unix: now_unix + 3600,
            snooze_until_unix: None,
            care_task_id: None,
        };
        let mut daily = DailyState::default();
        daily.reminders.push(water_reminder.clone());

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let run = |panel: &mut PawPanelState,
                   daily: &mut DailyState,
                   otps: &[OtpDelivery],
                   unreads: &[UnreadItem],
                   cursor: Option<Pos2>,
                   pressed: Option<bool>,
                   esc: bool,
                   t: f64|
         -> (egui::FullOutput, PawFrameOutput) {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(down) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: down,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            } else {
                events.push(egui::Event::PointerGone);
            }
            if esc {
                events.push(egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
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
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: otps,
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads,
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
        };

        // 1. 初始收起态 + 单个喝水提醒打开 notice_popover_open：原地变形为单一顶部胶囊，零第二浮卡
        panel.notice_popover_open = true;
        let mut inline_full = egui::FullOutput::default();
        let mut inline_out = PawFrameOutput::default();
        for i in 0..3 {
            let (full, out) = run(&mut panel, &mut daily, &[], &[], None, None, false, i as f64 * 0.05);
            inline_full = full;
            inline_out = out;
        }
        assert!(panel.notice_popover_open);
        assert!(
            panel.top_last_popover_rect.is_none(),
            "single quick notice on top capsule must NOT render a detached second popover below"
        );
        assert_eq!(
            inline_out.interactive_rects.len(),
            1,
            "inline quick notice must have exactly one unified capsule rect: {:?}",
            inline_out.interactive_rects
        );
        let capsule_rect = inline_out.interactive_rects[0];
        assert!(
            capsule_rect.height() <= 42.0,
            "unified inline quick notice capsule height must stay <= 42pt, got {}",
            capsule_rect.height()
        );

        let mut texts = Vec::new();
        for cs in &inline_full.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let title_r = texts
            .iter()
            .find(|(t, _)| t == "喝水时间到了")
            .map(|(_, r)| *r)
            .expect("inline capsule must show 喝水时间到了");
        let snooze_r = texts
            .iter()
            .find(|(t, _)| t == "稍后")
            .map(|(_, r)| *r)
            .expect("inline capsule must show 稍后");
        let drink_r = texts
            .iter()
            .find(|(t, _)| t == "喝一杯")
            .map(|(_, r)| *r)
            .expect("inline capsule must show 喝一杯");
        for (label, rect) in [
            ("喝水时间到了", title_r),
            ("稍后", snooze_r),
            ("喝一杯", drink_r),
        ] {
            assert!(
                capsule_rect.expand(1.5).contains_rect(rect),
                "{label} ({rect:?}) must render inside the single capsule rect ({capsule_rect:?})"
            );
        }
        assert!(
            title_r.right() < snooze_r.left() && snooze_r.right() < drink_r.left(),
            "inline quick notice layout must order [title] [稍后] [喝一杯] without overlap: title={title_r:?}, snooze={snooze_r:?}, drink={drink_r:?}"
        );

        // 2. 悬停在内联轻提醒胶囊上超过 0.3s 绝不得误触自动展开大面板
        for i in 0..8 {
            let _ = run(
                &mut panel,
                &mut daily,
                &[],
                &[],
                Some(drink_r.center()),
                None,
                false,
                0.20 + i as f64 * 0.05,
            );
        }
        assert!(
            !panel.open && panel.notice_popover_open,
            "hovering inline quick notice must NOT auto-expand the workbench drawer"
        );

        // 3. 点击「喝一杯」直接派发 StageCommand::DrinkWater 并平滑收起回正常胶囊
        let mut cmds = Vec::new();
        for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
            let (_, out) = run(
                &mut panel,
                &mut daily,
                &[],
                &[],
                Some(drink_r.center()),
                p,
                false,
                0.70 + idx as f64 * 0.05,
            );
            assert!(
                out.paw_pressed_center_win.is_none(),
                "clicking inline action button must not trigger paw drag/toggle"
            );
            cmds.extend(out.commands);
        }
        assert!(
            cmds.iter().any(|c| matches!(c, StageCommand::DrinkWater)),
            "clicking 喝一杯 in inline capsule must emit StageCommand::DrinkWater: {cmds:?}"
        );
        assert!(
            !panel.notice_popover_open && !panel.open,
            "clicking 喝一杯 should collapse inline notice without opening workbench"
        );

        // 4. 再次打开并点击「稍后」派发 SnoozeReminder
        panel.toggle_notice_popover(Some("rem-water-due"));
        let (snooze_full, _) = run(&mut panel, &mut daily, &[], &[], None, None, false, 0.90);
        let mut snooze_texts = Vec::new();
        for cs in &snooze_full.shapes {
            collect_texts(&cs.shape, &mut snooze_texts);
        }
        let snooze_pt = snooze_texts
            .iter()
            .find(|(t, _)| t == "稍后")
            .expect("稍后 button visible")
            .1
            .center();
        let mut snooze_cmds = Vec::new();
        for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
            let (_, out) = run(
                &mut panel,
                &mut daily,
                &[],
                &[],
                Some(snooze_pt),
                p,
                false,
                1.0 + idx as f64 * 0.05,
            );
            snooze_cmds.extend(out.commands);
        }
        assert!(
            snooze_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::SnoozeReminder { id, .. } if id == "water-due")),
            "clicking 稍后 must emit SnoozeReminder: {snooze_cmds:?}"
        );
        assert!(!panel.notice_popover_open);

        // 5. 按 Esc 与点击外部空白均能优雅收起内联轻提醒
        panel.toggle_notice_popover(Some("rem-water-due"));
        let _ = run(&mut panel, &mut daily, &[], &[], None, None, false, 1.20);
        assert!(panel.notice_popover_open);
        let _ = run(&mut panel, &mut daily, &[], &[], None, None, true, 1.25);
        assert!(!panel.notice_popover_open, "Esc must dismiss inline quick notice");

        panel.toggle_notice_popover(Some("rem-water-due"));
        let _ = run(&mut panel, &mut daily, &[], &[], None, None, false, 1.30);
        let outside = Pos2::new(4.0, screen.bottom() - 4.0);
        let _ = run(&mut panel, &mut daily, &[], &[], Some(outside), Some(true), false, 1.35);
        let _ = run(&mut panel, &mut daily, &[], &[], Some(outside), Some(false), false, 1.40);
        assert!(!panel.notice_popover_open, "clicking outside must dismiss inline quick notice");

        // 6. 单条邮箱验证码同样原地变形在胶囊内，点击「复制」派发 CopyOtp
        daily.reminders.clear();
        let otp = [OtpDelivery {
            code: "123456".into(),
            sender: "Test".into(),
            subject: "Login".into(),
            received_hhmm: "12:00".into(),
            arrived_at: Instant::now(),
            copied: false,
        }];
        panel.notice_popover_open = true;
        panel.notice_popover_item = None;
        let (otp_full, otp_out) = run(&mut panel, &mut daily, &otp, &[], None, None, false, 1.50);
        assert!(panel.top_last_popover_rect.is_none());
        assert_eq!(otp_out.interactive_rects.len(), 1);
        let otp_cap = otp_out.interactive_rects[0];
        assert!(otp_cap.height() <= 42.0);
        let mut otp_texts = Vec::new();
        for cs in &otp_full.shapes {
            collect_texts(&cs.shape, &mut otp_texts);
        }
        assert!(
            otp_texts.iter().any(|(t, r)| t == "邮箱验证码 123456" && otp_cap.expand(1.5).contains_rect(*r)),
            "single OTP inline capsule must display 邮箱验证码 123456 inside capsule: {otp_texts:?}"
        );
        let copy_pt = otp_texts
            .iter()
            .find(|(t, r)| t == "复制" && otp_cap.expand(1.5).contains_rect(*r))
            .expect("single OTP inline capsule must display 复制 inside capsule")
            .1
            .center();
        let mut otp_cmds = Vec::new();
        for (idx, p) in [Some(true), Some(false)].into_iter().enumerate() {
            let (_, out) = run(
                &mut panel,
                &mut daily,
                &otp,
                &[],
                Some(copy_pt),
                p,
                false,
                1.60 + idx as f64 * 0.05,
            );
            otp_cmds.extend(out.commands);
        }
        assert!(
            otp_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::CopyOtp(code) if code == "123456")),
            "clicking 复制 must emit StageCommand::CopyOtp: {otp_cmds:?}"
        );

        // 7. 多条提醒并存时：旧版「待处理提醒 (N)」下拉浮卡彻底关闭；
        //    点击单条轻提醒仍原地变形在胶囊内，未指定单条不再弹出第二浮卡
        daily.reminders.push(water_reminder);
        let unreads = [UnreadItem::unidentified(MessengerClient::WeChat)];
        panel.toggle_notice_popover(None);
        let (list_full, list_out) =
            run(&mut panel, &mut daily, &[], &unreads, None, None, false, 1.80);
        assert!(
            panel.top_last_popover_rect.is_none() && !panel.notice_popover_open,
            "multi-item legacy 待处理提醒 dropdown popover must stay disabled"
        );
        assert_eq!(list_out.interactive_rects.len(), 1);
        let mut list_texts = Vec::new();
        for cs in &list_full.shapes {
            collect_texts(&cs.shape, &mut list_texts);
        }
        assert!(
            list_texts.iter().all(|(t, _)| !t.contains("待处理提醒")),
            "must never render legacy 待处理提醒 header: {list_texts:?}"
        );

        // 多条提醒并存下，选中单条喝水提醒仍在胶囊本体内原地变形，零下拉浮卡
        panel.toggle_notice_popover(Some("rem-water-due"));
        let (multi_inline_full, multi_inline_out) =
            run(&mut panel, &mut daily, &[], &unreads, None, None, false, 1.90);
        assert!(
            panel.top_last_popover_rect.is_none() && multi_inline_out.interactive_rects.len() == 1,
            "selecting water notice with multiple pending items must morph inline inside capsule"
        );
        let mut multi_inline_texts = Vec::new();
        for cs in &multi_inline_full.shapes {
            collect_texts(&cs.shape, &mut multi_inline_texts);
        }
        assert!(
            multi_inline_texts.iter().any(|(t, _)| t == "喝一杯"),
            "inline quick notice must show action button inside capsule: {multi_inline_texts:?}"
        );
        assert!(
            multi_inline_texts.iter().all(|(t, _)| !t.contains("待处理提醒")),
            "inline quick notice must never render 待处理提醒: {multi_inline_texts:?}"
        );
    }

    #[test]
    fn privacy_dots_expand_capsule_width_and_render_orange_and_green_dots() {
        use crate::config::{PawAnchorMode, PawVisibility, Settings};
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
        use crate::shell::system_status::PrivacyUsage;

        fn collect_circle_fills(shape: &egui::Shape, out: &mut Vec<Color32>) {
            match shape {
                egui::Shape::Circle(c) => out.push(c.fill),
                egui::Shape::Vec(list) => {
                    for child in list {
                        collect_circle_fills(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;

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
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let run = |panel: &mut PawPanelState, daily: &mut DailyState, t: f64| {
            let mut paw_out = PawFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.05,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, paw_out)
        };

        super::set_active_privacy_usage(&ctx, PrivacyUsage::default());
        let (_, base_out) = run(&mut panel, &mut daily, 0.1);
        let base_w = base_out.interactive_rects[0].width();

        super::set_active_privacy_usage(
            &ctx,
            PrivacyUsage {
                mic_apps: vec!["腾讯会议".into()],
                cam_apps: vec!["腾讯会议".into()],
            },
        );
        let (priv_full, priv_out) = run(&mut panel, &mut daily, 0.2);
        let priv_w = priv_out.interactive_rects[0].width();
        assert!(
            priv_w > base_w + 15.0,
            "active mic+cam privacy dots must expand capsule width: base={base_w}, with_dots={priv_w}"
        );

        let mut fills = Vec::new();
        for cs in &priv_full.shapes {
            collect_circle_fills(&cs.shape, &mut fills);
        }
        let has_orange = fills.iter().any(|c| c.r() == 255 && c.g() == 149 && c.b() == 0 && c.a() > 200);
        let has_green = fills.iter().any(|c| c.r() == 48 && c.g() == 209 && c.b() == 88 && c.a() > 200);
        assert!(has_orange, "collapsed capsule must render persistent orange mic dot");
        assert!(has_green, "collapsed capsule must render persistent green cam dot");
    }

    #[test]
    fn taskbar_docked_capsule_anchors_at_bottom_and_expands_panel_upward() {
        use crate::config::{PawAnchorMode, PawVisibility, Settings};
        use crate::shell::native_stage::{
            resolve_taskbar_docked_placement, MonitorWorkArea, TaskbarEdge, TaskbarGeometry,
        };

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::Taskbar;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;

        let monitor = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        };
        let geom = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1260, 1612),
            alt_free_band_x: Some((120, 520)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let placement = resolve_taskbar_docked_placement(
            Some(&geom),
            &[monitor],
            Some(0),
            0.5,
            260.0,
            34.0,
            true,
            408.0,
            336.0,
            None,
        );
        assert!(placement.panel_opens_upward);

        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let mut run = |panel: &mut PawPanelState, t: f64| {
            let mut paw_out = PawFrameOutput::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.05,
                            life_time: t as f32,
                        },
                    );
                },
            );
            paw_out
        };

        let collapsed = run(&mut panel, 0.1);
        let cap_r = collapsed.interactive_rects[0];
        assert!(
            cap_r.center().y > screen.height() - 56.0,
            "taskbar capsule must sit near bottom of canvas: cap={cap_r:?}, h={}",
            screen.height()
        );

        panel.open = true;
        let expanded = run(&mut panel, 0.2);
        let panel_r = expanded
            .interactive_rects
            .iter()
            .max_by(|a, b| a.height().total_cmp(&b.height()))
            .copied()
            .expect("expanded panel rect");
        assert!(
            panel_r.bottom() <= cap_r.top() + 4.0 && panel_r.top() >= 0.0,
            "taskbar expanded panel must open UPWARD above capsule: panel={panel_r:?}, cap={cap_r:?}"
        );
    }

    #[test]
    fn collapsed_capsule_widget_hover_opens_matching_tab_and_preserves_notice_guards() {
        use crate::assist::ai_quota::{AiAccount, AiProvider};
        use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::assist::stock_watch::{
            DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
            StockStateSnapshot, TradingSession,
        };
        use crate::care::CityWeather;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};
        use std::sync::Arc;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let stock_id = SecurityId::new(Market::Sh, "600519");

        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_default_tab: PawTab::Todo,
            paw_reduce_motion: true,
            paw_capsule_hover_expand: true,
            paw_treasure_bag_events: true,
            capsule_show_clock: false,
            capsule_show_weather: true,
            capsule_show_ai_quota: true,
            capsule_show_wireless: true,
            capsule_show_stock: true,
            weather_enabled: true,
            ..Settings::default()
        };
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.ai_quota.enabled = true;
        settings.ai_quota.selected_account_id = "acc-codex".into();
        settings.ai_quota.accounts = vec![AiAccount {
            id: "acc-codex".into(),
            provider: AiProvider::Codex,
            alias: "Codex".into(),
            ..AiAccount::default()
        }];
        settings.stock_watch.enabled = true;
        settings.stock_watch.add_security(stock_id.clone());
        settings.stock_watch.set_pinned(Some(stock_id.clone()));

        let mut stock_snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Morning,
            ..Default::default()
        };
        stock_snap.quotes.insert(
            stock_id.clone(),
            QuoteSnapshot {
                id: stock_id.clone(),
                name: "贵州茅台".to_string(),
                kind: SecurityKind::Stock,
                price: Some(1528.60),
                pre_close: Some(1509.73),
                open: Some(1512.00),
                high: Some(1532.00),
                low: Some(1510.00),
                pct_change: Some(1.25),
                volume_lots: Some(12345.0),
                amount_yuan: Some(1.88e9),
                market_time: Some("2026-11-27 10:30:00".to_string()),
                fetched_at_unix: 1_795_746_600,
                source: "tencent".to_string(),
                delayed: false,
                session: TradingSession::Morning,
                freshness: DataFreshness::Live,
                status: QuoteStatus::Normal,
                error: None,
            },
        );

        let weather = WeatherPairSnapshot {
            office: Some(CityWeather {
                city: "上海".into(),
                temp_c: 22.0,
                wmo_code: 0,
                is_day: Some(true),
                ..CityWeather::default()
            }),
            ..WeatherPairSnapshot::default()
        };
        let bt_devices = vec![BtDevice {
            id: "dev-mouse".into(),
            name: "办公鼠标".into(),
            battery: Some(68),
            kind: BtDeviceKind::Mouse,
            charging: Some(false),
            connected: true,
            source: BatterySource::default(),
            is_receiver_24g: false,
            updated_unix: 0,
        }];
        super::set_active_bt_devices(&ctx, &bt_devices);
        let pomo = Pomodoro::Focusing {
            total_secs: 1500,
            remaining: 1120.0,
        };
        let wechat = [UnreadItem::unidentified(MessengerClient::WeChat)];
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut placement = resolve_top_paw_canvas(
            0.5,
            Some(0),
            &[MonitorWorkArea {
                index: 0,
                work_area: (0, 0, 1920, 1040),
                scale_factor_x100: 100,
                primary: true,
            }],
        );
        placement.win_w_pt = 640.0;
        placement.paw_center_x_in_win = 320.0;
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_stock_snapshot(Arc::new(stock_snap));

        let run_step = |panel: &mut PawPanelState,
                        settings: &Settings,
                        daily: &mut DailyState,
                        unreads: &[UnreadItem],
                        cursor: Option<Pos2>,
                        pressed: Option<bool>,
                        t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(down) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: down,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            } else {
                events.push(egui::Event::PointerGone);
            }
            let mut paw_out = PawFrameOutput::default();
            let _ = ctx.run(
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
                            pomo,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads,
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
            paw_out
        };

        // 稳定收起态胶囊并解析各组件的真实命中矩形
        for i in 0..3 {
            let _ = run_step(&mut panel, &settings, &mut daily, &wechat, None, None, i as f64 * 0.05);
        }
        let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
        let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
        let skin = DesktopSkinPalette::mist_mica();
        let bag = resolve_paw_bag_summary_with_reminders(
            &settings,
            &daily.reminders,
            now,
            0.0,
            &[],
            None,
            &wechat,
            None,
            false,
            true,
        );
        let extras = CapsuleExtras {
            weather: &weather,
            bt_devices: &bt_devices,
            sys_bat: None,
            ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
            ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
            ai_selected_windows: Some(&panel.ai_selected_window_by_account),
            ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
            ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
            stock_snapshot: panel.stock_snapshot.as_deref(),
            plugin_capsules: &[],
        };
        let mut zones = TopCapsuleZones::default();
        let _ = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            zones = paint_top_island_capsule(
                &painter,
                cap_rect,
                &style,
                &skin,
                0.0,
                1.0,
                false,
                1.0,
                0.0,
                now,
                &settings,
                pomo,
                None,
                None,
                None,
                &bag,
                &extras,
                None,
                None,
                0.0,
                None,
                0.0,
                false,
                1.0,
            );
        });

        let widget_pt = |tab: PawTab| {
            zones
                .widget_hits
                .iter()
                .find(|(_, t, _)| *t == tab)
                .map(|(r, _, _)| r.center())
                .unwrap_or_else(|| panic!("missing capsule widget hit for {tab:?}"))
        };
        let weather_pt = widget_pt(PawTab::Weather);
        let ai_pt = widget_pt(PawTab::AiQuota);
        let stock_pt = widget_pt(PawTab::Stock);
        let wireless_pt = zones
            .widget_hits
            .iter()
            .find(|(_, t, id)| *t == PawTab::Wireless && id.as_deref() == Some("dev-mouse"))
            .map(|(r, _, _)| r.center())
            .expect("missing capsule wireless device hit");
        let focus_pt = zones.slot_pill.map(|(r, _)| r.center()).expect("missing focus pill hit");
        let notice_pt = zones
            .notice_slots
            .first()
            .copied()
            .or(zones.event_icon)
            .expect("missing WeChat notice hit")
            .center();

        let mut clock_t = 0.30;
        let hover_at = |panel: &mut PawPanelState,
                        settings: &Settings,
                        daily: &mut DailyState,
                        clock_t: &mut f64,
                        pos: Pos2| {
            let mut cmds = Vec::new();
            for _ in 0..5 {
                let out = run_step(panel, settings, daily, &wechat, Some(pos), None, *clock_t);
                cmds.extend(out.commands);
                *clock_t += 0.05;
            }
            cmds
        };
        let reset_collapsed = |panel: &mut PawPanelState,
                               settings: &Settings,
                               daily: &mut DailyState,
                               clock_t: &mut f64| {
            panel.close();
            // 移出胶囊以重置 hover_rearm_needed
            let _ = run_step(panel, settings, daily, &wechat, None, None, *clock_t);
            *clock_t += 0.05;
        };

        // 1. 悬停天气 -> 直达天气页且标记为悬停展开
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, weather_pt);
        assert!(panel.open && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::Weather);
        reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

        // 2. 悬停 AI 额度 -> 直达 AI 额度页
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, ai_pt);
        assert!(panel.open && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::AiQuota);
        reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

        // 3. 悬停置顶个股 -> 直达股市个股详情并派发 K 线拉取命令
        let stock_cmds = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, stock_pt);
        assert!(panel.open && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::Stock);
        assert_eq!(
            panel.stock_state.subview,
            stock_tab::StockSubview::Detail(stock_id.clone())
        );
        assert!(
            stock_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::RequestStockKline(id) if id == &stock_id)),
            "hovering pinned stock must emit StageCommand::RequestStockKline: {stock_cmds:?}"
        );
        reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

        // 4. 悬停无线设备 -> 直达无线设备页并聚焦对应设备
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, wireless_pt);
        assert!(panel.open && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::Wireless);
        assert_eq!(panel.wireless_focus_id.as_deref(), Some("dev-mouse"));
        reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

        // 5. 悬停番茄钟专注胶囊 -> 直达专注页
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, focus_pt);
        assert!(panel.open && panel.opened_by_hover);
        assert_eq!(panel.active_tab, PawTab::Focus);
        reset_collapsed(&mut panel, &settings, &mut daily, &mut clock_t);

        // 6. 悬停未读微信图标及屏幕顶边桥接区上方均不得悬停抢展
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, notice_pt);
        assert!(
            !panel.open,
            "hovering unread WeChat notice icon must NOT hover-expand panel"
        );
        let bridge_above_notice = Pos2::new(notice_pt.x, 0.5);
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, bridge_above_notice);
        assert!(
            !panel.open,
            "hovering screen edge bridge directly above unread WeChat icon must NOT hover-expand"
        );

        // 7. 关闭悬停自动展开时：悬停天气不展开，单击天气仍可直达天气页
        settings.paw_capsule_hover_expand = false;
        let _ = hover_at(&mut panel, &settings, &mut daily, &mut clock_t, weather_pt);
        assert!(
            !panel.open,
            "with paw_capsule_hover_expand=false, hovering Weather must NOT expand"
        );
        for down in [Some(true), Some(false)] {
            let _ = run_step(
                &mut panel,
                &settings,
                &mut daily,
                &wechat,
                Some(weather_pt),
                down,
                clock_t,
            );
            clock_t += 0.05;
        }
        assert!(
            panel.open && !panel.opened_by_hover && panel.active_tab == PawTab::Weather,
            "clicking Weather with hover-expand disabled must still open Weather tab"
        );
    }

    #[test]
    fn taskbar_upward_tab_switch_anchors_bottom_on_frame_one_without_teleport() {
        use crate::shell::native_stage::{
            resolve_taskbar_docked_placement, MonitorWorkArea, TaskbarEdge, TaskbarGeometry,
        };

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::Taskbar,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            ..Settings::default()
        };
        settings.paw_enabled_tabs = PawTab::ALL.to_vec();
        settings.stock_watch.enabled = true;

        let monitor = MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1032),
            scale_factor_x100: 100,
            primary: true,
        };
        let geom = TaskbarGeometry {
            taskbar_rect: (0, 1032, 1920, 1080),
            edge: TaskbarEdge::Bottom,
            free_band_x: (1260, 1612),
            alt_free_band_x: Some((120, 520)),
            scale_factor_x100: 100,
            auto_hide: false,
        };
        let placement = resolve_taskbar_docked_placement(
            Some(&geom),
            &[monitor],
            Some(0),
            0.5,
            260.0,
            34.0,
            true,
            436.0,
            360.0,
            None,
        );
        assert!(placement.panel_opens_upward);

        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.taskbar_capsule_max_w_pt = Some(220.0);

        let mut step = |panel: &mut PawPanelState, cursor: Option<Pos2>, t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
            }
            let mut paw_out = PawFrameOutput::default();
            let _ = ctx.run(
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
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 0.025,
                            life_time: t as f32,
                        },
                    );
                },
            );
            paw_out
        };

        // 先验证 taskbar_capsule_max_w_pt 主动截断超出任务栏空闲带的收起态胶囊宽度，再测量收起态胶囊顶边
        panel.taskbar_capsule_max_w_pt = Some(86.0);
        let _ = step(&mut panel, None, 0.0);
        let clamped_cap = panel.top_last_paw_rect.expect("clamped taskbar collapsed capsule");
        assert!(
            clamped_cap.width() <= 80.5,
            "taskbar capsule must actively clamp to taskbar_capsule_max_w_pt - 6: {clamped_cap:?}"
        );
        panel.taskbar_capsule_max_w_pt = Some(220.0);
        let _ = step(&mut panel, None, 0.025);
        let cap_rect = panel.top_last_paw_rect.expect("taskbar collapsed capsule");
        assert!(
            cap_rect.width() <= 220.0,
            "taskbar capsule must respect taskbar_capsule_max_w_pt: {cap_rect:?}"
        );
        let expected_bottom = cap_rect.top() - 6.0;

        // 展开高页签（股市）并核对首帧及稳定态底边严格贴合锚点
        panel.open_with_tab(Some(PawTab::Stock), PawTab::Stock);
        panel.opened_by_hover = true;
        let _ = step(&mut panel, Some(cap_rect.center()), 0.05);
        let stock_f1 = panel.top_last_panel_rect.expect("stock frame 1 rect");
        assert!(
            (stock_f1.bottom() - expected_bottom).abs() <= 0.5,
            "Stock frame 1 bottom must anchor cleanly without teleport: got={}, expected={expected_bottom}",
            stock_f1.bottom()
        );
        for i in 1..6 {
            let _ = step(&mut panel, Some(stock_f1.center()), 0.05 + i as f64 * 0.025);
        }
        let tall_rect = panel.top_last_panel_rect.expect("settled stock rect");
        assert!(tall_rect.height() > 220.0, "tall stock rect={tall_rect:?}");
        assert!((tall_rect.bottom() - expected_bottom).abs() <= 0.5);

        // 鼠标停在高页签原顶边附近，直接切到矮页签（音乐）
        let former_top_cursor = Pos2::new(tall_rect.center().x, tall_rect.top() + 10.0);
        let _ = step(&mut panel, Some(former_top_cursor), 0.25);
        let mut dummy_out = PawFrameOutput::default();
        panel.select_workbench_tab(PawTab::Music, &mut dummy_out);

        // 切到矮页签后的第一帧：底边必须零跳动贴合锚点
        let _ = step(&mut panel, Some(former_top_cursor), 0.275);
        let music_f1 = panel.top_last_panel_rect.expect("music frame 1 rect");
        assert!(
            (music_f1.bottom() - expected_bottom).abs() <= 0.5,
            "Music frame 1 after tall->short switch must NOT teleport vertically: got={}, expected={expected_bottom}, rect={music_f1:?}",
            music_f1.bottom()
        );
        assert!(
            music_f1.top() > tall_rect.top() + 40.0,
            "Music top edge must sit clearly lower than tall Stock top: music={music_f1:?}, stock={tall_rect:?}"
        );

        // 鼠标继续停留在高页签原顶边处 0.55s：向上高水位保护必须防止误收起
        for i in 0..22 {
            let _ = step(&mut panel, Some(former_top_cursor), 0.30 + i as f64 * 0.025);
            assert!(
                panel.open,
                "upward shrink guard must keep hover-opened taskbar panel open while cursor rests near former top edge (frame {i})"
            );
            let cur = panel.top_last_panel_rect.expect("music held rect");
            assert!((cur.bottom() - expected_bottom).abs() <= 0.5);
        }

        // 再由矮页签（音乐）直接切回高页签（股市）：首帧底边依然零跳动且命中每页缓存高度
        panel.select_workbench_tab(PawTab::Stock, &mut dummy_out);
        let _ = step(&mut panel, Some(former_top_cursor), 0.90);
        let stock_back_f1 = panel.top_last_panel_rect.expect("stock back frame 1 rect");
        assert!(
            (stock_back_f1.bottom() - expected_bottom).abs() <= 0.5,
            "Stock frame 1 after short->tall switch must NOT teleport vertically: got={}, expected={expected_bottom}, rect={stock_back_f1:?}",
            stock_back_f1.bottom()
        );
        assert!(
            (stock_back_f1.height() - tall_rect.height()).abs() <= 1.0,
            "returning to cached Stock tab must restore height on frame 1 without frame N+2 jump: back={}, prev={}",
            stock_back_f1.height(),
            tall_rect.height()
        );

        // 再次切矮并将鼠标主动移出原高水位顶边上方，确认保护解除后可正常自动收起
        panel.select_workbench_tab(PawTab::Music, &mut dummy_out);
        let _ = step(&mut panel, Some(former_top_cursor), 0.95);
        let outside_above = Pos2::new(tall_rect.center().x, (tall_rect.top() - 40.0).max(0.0));
        for i in 0..20 {
            let _ = step(&mut panel, Some(outside_above), 1.00 + i as f64 * 0.025);
        }
        assert!(
            !panel.open,
            "moving cursor outside upward shrink guard must auto-close hover-opened panel"
        );
    }

    #[test]
    fn messenger_arrival_shows_compact_single_line_live_banner_and_opens_on_click() {
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::care::notify_queue::NotifyCategory;
        use crate::config::{
            PawAnchorMode, PersistedReminder, PersistedReminderKind, PersistedReminderState,
        };
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        fn count_red_dots(output: &egui::FullOutput) -> usize {
            fn visit(shape: &egui::Shape, count: &mut usize) {
                match shape {
                    egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48) => {
                        *count += 1;
                    }
                    egui::Shape::Vec(children) => {
                        for child in children {
                            visit(child, count);
                        }
                    }
                    _ => {}
                }
            }
            let mut count = 0;
            for cs in &output.shapes {
                visit(&cs.shape, &mut count);
            }
            count
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let now_unix = now.timestamp();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;
        settings.paw_capsule_hover_expand = true;
        settings.paw_treasure_bag_events = true;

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
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let run = |panel: &mut PawPanelState,
                   daily: &mut DailyState,
                   unreads: &[UnreadItem],
                   cursor: Option<Pos2>,
                   pressed: Option<bool>,
                   dt: f32,
                   t: f64|
         -> (egui::FullOutput, PawFrameOutput) {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(down) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: down,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            } else {
                events.push(egui::Event::PointerGone);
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
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads,
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: cursor,
                            pointer_pressed: pressed == Some(true),
                            pointer_down: pressed == Some(true),
                            dt_anim: dt,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, paw_out)
        };

        // 1. 微信新消息到达：收起态原地变形为紧凑单行横幅（图2风格），宽度自适应且远窄于 348pt，~5.5s 后自然收起并保留未读图标
        let wechat = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 101,
            window: 201,
        };
        let wechat_bubble = SpeechBubble {
            title: "微信有新消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(wechat))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.reminders_managed = true;
        panel.bag_is_presenting = true;
        panel.reminder_dispatch_key = Some("messenger-alert-WeChat-101".into());
        panel.sync_active_bubble(Some(&wechat_bubble), false, Some(NotifyCategory::Messenger));
        let stamp1 = Instant::now();
        panel.update_routed_popover(false, Some(stamp1));

        let mut t = 0.0_f64;
        let mut live_full = egui::FullOutput::default();
        let mut live_out = PawFrameOutput::default();
        for _ in 0..3 {
            let (full, out) = run(&mut panel, &mut daily, &[wechat], None, None, 0.05, t);
            live_full = full;
            live_out = out;
            t += 0.05;
        }
        assert_eq!(
            panel.live_notice_key.as_deref(),
            Some("messenger-alert-WeChat-101")
        );
        assert!(panel.top_last_popover_rect.is_none());
        assert_eq!(live_out.interactive_rects.len(), 1);
        let cap = live_out.interactive_rects[0];
        let drawn_paw = panel.top_last_paw_rect.expect("compact live banner rect");
        assert!(
            cap.width() >= 190.0 && cap.width() <= 260.0,
            "compact WeChat arrival banner must auto-fit cleanly below 260pt (far narrower than 348pt), got {}",
            cap.width()
        );
        assert!(
            drawn_paw.height() <= 39.0 && cap.height() <= 42.0,
            "compact WeChat arrival banner height must match single-line pill: paw={drawn_paw:?}, hit={cap:?}"
        );

        let mut texts = Vec::new();
        for cs in &live_full.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let title_r = texts
            .iter()
            .find(|(s, _)| s == "微信有新消息")
            .map(|(_, r)| *r)
            .expect("WeChat live banner must render 微信有新消息");
        let view_r = texts
            .iter()
            .find(|(s, _)| s == "查看")
            .map(|(_, r)| *r)
            .expect("WeChat live banner must render 查看 button");
        assert!(
            cap.expand(1.5).contains_rect(title_r) && cap.expand(1.5).contains_rect(view_r),
            "banner text and button must stay inside single capsule: cap={cap:?}, title={title_r:?}, btn={view_r:?}"
        );
        assert!(
            title_r.right() < view_r.left(),
            "title and 查看 must not overlap: title={title_r:?}, btn={view_r:?}"
        );

        // 悬停在消息横幅上不得误触自动展开大面板
        for _ in 0..8 {
            let _ = run(
                &mut panel,
                &mut daily,
                &[wechat],
                Some(view_r.center()),
                None,
                0.05,
                t,
            );
            t += 0.05;
        }
        assert!(
            !panel.open,
            "hovering messenger live banner must NOT auto-expand big panel"
        );

        // 移开鼠标并推进超过 5.5s，横幅自动折叠回常态收起胶囊且保留微信未读图标与红点
        let mut expired_full = egui::FullOutput::default();
        let mut expired_out = PawFrameOutput::default();
        for _ in 0..120 {
            let (full, out) = run(&mut panel, &mut daily, &[wechat], None, None, 0.05, t);
            expired_full = full;
            expired_out = out;
            t += 0.05;
        }
        assert!(
            panel.live_notice_key.is_none(),
            "WeChat arrival banner must expire after ~5.5s"
        );
        let mut expired_texts = Vec::new();
        for cs in &expired_full.shapes {
            collect_texts(&cs.shape, &mut expired_texts);
        }
        assert!(
            !expired_texts.iter().any(|(s, _)| s == "查看" || s == "微信有新消息"),
            "expired capsule must fold back without banner labels: {expired_texts:?}"
        );
        assert!(
            expired_out.interactive_rects[0].width() <= 120.0,
            "expired capsule must return to normal collapsed width, got {}",
            expired_out.interactive_rects[0].width()
        );
        assert!(
            count_red_dots(&expired_full) >= 1,
            "expired capsule must keep unread WeChat badge red dot"
        );

        // 2. QQ 新消息到达并点击「查看」：派发 OpenMessenger(QQ) 且立即清除横幅
        let qq = UnreadItem {
            client: MessengerClient::Qq,
            pid: 202,
            window: 302,
        };
        let qq_bubble = SpeechBubble {
            title: "QQ有新消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(qq))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        panel.reminder_dispatch_key = Some("messenger-alert-Qq-202".into());
        panel.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));
        panel.update_routed_popover(false, Some(stamp1 + std::time::Duration::from_secs(7)));

        let mut qq_full = egui::FullOutput::default();
        let mut qq_out = PawFrameOutput::default();
        for _ in 0..3 {
            let (full, out) = run(&mut panel, &mut daily, &[wechat, qq], None, None, 0.05, t);
            qq_full = full;
            qq_out = out;
            t += 0.05;
        }
        assert!(
            qq_out.interactive_rects[0].width() <= 260.0,
            "QQ compact arrival banner must stay compact, got {}",
            qq_out.interactive_rects[0].width()
        );
        let mut qq_texts = Vec::new();
        for cs in &qq_full.shapes {
            collect_texts(&cs.shape, &mut qq_texts);
        }
        assert!(
            qq_texts.iter().any(|(s, _)| s == "QQ有新消息"),
            "QQ banner must render QQ有新消息: {qq_texts:?}"
        );
        let qq_view_pt = qq_texts
            .iter()
            .find(|(s, _)| s == "查看")
            .expect("QQ banner must render 查看 button")
            .1
            .center();

        let mut cmds = Vec::new();
        for down in [Some(true), Some(false)] {
            let (_, out) = run(
                &mut panel,
                &mut daily,
                &[wechat, qq],
                Some(qq_view_pt),
                down,
                0.05,
                t,
            );
            cmds.extend(out.commands);
            t += 0.05;
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                StageCommand::ResolveReminder { key, action }
                    if key == "messenger-alert-Qq-202"
                        && matches!(action.as_ref(), StageCommand::OpenMessenger(Some(u)) if *u == qq)
            )),
            "clicking 查看 on managed QQ live banner must emit ResolveReminder(OpenMessenger(QQ)): {cmds:?}"
        );
        assert!(
            panel.live_notice_key.is_none() && !panel.open,
            "clicking 查看 must clear live banner without expanding panel"
        );

        // 3. 独立/非托管模式下多条提醒并存时，新到达并同步的 QQ 通知同样展示紧凑横幅，点击「查看」直接发出 OpenMessenger
        let mut standalone = PawPanelState::default();
        standalone.top_capsule_morph_t = Some(1.0);
        daily.reminders.push(PersistedReminder {
            id: "water-due".into(),
            kind: PersistedReminderKind::Water,
            state: PersistedReminderState::Pending,
            summary: "喝口温水润润喉".into(),
            created_unix: now_unix,
            expires_unix: now_unix + 3600,
            snooze_until_unix: None,
            care_task_id: None,
        });
        for _ in 0..160 {
            let _ = run(&mut standalone, &mut daily, &[], None, None, 0.05, t);
            t += 0.05;
        }
        assert!(standalone.live_notice_key.is_none());
        standalone.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));

        let mut multi_full = egui::FullOutput::default();
        let mut multi_out = PawFrameOutput::default();
        for _ in 0..3 {
            let (full, out) = run(&mut standalone, &mut daily, &[qq], None, None, 0.05, t);
            multi_full = full;
            multi_out = out;
            t += 0.05;
        }
        assert!(
            standalone.live_notice_key.is_some(),
            "new QQ unread must show live banner even alongside existing Water reminder"
        );
        assert!(multi_out.interactive_rects[0].width() <= 260.0);
        let mut multi_texts = Vec::new();
        for cs in &multi_full.shapes {
            collect_texts(&cs.shape, &mut multi_texts);
        }
        let multi_view_pt = multi_texts
            .iter()
            .find(|(s, _)| s == "查看")
            .expect("standalone QQ live banner must render 查看 button")
            .1
            .center();
        let mut direct_cmds = Vec::new();
        for down in [Some(true), Some(false)] {
            let (_, out) = run(
                &mut standalone,
                &mut daily,
                &[qq],
                Some(multi_view_pt),
                down,
                0.05,
                t,
            );
            direct_cmds.extend(out.commands);
            t += 0.05;
        }
        assert!(
            direct_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::OpenMessenger(Some(u)) if *u == qq)),
            "clicking 查看 in standalone mode must emit OpenMessenger(QQ): {direct_cmds:?}"
        );
        assert!(standalone.live_notice_key.is_none());
    }

    #[test]
    fn messenger_arrival_wakes_top_avoid_slim_banner_and_refolds_after_expiry() {
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::care::notify_queue::NotifyCategory;
        use crate::config::PawAnchorMode;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        fn count_red_dots(output: &egui::FullOutput) -> usize {
            output
                .shapes
                .iter()
                .filter(|cs| {
                    matches!(
                        &cs.shape,
                        egui::Shape::Circle(c) if c.fill == Color32::from_rgb(255, 59, 48)
                    )
                })
                .count()
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = chrono::Local::now();
        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_visibility = PawVisibility::Always;
        // 关闭 reduce_motion 以验证真实弹簧唤醒路径不会在第 1 帧把到达横幅吞掉
        settings.paw_reduce_motion = false;
        settings.paw_top_auto_avoid = true;
        settings.paw_treasure_bag_events = true;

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
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_top_avoid_overlap(true);
        panel.reminders_managed = true;

        let run = |panel: &mut PawPanelState,
                   daily: &mut DailyState,
                   unreads: &[UnreadItem],
                   dt: f32,
                   t: f64|
         -> (egui::FullOutput, PawFrameOutput) {
            let mut paw_out = PawFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads,
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
                            placement,
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: dt,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, paw_out)
        };

        // 1. 最大化遮挡下进入细条避让态
        let mut t = 0.0_f64;
        let mut slim_rect = Rect::NOTHING;
        for _ in 0..30 {
            let (_, out) = run(&mut panel, &mut daily, &[], 0.025, t);
            slim_rect = out.interactive_rects[0];
            t += 0.025;
        }
        assert!(panel.is_top_avoid_slim(), "must start in slim hairline mode");
        assert!(slim_rect.height() <= 12.0, "slim rect={slim_rect:?}");

        // 2. 微信新消息到达：临时唤醒细条展示紧凑单行横幅
        let wechat = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 501,
            window: 601,
        };
        let bubble = SpeechBubble {
            title: "微信有新消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(wechat))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        let stamp1 = Instant::now();
        panel.bag_is_presenting = true;
        panel.reminder_dispatch_key = Some("messenger-alert-WeChat-501".into());
        panel.sync_active_bubble(Some(&bubble), false, Some(NotifyCategory::Messenger));
        panel.update_routed_popover(false, Some(stamp1));

        let mut woken_full = egui::FullOutput::default();
        let mut woken_out = PawFrameOutput::default();
        for _ in 0..32 {
            let (full, out) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
            woken_full = full;
            woken_out = out;
            t += 0.025;
        }
        assert!(
            !panel.is_top_avoid_slim(),
            "incoming WeChat arrival must temporarily wake top capsule out of slim hairline"
        );
        assert_eq!(
            panel.live_notice_key.as_deref(),
            Some("messenger-alert-WeChat-501")
        );
        let woken_cap = woken_out.interactive_rects[0];
        assert!(
            woken_cap.width() <= 260.0 && woken_cap.height() >= 32.0,
            "woken WeChat banner must render at compact pill dimensions: {woken_cap:?}"
        );
        let mut woken_texts = Vec::new();
        for cs in &woken_full.shapes {
            collect_texts(&cs.shape, &mut woken_texts);
        }
        assert!(
            woken_texts.iter().any(|(s, _)| s == "微信有新消息")
                && woken_texts.iter().any(|(s, _)| s == "查看"),
            "woken WeChat banner must show title and 查看: {woken_texts:?}"
        );

        // 3. 5.5s 到期后自动折回细条避让态并保留红点提示
        let mut refold_full = egui::FullOutput::default();
        let mut refold_rect = Rect::NOTHING;
        for _ in 0..260 {
            let (full, out) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
            refold_full = full;
            refold_rect = out.interactive_rects[0];
            t += 0.025;
        }
        assert!(panel.live_notice_key.is_none());
        assert!(
            panel.is_top_avoid_slim() && refold_rect.height() <= 12.0,
            "top capsule must fold back into slim hairline after 5.5s expiry: slim_t={}, rect={refold_rect:?}",
            panel.top_avoid_slim_t
        );
        assert_eq!(
            count_red_dots(&refold_full),
            1,
            "refolded slim hairline must retain red dot for unread WeChat"
        );

        // 4. 同账号再次收到新消息（display_stamp 刷新）时，seen_notice_keys 不得拦截，须再次唤醒横幅
        panel.update_routed_popover(false, Some(stamp1 + std::time::Duration::from_secs(7)));
        let mut second_full = egui::FullOutput::default();
        for _ in 0..32 {
            let (full, _) = run(&mut panel, &mut daily, &[wechat], 0.025, t);
            second_full = full;
            t += 0.025;
        }
        assert!(
            !panel.is_top_avoid_slim()
                && panel.live_notice_key.as_deref() == Some("messenger-alert-WeChat-501"),
            "fresh WeChat dispatch must wake slim hairline again for another 5.5s banner"
        );
        let mut second_texts = Vec::new();
        for cs in &second_full.shapes {
            collect_texts(&cs.shape, &mut second_texts);
        }
        assert!(
            second_texts.iter().any(|(s, _)| s == "微信有新消息")
                && second_texts.iter().any(|(s, _)| s == "查看"),
            "second WeChat dispatch must render compact banner again: {second_texts:?}"
        );
    }

    #[test]
    fn notch_mode_renders_flush_top_expands_visual_ears_collapses_slim_and_switches_cleanly() {
        use crate::config::{DesktopSkinPreset, PawAnchorMode, PawTopShape};
        use crate::shell::native_stage::{resolve_top_paw_canvas_with_shape, MonitorWorkArea};

        fn collect_mesh_x_bounds(shape: &egui::Shape, out: &mut Option<(f32, f32)>) {
            match shape {
                egui::Shape::Mesh(m) => {
                    for v in &m.vertices {
                        assert!(v.pos.x.is_finite() && v.pos.y.is_finite());
                        *out = Some(match *out {
                            Some((lo, hi)) => (lo.min(v.pos.x), hi.max(v.pos.x)),
                            None => (v.pos.x, v.pos.x),
                        });
                    }
                }
                egui::Shape::Vec(children) => {
                    for c in children {
                        collect_mesh_x_bounds(c, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let monitors = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];
        let notch_placement = resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, true);
        let capsule_placement = resolve_top_paw_canvas_with_shape(0.5, Some(0), &monitors, false);
        assert_eq!(notch_placement.win_w_pt, 604.0);
        assert_eq!(notch_placement.win_y_px, 0);
        assert_eq!(capsule_placement.win_w_pt, 564.0);

        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut settings = Settings::default();
        settings.paw_anchor_mode = PawAnchorMode::TopFixed;
        settings.paw_top_shape = PawTopShape::Notch;
        settings.paw_visibility = PawVisibility::Always;
        settings.paw_reduce_motion = true;
        settings.paw_top_auto_avoid = true;

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        let run_once = |panel: &mut PawPanelState,
                        settings: &Settings,
                        daily: &mut DailyState,
                        placement: TopFixedPlacement,
                        t: f64|
         -> (egui::FullOutput, PawFrameOutput, Vec<crate::shell::backdrop::GlassBlurPiece>) {
            let screen = Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(placement.win_w_pt, placement.win_h_pt),
            );
            let mut paw_out = PawFrameOutput::default();
            let mut blur_pieces = Vec::new();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    crate::ui::theme::begin_glass_blur_frame(ctx);
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                    blur_pieces = crate::ui::theme::take_glass_blur_pieces(ctx);
                },
            );
            (full, paw_out, blur_pieces)
        };

        // 1. Collapsed Notch renders flush at y == 0.0 and widens visual_extra_rects for ears.
        let (full_c, out_c, _) = run_once(&mut panel, &settings, &mut daily, notch_placement, 0.1);
        let hit_c = out_c.interactive_rects[0];
        let drawn_c = panel.top_last_paw_rect.expect("collapsed notch rect");
        assert!(
            drawn_c.min.y.abs() < 1e-3 && hit_c.min.y.abs() < 1e-3,
            "collapsed Notch must sit flush at y=0: drawn={drawn_c:?}, hit={hit_c:?}"
        );
        assert_eq!(out_c.visual_extra_rects.len(), 1);
        let ear_c = out_c.visual_extra_rects[0];
        assert!(
            ear_c.min.x <= drawn_c.min.x - crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE
                && ear_c.max.x >= drawn_c.max.x + crate::ui::notch_shape::NOTCH_COLLAPSED_FLARE,
            "visual_extra_rects must widen HRGN bounds for collapsed notch ears: ear={ear_c:?}, drawn={drawn_c:?}"
        );
        let mut mesh_x = None;
        for cs in &full_c.shapes {
            collect_mesh_x_bounds(&cs.shape, &mut mesh_x);
        }
        let (mx0, mx1) = mesh_x.expect("collapsed notch must emit mesh geometry");
        assert!(
            mx0 < drawn_c.min.x - 4.0 && mx1 > drawn_c.max.x + 4.0,
            "collapsed notch ears must extend beyond paw_rect unclipped: mesh=({mx0}, {mx1}), drawn={drawn_c:?}"
        );

        // 2. Slim avoidance mode collapses flare to 0 and keeps y == 0.0 flush with no ear expansion.
        panel.set_top_avoid_overlap(true);
        let (full_slim, out_slim, _) =
            run_once(&mut panel, &settings, &mut daily, notch_placement, 0.2);
        assert!(panel.is_top_avoid_slim());
        let slim_drawn = panel.top_last_paw_rect.expect("slim notch rect");
        assert!(slim_drawn.min.y.abs() < 1e-3, "slim notch must remain flush at y=0");
        assert!(
            out_slim.visual_extra_rects.is_empty(),
            "slim avoidance bar must collapse flare to 0 with zero ear HRGN expansion: {:?}",
            out_slim.visual_extra_rects
        );
        let mut slim_mesh_x = None;
        for cs in &full_slim.shapes {
            collect_mesh_x_bounds(&cs.shape, &mut slim_mesh_x);
        }
        if let Some((sx0, sx1)) = slim_mesh_x {
            assert!(
                sx0 >= slim_drawn.min.x - 2.0 && sx1 <= slim_drawn.max.x + 2.0,
                "slim avoidance bar must not protrude ears: mesh=({sx0}, {sx1}), rect={slim_drawn:?}"
            );
        }
        panel.set_top_avoid_overlap(false);

        // 3. Expanded Notch renders flush at y == 0.0 across all skins; default blur OFF records 0 pieces,
        //    and explicitly enabling blur records body + ear blur pieces cleanly.
        panel.open_with_tab(Some(PawTab::Water), PawTab::Music);
        for (idx, preset) in DesktopSkinPreset::ALL.into_iter().enumerate() {
            settings.desktop_skin = preset;
            settings.desktop_skin_blur_override = None;
            let (_, out_e, blur_default) = run_once(
                &mut panel,
                &settings,
                &mut daily,
                notch_placement,
                0.3 + idx as f64 * 0.05,
            );
            assert!(
                blur_default.is_empty(),
                "default blur OFF should record 0 blur pieces on {preset:?}, got {}",
                blur_default.len()
            );
            let pr = panel.top_last_panel_rect.expect("expanded notch panel rect");
            assert!(
                pr.min.y.abs() < 1e-3,
                "expanded Notch panel must sit flush at y=0 for {preset:?}: {pr:?}"
            );
            assert!(
                out_e.visual_extra_rects.iter().any(|er| {
                    er.min.x <= pr.min.x - crate::ui::notch_shape::NOTCH_EXPANDED_FLARE
                        && er.max.x >= pr.max.x + crate::ui::notch_shape::NOTCH_EXPANDED_FLARE
                }),
                "expanded Notch must widen visual_extra_rects for 17.6pt ears on {preset:?}: {:?}, panel={pr:?}",
                out_e.visual_extra_rects
            );
            if matches!(
                preset,
                DesktopSkinPreset::MistMica
                    | DesktopSkinPreset::MochaNight
                    | DesktopSkinPreset::FluidCloud
                    | DesktopSkinPreset::LiquidGlass
            ) {
                settings.desktop_skin_blur_override = Some(true);
                let (_, _, blur_e) = run_once(
                    &mut panel,
                    &settings,
                    &mut daily,
                    notch_placement,
                    0.32 + idx as f64 * 0.05,
                );
                assert!(
                    blur_e.len() >= 3,
                    "frosted/glass/fluid Notch must record body + ear blur pieces when blur enabled on {preset:?}, got {}",
                    blur_e.len()
                );
            }
        }
        settings.desktop_skin_blur_override = None;

        // 4. Switching back to Capsule restores top gap and clears visual_extra_rects cleanly.
        panel.close();
        settings.desktop_skin = DesktopSkinPreset::ClassicBlack;
        settings.paw_top_shape = PawTopShape::Capsule;
        let (_, out_cap, _) = run_once(&mut panel, &settings, &mut daily, capsule_placement, 1.0);
        let cap_drawn = panel.top_last_paw_rect.expect("capsule rect");
        assert!(
            cap_drawn.min.y >= 2.5,
            "Capsule mode must restore floating top pad (~3pt), got {cap_drawn:?}"
        );
        assert!(
            out_cap.visual_extra_rects.is_empty(),
            "Capsule mode must emit zero visual_extra_rects: {:?}",
            out_cap.visual_extra_rects
        );
    }

    #[test]
    fn all_capsule_widgets_enabled_widen_adaptively_and_render_every_widget_without_dropping() {
        use crate::assist::ai_quota::{AiAccount, AiProvider};
        use crate::assist::bluetooth::{BatterySource, BtDevice, BtDeviceKind};
        use crate::assist::stock_watch::{
            DataFreshness, Market, QuoteSnapshot, QuoteStatus, SecurityId, SecurityKind,
            StockStateSnapshot, TradingSession,
        };
        use crate::care::CityWeather;
        use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
        use chrono::TimeZone;
        use std::sync::Arc;

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
            .earliest()
            .expect("valid local datetime");

        let stock_id = SecurityId::new(Market::Sh, "600519");
        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            capsule_show_clock: true,
            capsule_clock_show_seconds: true,
            capsule_clock_show_date: true,
            capsule_clock_show_year: false,
            capsule_clock_show_lunar: true,
            capsule_show_battery: true,
            capsule_show_weather: true,
            capsule_show_wireless: true,
            capsule_show_ai_quota: true,
            capsule_show_stock: true,
            weather_enabled: true,
            ..Default::default()
        };
        settings.ai_quota.enabled = true;
        settings.ai_quota.accounts.push(AiAccount {
            id: "acc-1".into(),
            provider: AiProvider::default(),
            alias: "Codex".into(),
            enabled: true,
            ..Default::default()
        });
        settings.stock_watch.enabled = true;
        settings.stock_watch.add_security(stock_id.clone());
        settings.stock_watch.set_pinned(Some(stock_id.clone()));

        let mut stock_snap = StockStateSnapshot {
            version: 1,
            session: TradingSession::Morning,
            ..Default::default()
        };
        stock_snap.quotes.insert(
            stock_id.clone(),
            QuoteSnapshot {
                id: stock_id,
                name: "贵州茅台".to_string(),
                kind: SecurityKind::Stock,
                price: Some(1528.60),
                pre_close: Some(1509.73),
                open: Some(1512.00),
                high: Some(1532.00),
                low: Some(1510.00),
                pct_change: Some(1.25),
                volume_lots: Some(12345.0),
                amount_yuan: Some(1.88e9),
                market_time: Some("2026-11-28 10:30:00".to_string()),
                fetched_at_unix: 1_795_833_000,
                source: "tencent".to_string(),
                delayed: false,
                session: TradingSession::Morning,
                freshness: DataFreshness::Live,
                status: QuoteStatus::Normal,
                error: None,
            },
        );

        let bt_devs = vec![
            BtDevice {
                id: "mouse-1".into(),
                name: "Mouse 1".into(),
                battery: Some(85),
                kind: BtDeviceKind::Mouse,
                charging: None,
                connected: true,
                source: BatterySource::default(),
                is_receiver_24g: false,
                updated_unix: 0,
            },
            BtDevice {
                id: "mouse-2".into(),
                name: "Mouse 2".into(),
                battery: Some(62),
                kind: BtDeviceKind::Mouse,
                charging: None,
                connected: true,
                source: BatterySource::default(),
                is_receiver_24g: false,
                updated_unix: 0,
            },
        ];
        set_active_bt_devices(&ctx, &bt_devs);
        set_active_system_battery(&ctx, Some((20, false)));

        let weather = WeatherPairSnapshot {
            office: Some(CityWeather {
                city: "杭州".into(),
                temp_c: 18.0,
                apparent_c: 17.0,
                wmo_code: 1,
                is_day: Some(true),
                humidity_pct: Some(55),
                wind_kmh: Some(8.0),
                ..Default::default()
            }),
            ..Default::default()
        };
        let media = MediaSnapshot {
            title: "夜空中最亮的星".into(),
            playing: true,
            ..Default::default()
        };
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_stock_snapshot(Arc::new(stock_snap));

        let monitors = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];

        // Frame 1 on baseline canvas measures full desired capsule width
        let init_placement = resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors, false, 0.0);
        let init_screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(init_placement.win_w_pt, init_placement.win_h_pt),
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(init_screen),
                time: Some(0.1),
                ..Default::default()
            },
            |ctx| {
                let _ = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement: init_placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 0.1,
                    },
                );
            },
        );

        let desired_w = panel.desired_top_capsule_width_pt();
        assert!(
            desired_w > 560.0,
            "enabling all widgets + extended clock should demand adaptive width > 560pt, got {desired_w:.1}pt"
        );

        // Frame 2 on adaptive canvas renders EVERY widget including rightmost Stock without dropping
        let adaptive_placement =
            resolve_top_paw_canvas_adaptive(0.5, Some(0), &monitors, false, desired_w);
        assert!(
            adaptive_placement.win_w_pt >= desired_w + 15.9,
            "adaptive canvas should accommodate full desired width: win_w={}, desired={}",
            adaptive_placement.win_w_pt,
            desired_w
        );
        let adaptive_screen = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(adaptive_placement.win_w_pt, adaptive_placement.win_h_pt),
        );
        let mut paw_out = PawFrameOutput::default();
        let full = ctx.run(
            egui::RawInput {
                screen_rect: Some(adaptive_screen),
                time: Some(0.2),
                ..Default::default()
            },
            |ctx| {
                paw_out = panel.render_top_fixed(
                    ctx,
                    TopFixedPawInput {
                        now,
                        settings: &settings,
                        daily: &mut daily,
                        pomo: Pomodoro::Idle,
                        sedentary_secs: 0.0,
                        weather: &weather,
                        clip_svc: &clip_svc,
                        recent_otps: &[],
                        media: Some(&media),
                        lyrics: None,
                        calendar: None,
                        unreads: &[],
                        active_bubble_kind: None,
                        gesture_owns_click: false,
                        is_top_fixed_mode: true,
                        top_presents: false,
                        placement: adaptive_placement,
                        cursor_in_window: None,
                        pointer_pressed: false,
                        pointer_down: false,
                        dt_anim: 1.0 / 60.0,
                        life_time: 0.2,
                    },
                );
            },
        );
        let cap_rect = panel
            .top_last_paw_rect
            .expect("collapsed adaptive capsule rect");
        assert!(
            cap_rect.width() >= desired_w - 1.0,
            "rendered capsule should span full desired width without clipping: cap={cap_rect:?}, desired={desired_w:.1}"
        );
        assert!(!paw_out.interactive_rects.is_empty());

        let mut texts = Vec::new();
        for cs in &full.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let find_text = |needle: &str| {
            texts
                .iter()
                .find(|(s, _)| s == needle || s.contains(needle))
                .map(|(_, r)| *r)
                .unwrap_or_else(|| {
                    panic!("expected widget label `{needle}` to render, got: {texts:?}")
                })
        };

        let bat_r = find_text("20%");
        let time_r = find_text("21:51:37");
        let date_r = find_text("11月28日");
        let lunar_r = find_text("十月二十");
        let weather_r = find_text("18°");
        let bt_low_r = find_text("62%");
        let bt_high_r = find_text("85%");
        let music_r = find_text("夜空中最亮的星");
        let stock_name_r = find_text("贵州茅台");
        let stock_pct_r = find_text("+1.25%");

        for (label, r) in [
            ("20%", bat_r),
            ("21:51:37", time_r),
            ("11月28日", date_r),
            ("十月二十", lunar_r),
            ("18°", weather_r),
            ("62%", bt_low_r),
            ("85%", bt_high_r),
            ("夜空中最亮的星", music_r),
            ("贵州茅台", stock_name_r),
            ("+1.25%", stock_pct_r),
        ] {
            assert!(
                cap_rect.expand(1.0).contains_rect(r),
                "widget `{label}` must render completely inside adaptive capsule: r={r:?}, cap={cap_rect:?}"
            );
        }
        assert!(
            bat_r.right() < time_r.left()
                && date_r.right() < weather_r.left()
                && weather_r.right() + 20.0 < bt_low_r.left()
                && bt_low_r.right() < bt_high_r.left()
                && bt_high_r.right() < music_r.left()
                && music_r.right() < stock_name_r.left(),
            "widgets must sit strictly left-to-right without overlap"
        );
    }

    #[test]
    fn capsule_clock_renders_seconds_solar_date_lunar_and_optional_year_without_overlap() {
        use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
        use chrono::TimeZone;

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        fn collect_vertical_lines(shape: &egui::Shape, out: &mut Vec<(f32, f32, f32)>) {
            match shape {
                egui::Shape::LineSegment {
                    points: [a, b], ..
                } => {
                    if (a.x - b.x).abs() < 0.5 && (b.y - a.y).abs() >= 10.0 {
                        out.push((a.x, a.y.min(b.y), a.y.max(b.y)));
                    }
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_vertical_lines(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
            .earliest()
            .expect("valid local datetime");
        let monitors = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            capsule_show_clock: true,
            capsule_clock_show_seconds: true,
            capsule_clock_show_date: true,
            capsule_clock_show_year: false,
            capsule_clock_show_lunar: true,
            capsule_show_battery: false,
            capsule_show_weather: false,
            capsule_show_wireless: false,
            capsule_show_ai_quota: false,
            capsule_show_stock: false,
            ..Default::default()
        };

        let run_clock = |panel: &mut PawPanelState,
                         settings: &Settings,
                         daily: &mut DailyState,
                         t: f64|
         -> (egui::FullOutput, Rect) {
            let placement = resolve_top_paw_canvas_adaptive(
                0.5,
                Some(0),
                &monitors,
                false,
                panel.desired_top_capsule_width_pt(),
            );
            let screen = Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(placement.win_w_pt, placement.win_h_pt),
            );
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            cursor_in_window: None,
                            pointer_pressed: false,
                            pointer_down: false,
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, panel.top_last_paw_rect.expect("clock capsule rect"))
        };

        // 1. seconds + solar month/day + lunar month/day (matches visual spec: 21:51:37 | 11月28日 / 十月二十)
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        let _ = run_clock(&mut panel, &settings, &mut daily, 0.1);
        let (full_md, cap_md) = run_clock(&mut panel, &settings, &mut daily, 0.2);
        assert!(
            cap_md.width() > 140.0,
            "extended clock must bypass 103pt fast-path width, got {:.1}pt",
            cap_md.width()
        );

        let mut texts_md = Vec::new();
        let mut vlines_md = Vec::new();
        for cs in &full_md.shapes {
            collect_texts(&cs.shape, &mut texts_md);
            collect_vertical_lines(&cs.shape, &mut vlines_md);
        }
        let time_r = texts_md
            .iter()
            .find(|(s, _)| s == "21:51:37")
            .map(|(_, r)| *r)
            .expect("must render HH:MM:SS time `21:51:37`");
        let date_r = texts_md
            .iter()
            .find(|(s, _)| s == "11月28日")
            .map(|(_, r)| *r)
            .expect("must render solar date `11月28日`");
        let lunar_r = texts_md
            .iter()
            .find(|(s, _)| s == "十月二十")
            .map(|(_, r)| *r)
            .expect("must render lunar date `十月二十`");

        assert!(
            time_r.right() < date_r.left() && time_r.right() < lunar_r.left(),
            "time must sit strictly left of date/lunar stack: time={time_r:?}, date={date_r:?}, lunar={lunar_r:?}"
        );
        assert!(
            date_r.bottom() <= lunar_r.top() + 0.5,
            "solar date must sit cleanly above lunar date with zero overlap: date={date_r:?}, lunar={lunar_r:?}"
        );
        assert!(
            cap_md.expand(0.5).contains_rect(time_r)
                && cap_md.expand(0.5).contains_rect(date_r)
                && cap_md.expand(0.5).contains_rect(lunar_r),
            "clock text must fit cleanly inside capsule without clipping: cap={cap_md:?}, time={time_r:?}, date={date_r:?}, lunar={lunar_r:?}"
        );
        assert!(
            vlines_md
                .iter()
                .any(|&(lx, _, _)| lx > time_r.right() && lx < date_r.left().min(lunar_r.left())),
            "vertical hairline divider must appear between time and date/lunar stack: lines={vlines_md:?}"
        );

        // 2. Enabling year renders `2026年11月28日` cleanly without overlap or clipping
        settings.capsule_clock_show_year = true;
        let _ = run_clock(&mut panel, &settings, &mut daily, 0.3);
        let (full_ymd, cap_ymd) = run_clock(&mut panel, &settings, &mut daily, 0.4);
        assert!(
            cap_ymd.width() > cap_md.width(),
            "enabling year prefix should widen capsule cleanly: ymd={:.1}, md={:.1}",
            cap_ymd.width(),
            cap_md.width()
        );
        let mut texts_ymd = Vec::new();
        for cs in &full_ymd.shapes {
            collect_texts(&cs.shape, &mut texts_ymd);
        }
        let year_date_r = texts_ymd
            .iter()
            .find(|(s, _)| s == "2026年11月28日")
            .map(|(_, r)| *r)
            .expect("must render full solar date `2026年11月28日` when show_year is true");
        let year_lunar_r = texts_ymd
            .iter()
            .find(|(s, _)| s == "十月二十")
            .map(|(_, r)| *r)
            .expect("must keep lunar date `十月二十` alongside year date");
        assert!(year_date_r.bottom() <= year_lunar_r.top() + 0.5);
        assert!(
            cap_ymd.expand(0.5).contains_rect(year_date_r)
                && cap_ymd.expand(0.5).contains_rect(year_lunar_r),
            "year+date+lunar must stay inside capsule: cap={cap_ymd:?}, date={year_date_r:?}, lunar={year_lunar_r:?}"
        );

        // 3. Pure capsule mode also respects extended clock width instead of 103pt hardcode
        panel.pure_capsule_mode = true;
        settings.capsule_clock_show_year = false;
        let _ = run_clock(&mut panel, &settings, &mut daily, 0.5);
        let (full_pure, cap_pure) = run_clock(&mut panel, &settings, &mut daily, 0.6);
        assert!(
            cap_pure.width() > 140.0,
            "pure_capsule_mode with extended clock must measure actual width, got {:.1}pt",
            cap_pure.width()
        );
        let mut texts_pure = Vec::new();
        for cs in &full_pure.shapes {
            collect_texts(&cs.shape, &mut texts_pure);
        }
        assert!(texts_pure.iter().any(|(s, _)| s == "21:51:37"));
        assert!(texts_pure.iter().any(|(s, _)| s == "11月28日"));
        assert!(texts_pure.iter().any(|(s, _)| s == "十月二十"));
    }

    #[test]
    fn ai_sessions_capsule_badge_is_zero_width_when_disabled_and_opens_sessions_on_click() {
        use crate::assist::ai_sessions::{
            AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
            SessionOrigin, SessionPhase,
        };
        use crate::shell::native_stage::{resolve_top_paw_canvas_adaptive, MonitorWorkArea};
        use chrono::TimeZone;
        use std::sync::Arc;

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local
            .with_ymd_and_hms(2026, 11, 28, 21, 51, 37)
            .earliest()
            .expect("valid local datetime");
        let ts = now.timestamp();
        let monitors = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let blocked_snap = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![AgentSession {
                key: SessionKey::new(AgentProvider::Codex, "thread-cap-1"),
                origin: SessionOrigin::Desktop,
                title: "等待审批任务".to_owned(),
                cwd: Some(r"D:\work\pawkit".to_owned()),
                project_name: "pawkit".to_owned(),
                phase: SessionPhase::Blocked,
                phase_source: PhaseSource::Rollout,
                blocked_reason: Some("等待命令审批".to_owned()),
                active_turn_id: None,
                started_at_ts: ts - 60,
                updated_at_ts: ts - 5,
                can_jump: true,
                is_stale_running: false,
            }],
            active_count: 0,
            blocked_count: 1,
            completed_recent_count: 0,
            filtered_subagent_count: 0,
            unknown_origin_count: 0,
            codex_root_present: true,
            claude_root_present: false,
            last_scan_ts: Some(ts),
            last_error: None,
            generation: 1,
        });
        let idle_snap = Arc::new(AgentSessionSnapshot {
            enabled: true,
            codex_root_present: true,
            ..Default::default()
        });

        let run_step = |panel: &mut PawPanelState,
                        settings: &Settings,
                        daily: &mut DailyState,
                        cursor: Option<Pos2>,
                        pressed: Option<bool>,
                        t: f64| {
            let placement = resolve_top_paw_canvas_adaptive(
                0.5,
                Some(0),
                &monitors,
                false,
                panel.desired_top_capsule_width_pt(),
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
                            weather: &weather,
                            clip_svc: &clip_svc,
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
                            dt_anim: 1.0 / 60.0,
                            life_time: t as f32,
                        },
                    );
                },
            );
            (full, paw_out, panel.top_last_paw_rect.expect("capsule rect"))
        };

        let mut settings = Settings {
            paw_anchor_mode: crate::config::PawAnchorMode::TopFixed,
            paw_reduce_motion: true,
            ..Default::default()
        };
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);

        // 1. Disabled by default -> 0.0pt width contribution even with active snapshot
        let _ = run_step(&mut panel, &settings, &mut daily, None, None, 0.02);
        let (_, _, base_rect) = run_step(&mut panel, &settings, &mut daily, None, None, 0.05);
        let base_w = panel.desired_top_capsule_width_pt();

        panel.set_ai_sessions_snapshot(Some(Arc::clone(&blocked_snap)));
        let (full_disabled, _, disabled_rect) =
            run_step(&mut panel, &settings, &mut daily, None, None, 0.10);
        assert!(
            (panel.desired_top_capsule_width_pt() - base_w).abs() < 0.01
                && (disabled_rect.width() - base_rect.width()).abs() < 0.01,
            "关闭 ai-sessions 时顶部胶囊宽度贡献必须为 0.0pt: base={base_w:.2}, got={:.2}",
            panel.desired_top_capsule_width_pt()
        );
        let mut disabled_texts = Vec::new();
        for cs in &full_disabled.shapes {
            collect_texts(&cs.shape, &mut disabled_texts);
        }
        assert!(
            !disabled_texts.iter().any(|(t, _)| t.contains("待操作")),
            "关闭 ai-sessions 时不得绘制会话胶囊徽章"
        );

        // 2. Enabled but idle -> 0.0pt width contribution
        settings.ai_sessions.enabled = true;
        panel.set_ai_sessions_snapshot(Some(idle_snap));
        let (_, _, idle_rect) = run_step(&mut panel, &settings, &mut daily, None, None, 0.15);
        assert!(
            (panel.desired_top_capsule_width_pt() - base_w).abs() < 0.01
                && (idle_rect.width() - base_rect.width()).abs() < 0.01,
            "无活跃会话时顶部胶囊宽度贡献必须为 0.0pt"
        );

        // 3. Enabled with blocked session -> renders compact brand orb (no bulky text) and clicking opens AI -> Sessions
        panel.set_ai_sessions_snapshot(Some(Arc::clone(&blocked_snap)));
        let _ = run_step(&mut panel, &settings, &mut daily, None, None, 0.20);
        let (full_blocked, _, blocked_rect) =
            run_step(&mut panel, &settings, &mut daily, None, None, 0.25);
        assert!(
            blocked_rect.width() > base_rect.width() + 24.0
                && blocked_rect.width() < base_rect.width() + 52.0,
            "未开额度环时单品牌药丸微标应紧凑增宽胶囊: base={:.1}, blocked={:.1}",
            base_rect.width(),
            blocked_rect.width()
        );
        let mut blocked_texts = Vec::new();
        for cs in &full_blocked.shapes {
            collect_texts(&cs.shape, &mut blocked_texts);
        }
        assert!(
            !blocked_texts.iter().any(|(t, _)| t == "待操作" || t == "AI 运行"),
            "胶囊应改用极简品牌药丸微标，不再渲染宽文字徽章: {:?}",
            blocked_texts
        );
        let layout = resolve_ai_session_capsule_layout(
            &settings,
            panel.ai_sessions_snapshot.as_deref(),
            Some(&panel.ai_session_completed_acked),
            &[],
            ts,
        );
        assert!(layout.merged_on_quota.is_empty());
        let strip = layout.standalone.expect("blocked standalone strip");
        assert_eq!(strip.orbs.len(), 1);
        assert_eq!(strip.orbs[0].provider, AgentProvider::Codex);
        assert_eq!(strip.orbs[0].kind, AiProviderOrbKind::Blocked);

        // Click right-hand AI activity pill slot inside the capsule
        let click_pos = Pos2::new(blocked_rect.right() - 22.0, blocked_rect.center().y);
        let _ = run_step(&mut panel, &settings, &mut daily, Some(click_pos), Some(true), 0.30);
        let (_, click_out, _) =
            run_step(&mut panel, &settings, &mut daily, Some(click_pos), Some(false), 0.35);
        assert!(panel.open, "点击胶囊 AI 品牌微标应展开百宝袋");
        assert_eq!(panel.active_tab, PawTab::AiQuota);
        assert_eq!(panel.ai_subtab, AiSubTab::Sessions);
        assert!(
            click_out
                .commands
                .iter()
                .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota))),
            "点击胶囊 AI 品牌微标应同步发出 SetPawTab(PawTab::AiQuota)"
        );
    }

    #[test]
    fn top_capsule_ai_sessions_multi_session_unread_done_and_multi_provider_orbs() {
        use crate::assist::ai_sessions::{
            AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
            SessionOrigin, SessionPhase,
        };
        use std::sync::Arc;

        let ts = 1_796_000_000i64;
        let mk = |provider: AgentProvider, id: &str, phase: SessionPhase, updated: i64| AgentSession {
            key: SessionKey::new(provider, id),
            origin: SessionOrigin::Desktop,
            title: format!("{id}-task"),
            cwd: Some(r"D:\work\pawkit".to_owned()),
            project_name: "pawkit".to_owned(),
            phase,
            phase_source: PhaseSource::Rollout,
            blocked_reason: (phase == SessionPhase::Blocked).then(|| "等待确认".to_owned()),
            active_turn_id: None,
            started_at_ts: updated - 60,
            updated_at_ts: updated,
            can_jump: true,
            is_stale_running: false,
        };

        let mut settings = Settings::default();
        settings.ai_sessions.enabled = true;
        settings.ai_sessions.show_capsule_indicator = true;

        // 1. 同一 AI 多会话：Codex A 已完成（未读）+ Codex B 仍在运行 -> 未开额度环时展示单枚 Codex 药丸且保留 unread_completed=1
        let mut panel = PawPanelState::default();
        let mixed_codex = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                mk(AgentProvider::Codex, "codex-a", SessionPhase::Completed, ts - 10),
                mk(AgentProvider::Codex, "codex-b", SessionPhase::Running, ts - 2),
            ],
            active_count: 1,
            blocked_count: 0,
            completed_recent_count: 1,
            codex_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        });
        panel.set_ai_sessions_snapshot(Some(Arc::clone(&mixed_codex)));
        let strip = resolve_ai_session_capsule_layout(
            &settings,
            panel.ai_sessions_snapshot.as_deref(),
            Some(&panel.ai_session_completed_acked),
            &[],
            ts,
        )
        .standalone
        .expect("mixed codex strip");
        assert_eq!(strip.orbs.len(), 1);
        assert_eq!(strip.orbs[0].provider, AgentProvider::Codex);
        assert_eq!(strip.orbs[0].kind, AiProviderOrbKind::Running);
        assert_eq!(strip.orbs[0].active_count, 1);
        assert_eq!(strip.orbs[0].unread_completed_count, 1);

        // 1b. 同品牌智能合一：左侧已显示 Codex 额度环时，Codex 运行+未读完成直接合并到额度环，右侧不重复画第二个 OpenAI 图标！
        let merged = resolve_ai_session_capsule_layout(
            &settings,
            panel.ai_sessions_snapshot.as_deref(),
            Some(&panel.ai_session_completed_acked),
            &[crate::assist::AiProvider::Codex],
            ts,
        );
        let merged_orb = merged
            .merged_for(crate::assist::AiProvider::Codex)
            .expect("Codex 应直接合一到 Codex 额度环");
        assert_eq!(merged_orb.provider, AgentProvider::Codex);
        assert_eq!(merged_orb.kind, AiProviderOrbKind::Running);
        assert_eq!(merged_orb.unread_completed_count, 1);
        assert!(
            merged.standalone.is_none(),
            "同品牌合一后右侧不得再重复生成第二个同品牌图标"
        );

        // 2. 打开会话页验收后：codex-a 未读蓝✓角标立即消除，但 codex-b 的运行态继续保留
        panel.open_ai_sessions_tab();
        assert!(panel.is_ai_session_completed_acked("codex:codex-a", ts - 10));
        let strip_after_ack = resolve_ai_session_capsule_layout(
            &settings,
            panel.ai_sessions_snapshot.as_deref(),
            Some(&panel.ai_session_completed_acked),
            &[],
            ts,
        )
        .standalone
        .expect("still running strip");
        assert_eq!(strip_after_ack.orbs.len(), 1);
        assert_eq!(strip_after_ack.orbs[0].kind, AiProviderOrbKind::Running);
        assert_eq!(strip_after_ack.orbs[0].unread_completed_count, 0);

        // 3. 同一会话 codex-a 后续新开一轮并完成（时间戳更新）-> 自动重新点亮未读蓝✓
        let codex_a_new_turn = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                mk(AgentProvider::Codex, "codex-a", SessionPhase::Completed, ts + 40),
                mk(AgentProvider::Codex, "codex-b", SessionPhase::Running, ts + 35),
            ],
            active_count: 1,
            blocked_count: 0,
            completed_recent_count: 1,
            codex_root_present: true,
            last_scan_ts: Some(ts + 45),
            ..Default::default()
        });
        panel.set_ai_sessions_snapshot(Some(codex_a_new_turn));
        let strip_retriggered = resolve_ai_session_capsule_layout(
            &settings,
            panel.ai_sessions_snapshot.as_deref(),
            Some(&panel.ai_session_completed_acked),
            &[],
            ts + 45,
        )
        .standalone
        .expect("retriggered strip");
        assert_eq!(strip_retriggered.orbs[0].unread_completed_count, 1);

        // 4. 多 AI 并行：Codex 运行 2 个 + Claude Code 待操作 1 个
        let multi_ai = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                mk(AgentProvider::Codex, "cx-1", SessionPhase::Running, ts - 1),
                mk(AgentProvider::Codex, "cx-2", SessionPhase::Running, ts - 3),
                mk(AgentProvider::ClaudeCode, "cl-1", SessionPhase::Blocked, ts - 5),
            ],
            active_count: 2,
            blocked_count: 1,
            completed_recent_count: 0,
            codex_root_present: true,
            claude_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        });
        // 4a. 无额度环时：2 枚药丸并排且高危 Claude 排前
        let multi_strip = resolve_ai_session_capsule_layout(&settings, Some(&multi_ai), None, &[], ts)
            .standalone
            .expect("multi provider strip");
        assert_eq!(multi_strip.orbs.len(), 2);
        assert_eq!(multi_strip.overflow_providers, 0);
        assert_eq!(multi_strip.orbs[0].provider, AgentProvider::ClaudeCode);
        assert_eq!(multi_strip.orbs[0].kind, AiProviderOrbKind::Blocked);
        assert_eq!(multi_strip.orbs[1].provider, AgentProvider::Codex);
        assert_eq!(multi_strip.orbs[1].kind, AiProviderOrbKind::Running);
        assert_eq!(multi_strip.orbs[1].active_count, 2);

        // 4b. 左侧仅展示 Codex + Kiro 额度环时：Codex 合一到 Codex 环，右侧仅展示未配置额度环的 Claude Code 药丸
        let multi_merged_partial = resolve_ai_session_capsule_layout(
            &settings,
            Some(&multi_ai),
            None,
            &[crate::assist::AiProvider::Codex, crate::assist::AiProvider::Kiro],
            ts,
        );
        let m_codex = multi_merged_partial
            .merged_for(crate::assist::AiProvider::Codex)
            .expect("Codex merged");
        assert_eq!(m_codex.provider, AgentProvider::Codex);
        assert_eq!(m_codex.active_count, 2);
        assert!(multi_merged_partial
            .merged_for(crate::assist::AiProvider::Kiro)
            .is_none());
        let m_right = multi_merged_partial.standalone.expect("Claude standalone");
        assert_eq!(m_right.orbs.len(), 1);
        assert_eq!(m_right.orbs[0].provider, AgentProvider::ClaudeCode);
        assert_eq!(m_right.orbs[0].kind, AiProviderOrbKind::Blocked);

        // 4c. 左侧同时展示 Codex + Claude 额度环时：各自直接挂载到自己的品牌圆环上，右侧零重复图标！
        let multi_merged_both = resolve_ai_session_capsule_layout(
            &settings,
            Some(&multi_ai),
            None,
            &[crate::assist::AiProvider::Codex, crate::assist::AiProvider::Claude],
            ts,
        );
        assert_eq!(multi_merged_both.merged_on_quota.len(), 2);
        assert_eq!(
            multi_merged_both
                .merged_for(crate::assist::AiProvider::Codex)
                .expect("Codex merged")
                .active_count,
            2
        );
        assert_eq!(
            multi_merged_both
                .merged_for(crate::assist::AiProvider::Claude)
                .expect("Claude merged")
                .kind,
            AiProviderOrbKind::Blocked
        );
        assert!(
            multi_merged_both.standalone.is_none(),
            "所有活跃 AI 均已在各自额度环上挂载运行态时，右侧不得再重复生成独立药丸"
        );

        // 5. 3 家及以上 AI 并行（无额度环合并）：最多展示 2 枚药丸 + overflow_providers=1 (+1)
        let three_ai = Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![
                mk(AgentProvider::Codex, "cx-1", SessionPhase::Running, ts - 1),
                mk(AgentProvider::ClaudeCode, "cl-1", SessionPhase::Running, ts - 2),
                mk(AgentProvider::CursorAgent, "cu-1", SessionPhase::Completed, ts - 3),
            ],
            active_count: 2,
            blocked_count: 0,
            completed_recent_count: 1,
            codex_root_present: true,
            claude_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        });
        let three_strip = resolve_ai_session_capsule_layout(&settings, Some(&three_ai), None, &[], ts)
            .standalone
            .expect("three provider strip");
        assert_eq!(three_strip.orbs.len(), 2);
        assert_eq!(three_strip.overflow_providers, 1);
    }

    #[test]
    fn top_capsule_ai_session_completed_orb_auto_expires_when_last_scan_ts_is_frozen() {
        use crate::assist::ai_sessions::{
            AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
            SessionOrigin, SessionPhase,
        };

        let ts = 1_796_000_000i64;
        let mut settings = Settings::default();
        settings.ai_sessions.enabled = true;
        settings.ai_sessions.show_capsule_indicator = true;

        let completed_session = AgentSession {
            key: SessionKey::new(AgentProvider::Codex, "codex-done-freeze"),
            origin: SessionOrigin::Desktop,
            title: "done-task".to_owned(),
            cwd: Some(r"D:\work\pawkit".to_owned()),
            project_name: "pawkit".to_owned(),
            phase: SessionPhase::Completed,
            phase_source: PhaseSource::Rollout,
            blocked_reason: None,
            active_turn_id: None,
            started_at_ts: ts - 120,
            updated_at_ts: ts - 10,
            can_jump: true,
            is_stale_running: false,
        };

        let snap = AgentSessionSnapshot {
            enabled: true,
            sessions: vec![completed_session.clone()],
            active_count: 0,
            blocked_count: 0,
            completed_recent_count: 1,
            codex_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        };

        // 1. 刚完成时（now_ts == ts）：独立药丸与额度环合一态均点亮蓝 ✓
        let fresh_standalone =
            resolve_ai_session_capsule_layout(&settings, Some(&snap), None, &[], ts);
        let orb = fresh_standalone
            .standalone
            .expect("fresh completed orb should appear")
            .orbs[0];
        assert_eq!(orb.kind, AiProviderOrbKind::Completed);
        assert_eq!(orb.unread_completed_count, 1);

        let fresh_merged = resolve_ai_session_capsule_layout(
            &settings,
            Some(&snap),
            None,
            &[crate::assist::AiProvider::Codex],
            ts,
        );
        assert_eq!(
            fresh_merged
                .merged_for(crate::assist::AiProvider::Codex)
                .expect("fresh completed orb merged on Codex ring")
                .kind,
            AiProviderOrbKind::Completed
        );

        // 2. last_scan_ts 冻结在 ts，现实时间 now_ts 越过 AI_SESSION_COMPLETED_RECENT_SECS -> 蓝 ✓ 自动消退
        let expired_now = ts + AI_SESSION_COMPLETED_RECENT_SECS + 1;
        let expired_standalone =
            resolve_ai_session_capsule_layout(&settings, Some(&snap), None, &[], expired_now);
        assert!(
            expired_standalone.standalone.is_none() && expired_standalone.merged_on_quota.is_empty(),
            "completed ✓ orb must auto-expire once real clock exceeds window even with frozen last_scan_ts"
        );

        let expired_merged = resolve_ai_session_capsule_layout(
            &settings,
            Some(&snap),
            None,
            &[crate::assist::AiProvider::Codex],
            expired_now,
        );
        assert!(
            expired_merged.merged_on_quota.is_empty() && expired_merged.standalone.is_none(),
            "merged completed ✓ overlay must also auto-expire with frozen last_scan_ts"
        );

        // 3. 混合态（A 已完成 + B 运行中）：过期后仅消除未读蓝 ✓，B 的运行态保留
        let running_session = AgentSession {
            key: SessionKey::new(AgentProvider::Codex, "codex-still-running"),
            phase: SessionPhase::Running,
            updated_at_ts: ts - 2,
            ..completed_session
        };
        let mixed_snap = AgentSessionSnapshot {
            enabled: true,
            sessions: vec![running_session, snap.sessions[0].clone()],
            active_count: 1,
            blocked_count: 0,
            completed_recent_count: 1,
            codex_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        };
        let mixed_expired = resolve_ai_session_capsule_layout(
            &settings,
            Some(&mixed_snap),
            None,
            &[],
            expired_now,
        )
        .standalone
        .expect("running session should remain visible");
        assert_eq!(mixed_expired.orbs.len(), 1);
        assert_eq!(mixed_expired.orbs[0].kind, AiProviderOrbKind::Running);
        assert_eq!(mixed_expired.orbs[0].active_count, 1);
        assert_eq!(mixed_expired.orbs[0].unread_completed_count, 0);
    }

    #[test]
    fn capsule_shows_all_enabled_ai_quota_rings_and_routes_clicks_per_ring() {
        use crate::assist::ai_quota::{AiAccount, AiProvider};
        use crate::assist::ai_sessions::{
            AgentProvider, AgentSession, AgentSessionSnapshot, PhaseSource, SessionKey,
            SessionOrigin, SessionPhase,
        };
        use std::sync::Arc;

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let ts = now.timestamp();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut settings = make_ai_quota_test_settings("acc-codex", 20, true);
        settings.ai_sessions.enabled = true;
        settings.ai_sessions.show_capsule_indicator = true;
        settings.ai_quota.accounts.push(AiAccount {
            id: "acc-kiro".into(),
            provider: AiProvider::Kiro,
            alias: "Kiro".into(),
            ..AiAccount::default()
        });

        let skin = active_desktop_skin(&ctx);
        let rings = capsule_ai_quota_rings(&settings, None, None, None, &skin);
        assert_eq!(rings.len(), 2, "启用 2 个 AI 额度账号时，胶囊应并排展示 2 枚额度环");
        assert_eq!(rings[0].account_id, "acc-codex");
        assert_eq!(rings[0].provider, AiProvider::Codex);
        assert_eq!(rings[1].account_id, "acc-kiro");
        assert_eq!(rings[1].provider, AiProvider::Kiro);
        assert!(
            (capsule_ai_quota_rings_width(2, 1.0) - (23.0 * 2.0 + 5.0)).abs() < 0.01,
            "2 枚 AI 额度环总宽应精确等于 2*23 + 5 = 51pt"
        );

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_ai_sessions_snapshot(Some(Arc::new(AgentSessionSnapshot {
            enabled: true,
            sessions: vec![AgentSession {
                key: SessionKey::new(AgentProvider::Codex, "cx-live"),
                origin: SessionOrigin::Desktop,
                title: "Refactor capsule".into(),
                cwd: Some(r"D:\work\pawkit".to_owned()),
                project_name: "pawkit".to_owned(),
                phase: SessionPhase::Running,
                phase_source: PhaseSource::Rollout,
                blocked_reason: None,
                active_turn_id: None,
                started_at_ts: ts - 30,
                updated_at_ts: ts - 2,
                can_jump: true,
                is_stale_running: false,
            }],
            active_count: 1,
            blocked_count: 0,
            completed_recent_count: 0,
            codex_root_present: true,
            last_scan_ts: Some(ts),
            ..Default::default()
        })));

        // 渲染折叠态胶囊并探测所有 AI 额度环命中区
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
        );
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
        );
        let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
        let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
        let cap_s = stage_ui_scale(settings.stage_scale).min(1.06);
        let empty_bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let extras = CapsuleExtras {
            weather: &weather,
            bt_devices: &[],
            sys_bat: None,
            ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
            ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
            ai_selected_windows: Some(&panel.ai_selected_window_by_account),
            ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
            ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
            stock_snapshot: panel.stock_snapshot.as_deref(),
            plugin_capsules: &[],
        };
        let probe_ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&probe_ctx);
        let mut zones = TopCapsuleZones::default();
        let _ = probe_ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 400.0))),
                time: Some(0.12),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                zones = paint_top_island_capsule(
                    &painter,
                    cap_rect,
                    &style,
                    &skin,
                    0.0,
                    1.0,
                    false,
                    1.0,
                    0.0,
                    now,
                    &settings,
                    Pomodoro::Idle,
                    None,
                    None,
                    None,
                    &empty_bag,
                    &extras,
                    None,
                    None,
                    0.0,
                    None,
                    0.0,
                    false,
                    cap_s,
                );
            },
        );
        assert!(
            zones.ai_session_hit.is_none(),
            "Codex 运行态已挂载到 Codex 额度环上，右侧不得出现重复的独立 AI 胶囊药丸"
        );
        let ai_hits: Vec<(Rect, Option<String>)> = zones
            .widget_hits
            .iter()
            .filter(|(_, tab, _)| *tab == PawTab::AiQuota)
            .map(|(r, _, arg)| (*r, arg.clone()))
            .collect();
        assert_eq!(ai_hits.len(), 2, "胶囊命中表应包含 2 枚独立的 AI 额度环");
        assert_eq!(ai_hits[0].1.as_deref(), Some("sessions:acc-codex"));
        assert_eq!(ai_hits[1].1.as_deref(), Some("quota:acc-kiro"));
        assert!(
            ai_hits[0].0.right() < ai_hits[1].0.left(),
            "2 枚 AI 额度环命中区应左右无重叠排布"
        );

        // 1. 点击空闲的 Kiro 环 -> 打开 Quota 子页并精准切到 acc-kiro
        let kiro_pt = ai_hits[1].0.center();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(kiro_pt),
            Some(true), 0.15,
        );
        let (_, kiro_out) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(kiro_pt),
            Some(false), 0.20,
        );
        assert!(panel.open);
        assert_eq!(panel.ai_subtab, AiSubTab::Quota);
        assert!(
            kiro_out.commands.iter().any(|c| matches!(
                c,
                StageCommand::SelectAiQuotaAccount(id) if id == "acc-kiro"
            )),
            "点击 Kiro 额度环应发出 SelectAiQuotaAccount(acc-kiro): {:?}",
            kiro_out.commands
        );

        // 2. 收起后点击正在运行的 Codex 环 -> 直达 Sessions 子页
        panel.close();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
        );
        let codex_pt = ai_hits[0].0.center();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(codex_pt),
            Some(true), 0.30,
        );
        let (_, codex_out) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(codex_pt),
            Some(false), 0.35,
        );
        assert!(panel.open);
        assert_eq!(
            panel.ai_subtab,
            AiSubTab::Sessions,
            "点击挂有实时运行角标的 Codex 环应直达 AI 会话子页"
        );
        assert!(codex_out
            .commands
            .iter()
            .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota))));
    }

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

    #[test]
    fn ai_quota_low_red_dot_clears_after_viewing_quota_while_ring_keeps_critical_track() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let reset_ts = now.timestamp() + 3_600;
        let settings = make_ai_quota_test_settings("acc-low", 20, true);
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            2.0,
            Some(reset_ts),
            now.timestamp(),
        ));

        // 1. Initially low (2% remaining) -> shows red dot and suppresses 12 o'clock micro-sliver caps.
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
        );
        let (full_low, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
        );
        assert_eq!(
            count_capsule_red_dots(&full_low.shapes),
            1,
            "低额度初始折叠态应显示 1 枚告警红点"
        );
        let skin = active_desktop_skin(&ctx);
        let ring_before = primary_ai_quota_ring(
            &settings,
            panel.ai_quota_snapshot.as_ref(),
            Some(&panel.ai_low_quota_acked),
            &skin,
        )
        .expect("primary AI quota ring");
        assert!(ring_before.show_alert_dot);
        assert!(ring_before.critical_low);
        assert!(
            !has_small_filled_circle_with_color(&full_low.shapes, ring_before.arc_col, 2.0),
            "剩余 2% 微弧不得在 12 点位置绘制残留圆点"
        );

        // 2. Settings preview (is_preview = true) must NOT acknowledge low quota.
        let preview_ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&preview_ctx);
        set_desktop_skin(&preview_ctx, skin);
        let mut preview_panel = PawPanelState::default();
        preview_panel.open = true;
        preview_panel.active_tab = PawTab::AiQuota;
        preview_panel.ai_subtab = AiSubTab::Quota;
        preview_panel.ai_quota_snapshot = panel.ai_quota_snapshot.clone();
        let _ = preview_ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 200.0))),
                time: Some(0.12),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    preview_panel.render_settings_preview(
                        ui,
                        now,
                        &settings,
                        &mut daily,
                        &weather,
                        &clip_svc,
                    );
                });
            },
        );
        assert!(
            !preview_panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)),
            "设置页预览渲染不得误消低额度红点"
        );

        // 3. Opening Quota tab acknowledges low quota; subsequent collapsed frames clear the red dot
        //    while keeping `critical_low = true` for the red-tinted ring track.
        panel.open_ai_quota_tab();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
        );
        assert!(panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

        panel.close();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
        );
        let (full_acked, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
        );
        assert_eq!(
            count_capsule_red_dots(&full_acked.shapes),
            0,
            "查看额度页后即使额度仍低，红点也应已清除"
        );
        let ring_after = primary_ai_quota_ring(
            &settings,
            panel.ai_quota_snapshot.as_ref(),
            Some(&panel.ai_low_quota_acked),
            &skin,
        )
        .expect("primary AI quota ring after ack");
        assert!(!ring_after.show_alert_dot);
        assert!(
            ring_after.critical_low,
            "红点清除后圆环本身仍应保持 critical_low 低额度红轨道视觉提示"
        );
    }

    #[test]
    fn ai_quota_sessions_subtab_does_not_clear_dot_and_clicking_capsule_ring_opens_quota_and_clears_it() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let reset_ts = now.timestamp() + 3_600;
        let mut settings = make_ai_quota_test_settings("acc-low", 20, true);
        settings.ai_sessions.enabled = true;
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_ts),
            now.timestamp(),
        ));

        // 1. Initial collapsed state shows red dot.
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
        );
        let (full_init, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
        );
        assert_eq!(count_capsule_red_dots(&full_init.shapes), 1);

        // 2. Viewing Sessions subtab must NOT clear the low-quota red dot.
        panel.open_ai_sessions_tab();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
        );
        assert_eq!(panel.effective_ai_subtab(&settings), AiSubTab::Sessions);
        assert!(!panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

        panel.close();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
        );
        let (full_after_sessions, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
        );
        assert_eq!(
            count_capsule_red_dots(&full_after_sessions.shapes),
            1,
            "仅查看 AI 会话子页不得清除低额度红点"
        );

        // 3. Locate CapsuleWidget::AiQuota hit rect and click it: must switch back to Quota subtab and clear dot.
        let cap_rect = panel.top_last_paw_rect.expect("collapsed capsule rect");
        let skin = active_desktop_skin(&ctx);
        let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
        let cap_s = stage_ui_scale(settings.stage_scale).min(1.06);
        let empty_bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let extras = CapsuleExtras {
            weather: &weather,
            bt_devices: &[],
            sys_bat: None,
            ai_quota_snapshot: panel.ai_quota_snapshot.as_ref(),
            ai_low_quota_acked: Some(&panel.ai_low_quota_acked),
            ai_selected_windows: Some(&panel.ai_selected_window_by_account),
            ai_sessions_snapshot: panel.ai_sessions_snapshot.as_deref(),
            ai_session_completed_acked: Some(&panel.ai_session_completed_acked),
            stock_snapshot: panel.stock_snapshot.as_deref(),
            plugin_capsules: &[],
        };
        let probe_ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&probe_ctx);
        let mut zones = TopCapsuleZones::default();
        let _ = probe_ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 400.0))),
                time: Some(0.28),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                zones = paint_top_island_capsule(
                    &painter,
                    cap_rect,
                    &style,
                    &skin,
                    0.0,
                    1.0,
                    false,
                    1.0,
                    0.0,
                    now,
                    &settings,
                    Pomodoro::Idle,
                    None,
                    None,
                    None,
                    &empty_bag,
                    &extras,
                    None,
                    None,
                    0.0,
                    None,
                    0.0,
                    false,
                    cap_s,
                );
            },
        );
        let ai_pt = zones
            .widget_hits
            .iter()
            .find(|(_, tab, _)| *tab == PawTab::AiQuota)
            .map(|(r, _, _)| r.center())
            .expect("missing CapsuleWidget::AiQuota hit rect");

        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(ai_pt),
            Some(true), 0.30,
        );
        let (_, click_out) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, Some(ai_pt),
            Some(false), 0.35,
        );
        assert!(panel.open, "点击胶囊 AI 额度环应展开百宝袋");
        assert_eq!(panel.active_tab, PawTab::AiQuota);
        assert_eq!(
            panel.ai_subtab,
            AiSubTab::Quota,
            "即使上次停留在 Sessions，点击胶囊 AI 额度环也必须切回 Quota 子页"
        );
        assert!(
            click_out
                .commands
                .iter()
                .any(|c| matches!(c, StageCommand::SetPawTab(PawTab::AiQuota)))
        );

        // Render open Quota frame so render_panel_area acknowledges low quota, then collapse.
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.40,
        );
        assert!(panel.is_ai_low_quota_acked("acc-low", Some(reset_ts)));

        panel.close();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.45,
        );
        let (full_cleared, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.50,
        );
        assert_eq!(
            count_capsule_red_dots(&full_cleared.shapes),
            0,
            "点击胶囊 AI 额度环查看额度后收起，红点应消失"
        );
    }

    #[test]
    fn ai_quota_red_dot_rearms_after_recovery_or_new_reset_window() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let reset_t1 = now.timestamp() + 3_600;
        let settings = make_ai_quota_test_settings("acc-low", 20, true);
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_t1),
            now.timestamp(),
        ));

        // 1. Initial low -> ack by viewing Quota -> collapsed has 0 red dots.
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
        );
        let (full_init, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
        );
        assert_eq!(count_capsule_red_dots(&full_init.shapes), 1);

        panel.open_ai_quota_tab();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
        );
        panel.close();
        let (full_acked, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
        );
        assert_eq!(count_capsule_red_dots(&full_acked.shapes), 0);

        // 2. Small reset_at_ts jitter (<= 600s) keeps ack intact.
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_t1 + 300),
            now.timestamp(),
        ));
        let (full_jitter, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.25,
        );
        assert_eq!(
            count_capsule_red_dots(&full_jitter.shapes),
            0,
            "10 分钟内的 reset_at_ts 抖动不应重新弹出红点"
        );

        // 3. Hysteresis zone (< thresh + 5.0 = 25.0) does NOT re-arm; recovering >= 25.0 DOES re-arm.
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            24.0,
            Some(reset_t1),
            now.timestamp(),
        ));
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.30,
        );
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_t1),
            now.timestamp(),
        ));
        let (full_hyst, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.35,
        );
        assert_eq!(
            count_capsule_red_dots(&full_hyst.shapes),
            0,
            "未恢复至 thresh + 5% 的滞回区间内波动不应重新弹出红点"
        );

        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            25.0,
            Some(reset_t1),
            now.timestamp(),
        ));
        let (full_recovered, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.40,
        );
        assert_eq!(count_capsule_red_dots(&full_recovered.shapes), 0);

        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_t1),
            now.timestamp(),
        ));
        let (full_rearmed_recovery, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.45,
        );
        assert_eq!(
            count_capsule_red_dots(&full_rearmed_recovery.shapes),
            1,
            "恢复至 >= thresh + 5% 后再次跌破阈值应重新亮起红点"
        );

        // 4. Ack again, then shift reset_at_ts by > 600s (new reset window) -> must re-arm red dot.
        panel.open_ai_quota_tab();
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.50,
        );
        panel.close();
        let (full_acked2, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.55,
        );
        assert_eq!(count_capsule_red_dots(&full_acked2.shapes), 0);

        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            12.0,
            Some(reset_t1 + 18_000),
            now.timestamp(),
        ));
        let (full_new_window, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.60,
        );
        assert_eq!(
            count_capsule_red_dots(&full_new_window.shapes),
            1,
            "跨入新重置周期（reset_at_ts 偏移 > 600s）后应重新亮起红点"
        );
    }

    #[test]
    fn ai_quota_low_remind_disabled_and_exact_threshold_control_red_dot() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        // 1. low_quota_remind == false suppresses red dot even when remaining_pct <= threshold.
        let mut settings = make_ai_quota_test_settings("acc-low", 20, false);
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            5.0,
            Some(now.timestamp() + 3_600),
            now.timestamp(),
        ));
        let _ = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.05,
        );
        let (full_disabled, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.10,
        );
        assert_eq!(
            count_capsule_red_dots(&full_disabled.shapes),
            0,
            "关闭 low_quota_remind 时不得显示低额度红点"
        );

        // 2. Exact low_quota_threshold_pct (no .max(10) clamp): threshold 5% -> 8% no dot, 5% shows dot.
        settings.ai_quota.low_quota_remind = true;
        settings.ai_quota.low_quota_threshold_pct = 5;
        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            8.0,
            Some(now.timestamp() + 3_600),
            now.timestamp(),
        ));
        let (full_above, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.15,
        );
        assert_eq!(
            count_capsule_red_dots(&full_above.shapes),
            0,
            "阈值设为 5% 时，剩余 8% 不得误报红点"
        );

        panel.set_ai_quota_snapshot(build_ai_quota_snapshot(
            "acc-low",
            5.0,
            Some(now.timestamp() + 3_600),
            now.timestamp(),
        ));
        let (full_at_thresh, _) = run_ai_quota_top_frame(
            &ctx, &mut panel, &settings, &mut daily, now, &weather, &clip_svc, None, None, 0.20,
        );
        assert_eq!(
            count_capsule_red_dots(&full_at_thresh.shapes),
            1,
            "阈值设为 5% 时，剩余 5% 应显示低额度红点"
        );
    }

    #[test]
    fn messenger_live_banner_renders_ignore_and_view_and_emits_ignore_messenger() {
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::care::notify_queue::NotifyCategory;
        use crate::config::PawAnchorMode;
        use crate::shell::native_stage::{resolve_top_paw_canvas, MonitorWorkArea};

        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(ts) => {
                    out.push((ts.galley.text().to_string(), ts.visual_bounding_rect()));
                }
                egui::Shape::Vec(children) => {
                    for child in children {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let settings = Settings {
            paw_anchor_mode: PawAnchorMode::TopFixed,
            paw_visibility: PawVisibility::Always,
            paw_reduce_motion: true,
            paw_treasure_bag_events: true,
            ..Settings::default()
        };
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
        let screen =
            Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();

        let run = |panel: &mut PawPanelState,
                   daily: &mut DailyState,
                   unreads: &[UnreadItem],
                   cursor: Option<Pos2>,
                   pressed: Option<bool>,
                   t: f64| {
            let mut events = Vec::new();
            if let Some(pos) = cursor {
                events.push(egui::Event::PointerMoved(pos));
                if let Some(down) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: down,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            let mut paw_out = PawFrameOutput::default();
            let full = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    paw_out = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads,
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: true,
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
        };

        // 1. Managed QQ live banner renders both「忽略」and「查看」, clicking「忽略」emits ResolveReminder(IgnoreMessenger(QQ))
        let qq = UnreadItem {
            client: MessengerClient::Qq,
            pid: 707,
            window: 808,
        };
        let qq_bubble = SpeechBubble {
            title: "QQ有新消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(qq))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        let mut panel = PawPanelState::default();
        panel.top_capsule_morph_t = Some(1.0);
        panel.reminders_managed = true;
        panel.bag_is_presenting = true;
        panel.reminder_dispatch_key = Some("messenger-alert-Qq-707".into());
        panel.sync_active_bubble(Some(&qq_bubble), false, Some(NotifyCategory::Messenger));

        let mut t = 0.0_f64;
        let mut full = egui::FullOutput::default();
        let mut out = PawFrameOutput::default();
        for _ in 0..3 {
            let res = run(&mut panel, &mut daily, &[qq], None, None, t);
            full = res.0;
            out = res.1;
            t += 0.05;
        }
        assert!(
            out.interactive_rects[0].width() <= 260.0,
            "QQ banner with 忽略 + 查看 must stay compact <= 260pt, got {}",
            out.interactive_rects[0].width()
        );
        let mut texts = Vec::new();
        for cs in &full.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let title_r = texts
            .iter()
            .find(|(s, _)| s == "QQ有新消息")
            .expect("QQ banner title")
            .1;
        let ignore_r = texts
            .iter()
            .find(|(s, _)| s == "忽略")
            .expect("QQ banner must render 忽略 chip")
            .1;
        let view_r = texts
            .iter()
            .find(|(s, _)| s == "查看")
            .expect("QQ banner must render 查看 button")
            .1;
        assert!(
            title_r.right() < ignore_r.left() && ignore_r.right() < view_r.left(),
            "layout must order title < 忽略 < 查看 without overlap: title={title_r:?}, ign={ignore_r:?}, view={view_r:?}"
        );

        let mut cmds = Vec::new();
        for down in [Some(true), Some(false)] {
            let (_, frame_out) = run(
                &mut panel,
                &mut daily,
                &[qq],
                Some(ignore_r.center()),
                down,
                t,
            );
            cmds.extend(frame_out.commands);
            t += 0.05;
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                StageCommand::ResolveReminder { key, action }
                    if key == "messenger-alert-Qq-707"
                        && matches!(action.as_ref(), StageCommand::IgnoreMessenger(Some(u)) if *u == qq)
            )),
            "clicking 忽略 on managed QQ live banner must emit ResolveReminder(IgnoreMessenger(QQ)): {cmds:?}"
        );
        assert!(
            panel.live_notice_key.is_none() && !panel.open,
            "clicking 忽略 must clear live banner without expanding panel"
        );

        // 2. Standalone WeChat live banner emits direct IgnoreMessenger(WeChat)
        let wechat = UnreadItem {
            client: MessengerClient::WeChat,
            pid: 909,
            window: 1010,
        };
        let wx_bubble = SpeechBubble {
            title: "微信有新消息".into(),
            body: String::new(),
            action_label: Some("查看".into()),
            action: Some(BubbleAction::OpenMessenger(Some(wechat))),
            remaining_secs: 5.5,
            is_messenger_alert: true,
        };
        let mut standalone = PawPanelState::default();
        standalone.top_capsule_morph_t = Some(1.0);
        standalone.sync_active_bubble(Some(&wx_bubble), false, Some(NotifyCategory::Messenger));
        let mut wx_full = egui::FullOutput::default();
        for _ in 0..3 {
            let (f, _) = run(&mut standalone, &mut daily, &[wechat], None, None, t);
            wx_full = f;
            t += 0.05;
        }
        let mut wx_texts = Vec::new();
        for cs in &wx_full.shapes {
            collect_texts(&cs.shape, &mut wx_texts);
        }
        let wx_ign_pt = wx_texts
            .iter()
            .find(|(s, _)| s == "忽略")
            .expect("WeChat live banner must render 忽略 chip")
            .1
            .center();
        let mut direct_cmds = Vec::new();
        for down in [Some(true), Some(false)] {
            let (_, frame_out) = run(
                &mut standalone,
                &mut daily,
                &[wechat],
                Some(wx_ign_pt),
                down,
                t,
            );
            direct_cmds.extend(frame_out.commands);
            t += 0.05;
        }
        assert!(
            direct_cmds
                .iter()
                .any(|c| matches!(c, StageCommand::IgnoreMessenger(Some(u)) if *u == wechat)),
            "clicking 忽略 in standalone mode must emit direct IgnoreMessenger(WeChat): {direct_cmds:?}"
        );
        assert!(standalone.live_notice_key.is_none());
    }

    #[test]
    fn leading_paw_orb_remains_visible_with_multiple_notices_in_capsule_and_notch() {
        use crate::assist::messenger::{MessengerClient, UnreadItem};
        use crate::config::{PawAnchorMode, PawTopShape};
        use crate::shell::native_stage::{resolve_top_paw_canvas_with_shape, MonitorWorkArea};

        let now = Local::now();
        let monitors = [MonitorWorkArea {
            index: 0,
            work_area: (0, 0, 1920, 1040),
            scale_factor_x100: 100,
            primary: true,
        }];
        let weather = WeatherPairSnapshot::default();
        let clip_svc = SafeClipboardService::start(false, || {});
        let mut daily = DailyState::default();
        let unreads = [
            UnreadItem {
                client: MessengerClient::WeChat,
                pid: 111,
                window: 222,
            },
            UnreadItem {
                client: MessengerClient::Qq,
                pid: 333,
                window: 444,
            },
        ];

        for shape in [PawTopShape::Capsule, PawTopShape::Notch] {
            let ctx = egui::Context::default();
            crate::ui::theme::install_fonts_and_theme(&ctx);
            let placement = resolve_top_paw_canvas_with_shape(
                0.5,
                Some(0),
                &monitors,
                shape == PawTopShape::Notch,
            );
            let screen =
                Rect::from_min_size(Pos2::ZERO, Vec2::new(placement.win_w_pt, placement.win_h_pt));
            let settings = Settings {
                paw_anchor_mode: PawAnchorMode::TopFixed,
                paw_top_shape: shape,
                paw_visibility: PawVisibility::Always,
                paw_reduce_motion: true,
                paw_treasure_bag_events: true,
                ..Settings::default()
            };
            let mut panel = PawPanelState::default();
            panel.top_capsule_morph_t = Some(1.0);
            let mut paw_rect = Rect::NOTHING;
            for i in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(i as f64 * 0.05),
                        ..Default::default()
                    },
                    |ctx| {
                        let _ = panel.render_top_fixed(
                            ctx,
                            TopFixedPawInput {
                                now,
                                settings: &settings,
                                daily: &mut daily,
                                pomo: Pomodoro::Idle,
                                sedentary_secs: 0.0,
                                weather: &weather,
                                clip_svc: &clip_svc,
                                recent_otps: &[],
                                media: None,
                                lyrics: None,
                                calendar: None,
                                unreads: &unreads,
                                active_bubble_kind: None,
                                gesture_owns_click: false,
                                is_top_fixed_mode: true,
                                top_presents: false,
                                placement,
                                cursor_in_window: None,
                                pointer_pressed: false,
                                pointer_down: false,
                                dt_anim: 0.05,
                                life_time: i as f32 * 0.05,
                            },
                        );
                        paw_rect = panel.top_last_paw_rect.expect("capsule rect");
                    },
                );
            }
            let orb_pt = Pos2::new(paw_rect.left() + 23.0, paw_rect.center().y);
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(0.25),
                    events: vec![
                        egui::Event::PointerMoved(orb_pt),
                        egui::Event::PointerButton {
                            pos: orb_pt,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    let _ = panel.render_top_fixed(
                        ctx,
                        TopFixedPawInput {
                            now,
                            settings: &settings,
                            daily: &mut daily,
                            pomo: Pomodoro::Idle,
                            sedentary_secs: 0.0,
                            weather: &weather,
                            clip_svc: &clip_svc,
                            recent_otps: &[],
                            media: None,
                            lyrics: None,
                            calendar: None,
                            unreads: &unreads,
                            active_bubble_kind: None,
                            gesture_owns_click: false,
                            is_top_fixed_mode: true,
                            top_presents: false,
                            placement,
                            cursor_in_window: Some(orb_pt),
                            pointer_pressed: true,
                            pointer_down: true,
                            dt_anim: 0.05,
                            life_time: 0.25,
                        },
                    );
                },
            );
        assert!(
            panel.last_press_was_paw_orb,
            "{shape:?} mode with 2+ notices must still render leftmost clickable/draggable Paw orb at {orb_pt:?} inside {paw_rect:?}"
        );
        }
    }

    #[test]
    fn capsule_clock_reflects_pc_clock_date_and_optional_timezone_offset() {
        use chrono::{FixedOffset, NaiveDate};

        let offset = FixedOffset::west_opt(5 * 3600).unwrap();
        let naive_local = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap()
            .and_hms_opt(22, 15, 42)
            .unwrap();
        let dt = DateTime::<Local>::from_naive_utc_and_offset(naive_local - offset, offset);

        let mut settings = Settings::default();
        settings.capsule_clock_show_date = true;
        settings.capsule_clock_show_year = true;
        settings.capsule_clock_show_lunar = false;
        settings.capsule_clock_show_tz = true;
        let layout = format_capsule_clock(dt, &settings);
        assert_eq!(layout.time_str, "22:15");
        assert_eq!(layout.date_line.as_deref(), Some("2026年11月30日"));
        assert_eq!(layout.lunar_line.as_deref(), Some("UTC-5"));
        assert!(clock_has_extended_display(&settings));

        // 公历 + 农历 + 时区同时开启：次行合并为「农历 · 时区」保持两行紧凑布局
        settings.capsule_clock_show_lunar = true;
        let layout_all = format_capsule_clock(dt, &settings);
        assert_eq!(layout_all.date_line.as_deref(), Some("2026年11月30日"));
        assert!(
            layout_all
                .lunar_line
                .as_deref()
                .is_some_and(|s| s.ends_with(" · UTC-5")),
            "期望包含农历与 UTC-5 偏移，实际 {:?}",
            layout_all.lunar_line
        );

        // 仅开启时区偏移
        settings.capsule_clock_show_date = false;
        settings.capsule_clock_show_lunar = false;
        let layout_tz_only = format_capsule_clock(dt, &settings);
        assert_eq!(layout_tz_only.date_line.as_deref(), Some("UTC-5"));
        assert_eq!(layout_tz_only.lunar_line, None);
    }

    #[test]
    fn capsule_ai_quota_ring_follows_selected_window_live_and_persisted() {
        use crate::assist::ai_quota::{
            AiAccount, AiAccountSnapshot, AiAccountStatus, AiProvider, AiQuotaStateSnapshot,
            AiQuotaWindow,
        };
        use std::collections::HashMap;

        let mut settings = Settings::default();
        settings.ai_quota.enabled = true;
        settings.ai_quota.low_quota_remind = true;
        settings.ai_quota.low_quota_threshold_pct = 15;
        let acc_agy = AiAccount {
            id: "local-antigravity".into(),
            provider: AiProvider::Antigravity,
            alias: "Antigravity CLI".into(),
            enabled: true,
            ..AiAccount::default()
        };
        settings.ai_quota.accounts = vec![acc_agy];

        let mut statuses = HashMap::new();
        statuses.insert(
            "local-antigravity".to_string(),
            AiAccountStatus::Live(AiAccountSnapshot {
                plan: "CLI".into(),
                updated_at_ts: 1_796_012_915,
                windows: vec![
                    AiQuotaWindow {
                        label: "Claude/GPT 本周".into(),
                        window_secs: Some(604_800),
                        remaining_pct: 5.5,
                        reset_at_ts: Some(1_796_200_370),
                        count_detail: None,
                    },
                    AiQuotaWindow {
                        label: "Gemini 本周".into(),
                        window_secs: Some(604_800),
                        remaining_pct: 60.4,
                        reset_at_ts: Some(1_796_281_309),
                        count_detail: None,
                    },
                ],
                wallet: None,
                local_tokens: None,
            }),
        );
        let snap = AiQuotaStateSnapshot {
            statuses,
            refreshing: false,
            last_refresh_ts: Some(1_796_012_915),
        };
        let skin = DesktopSkinPalette::mist_mica();

        // 1. 未选定时默认展示最低剩余窗口（Claude/GPT 本周 5.5%，触发低额度告警）
        let default_rings = capsule_ai_quota_rings(&settings, Some(&snap), None, None, &skin);
        assert_eq!(default_rings.len(), 1);
        assert!((default_rings[0].frac - 0.055).abs() < 0.01);
        assert!(default_rings[0].critical_low);
        assert!(default_rings[0].show_alert_dot);

        // 2. 在面板中即时选中 Gemini 本周（通过内存映射）-> 胶囊立即切换展示 60.4% 且不再红警
        let mut live_sel = HashMap::new();
        live_sel.insert("local-antigravity".to_string(), "Gemini 本周".to_string());
        let live_rings =
            capsule_ai_quota_rings(&settings, Some(&snap), None, Some(&live_sel), &skin);
        assert!((live_rings[0].frac - 0.604).abs() < 0.01);
        assert!(!live_rings[0].critical_low);
        assert!(!live_rings[0].show_alert_dot);

        // 3. 持久化到账号配置（重启后内存映射为空）-> 胶囊依然稳稳展示 Gemini 本周 60.4%
        settings.ai_quota.accounts[0].selected_window_label = "Gemini 本周".into();
        let persisted_rings = capsule_ai_quota_rings(&settings, Some(&snap), None, None, &skin);
        assert!((persisted_rings[0].frac - 0.604).abs() < 0.01);
        assert!(!persisted_rings[0].critical_low);
        assert!(!persisted_rings[0].show_alert_dot);
    }

    #[test]
    fn leading_paw_orb_stays_visible_during_music_playback_with_modular_widgets() {
        use crate::assist::bluetooth::{BatterySource, BtDeviceKind};
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_and_theme(&ctx);
        let now = Local::now();
        let mut settings = Settings::default();
        settings.capsule_show_clock = true;
        settings.capsule_show_battery = true;
        settings.capsule_show_weather = true;
        settings.capsule_show_wireless = true;
        settings.weather_enabled = true;

        let weather = WeatherPairSnapshot {
            office: Some(crate::care::CityWeather {
                city: "测试城".into(),
                temp_c: 25.0,
                wmo_code: 0,
                is_day: Some(true),
                ..Default::default()
            }),
            ..WeatherPairSnapshot::default()
        };
        let bt_devices = vec![
            BtDevice {
                id: "mouse-1".into(),
                name: "Mouse".into(),
                battery: Some(35),
                kind: BtDeviceKind::Mouse,
                charging: Some(false),
                connected: true,
                source: BatterySource::default(),
                is_receiver_24g: false,
                updated_unix: 0,
            },
            BtDevice {
                id: "headset-1".into(),
                name: "Headset".into(),
                battery: Some(60),
                kind: BtDeviceKind::Headphones,
                charging: Some(false),
                connected: true,
                source: BatterySource::default(),
                is_receiver_24g: false,
                updated_unix: 0,
            },
        ];
        let media = MediaSnapshot {
            playing: true,
            title: "~~WAVE~~".into(),
            artist: "Artist".into(),
            ..Default::default()
        };
        let bag = PawBagSummary {
            icon: PawBagIcon::Paw,
            has_more_dot: false,
            hover_tooltip: String::new(),
            items: Vec::new(),
        };
        let extras = CapsuleExtras {
            weather: &weather,
            bt_devices: &bt_devices,
            sys_bat: Some((88, true)),
            ai_quota_snapshot: None,
            ai_low_quota_acked: None,
            ai_selected_windows: None,
            ai_sessions_snapshot: None,
            ai_session_completed_acked: None,
            stock_snapshot: None,
            plugin_capsules: &[],
        };
        let style = PawCushionStyle::from_preset(settings.paw_preset, settings.paw_custom_color);
        let skin = DesktopSkinPalette::warm_porcelain();

        let mut zones = TopCapsuleZones::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let w = compute_modular_capsule_width(
                ctx,
                now,
                &settings,
                Pomodoro::Idle,
                true,
                false,
                &bag,
                &extras,
                false,
                1.0,
            );
            let rect = Rect::from_min_size(Pos2::new(10.0, 4.0), Vec2::new(w, 34.0));
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    zones = paint_top_island_capsule_with_surface(
                        ui.painter(),
                        ui.painter(),
                        rect,
                        &style,
                        &skin,
                        0.0,
                        1.0,
                        true,
                        1.0,
                        0.0,
                        None,
                        now,
                        &settings,
                        Pomodoro::Idle,
                        Some(&media),
                        None,
                        None,
                        &bag,
                        &extras,
                        None,
                        None,
                        0.0,
                        None,
                        0.5,
                        false,
                        1.0,
                    );
                });
        });

        let orb = zones
            .paw_orb
            .expect("播放音乐且多组件并存时，最左侧猫爪百宝袋按钮绝不能消失");
        let music = zones
            .music_caption
            .expect("音乐歌词/歌名模块应正常渲染");
        assert!(
            orb.right() < music.left(),
            "猫爪百宝袋应稳居最左侧且不与音乐区重叠: orb={orb:?}, music={music:?}"
        );
    }
}
