//! 顶部灵动胶囊 AI 会话微标与 AI 额度圆环模块。

use super::super::*;
use crate::assist::ai_quota::{AiDisplayMode, AiProvider};
use crate::ui::theme::{linear_premul, linear_scale_alpha, tfont_w};
use chrono::Timelike;

pub(super) const AI_SESSION_COMPLETED_RECENT_SECS: i64 = crate::assist::ai_sessions::COMPLETED_RECENT_SECS;
const AI_SESSION_MAX_VISIBLE_ORBS: usize = 2;
const MAX_CAPSULE_AI_QUOTA_RINGS: usize = 4;
pub(super) const AI_QUOTA_RING_SLOT_W: f32 = 23.0;
pub(super) const AI_QUOTA_RING_GAP: f32 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AiProviderOrbKind {
    Blocked = 0,
    Running = 1,
    Completed = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AiProviderCapsuleOrb {
    pub(super) provider: crate::assist::ai_sessions::AgentProvider,
    pub(super) kind: AiProviderOrbKind,
    pub(super) active_count: usize,
    pub(super) blocked_count: usize,
    pub(super) unread_completed_count: usize,
    pub(super) latest_ts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AiSessionCapsuleStrip {
    pub(super) orbs: Vec<AiProviderCapsuleOrb>,
    pub(super) overflow_providers: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AiSessionCapsuleLayout {
    /// 与顶部已展示的 AI 额度环同品牌的会话状态：分别直接挂载到各自品牌的额度圆环上（零重复图标、零额外占宽）。
    pub(super) merged_on_quota: Vec<AiProviderCapsuleOrb>,
    /// 未在额度环展示的品牌（或未开启额度环时），在右侧以「品牌图标 + 活体波形」药丸形态独立呈现。
    pub(super) standalone: Option<AiSessionCapsuleStrip>,
}

impl AiSessionCapsuleLayout {
    pub(super) fn merged_for(&self, provider: AiProvider) -> Option<&AiProviderCapsuleOrb> {
        self.merged_on_quota
            .iter()
            .find(|orb| agent_provider_to_ai_provider(orb.provider) == Some(provider))
    }
}

pub(in crate::ui::paw_panel) fn agent_provider_to_ai_provider(
    provider: crate::assist::ai_sessions::AgentProvider,
) -> Option<crate::assist::AiProvider> {
    use crate::assist::ai_sessions::AgentProvider;
    match provider {
        AgentProvider::Codex => Some(crate::assist::AiProvider::Codex),
        AgentProvider::ClaudeCode => Some(crate::assist::AiProvider::Claude),
        AgentProvider::Antigravity => Some(crate::assist::AiProvider::Antigravity),
        AgentProvider::WorkBuddy => Some(crate::assist::AiProvider::WorkBuddy),
        AgentProvider::Kiro => Some(crate::assist::AiProvider::Kiro),
        AgentProvider::OpenCode => Some(crate::assist::AiProvider::OpenCodeLocal),
        AgentProvider::GeminiCli => Some(crate::assist::AiProvider::GeminiWeb),
        AgentProvider::KimiCli => Some(crate::assist::AiProvider::KimiCode),
        AgentProvider::CursorAgent
        | AgentProvider::Cline
        | AgentProvider::Windsurf
        | AgentProvider::Trae
        | AgentProvider::QwenCode
        | AgentProvider::Custom => None,
    }
}

pub(in crate::ui::paw_panel) fn ai_provider_to_agent_provider(
    provider: crate::assist::AiProvider,
) -> Option<crate::assist::ai_sessions::AgentProvider> {
    use crate::assist::ai_sessions::AgentProvider;
    use crate::assist::AiProvider;
    match provider {
        AiProvider::Codex => Some(AgentProvider::Codex),
        AiProvider::Claude => Some(AgentProvider::ClaudeCode),
        AiProvider::Antigravity => Some(AgentProvider::Antigravity),
        AiProvider::WorkBuddy => Some(AgentProvider::WorkBuddy),
        AiProvider::Kiro => Some(AgentProvider::Kiro),
        AiProvider::OpenCodeLocal => Some(AgentProvider::OpenCode),
        AiProvider::GeminiWeb => Some(AgentProvider::GeminiCli),
        AiProvider::KimiCode => Some(AgentProvider::KimiCli),
        AiProvider::DeepSeek
        | AiProvider::Glm
        | AiProvider::MiniMax
        | AiProvider::Moonshot
        | AiProvider::OpenRouter
        | AiProvider::OpenCodeGo
        | AiProvider::CursorGrok
        | AiProvider::Doubao
        | AiProvider::Relay => None,
    }
}

pub(in crate::ui::paw_panel) fn agent_provider_sort_rank(provider: crate::assist::ai_sessions::AgentProvider) -> u8 {
    use crate::assist::ai_sessions::AgentProvider;
    match provider {
        AgentProvider::Codex => 0,
        AgentProvider::ClaudeCode => 1,
        AgentProvider::Antigravity => 2,
        AgentProvider::WorkBuddy => 3,
        AgentProvider::CursorAgent => 4,
        AgentProvider::Kiro => 5,
        AgentProvider::OpenCode => 6,
        AgentProvider::GeminiCli => 7,
        AgentProvider::Cline => 8,
        AgentProvider::Windsurf => 9,
        AgentProvider::Trae => 10,
        AgentProvider::KimiCli => 11,
        AgentProvider::QwenCode => 12,
        AgentProvider::Custom => 13,
    }
}

/// 统一绘制全部 14 种 AI 会话提供方的品牌小标：
/// - 已配置官方 SVG 资产的 8 大平台直接像素对齐复用；
/// - 其余平台（Cursor / Windsurf / Trae / Cline / Qwen）以清晰品牌色字母微章呈现，Custom 绘制星标。
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::paw_panel) fn paint_agent_provider_emblem(
    painter: &egui::Painter,
    center: Pos2,
    size_pt: f32,
    provider: crate::assist::ai_sessions::AgentProvider,
    tint_fg: Color32,
    skin: &DesktopSkinPalette,
    alpha: f32,
    s: f32,
) {
    use crate::assist::ai_sessions::AgentProvider;

    if let Some(ai_prov) = agent_provider_to_ai_provider(provider) {
        if super::super::ai_quota_tab::paint_pixel_snapped_logo_tinted(
            painter,
            painter.ctx(),
            center,
            size_pt,
            ai_prov,
            tint_fg,
            alpha,
        ) {
            return;
        }
    }

    let badge_spec: Option<(&'static str, Color32)> = match provider {
        AgentProvider::CursorAgent => Some((
            "Cu",
            if skin.is_dark {
                Color32::from_rgb(0x3B, 0x82, 0xF6)
            } else {
                Color32::from_rgb(0x25, 0x63, 0xEB)
            },
        )),
        AgentProvider::Windsurf => Some((
            "W",
            if skin.is_dark {
                Color32::from_rgb(0x06, 0xB6, 0xD4)
            } else {
                Color32::from_rgb(0x08, 0x91, 0xB2)
            },
        )),
        AgentProvider::Trae => Some((
            "T",
            if skin.is_dark {
                Color32::from_rgb(0x10, 0xB9, 0x81)
            } else {
                Color32::from_rgb(0x05, 0x96, 0x69)
            },
        )),
        AgentProvider::Cline => Some((
            "Cl",
            if skin.is_dark {
                Color32::from_rgb(0x8B, 0x5C, 0xF6)
            } else {
                Color32::from_rgb(0x7C, 0x3A, 0xED)
            },
        )),
        AgentProvider::QwenCode => Some((
            "Q",
            if skin.is_dark {
                Color32::from_rgb(0x63, 0x66, 0xF1)
            } else {
                Color32::from_rgb(0x4F, 0x46, 0xE5)
            },
        )),
        _ => None,
    };

    if let Some((glyph, brand_bg)) = badge_spec {
        let badge_r = Rect::from_center_size(center, Vec2::splat(size_pt));
        painter.rect_filled(
            badge_r,
            (size_pt * 0.28_f32).max(2.2_f32),
            linear_scale_alpha(brand_bg, alpha),
        );
        let mut font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Bold, s);
        font.size = if glyph.len() > 1 {
            (size_pt * 0.56_f32).max(6.2_f32)
        } else {
            (size_pt * 0.68_f32).max(7.0_f32)
        };
        let fg = linear_scale_alpha(Color32::WHITE, alpha);
        let g = painter.layout_no_wrap(glyph.to_owned(), font, fg);
        paint_crisp_galley(
            painter,
            badge_r.center() - g.mesh_bounds.center().to_vec2(),
            g,
            fg,
        );
    } else {
        super::super::tab_helpers::paint_sparkle_4pt(
            painter,
            center,
            (size_pt * 0.36_f32).max(3.6_f32 * s),
            linear_scale_alpha(tint_fg, alpha),
        );
    }
}

pub(super) fn resolve_ai_session_capsule_layout(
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
    if !super::super::ai_sessions_is_active(settings) || !settings.ai_sessions.show_capsule_indicator {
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

pub(super) fn ai_session_capsule_strip_width(strip: &AiSessionCapsuleStrip, s: f32) -> f32 {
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
pub(super) fn paint_ai_quota_session_overlay(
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

pub(super) type AiSessionOrbHit = (Rect, Option<crate::assist::ai_sessions::AgentProvider>);
pub(super) type AiSessionCapsuleStripHit = (Rect, Vec<AiSessionOrbHit>);

/// 异品牌或未开额度环时的独立右侧微标：圆角药丸 `[品牌图标 + 活体波形/状态标]`，与左侧进度圆环造型彻底区隔。
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_ai_session_capsule_strip(
    painter: &egui::Painter,
    strip: &AiSessionCapsuleStrip,
    right_limit: f32,
    content_start: f32,
    cy: f32,
    skin: &DesktopSkinPalette,
    interact_pos: Option<Pos2>,
    detail_alpha: f32,
    s: f32,
) -> Option<AiSessionCapsuleStripHit> {
    let strip_w = ai_session_capsule_strip_width(strip, s);
    let pill_h = 19.5 * s;
    if strip_w <= 0.0 || right_limit - strip_w < content_start + 22.0 * s {
        return None;
    }

    let strip_r = Rect::from_min_size(
        Pos2::new(right_limit - strip_w, cy - pill_h * 0.5),
        Vec2::new(strip_w, pill_h),
    );
    let cutout_col = linear_scale_alpha(skin.surface, detail_alpha);
    let done_blue = if skin.is_dark {
        Color32::from_rgb(0x38, 0x9B, 0xFF)
    } else {
        Color32::from_rgb(0x1D, 0x76, 0xE8)
    };
    let gap = 4.0 * s;
    let logo_sz = 11.4 * s;
    let mut cursor_x = strip_r.left();
    let mut orb_hits = Vec::with_capacity(
        strip.orbs.len() + usize::from(strip.overflow_providers > 0),
    );

    for orb in &strip.orbs {
        let pw = ai_session_pill_width(orb, s);
        let pill_r = Rect::from_min_size(Pos2::new(cursor_x, cy - pill_h * 0.5), Vec2::new(pw, pill_h));
        let hov = interact_pos.is_some_and(|p| pill_r.expand(1.5).contains(p));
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
        paint_agent_provider_emblem(
            painter,
            logo_c,
            logo_sz,
            orb.provider,
            skin.text_primary,
            skin,
            detail_alpha,
            s,
        );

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

        orb_hits.push((pill_r, Some(orb.provider)));
        cursor_x += pw + gap;
    }

    if strip.overflow_providers > 0 {
        let more_txt = format!("+{}", strip.overflow_providers);
        let mut more_font = tfont_w(Surface::Capsule, TypeRole::Axis, Weight::Semibold, s);
        more_font.size = (9.0 * s).max(8.2);
        let more_hit_r = Rect::from_min_size(
            Pos2::new(strip_r.right() - 16.0 * s, cy - pill_h * 0.5),
            Vec2::new(16.0 * s, pill_h),
        );
        let more_hov = interact_pos.is_some_and(|p| more_hit_r.expand(1.5).contains(p));
        let fg = linear_scale_alpha(
            if more_hov {
                skin.text_primary
            } else {
                skin.text_secondary
            },
            detail_alpha,
        );
        let mg = painter.layout_no_wrap(more_txt, more_font, fg);
        let more_r = Rect::from_min_size(
            Pos2::new(strip_r.right() - 16.0 * s, cy - 7.0 * s),
            Vec2::new(16.0 * s, 14.0 * s),
        );
        let more_bg = if more_hov {
            mix_rgb(skin.neutral_chip, skin.text_primary, 0.12)
        } else {
            skin.neutral_chip
        };
        painter.rect_filled(more_r, 7.0 * s, linear_scale_alpha(more_bg, detail_alpha));
        paint_crisp_galley(
            painter,
            more_r.center() - mg.mesh_bounds.center().to_vec2(),
            mg,
            fg,
        );
        orb_hits.push((more_hit_r, None));
    }

    Some((strip_r, orb_hits))
}


#[derive(Clone, Debug)]
pub(super) struct CapsuleAiQuotaRing {
    pub(super) account_id: String,
    pub(super) frac: f32,
    pub(super) extra_rings: Vec<f32>,
    pub(super) arc_col: Color32,
    pub(super) provider: AiProvider,
    pub(super) show_alert_dot: bool,
    pub(super) critical_low: bool,
}

pub(super) fn pick_capsule_ai_quota_accounts(
    settings: &Settings,
) -> Vec<&crate::assist::ai_quota::AiAccount> {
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

pub(super) fn capsule_ai_quota_rings_width(count: usize, s: f32) -> f32 {
    if count == 0 {
        return 0.0;
    }
    count as f32 * AI_QUOTA_RING_SLOT_W * s
        + count.saturating_sub(1) as f32 * AI_QUOTA_RING_GAP * s
}

pub(super) fn capsule_ai_quota_rings(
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
                acc_snap.and_then(|s| super::super::ai_account_selected_reset_ts(s, sel_lbl));
            let is_acked = acked.is_some_and(|map| {
                super::super::is_ai_low_quota_acked_in_map(map, &acc.id, cur_reset_ts)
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
            let extra_rings = if settings.ai_quota.capsule_multi_ring {
                acc_snap
                    .map(|s| {
                        let mut wins: Vec<&crate::assist::ai_quota::AiQuotaWindow> =
                            s.windows.iter().collect();
                        wins.sort_by_key(|w| w.window_secs.unwrap_or(i64::MAX));
                        wins.into_iter()
                            .skip(1)
                            .take(2)
                            .map(|w| {
                                (w.display_pct(settings.ai_quota.display_mode) / 100.0)
                                    .clamp(0.0, 1.0)
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let now_local = chrono::Local::now();
            let in_offpeak =
                settings.ai_quota.is_in_offpeak_at(now_local.hour(), now_local.minute());
            let arc_col = if in_offpeak && !critical_low && used_pct < 80.0 {
                skin.sage
            } else {
                super::super::ai_quota_tab::quota_semantic_color(
                    used_pct,
                    acc.effective_rgb(),
                    skin,
                )
            };
            CapsuleAiQuotaRing {
                account_id: acc.id.clone(),
                frac: frac.clamp(0.0, 1.0),
                extra_rings,
                arc_col,
                provider: acc.provider,
                show_alert_dot,
                critical_low,
            }
        })
        .collect()
}

#[cfg(test)]
pub(super) fn primary_ai_quota_ring(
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
